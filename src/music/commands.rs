use std::sync::Arc;
use std::time::Duration;

use lavalink_rs::model::events::{Ready, TrackEnd, TrackEndReason, TrackException, TrackStart};
use lavalink_rs::model::track::TrackData;
use lavalink_rs::model::BoxFuture;
use lavalink_rs::prelude::*;
use serenity::all::{
    ButtonStyle, ChannelId, ComponentInteraction, Context as SerenityContext, CreateActionRow,
    CreateButton, CreateEmbed, CreateEmbedFooter, CreateInteractionResponse,
    CreateInteractionResponseMessage, CreateMessage, EditMessage, FullEvent, GuildId, Http,
    Interaction, VoiceState,
};

use crate::{AppState, Context, Data, Error, Requester};

const EMBED_COLOR: u32 = 0x2B2D31;
const INVITE_EMBED_COLOR: u32 = 0xE84A0A;
const INVITE_COVER_IMAGE: &str = "https://cdn.discordapp.com/app-icons/1583165675474780162/b313277b71eab89b5c1a174d3b2427b8.png?size=1024&keep_aspect_ratio=true";
const INVITE_ICON_IMAGE: &str = "https://cdn.discordapp.com/app-icons/1583165675474780162/f7f9d7b066ab37e4fefbfec7eeb1b7a4.png?size=256";
const EPHEMERAL_LIFETIME: Duration = Duration::from_secs(10);
const MAX_HISTORY_PER_GUILD: usize = 50;

fn is_music_channel_info(id: ChannelId, name: &str) -> bool {
    let lower = name.to_lowercase();
    id.get() == 886485162978869268
        || lower.contains("musica")
        || lower.contains("música")
        || lower.contains("music")
}

fn format_time(ms: u64) -> String {
    let total_seconds = ms / 1000;
    format!("{:02}:{:02}", total_seconds / 60, total_seconds % 60)
}

fn player_components(paused: bool) -> Vec<CreateActionRow> {
    vec![CreateActionRow::Buttons(vec![
        CreateButton::new("music_prev")
            .label("⏮")
            .style(ButtonStyle::Secondary),
        CreateButton::new("music_pause")
            .label(if paused { "▶" } else { "⏸" })
            .style(if paused {
                ButtonStyle::Primary
            } else {
                ButtonStyle::Secondary
            }),
        CreateButton::new("music_skip")
            .label("⏭")
            .style(ButtonStyle::Secondary),
        CreateButton::new("music_stop")
            .label("⏹")
            .style(ButtonStyle::Secondary),
        CreateButton::new("music_queue")
            .label("Cola")
            .style(ButtonStyle::Secondary),
    ])]
}

fn build_embed(
    track: &TrackData,
    position_ms: u64,
    queue_len: usize,
    requester: Option<&Requester>,
) -> CreateEmbed {
    let info = &track.info;
    let title = info.title.replace('[', "\\[").replace(']', "\\]");
    let title_part = match info.uri.as_deref().filter(|uri| !uri.is_empty()) {
        Some(uri) => format!("**[{title}]({uri})**"),
        None => format!("**{title}**"),
    };

    let description = format!(
        "{title_part}\n{} · `{} / {}`",
        info.author,
        format_time(position_ms),
        format_time(info.length)
    );

    let user = requester
        .map(|(_, name)| name.clone())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "Desconocido".to_string());

    let mut embed = CreateEmbed::new()
        .color(EMBED_COLOR)
        .description(description)
        .footer(CreateEmbedFooter::new(format!(
            "Pedido por {user} · {queue_len} en cola"
        )));

    if let Some(artwork) = info.artwork_url.as_deref().filter(|url| !url.is_empty()) {
        embed = embed.thumbnail(artwork);
    }

    embed
}

