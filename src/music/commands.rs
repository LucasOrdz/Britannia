use lavalink_rs::model::search::SearchEngines;
use lavalink_rs::prelude::*;
use serenity::all::{ChannelId, Context as SerenityContext, FullEvent, GuildId};

use crate::{Context, Data, Error};

async fn enqueue_track(
    serenity_ctx: &SerenityContext,
    lavalink: &LavalinkClient,
    guild_id: GuildId,
    channel_id: ChannelId,
    query: &str,
) -> Result<String, Error> {
    let manager = songbird::get(serenity_ctx)
        .await
        .ok_or("Songbird no está inicializado.")?;

    if lavalink.get_player_context(guild_id).is_none() {
        let (connection_info, _) = manager.join_gateway(guild_id, channel_id).await?;
        lavalink.create_player_context(guild_id, connection_info).await?;
    }

    let player = lavalink
        .get_player_context(guild_id)
        .ok_or("No se pudo obtener el reproductor de Lavalink.")?;

    let search = if query.starts_with("http://") || query.starts_with("https://") {
        query.to_string()
    } else {
        SearchEngines::SoundCloud.to_query(query)?
    };

    let loaded = lavalink.load_tracks(guild_id, &search).await?;

    let track = match loaded.data {
        Some(TrackLoadData::Track(t)) => t,
        Some(TrackLoadData::Search(mut list)) if !list.is_empty() => list.remove(0),
        Some(TrackLoadData::Playlist(mut pl)) if !pl.tracks.is_empty() => pl.tracks.remove(0),
        _ => return Err(format!("No se encontró audio para: `{query}`").into()),
    };

    let title = format!("{} - {}", track.info.author, track.info.title);
    let is_playing = player.get_player().await?.track.is_some();
    if is_playing {
        player.queue(track)?;
        Ok(format!("🎵 Añadido a la cola: **{title}**"))
    } else {
        player.play(&track).await?;
        Ok(format!("🎵 Reproduciendo: **{title}**"))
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

    match enqueue_track(ctx, &data.lavalink, guild_id, channel_id, query).await {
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
        &ctx.data().lavalink,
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

    ctx.data().lavalink.delete_player(guild_id).await?;
    if manager.get(guild_id).is_some() {
        manager.remove(guild_id).await?;
    }

    ctx.say("⏹️ Reproducción detenida y desconectado.").await?;
    Ok(())
}

#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn pause(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().ok_or("Este comando solo funciona en servidores.")?;
    let player = ctx
        .data()
        .lavalink
        .get_player_context(guild_id)
        .ok_or("No hay reproducción activa.")?;

    player.set_pause(true).await?;
    ctx.say("⏸️ Pausado.").await?;
    Ok(())
}

#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn resume(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().ok_or("Este comando solo funciona en servidores.")?;
    let player = ctx
        .data()
        .lavalink
        .get_player_context(guild_id)
        .ok_or("No hay reproducción activa.")?;

    player.set_pause(false).await?;
    ctx.say("▶️ Reanudado.").await?;
    Ok(())
}

#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn skip(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().ok_or("Este comando solo funciona en servidores.")?;
    let player = ctx
        .data()
        .lavalink
        .get_player_context(guild_id)
        .ok_or("No hay reproducción activa.")?;

    player.skip()?;
    ctx.say("⏭️ Canción saltada.").await?;
    Ok(())
}
