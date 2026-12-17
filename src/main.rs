mod music;

use serenity::prelude::*;
use songbird::SerenityInit;

pub struct Data {
    pub http: reqwest::Client,
}

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Context<'a> = poise::Context<'a, Data, Error>;

async fn on_error(error: poise::FrameworkError<'_, Data, Error>) {
    if let poise::FrameworkError::Command { error, ctx, .. } = error {
        let _ = ctx.say(format!("❌ {error}")).await;
    } else if let Err(e) = poise::builtins::on_error(error).await {
        eprintln!("Error en framework: {e}");
    }
}

#[tokio::main]
async fn main() {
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
            on_error: |error| Box::pin(on_error(error)),
            event_handler: |ctx, event, _framework, data| {
                Box::pin(music::commands::handle_message_event(ctx, event, data))
            },
            prefix_options: poise::PrefixFrameworkOptions {
                prefix: Some("!".into()),
                ..Default::default()
            },
            ..Default::default()
        })
        .setup(|ctx, ready, framework| {
            Box::pin(async move {
                println!("Conectado como {}", ready.user.name);
                poise::builtins::register_globally(ctx, &framework.options().commands).await?;
                let http = reqwest::Client::builder()
                    .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
                    .build()
                    .unwrap_or_else(|_| reqwest::Client::new());
                Ok(Data { http })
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