async fn edit_or_send_embed(
    http: &Http,
    state: &AppState,
    guild_id: GuildId,
    channel_id: ChannelId,
    embed: CreateEmbed,
    components: Vec<CreateActionRow>,
    move_to_bottom: bool,
) -> Result<(), Error> {
    // Serialize player-panel updates: on_track_start and the play command can
    // race and both send a new message, leaving duplicate panels in the chat.
    let _guard = state.player_message_lock.lock().await;

    if !move_to_bottom {
        let existing = state
            .player_messages
            .lock()
            .unwrap()
            .get(&guild_id)
            .copied();

        if let Some((stored_channel_id, message_id)) = existing {
            let edited = stored_channel_id
                .edit_message(
                    http,
                    message_id,
                    EditMessage::new()
                        .content("")
                        .embed(embed.clone())
                        .components(components.clone()),
                )
                .await;

            if edited.is_ok() {
                return Ok(());
            }
        }
    }

    // The panel must always stay at the bottom of the chat: remove the old
    // player message (if any) and send a fresh one at the end of the channel.
    let old_message = state.player_messages.lock().unwrap().remove(&guild_id);
    if let Some((old_channel_id, old_message_id)) = old_message {
        let _ = old_channel_id.delete_message(http, old_message_id).await;
    }

    let message = channel_id
        .send_message(
            http,
            CreateMessage::new().embed(embed).components(components),
        )
        .await?;

    state
        .player_messages
        .lock()
        .unwrap()
        .insert(guild_id, (channel_id, message.id));

    Ok(())
}

async fn refresh_player_message(
    http: &Http,
    state: &AppState,
    lavalink: &LavalinkClient,
    guild_id: GuildId,
    channel_id: ChannelId,
    fallback_requester: Option<Requester>,
    move_to_bottom: bool,
) -> Result<(), Error> {
    let Some(player_context) = lavalink.get_player_context(guild_id) else {
        return Ok(());
    };

    let player = player_context.get_player().await?;
    let Some(track) = player.track.clone() else {
        return Ok(());
    };

    let queue_len = player_context.get_queue().get_count().await.unwrap_or(0);
    let requester = state
        .current_requester
        .lock()
        .unwrap()
        .get(&guild_id)
        .cloned()
        .or(fallback_requester);

    let embed = build_embed(&track, player.state.position, queue_len, requester.as_ref());
    let components = player_components(player.paused);

    edit_or_send_embed(
        http,
        state,
        guild_id,
        channel_id,
        embed,
        components,
        move_to_bottom,
    )
    .await
}

async fn finalize_player_message_with_text(
    http: &Http,
    state: &AppState,
    guild_id: GuildId,
    text: &str,
) -> Result<(), Error> {
    let existing = state
        .player_messages
        .lock()
        .unwrap()
        .get(&guild_id)
        .copied();

    if let Some((channel_id, message_id)) = existing {
        let _ = channel_id
            .edit_message(
                http,
                message_id,
                EditMessage::new()
                    .content(text)
                    .embeds(vec![])
                    .components(vec![]),
            )
            .await;
    }

    Ok(())
}

async fn finalize_player_message(
    http: &Http,
    state: &AppState,
    guild_id: GuildId,
) -> Result<(), Error> {
    finalize_player_message_with_text(http, state, guild_id, "Reproducción finalizada").await
}

fn cancel_idle_disconnect(state: &AppState, guild_id: GuildId) {
    if let Some(handle) = state.idle_tasks.lock().unwrap().remove(&guild_id) {
        handle.abort();
    }
}

fn schedule_idle_disconnect(
    state: Arc<AppState>,
    lavalink: LavalinkClient,
    guild_id: GuildId,
) {
    if state.idle_timeout.is_zero() {
        return;
    }

    let mut tasks = state.idle_tasks.lock().unwrap();
    if tasks.contains_key(&guild_id) {
        return;
    }

    let timeout = state.idle_timeout;
    let state_for_task = Arc::clone(&state);
    let handle = tokio::spawn(async move {
        tokio::time::sleep(timeout).await;

        // If the task was already cancelled/removed, do not disconnect.
        if state_for_task
            .idle_tasks
            .lock()
            .unwrap()
            .remove(&guild_id)
            .is_none()
        {
            return;
        }

        let _ = lavalink.delete_player(guild_id).await;
        if let Some(manager) = state_for_task.songbird.get() {
            if manager.get(guild_id).is_some() {
                let _ = manager.remove(guild_id).await;
            }
        }

        reset_guild_playback_state(&state_for_task, guild_id);
        if let Some(http) = state_for_task.http.get() {
            let _ = finalize_player_message_with_text(
                http,
                &state_for_task,
                guild_id,
                "Desconectado por inactividad",
            )
            .await;
        }
    });

    tasks.insert(guild_id, handle);
}

fn reset_guild_playback_state(state: &AppState, guild_id: GuildId) {
    state.requesters.lock().unwrap().remove(&guild_id);
    state.current_requester.lock().unwrap().remove(&guild_id);
    state.current_tracks.lock().unwrap().remove(&guild_id);
    state.history.lock().unwrap().remove(&guild_id);
}

