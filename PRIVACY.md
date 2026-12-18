# Privacy Policy — Britannia

**Last updated:** December 18, 2026

This Privacy Policy explains how **Britannia** (the "Bot"), operated by **Britannia Team**, handles information when you use the Bot on Discord.

## 1. Data Processed in Memory
Britannia does **not** use a persistent database. To provide music playback functionality, the Bot processes minimal data temporarily in memory while running:
- **Discord IDs:** Server (guild) IDs, voice and text channel IDs, user IDs of requesters, and player message IDs needed to manage playback and interactive controls.
- **Music requests:** Search queries and media links sent via `/play` or in the music channel so the Bot can resolve and queue tracks.

## 2. Audio and Voice Data
Britannia joins voice channels solely to **send** audio playback. The Bot **does not** record, listen to, store, or transmit users' voice audio.

## 3. Data Storage and Retention
- Britannia does **not** store personal profiles, email addresses, passwords, or chat histories.
- Track queues and playback state exist **only in memory** and are cleared when the queue ends, the Bot disconnects, or the service restarts.
- Basic runtime logs (such as connection status and error messages) may be generated temporarily on the host server for debugging and stability. These logs are not sold or shared with third parties for marketing.

## 4. Third-Party Services
To search for and play requested tracks, song titles or links are forwarded to:
- **Discord** (for bot gateway, commands, and voice delivery)
- **Lavalink / `yt-cipher`** (for audio stream resolution)
- **External media providers** requested by users (such as YouTube and Spotify), which operate under their own privacy policies.

## 5. Data Deletion and User Rights
Because Britannia does not maintain persistent user records, there is no stored profile to delete. Server administrators may stop all interaction with the Bot at any time by removing Britannia from their server. If you have questions or requests regarding your data, please contact us using the link below.

## 6. Children's Privacy
Britannia is intended for users who meet the minimum age required by Discord's Terms of Service. We do not knowingly collect personal information from children.

## 7. Changes to This Policy
We may update this Privacy Policy as the Bot evolves. Updates will be reflected by the "Last updated" date at the top of this document.

## 8. Contact
For privacy inquiries or requests, please open an issue at:
https://github.com/LucasOrdz/Britannia/issues
