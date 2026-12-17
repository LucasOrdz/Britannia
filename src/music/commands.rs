use songbird::input::Compose;
use serenity::all::{ChannelId, Context as SerenityContext, FullEvent, GuildId};
use songbird::events::{Event, EventContext, EventHandler as VoiceEventHandler, TrackEvent};
use songbird::input::YoutubeDl;

use crate::{Context, Data, Error};

struct TrackErrorLogger;

#[serenity::async_trait]
impl VoiceEventHandler for TrackErrorLogger {
    async fn act(&self, ctx: &EventContext<'_>) -> Option<Event> {
        if let EventContext::Track(track_list) = ctx {
            for (state, handle) in *track_list {
                eprintln!(
                    "Error en pista {:?}: {:?}",
                    handle.uuid(),
                    state.playing
                );
            }
        }
        None
    }
}

async fn enqueue_track(
    serenity_ctx: &SerenityContext,
    http: &reqwest::Client,
    guild_id: GuildId,
    channel_id: ChannelId,
    query: &str,
) -> Result<String, Error> {
    let manager = songbird::get(serenity_ctx)
        .await
        .ok_or("Songbird no está inicializado.")?;

    let call_lock = match manager.get(guild_id) {
        Some(call) => call,
        None => manager.join(guild_id, channel_id).await?,
    };

    let target = if query.starts_with("http://") || query.starts_with("https://") {
        query.to_string()
    } else {
        format!("ytsearch:{query}")
    };

    let mut src = YoutubeDl::new(http.clone(), target);
    let metadata = src
        .aux_metadata()
        .await
        .map_err(|_| format!("No se pudo encontrar o cargar audio para: `{query}`"))?;

    let title = metadata.title.unwrap_or_else(|| query.to_string());

    let mut handler = call_lock.lock().await;
    let handle = handler.enqueue_input(src.into()).await;
    let _ = handle.add_event(Event::Track(TrackEvent::Error), TrackErrorLogger);
    let len = handler.queue().len();
    drop(handler);

    if len <= 1 {
        Ok(format!("🎵 Reproduciendo: **{title}**"))
    } else {
        Ok(format!("🎵 Añadido a la cola (#{len}): **{title}**"))
    }
}

pub async fn handle_message_event(
    ctx: &SerenityContext,
    event: &FullEvent,
    data: &Data,
) -> Result<(), Error> {
    let FullEvent::Message { new_message } = event else {
        return Ok(());
    };

    if new_message.author.bot || new_message.content.starts_with('!') {
        return Ok(());
    }

    let Some(guild_id) = new_message.guild_id else {
        return Ok(());
    };

    let is_music_channel = new_message
        .channel(&ctx.http)
        .await
        .ok()
        .and_then(|ch| ch.guild())
        .map(|gc| {
            let name = gc.name.to_lowercase();
            gc.id.get() == 886485162978869268
                || name.contains("musica")
                || name.contains("música")
                || name.contains("music")
        })
        .unwrap_or(false);

    if !is_music_channel {
        return Ok(());
    }

    let channel_id = ctx
        .cache
        .guild(guild_id)
        .and_then(|g| g.voice_states.get(&new_message.author.id).and_then(|vs| vs.channel_id));

    let Some(channel_id) = channel_id else {
        let _ = new_message
            .reply(&ctx.http, "❌ Debes estar en un canal de voz.")
            .await;
        return Ok(());
    };

    let query = new_message.content.trim();
    if query.is_empty() {
        return Ok(());
    }

    match enqueue_track(ctx, &data.http, guild_id, channel_id, query).await {
        Ok(msg) => {
            let _ = new_message.reply(&ctx.http, msg).await;
        }
        Err(e) => {
            let _ = new_message.reply(&ctx.http, format!("❌ {e}")).await;
        }
    }

    Ok(())
}

#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn play(
    ctx: Context<'_>,
    #[description = "URL o búsqueda (nombre y artista)"]
    #[rest]
    query: String,
) -> Result<(), Error> {
    ctx.defer().await?;

    let (guild_id, channel_id) = {
        let guild = ctx
            .guild()
            .ok_or("Este comando solo funciona en servidores.")?;
        let channel_id = guild
            .voice_states
            .get(&ctx.author().id)
            .and_then(|vs| vs.channel_id)
            .ok_or("Debes estar en un canal de voz.")?;
        (guild.id, channel_id)
    };

    let msg = enqueue_track(
        ctx.serenity_context(),
        &ctx.data().http,
        guild_id,
        channel_id,
        &query,
    )
    .await?;

    ctx.say(msg).await?;
    Ok(())
}

#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn stop(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().ok_or("Este comando solo funciona en servidores.")?;
    let manager = songbird::get(ctx.serenity_context())
        .await
        .ok_or("Songbird no está inicializado.")?;

    if let Some(call_lock) = manager.get(guild_id) {
        let handler = call_lock.lock().await;
        handler.queue().stop();
        drop(handler);
        manager.remove(guild_id).await?;
        ctx.say("⏹️ Reproducción detenida y desconectado.").await?;
    } else {
        ctx.say("No estoy conectado a ningún canal de voz.").await?;
    }

    Ok(())
}

#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn pause(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().ok_or("Este comando solo funciona en servidores.")?;
    let manager = songbird::get(ctx.serenity_context())
        .await
        .ok_or("Songbird no está inicializado.")?;

    let call_lock = manager
        .get(guild_id)
        .ok_or("No estoy conectado a ningún canal de voz.")?;

    let handler = call_lock.lock().await;
    handler.queue().pause()?;
    ctx.say("⏸️ Pausado.").await?;

    Ok(())
}

#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn resume(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().ok_or("Este comando solo funciona en servidores.")?;
    let manager = songbird::get(ctx.serenity_context())
        .await
        .ok_or("Songbird no está inicializado.")?;

    let call_lock = manager
        .get(guild_id)
        .ok_or("No estoy conectado a ningún canal de voz.")?;

    let handler = call_lock.lock().await;
    handler.queue().resume()?;
    ctx.say("▶️ Reanudado.").await?;

    Ok(())
}

#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn skip(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().ok_or("Este comando solo funciona en servidores.")?;
    let manager = songbird::get(ctx.serenity_context())
        .await
        .ok_or("Songbird no está inicializado.")?;

    let call_lock = manager
        .get(guild_id)
        .ok_or("No estoy conectado a ningún canal de voz.")?;

    let handler = call_lock.lock().await;
    if handler.queue().is_empty() {
        ctx.say("No hay canciones en la cola.").await?;
        return Ok(());
    }

    handler.queue().skip()?;
    ctx.say("⏭️ Canción saltada.").await?;

    Ok(())
}