async fn stop_playback(
    ctx: &SerenityContext,
    data: &Data,
    guild_id: GuildId,
) -> Result<(), Error> {
    cancel_idle_disconnect(&data.state, guild_id);

    let manager = songbird::get(ctx)
        .await
        .ok_or("Songbird no está inicializado.")?;

    data.lavalink.delete_player(guild_id).await?;
    if manager.get(guild_id).is_some() {
        manager.remove(guild_id).await?;
    }

    reset_guild_playback_state(&data.state, guild_id);
    Ok(())
}

async fn enqueue_track(
    serenity_ctx: &SerenityContext,
    lavalink: &LavalinkClient,
    state: &AppState,
    guild_id: GuildId,
    channel_id: ChannelId,
    requester: Requester,
    query: &str,
) -> Result<String, Error> {
    let manager = songbird::get(serenity_ctx)
        .await
        .ok_or("Songbird no está inicializado.")?;

    cancel_idle_disconnect(state, guild_id);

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
        format!("ytmsearch:{query}")
    };

    let loaded = lavalink.load_tracks(guild_id, &search).await?;

    let (tracks, playlist_name): (Vec<TrackData>, Option<String>) = match loaded.data {
        Some(TrackLoadData::Track(t)) => (vec![t], None),
        Some(TrackLoadData::Search(mut list)) if !list.is_empty() => (vec![list.remove(0)], None),
        Some(TrackLoadData::Playlist(pl)) if !pl.tracks.is_empty() => {
            (pl.tracks, Some(pl.info.name))
        }
        _ => return Err(format!("No se encontró audio para: `{query}`").into()),
    };

    let track_title = |track: &TrackData| format!("{} - {}", track.info.author, track.info.title);
    let is_playing = player.get_player().await?.track.is_some();

    // One requester entry per track so on_track_start pops them in order.
    // Scoped so the MutexGuard is dropped before any `.await` (keeps the future `Send`).
    {
        let mut requesters = state.requesters.lock().unwrap();
        let queue = requesters.entry(guild_id).or_default();
        for _ in &tracks {
            queue.push_back(requester.clone());
        }
    }

    if is_playing {
        for track in &tracks {
            player.queue(track.clone())?;
        }

        return Ok(match playlist_name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
            Some(name) => format!(
                "🎵 Añadidas **{}** canciones de **{name}** a la cola",
                tracks.len()
            ),
            None if tracks.len() == 1 => {
                format!("🎵 Añadido a la cola: **{}**", track_title(&tracks[0]))
            }
            None => format!("🎵 Añadidas **{}** canciones a la cola", tracks.len()),
        });
    }

    let first = &tracks[0];
    state
        .current_requester
        .lock()
        .unwrap()
        .insert(guild_id, requester);
    player.play(first).await?;
    for track in &tracks[1..] {
        player.queue(track.clone())?;
    }

    Ok(match playlist_name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        Some(name) if tracks.len() > 1 => format!(
            "🎵 Reproduciendo **{}** · **{}** canciones de **{name}** en cola",
            track_title(first),
            tracks.len() - 1
        ),
        Some(name) => format!("🎵 Reproduciendo: **{}** · playlist **{name}**", track_title(first)),
        None => format!("🎵 Reproduciendo: **{}**", track_title(first)),
    })
}

pub fn on_ready(
    client: LavalinkClient,
    _session_id: String,
    event: &Ready,
) -> BoxFuture<'_, ()> {
    let resumed = event.resumed;

    Box::pin(async move {
        // After a Lavalink restart the node gives us a brand new session, so
        // any player context cached in lavalink-rs is stale and its Lavalink
        // player has no voice connection. Drop them so the next play rejoins.
        if !resumed {
            let _ = client.delete_all_player_contexts().await;
        }
    })
}

