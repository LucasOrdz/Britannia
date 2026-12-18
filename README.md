# Britannia

Bot de música para Discord escrito en Rust (serenity + poise + lavalink-rs), usando
Lavalink 4 y `yt-cipher` para reproducir YouTube/Spotify.

## Requisitos

- [Docker](https://docs.docker.com/get-docker/) con Docker Compose (recomendado), o
  Rust, Java 17 y Node/`yt-cipher` para correrlo a mano.

## Configuración

1. Copia `.env.example` a `.env` y pon tu token de Discord:
   ```
   DISCORD_TOKEN=tu_token
   LAVALINK_HOST=127.0.0.1:2333
   LAVALINK_PASSWORD=youshallnotpass
   IDLE_TIMEOUT_SECS=180
   ```
2. Copia `lavalink/application.yml.example` a `lavalink/application.yml` y completa
   tus credenciales (`refreshToken` de YouTube OAuth, `clientId`/`clientSecret` de
   Spotify). Ese archivo está en `.gitignore`: **no se sube al repo**.

## Correr con Docker

```bash
docker compose up -d --build
```

Esto levanta:

- `bot`: el bot de Britannia (compilado desde el `Dockerfile`).
- `lavalink`: servidor de audio en `127.0.0.1:2333`.
- `yt-cipher`: servicio de descifrado de YouTube en `127.0.0.1:8001` (usado por
  Lavalink dentro de la red de Docker).

En Docker el bot se conecta a `lavalink:2333` automáticamente (ver
`docker-compose.yml`).

Para ver logs: `docker compose logs -f bot`.

## Correr en local (sin Docker)

```bash
# Terminal 1: Lavalink (necesitas el Lavalink.jar en lavalink/)
java -jar lavalink/Lavalink.jar

# Terminal 2: bot
cargo run --release
```

Si corres Lavalink fuera de Docker, en `lavalink/application.yml` cambia
`remoteCipher.url` a `https://cipher.kikkia.dev/` (o levanta `yt-cipher` en
`localhost:8001`).

## Uso

- Escribe el nombre de una canción en el canal de música.
- Pega un enlace de YouTube, Spotify (canción, álbum o playlist), etc. Las playlists
  se añaden completas a la cola.
- Comandos slash: `/play`, `/pause`, `/resume`, `/skip`, `/stop`.
- Botones en el panel del reproductor para controlar la cola.
