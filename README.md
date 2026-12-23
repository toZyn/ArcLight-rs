# ArcLight-rs

Native Rust migration of [Tiny-Orca/Arc-Light](https://github.com/Tiny-Orca/Arc-Light) — a multi-device WhatsApp bot rewritten from JavaScript/Node.js to pure Rust with **zero Node.js runtime dependency**.

## Features Preserved

- **WhatsApp Multi-Device Protocol (`naut21/bugleys-rs`)**: Faithful Rust port of `naut21/bugleys` (Baileys 7.3.0) with `WASocket`, `MultiFileAuthState`, `SignalRepository` / `LidMappingStore`, `BinaryNode`, `BaileysEvent`, and group management.
- **SQLite Persistence (`patiu.db`)**: 100% schema-compatible with the original `libreria/db.js` (`auth_state`, `groups`, `users`, `user_aliases`, `subbots`, `settings`), WAL mode, LRU caching, group activity tracking, and automatic LID ↔ Phone Number aliasing & user profile merging.
- **Command & Hook Architecture**: 77 commands across 12 categories + 9 message/participant hooks (`_activity`, `_antibot`, `_antilink`, `_antistatus`, `_welcome`, `ppt`, `tresenraya`, `conecta4`, `reactstickers`), prefix dispatch (`!`, `.`, `/`), aliases, cooldowns, deduplication, `antiprivado`, `botDisabled`/`disabledBots`, and `primaryBot` gating.
- **Personalities & Timezone Clock**: `default` and `marin` (Marin Kitagawa) personalities with per-command emoji overrides and bundled `assets/marin.jpg`, plus a 170+ country phone-prefix → IANA timezone clock (`chrono-tz`) in `!menu`.
- **Economy & Moderation**: `balance`, `work`, `crime`, `daily` (with 24h/48h streak system), `advertencias` (3-warning auto-kick escalation), `antilink` (`base`/`all`), `antibot`, `antistatus`, `ghosts`, `grupo`, `kick`, `promote`/`demote`, `hidetag`, `todos`, `tema`, `welcome`/`bye`, `setpp`, `setprimary`/`delprimary`.
- **Games**: `ppt` (PvE + PvP duels), `tresenraya` (PvP with exact minimax intelligence % bonus), and `conecta4` (PvE with native Rust alpha-beta pruning AI + PvP + native JPEG board compositing using extracted `assets/conecta4/`).
- **AI, Downloaders & Tools**: `chatgpt`, `gemini`, `imgia`, `canvas` (with SVG sanitization), `facebook`, `instagram`, `mediafire`, `pinterest`, `play`, `play2`, `tiktok`, `ytsearch`, `fetch`/`get` (SSRF-hardened), `join`, `s`/`sticker` (native Rust WebP EXIF injector + `ffmpeg` animated stickers), `tourl`, `steps`.
- **Stickers & 24 Native Rust Visual (Canvas) Generators**: `brat`, `reacts`, `stickeraudio`, `stickers` (with pure-Rust ZIP store builder), and all 24 `Visual (Canvas)` generators powered natively by `tiny-skia`, `ab_glyph`, `image`, and `resvg`.
- **Voice Call Agent Pipeline (`call_agent`)**: Native Rust 16kHz PCM ↔ WAV encoding/decoding, linear resampling, gain normalization, RMS VAD, hallucination filtering, and concurrent STT/LLM/TTS racing.

## Requirements

- **Rust**: `1.95+` (edition 2024; verified on `rustc 1.100.1`)
- **System tools**: `ffmpeg` (required for animated video stickers, Opus PTT audio, GIF→MP4 conversion, and music videos)

## Installation

```bash
git clone git@github.com:toZyn/ArcLight-rs.git
cd ArcLight-rs
cargo build --release
```

The optimized native binary will be created at `target/release/arclight-rs`.

## Configuration

Copy `.env.example` to `.env` and adjust as needed:

```bash
cp .env.example .env
```

| Variable | Default | Description |
|---|---|---|
| `ARCLIGHT_BOT_NAME` | `ArcLight` | Bot display name |
| `ARCLIGHT_API_URL` | `https://intapi.duckdns.org` | External API base URL |
| `ARCLIGHT_DB_PATH` | `./patiu.db` | SQLite database path |
| `ARCLIGHT_SESSION_DIR` | `./Sessions/Owner` | Main bot WhatsApp session directory |
| `ARCLIGHT_SUBS_DIR` | `./Sessions/Subs` | Sub-bot sessions directory |
| `ARCLIGHT_PREFIXES` | `!,.,/` | Comma-separated command prefixes |
| `ARCLIGHT_OWNERS` | `50498273976,51921826291` | Comma-separated owner phone numbers |
| `ARCLIGHT_PHONE` | *(empty)* | Phone number with country code for pairing-code auth (if omitted, prompts or uses QR) |
| `MENU_TIME_ZONE` | *(UTC)* | Fallback IANA timezone for `!menu` |
| `CODEX_STT_KEY` | *(unset)* | Optional API key for STT/TTS in `calltwo` (never hardcoded) |
| `CODEX_API_KEY` | *(unset)* | Optional API key for generative SVG editing in `canvas` (never hardcoded) |
| `BEACON_API_KEY` | *(unset)* | Optional Bearer key for `beacon.host` in `tourl` (falls back to `temp.sh` when unset) |
| `RUST_LOG` | `info,whatsapp_rust=warn` | Tracing log filter |

## Execution

```bash
# Run release binary
./target/release/arclight-rs

# Or run directly via cargo
cargo run --release
```

On first launch, either scan the QR code or enter the 8-digit pairing code shown in the terminal under **WhatsApp → Linked Devices → Link with phone number**.

## Testing & Verification

```bash
cargo fmt --check
cargo check
cargo clippy --all-targets
cargo test
cargo build --release
```

See [MIGRATION_NOTES.md](MIGRATION_NOTES.md) for the complete dependency replacement table, security hardening, and documented technical impediments / justified omissions.