pub fn on_track_start(
    client: LavalinkClient,
    _session_id: String,
    event: &TrackStart,
) -> BoxFuture<'_, ()> {
    let event = event.clone();

    Box::pin(async move {
        let Ok(state) = client.data::<AppState>() else {
            return;
        };

        let guild_id = GuildId::new(event.guild_id.0);
        cancel_idle_disconnect(&state, guild_id);

        let previous_track = {
            let mut current = state.current_tracks.lock().unwrap();
            current.insert(guild_id, event.track.clone())
        };

        if let Some(previous) = previous_track {
            let previous_requester = state
                .current_requester
                .lock()
                .unwrap()
                .get(&guild_id)
                .cloned();

            if let Some(requester) = previous_requester {
                let mut histories = state.history.lock().unwrap();
                let history = histories.entry(guild_id).or_default();
                history.push((previous, requester));
                if history.len() > MAX_HISTORY_PER_GUILD {
                    let excess = history.len() - MAX_HISTORY_PER_GUILD;
                    history.drain(..excess);
                }
            }
        }

        let next_requester = {
            let mut requesters = state.requesters.lock().unwrap();
            match requesters.get_mut(&guild_id) {
                Some(queue) => queue.pop_front(),
                None => None,
            }
        };

        if let Some(requester) = next_requester {
            state
                .current_requester
                .lock()
                .unwrap()
                .insert(guild_id, requester);
        }

        let requester = state
            .current_requester
            .lock()
            .unwrap()
            .get(&guild_id)
            .cloned();

        let queue_len = if let Some(player) = client.get_player_context(guild_id) {
            player.get_queue().get_count().await.unwrap_or(0)
        } else {
            0
        };

        let existing_channel = state
            .player_messages
            .lock()
            .unwrap()
            .get(&guild_id)
            .map(|(channel_id, _)| *channel_id);

        let Some(channel_id) = existing_channel else {
            return;
        };
        let Some(http) = state.http.get() else {
            return;
        };

        let embed = build_embed(&event.track, 0, queue_len, requester.as_ref());
        let components = player_components(false);

        // Track changes move the player panel to the bottom of the chat.
        let _ = edit_or_send_embed(
            http,
            &state,
            guild_id,
            channel_id,
            embed,
            components,
            true,
        )
        .await;
    })
}

pub fn on_track_exception(
    _client: LavalinkClient,
    _session_id: String,
    event: &TrackException,
) -> BoxFuture<'_, ()> {
    let guild_id = event.guild_id.0;
    let title = event.track.info.title.clone();
    let message = event.exception.message.clone();
    let cause = event.exception.cause.clone();

    Box::pin(async move {
        eprintln!(
            "[TrackException] guild={guild_id} track={title} | message={message} | cause={cause}"
        );
    })
}

pub fn on_track_end(
    client: LavalinkClient,
    _session_id: String,
    event: &TrackEnd,
) -> BoxFuture<'_, ()> {
    let event = event.clone();

    Box::pin(async move {
        let Ok(state) = client.data::<AppState>() else {
            return;
        };

        let guild_id = GuildId::new(event.guild_id.0);
        cancel_idle_disconnect(&state, guild_id);

        if matches!(event.reason, TrackEndReason::Stopped) {
            if let Some(player) = client.get_player_context(guild_id) {
                let count = player.get_queue().get_count().await.unwrap_or(0);
                if count == 0 {
                    reset_guild_playback_state(&state, guild_id);
                    if let Some(http) = state.http.get() {
                        let _ = finalize_player_message(http, &state, guild_id).await;
                    }
                    schedule_idle_disconnect(Arc::clone(&state), client.clone(), guild_id);
                }
            }
            return;
        }

        let continues = matches!(
            event.reason,
            TrackEndReason::Finished | TrackEndReason::LoadFailed
        );
        if !continues {
            return;
        }

        // Give lavalink-rs time to start the next queued track before deciding
        // that playback has finished.
        tokio::time::sleep(Duration::from_millis(500)).await;

        let Some(player) = client.get_player_context(guild_id) else {
            return;
        };

        let player_data = player.get_player().await;
        let queue_len = player.get_queue().get_count().await.unwrap_or(0);
        let no_track = player_data
            .as_ref()
            .map(|p| p.track.is_none())
            .unwrap_or(true);

        if no_track && queue_len == 0 {
            reset_guild_playback_state(&state, guild_id);
            if let Some(http) = state.http.get() {
                let _ = finalize_player_message(http, &state, guild_id).await;
            }
            schedule_idle_disconnect(Arc::clone(&state), client.clone(), guild_id);
        }
    })
}

async fn queue_content(lavalink: &LavalinkClient, guild_id: GuildId) -> String {
    let Some(player) = lavalink.get_player_context(guild_id) else {
        return "No hay reproducción activa.".to_string();
    };

    let queue = match player.get_queue().get_queue().await {
        Ok(queue) => queue,
        Err(_) => return "No se pudo obtener la cola.".to_string(),
    };

    if queue.is_empty() {
        return "La cola está vacía.".to_string();
    }

    let mut lines = vec!["Próximas canciones:".to_string()];
    for (index, item) in queue.iter().take(10).enumerate() {
        let info = &item.track.info;
        let title: String = info.title.chars().take(80).collect();
        let author: String = info.author.chars().take(40).collect();
        lines.push(format!("{}. **{}** — {}", index + 1, title, author));
    }

    if queue.len() > 10 {
        lines.push(format!("… y {} más.", queue.len() - 10));
    }

    lines.join("\n")
}

