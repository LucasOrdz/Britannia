mod music;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use lavalink_rs::{
    client::LavalinkClient,
    model::{events::Events, track::TrackData},
    node::NodeBuilder,
    prelude::*,
};
use serenity::all::{ChannelId, GuildId, Http, MessageId, UserId};
use serenity::prelude::*;
use songbird::{SerenityInit, Songbird};

const DEFAULT_IDLE_TIMEOUT_SECS: u64 = 180;

fn parse_idle_timeout() -> Duration {
    let secs = std::env::var("IDLE_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_IDLE_TIMEOUT_SECS);
    Duration::from_secs(secs)
}

fn parse_allowed_guild_ids() -> HashSet<GuildId> {
    std::env::var("ALLOWED_GUILD_IDS")
        .unwrap_or_default()
        .split(',')
        .filter_map(|raw| raw.trim().parse::<u64>().ok())
        .map(GuildId::new)
        .collect()
}

pub type Requester = (UserId, String);

pub struct AppState {
    pub player_messages: Mutex<HashMap<GuildId, (ChannelId, MessageId)>>,
    pub requesters: Mutex<HashMap<GuildId, VecDeque<Requester>>>,
    pub current_requester: Mutex<HashMap<GuildId, Requester>>,
    pub current_tracks: Mutex<HashMap<GuildId, TrackData>>,
    pub history: Mutex<HashMap<GuildId, Vec<(TrackData, Requester)>>>,
    pub http: OnceLock<Arc<Http>>,
    pub songbird: OnceLock<Arc<Songbird>>,
    pub idle_tasks: Mutex<HashMap<GuildId, tokio::task::JoinHandle<()>>>,
    pub idle_timeout: Duration,
    pub allowed_guild_ids: HashSet<GuildId>,
    pub player_message_lock: tokio::sync::Mutex<()>,
}

impl AppState {
    pub fn new() -> Self {
        Self {
            player_messages: Mutex::new(HashMap::new()),
            requesters: Mutex::new(HashMap::new()),
            current_requester: Mutex::new(HashMap::new()),
            current_tracks: Mutex::new(HashMap::new()),
            history: Mutex::new(HashMap::new()),
            http: OnceLock::new(),
            songbird: OnceLock::new(),
            idle_tasks: Mutex::new(HashMap::new()),
            idle_timeout: parse_idle_timeout(),
            allowed_guild_ids: parse_allowed_guild_ids(),
            player_message_lock: tokio::sync::Mutex::new(()),
        }
    }

    pub fn is_guild_allowed(&self, guild_id: GuildId) -> bool {
        self.allowed_guild_ids.is_empty() || self.allowed_guild_ids.contains(&guild_id)
    }
}

pub struct Data {
    pub lavalink: LavalinkClient,
    pub state: Arc<AppState>,
}

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Context<'a> = poise::Context<'a, Data, Error>;

async fn on_error(error: poise::FrameworkError<'_, Data, Error>) {
    if let poise::FrameworkError::Command { error, ctx, .. } = error {
        let _ = music::commands::send_ephemeral_autodelete(ctx, format!("❌ {error}")).await;
    } else if let Err(e) = poise::builtins::on_error(error).await {
        eprintln!("Error en framework: {e}");
    }
}

#[tokio::main]
async fn main() {
    let _ = dotenvy::dotenv();

    let token = std::env::var("DISCORD_TOKEN")
        .expect("Falta la variable de entorno DISCORD_TOKEN");

    let intents = GatewayIntents::non_privileged()
        | GatewayIntents::GUILD_VOICE_STATES
        | GatewayIntents::MESSAGE_CONTENT;

    let mut commands = Vec::new();
    commands.extend(music::commands());

    let framework = poise::Framework::builder()
        .options(poise::FrameworkOptions {
            commands,
            command_check: Some(|ctx| {
                Box::pin(async move {
                    if let Some(guild_id) = ctx.guild_id() {
                        Ok(ctx.data().state.is_guild_allowed(guild_id))
                    } else {
                        Ok(true)
                    }
                })
            }),
            on_error: |error| Box::pin(on_error(error)),
            event_handler: |ctx, event, _framework, data| {
                Box::pin(music::commands::handle_message_event(ctx, event, data))
            },
            ..Default::default()
        })
        .setup(|ctx, ready, framework| {
            Box::pin(async move {
                println!("Conectado como {}", ready.user.name);
                poise::builtins::register_globally(ctx, &framework.options().commands).await?;

                let host = std::env::var("LAVALINK_HOST").unwrap_or_else(|_| "127.0.0.1:2333".into());
                let password = std::env::var("LAVALINK_PASSWORD").unwrap_or_else(|_| "youshallnotpass".into());

                let state = Arc::new(AppState::new());
                let _ = state.http.set(ctx.http.clone());
                if let Some(sb) = songbird::get(ctx).await {
                    let _ = state.songbird.set(sb);
                }

                let events = Events {
                    ready: Some(music::commands::on_ready),
                    track_start: Some(music::commands::on_track_start),
                    track_end: Some(music::commands::on_track_end),
                    track_exception: Some(music::commands::on_track_exception),
                    ..Default::default()
                };

                let node = NodeBuilder {
                    hostname: host,
                    password,
                    user_id: ready.user.id.into(),
                    ..Default::default()
                };

                let lavalink = LavalinkClient::new_with_data(
                    events,
                    vec![node],
                    NodeDistributionStrategy::round_robin(),
                    state.clone(),
                )
                .await;

                Ok(Data { lavalink, state })
            })
        })
        .build();

    let mut client = Client::builder(token, intents)
        .framework(framework)
        .register_songbird()
        .await
        .expect("No se pudo crear el cliente de Serenity");

    let shard_manager = client.shard_manager.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            shard_manager.shutdown_all().await;
        }
    });

    if let Err(why) = client.start().await {
        eprintln!("Error al iniciar el cliente: {why:?}");
    }
}
