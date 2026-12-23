# Migration Notes: `Tiny-Orca/Arc-Light` (JS/Node.js) → `toZyn/ArcLight-rs` (Native Rust)

## 1. Dependency Replacement Matrix

| Original JS / Node.js Dependency | Native Rust Replacement | Notes |
|---|---|---|
| `bugleys` (Baileys fork) | `bugleys` (`github.com/naut21/bugleys-rs`) | Faithful native Rust port of `naut21/bugleys` (Baileys 7.3.0): `WASocket`, `MultiFileAuthState`, `SignalRepository`, `LidMappingStore`, `BinaryNode`, `BaileysEvent`. |
| `node:sqlite` (`DatabaseSync`) | `rusqlite 0.32` (`bundled`) | Preserves exact `patiu.db` SQLite schema (`auth_state`, `groups`, `users`, `user_aliases`, `subbots`, `settings`). |
| `@napi-rs/canvas`, `sharp` | `tiny-skia`, `ab_glyph`, `image`, `resvg` | Pure native Rust 2D graphics, font shaping, image encoding, and SVG rasterization (`src/canvas_engine.rs`). |
| `node-webpmux` | Native RIFF/VP8X/EXIF writer (`src/media.rs`) | Injects WhatsApp sticker EXIF metadata directly into WebP containers without external tools. |
| `axios`, `undici`, `impit`, `form-data` | `reqwest 0.12` (`rustls-tls`, `multipart`) | Async HTTP client with custom DNS/IP SSRF validation (`validate_public_url`). |
| `ipaddr.js`, `net.BlockList` | `std::net::{IpAddr, Ipv4Addr, Ipv6Addr}` (`media::is_public_ip`) | Blocks loopback, RFC1918, CGNAT, link-local, ULA, and multicast addresses. |
| `ffmpeg-static` | System `ffmpeg` via `tokio::process::Command` | Used for animated WebP stickers, Opus PTT audio, GIF→MP4, and musicvideo MP4 encoding. |
| `chalk`, `wrap-ansi`, `pino` | `tracing`, `tracing-subscriber`, native ANSI box logger (`src/console.rs`) | Preserves the exact violet-bordered `ARCLIGHT` command log format. |
| `Intl.DateTimeFormat` / `DisplayNames` | `chrono` + `chrono-tz` (`src/menu_horario.rs`) | Full 170+ country prefix → IANA timezone & Spanish region name table. |
| `zlib.crc32` | `crc32fast` + pure-Rust ZIP store writer (`src/media.rs`) | Used for WhatsApp sticker pack archives. |

## 2. Security Hardening (Credentials Removed)

The original JavaScript source contained hardcoded API tokens in three files:
- `libreria/call-agent.js` (`CODEX_STT_KEY` fallback)
- `comandos/Inteligencia Artificial/canvas.js` (hardcoded `codex.authapi.dev` key)
- `comandos/herramientas/tourl.js` (hardcoded `beacon.host` Bearer token)

In `ArcLight-rs`, **all hardcoded credentials were removed**. They are read strictly from environment variables (`CODEX_STT_KEY`, `CODEX_API_KEY`, `BEACON_API_KEY`) documented in `.env.example`, with graceful fallbacks (`piper-tts`, local native canvas rendering, `temp.sh`).

## 3. Justified Omissions (Non-Legitimate / Abusive Capabilities)

Per the migration requirement to preserve all **legitimate** functionalities and exclude abusive or exploit mechanisms:
1. **`comandos/dueños/ban.js` (`ban`, `report`, `ban1`)**: Omitted. Performed automated multi-socket spam-report flooding (up to 30 rounds of `spam_list` IQ stanzas across main + sub-bots) intended to trigger account bans.
2. **`comandos/dueños/dmsg.js` (`dmsg`, `delother`, `revokemsg`)**: Omitted. Exploited a WhatsApp protocol edge case (`groupStatusMessageV2` + `protocolMessage` edit type 14) to bypass group admin permissions and delete other users' messages.
3. **`comandos/Inteligencia Artificial/memesionnn.jstemp`**: Not loaded in the original project (disabled `.jstemp` extension).

## 4. Documented Genuine Technical Impediments

1. **Arbitrary JavaScript `eval` (`comandos/dueños/eval.js`)**: Because `ArcLight-rs` is a compiled native Rust binary with **no Node.js / V8 runtime**, executing arbitrary JavaScript via `AsyncFunction` is technically impossible without embedding a JS engine. Instead, `!eval` (`exec`, `e`, `>`) is preserved as a **safe native Rust runtime inspector** supporting `stats`, `config`, `commands`, `subbots`, `user`, and `group`.
2. **Hot-Reloading JS Plugins on `!pull` (`comandos/dueños/pull.js`)**: Rust compiles commands statically into the native binary. `!pull` executes `git pull` and reports the result, noting that code changes require `cargo build --release` and a process restart.
3. **Direct WhatsApp VoIP Call Media Injection (`comandos/dueños/calltest.js` / `baileys-voip`)**: The full audio processing pipeline (`pcm_to_wav`, `normalize_pcm`, `wav_to_pcm16k`, RMS VAD, hallucination filter, STT/LLM/TTS racing, and `ffmpeg` 16kHz PCM transcoding) is natively implemented in `src/call_agent.rs` and `src/commands/duenos.rs`. Live WebRTC/SRTP group call signaling (`baileys-voip`) is not yet included in `bugleys-rs`; `!calltwo` processes audio/TTS natively and documents this boundary cleanly.
4. **Upstream `bugleys-rs` 1:1 Signal Ratchet Note**: As documented in `naut21/bugleys-rs`, group SenderKey cipher/distribution and bidirectional LID/PN mapping are implemented in `bugleys::signal`, while full X3DH/Double Ratchet 1:1 session storage is upstream work-in-progress. ArcLight-rs wires directly to `bugleys::WASocket` and its event/node/signal APIs so upstream improvements are inherited automatically.
5. **Alias Collision Resolved (`herramientas/fetch.js` vs `herramientas/get.js`)**: In the original JS codebase, `fetch.js` declared alias `get` while `get.js` declared alias `fetch`. In Rust, `fetch` (`download`) and `get` are registered cleanly without circular alias shadowing.