async fn respond_ephemeral(
    component: &ComponentInteraction,
    http: &Arc<Http>,
    content: impl Into<String>,
) {
    let sent = component
        .create_response(
            http.as_ref(),
            CreateInteractionResponse::Message(
                CreateInteractionResponseMessage::new()
                    .content(content)
                    .ephemeral(true),
            ),
        )
        .await;

    if sent.is_ok() {
        let http = Arc::clone(http);
        let token = component.token.clone();
        tokio::spawn(async move {
            tokio::time::sleep(EPHEMERAL_LIFETIME).await;
            let _ = http.delete_original_interaction_response(&token).await;
        });
    }
}

pub async fn send_ephemeral_autodelete(
    ctx: Context<'_>,
    content: impl Into<String>,
) -> Result<(), Error> {
    let was_deferred = match ctx {
        poise::Context::Application(app) => app
            .has_sent_initial_response
            .load(std::sync::atomic::Ordering::SeqCst),
        poise::Context::Prefix(_) => false,
    };

    let handle = ctx
        .send(
            poise::CreateReply::default()
                .content(content)
                .ephemeral(true),
        )
        .await?;

    let http = ctx.serenity_context().http.clone();
    match ctx {
        poise::Context::Application(app) => {
            let token = app.interaction.token.clone();
            if was_deferred {
                if let Ok(message) = handle.into_message().await {
                    tokio::spawn(async move {
                        tokio::time::sleep(EPHEMERAL_LIFETIME).await;
                        let _ = http.delete_followup_message(&token, message.id).await;
                    });
                }
            } else {
                tokio::spawn(async move {
                    tokio::time::sleep(EPHEMERAL_LIFETIME).await;
                    let _ = http.delete_original_interaction_response(&token).await;
                });
            }
        }
        poise::Context::Prefix(_) => {
            if let Ok(message) = handle.into_message().await {
                let channel_id = message.channel_id;
                let message_id = message.id;
                tokio::spawn(async move {
                    tokio::time::sleep(EPHEMERAL_LIFETIME).await;
                    let _ = http.delete_message(channel_id, message_id, None).await;
                });
            }
        }
    }

    Ok(())
}

async fn handle_component_interaction(
    ctx: &SerenityContext,
    component: &ComponentInteraction,
    data: &Data,
) -> Result<(), Error> {
    let custom_id = component.data.custom_id.as_str();
    if !custom_id.starts_with("music_") {
        return Ok(());
    }

    let Some(guild_id) = component.guild_id else {
        respond_ephemeral(component, &ctx.http, "Solo disponible en servidores.").await;
        return Ok(());
    };

    if custom_id == "music_queue" {
        let content = queue_content(&data.lavalink, guild_id).await;
        respond_ephemeral(component, &ctx.http, content).await;
        return Ok(());
    }

    let bot_id = ctx.cache.current_user().id;
    let voice_channels = ctx.cache.guild(guild_id).map(|guild| {
        let user_channel = guild
            .voice_states
            .get(&component.user.id)
            .and_then(|state| state.channel_id);
        let bot_channel = guild
            .voice_states
            .get(&bot_id)
            .and_then(|state| state.channel_id);
        (user_channel, bot_channel)
    });

    let Some((user_channel, bot_channel)) = voice_channels else {
        respond_ephemeral(
            component,
            &ctx.http,
            "No se pudo verificar el canal de voz.",
        )
        .await;
        return Ok(());
    };

    if user_channel.is_none() {
        respond_ephemeral(component, &ctx.http, "Debes estar en un canal de voz.").await;
        return Ok(());
    }

    if bot_channel.is_none() || user_channel != bot_channel {
        respond_ephemeral(
            component,
            &ctx.http,
            "Debes estar en el mismo canal de voz que el bot.",
        )
        .await;
        return Ok(());
    }

    let Some(player) = data.lavalink.get_player_context(guild_id) else {
        respond_ephemeral(component, &ctx.http, "No hay reproducción activa.").await;
        return Ok(());
    };

    component
        .create_response(&ctx.http, CreateInteractionResponse::Acknowledge)
        .await?;

    let result: Result<(), Error> = match custom_id {
        "music_pause" => {
            let player_data = player.get_player().await?;
            player.set_pause(!player_data.paused).await?;
            refresh_player_message(
                &ctx.http,
                &data.state,
                &data.lavalink,
                guild_id,
                component.channel_id,
                Some((
                    component.user.id,
                    component.user.display_name().to_string(),
                )),
                false,
            )
            .await
        }
        "music_skip" => {
            let queue_len = player.get_queue().get_count().await.unwrap_or(0);
            player.skip()?;
            if queue_len == 0 {
                reset_guild_playback_state(&data.state, guild_id);
                finalize_player_message(&ctx.http, &data.state, guild_id).await?;
                schedule_idle_disconnect(
                    Arc::clone(&data.state),
                    data.lavalink.clone(),
                    guild_id,
                );
            }
            Ok(())
        }
        "music_prev" => {
            let previous = data
                .state
                .history
                .lock()
                .unwrap()
                .get_mut(&guild_id)
                .and_then(|history| history.pop());

            if let Some((track, _requester)) = previous {
                player.play_now(&track).await?;
            } else {
                let player_data = player.get_player().await?;
                if player_data.track.is_some() {
                    player.set_position(Duration::from_millis(0)).await?;
                    refresh_player_message(
                        &ctx.http,
                        &data.state,
                        &data.lavalink,
                        guild_id,
                        component.channel_id,
                        Some((
                            component.user.id,
                            component.user.display_name().to_string(),
                        )),
                        false,
                    )
                    .await?;
                }
            }
            Ok(())
        }
        "music_stop" => {
            stop_playback(ctx, data, guild_id).await?;
            finalize_player_message(&ctx.http, &data.state, guild_id).await?;
            Ok(())
        }
        _ => Ok(()),
    };

    if let Err(error) = result {
        eprintln!("Error en interacción musical: {error}");
    }

    Ok(())
}

async fn handle_voice_state_update(
    ctx: &SerenityContext,
    old: Option<&VoiceState>,
    new: &VoiceState,
    data: &Data,
) {
    let Some(guild_id) = new.guild_id.or_else(|| old.and_then(|v| v.guild_id)) else {
        return;
    };

    let bot_id = ctx.cache.current_user().id;
    let voice_info = ctx.cache.guild(guild_id).map(|guild| {
        let bot_channel = guild
            .voice_states
            .get(&bot_id)
            .and_then(|vs| vs.channel_id);

        let human_count = bot_channel
            .map(|vc_id| {
                guild
                    .voice_states
                    .values()
                    .filter(|vs| vs.channel_id == Some(vc_id))
                    .filter(|vs| {
                        vs.user_id != bot_id
                            && !vs
                                .member
                                .as_ref()
                                .or_else(|| guild.members.get(&vs.user_id))
                                .map(|m| m.user.bot)
                                .unwrap_or(false)
                    })
                    .count()
            })
            .unwrap_or(0);

        (bot_channel, human_count)
    });

    match voice_info {
        Some((None, _)) => {
            let had_player = data.lavalink.get_player_context(guild_id).is_some();
            let had_idle_task = data.state.idle_tasks.lock().unwrap().contains_key(&guild_id);
            if had_player || had_idle_task {
                cancel_idle_disconnect(&data.state, guild_id);
                let _ = data.lavalink.delete_player(guild_id).await;
                if let Some(manager) = songbird::get(ctx).await {
                    if manager.get(guild_id).is_some() {
                        let _ = manager.remove(guild_id).await;
                    }
                }
                reset_guild_playback_state(&data.state, guild_id);
                let _ = finalize_player_message(&ctx.http, &data.state, guild_id).await;
            }
        }
        Some((Some(_), 0)) => {
            schedule_idle_disconnect(Arc::clone(&data.state), data.lavalink.clone(), guild_id);
        }
        Some((Some(_), _)) => {
            if let Some(player) = data.lavalink.get_player_context(guild_id) {
                if player
                    .get_player()
                    .await
                    .map(|p| p.track.is_some())
                    .unwrap_or(false)
                {
                    cancel_idle_disconnect(&data.state, guild_id);
                }
            }
        }
        None => {}
    }
}

pub async fn handle_message_event(
    ctx: &SerenityContext,
    event: &FullEvent,
    data: &Data,
) -> Result<(), Error> {
    if let FullEvent::GuildCreate { guild, .. } = event {
        if !data.state.is_guild_allowed(guild.id) {
            eprintln!(
                "Servidor no autorizado ({} / {}). Saliendo automáticamente.",
                guild.name, guild.id
            );
            let _ = guild.id.leave(&ctx.http).await;
        }
        return Ok(());
    }

    if let FullEvent::VoiceStateUpdate { old, new } = event {
        handle_voice_state_update(ctx, old.as_ref(), new, data).await;
        return Ok(());
    }

    if let FullEvent::InteractionCreate { interaction } = event {
        if let Interaction::Component(component) = interaction {
            if let Some(guild_id) = component.guild_id {
                if !data.state.is_guild_allowed(guild_id) {
                    return Ok(());
                }
            }
            handle_component_interaction(ctx, component, data).await?;
        }
        return Ok(());
    }

    let FullEvent::Message { new_message } = event else {
        return Ok(());
    };

    if new_message.author.bot || new_message.content.starts_with('!') {
        return Ok(());
    }

    let Some(guild_id) = new_message.guild_id else {
        return Ok(());
    };

    if !data.state.is_guild_allowed(guild_id) {
        return Ok(());
    }

    let cached_is_music = ctx.cache.guild(guild_id).and_then(|g| {
        g.channels
            .get(&new_message.channel_id)
            .map(|ch| is_music_channel_info(ch.id, &ch.name))
    });

    let is_music_channel = match cached_is_music {
        Some(flag) => flag,
        None => new_message
            .channel(&ctx.http)
            .await
            .ok()
            .and_then(|ch| ch.guild())
            .map(|gc| is_music_channel_info(gc.id, &gc.name))
            .unwrap_or(false),
    };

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

    match enqueue_track(
        ctx,
        &data.lavalink,
        &data.state,
        guild_id,
        channel_id,
        (
            new_message.author.id,
            new_message.author.display_name().to_string(),
        ),
        query,
    )
    .await
    {
        Ok(_) => {
            let _ = refresh_player_message(
                &ctx.http,
                &data.state,
                &data.lavalink,
                guild_id,
                new_message.channel_id,
                Some((
                    new_message.author.id,
                    new_message.author.display_name().to_string(),
                )),
                true,
            )
            .await;
        }
        Err(e) => {
            let _ = new_message.reply(&ctx.http, format!("❌ {e}")).await;
        }
    }

    Ok(())
}

#[poise::command(slash_command, guild_only)]
pub async fn play(
    ctx: Context<'_>,
    #[description = "URL o búsqueda (nombre y artista)"]
    #[rest]
    query: String,
) -> Result<(), Error> {
    ctx.defer_ephemeral().await?;

    let guild_id = ctx
        .guild_id()
        .ok_or("Este comando solo funciona en servidores.")?;
    let (guild_cached, channel_id) = match ctx.serenity_context().cache.guild(guild_id) {
        Some(guild) => (
            true,
            guild
                .voice_states
                .get(&ctx.author().id)
                .and_then(|vs| vs.channel_id),
        ),
        None => (false, None),
    };
    let channel_id = channel_id.ok_or(if guild_cached {
        "Debes estar en un canal de voz."
    } else {
        "El servidor no está en el caché de serenity."
    })?;

    let requester = (
        ctx.author().id,
        ctx.author().display_name().to_string(),
    );

    let msg = enqueue_track(
        ctx.serenity_context(),
        &ctx.data().lavalink,
        &ctx.data().state,
        guild_id,
        channel_id,
        requester.clone(),
        &query,
    )
    .await?;

    refresh_player_message(
        &ctx.serenity_context().http,
        &ctx.data().state,
        &ctx.data().lavalink,
        guild_id,
        ctx.channel_id(),
        Some(requester),
        true,
    )
    .await?;

    send_ephemeral_autodelete(ctx, msg).await?;
    Ok(())
}

#[poise::command(slash_command, guild_only)]
pub async fn stop(ctx: Context<'_>) -> Result<(), Error> {
    ctx.defer_ephemeral().await?;
    let guild_id = ctx.guild_id().ok_or("Este comando solo funciona en servidores.")?;

    stop_playback(ctx.serenity_context(), ctx.data(), guild_id).await?;
    finalize_player_message(
        &ctx.serenity_context().http,
        &ctx.data().state,
        guild_id,
    )
    .await?;

    send_ephemeral_autodelete(ctx, "⏹️ Reproducción detenida y desconectado.").await?;
    Ok(())
}

#[poise::command(slash_command, guild_only)]
pub async fn pause(ctx: Context<'_>) -> Result<(), Error> {
    ctx.defer_ephemeral().await?;
    let guild_id = ctx.guild_id().ok_or("Este comando solo funciona en servidores.")?;
    let player = ctx
        .data()
        .lavalink
        .get_player_context(guild_id)
        .ok_or("No hay reproducción activa.")?;

    player.set_pause(true).await?;
    refresh_player_message(
        &ctx.serenity_context().http,
        &ctx.data().state,
        &ctx.data().lavalink,
        guild_id,
        ctx.channel_id(),
        Some((ctx.author().id, ctx.author().display_name().to_string())),
        false,
    )
    .await?;

    send_ephemeral_autodelete(ctx, "⏸️ Pausado.").await?;
    Ok(())
}

#[poise::command(slash_command, guild_only)]
pub async fn resume(ctx: Context<'_>) -> Result<(), Error> {
    ctx.defer_ephemeral().await?;
    let guild_id = ctx.guild_id().ok_or("Este comando solo funciona en servidores.")?;
    let player = ctx
        .data()
        .lavalink
        .get_player_context(guild_id)
        .ok_or("No hay reproducción activa.")?;

    player.set_pause(false).await?;
    refresh_player_message(
        &ctx.serenity_context().http,
        &ctx.data().state,
        &ctx.data().lavalink,
        guild_id,
        ctx.channel_id(),
        Some((ctx.author().id, ctx.author().display_name().to_string())),
        false,
    )
    .await?;

    send_ephemeral_autodelete(ctx, "▶️ Reanudado.").await?;
    Ok(())
}

#[poise::command(slash_command, guild_only)]
pub async fn skip(ctx: Context<'_>) -> Result<(), Error> {
    ctx.defer_ephemeral().await?;
    let guild_id = ctx.guild_id().ok_or("Este comando solo funciona en servidores.")?;
    let player = ctx
        .data()
        .lavalink
        .get_player_context(guild_id)
        .ok_or("No hay reproducción activa.")?;

    player.skip()?;
    send_ephemeral_autodelete(ctx, "⏭️ Canción saltada.").await?;
    Ok(())
}

/// Envía una tarjeta para unirse al canal de voz donde Britannia está reproduciendo música.
#[poise::command(slash_command, guild_only)]
pub async fn invite(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().ok_or("Este comando solo funciona en servidores.")?;
    let bot_id = ctx.serenity_context().cache.current_user().id;

    let voice_info = {
        let Some(guild) = ctx.serenity_context().cache.guild(guild_id) else {
            return Err("No pude leer la información del servidor.".into());
        };
        let voice_channel_id = guild
            .voice_states
            .get(&bot_id)
            .and_then(|state| state.channel_id);

        voice_channel_id.map(|channel_id| {
            let listeners = guild
                .voice_states
                .values()
                .filter(|state| state.channel_id == Some(channel_id) && state.user_id != bot_id)
                .count();
            (channel_id, listeners)
        })
    };

    let Some((voice_channel_id, listeners)) = voice_info else {
        return Err("Britannia no está en ningún canal de voz ahora mismo.".into());
    };

    let current_track = ctx
        .data()
        .state
        .current_tracks
        .lock()
        .ok()
        .and_then(|tracks| tracks.get(&guild_id).cloned());

    let listeners_text = if listeners == 1 {
        "1 persona escuchando".to_string()
    } else {
        format!("{listeners} personas escuchando")
    };

    let mut lines = vec![format!("🔊 **Canal:** <#{voice_channel_id}>"), format!("👥 {listeners_text}")];
    if let Some(track) = current_track {
        lines.push(format!("🎵 **Sonando:** {} — {}", track.info.title, track.info.author));
    }

    let join_url = format!("https://discord.com/channels/{guild_id}/{voice_channel_id}");

    let embed = CreateEmbed::new()
        .color(INVITE_EMBED_COLOR)
        .title("Britannia Music")
        .description(lines.join("\n"))
        .thumbnail(INVITE_ICON_IMAGE)
        .image(INVITE_COVER_IMAGE)
        .footer(CreateEmbedFooter::new("Únete al canal de voz para escuchar juntos"));

    let components = vec![CreateActionRow::Buttons(vec![CreateButton::new_link(
        join_url,
    )
    .label("🎧 Unirse al canal")])];

    ctx.send(
        poise::CreateReply::default()
            .embed(embed)
            .components(components),
    )
    .await?;

    Ok(())
}
