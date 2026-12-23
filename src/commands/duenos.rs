use anyhow::Result;
use async_trait::async_trait;
use dashmap::DashMap;
use std::sync::LazyLock;
use tokio::process::Command as TokioCommand;

use crate::call_agent;
use crate::handler::{Command, CommandContext, CommandMeta};
use crate::media;
use crate::serializer::SerializedMessage;
use crate::utils;

static ACTIVE_CALLS: LazyLock<DashMap<String, bool>> = LazyLock::new(DashMap::new);

pub struct AntiprivadoCommand;

#[async_trait]
impl Command for AntiprivadoCommand {
    fn meta(&self) -> CommandMeta {
        let mut m = CommandMeta::new(
            "antiprivado",
            &["antipriv", "antipv"],
            "Activa o desactiva el modo anti-privado del bot.",
            "dueños",
        );
        m.owner = true;
        m
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let arg = ctx.args.first().map(|s| s.to_lowercase());
        let marker = ctx.personality.emoji("🌳");
        let current = ctx.db.get_bot_settings().antiprivado;

        let next = match arg.as_deref() {
            Some("on" | "activar" | "enable" | "1") => true,
            Some("off" | "desactivar" | "disable" | "0") => false,
            _ => {
                let state = if current { "activado" } else { "desactivado" };
                m.reply_text(format!(
                    "> {marker} *Antiprivado* está *{state}*.\n> Uso: *{}antiprivado on* | *off*",
                    ctx.prefix
                ))
                .await?;
                return Ok(());
            }
        };

        ctx.db.update_bot_settings(|s| s.antiprivado = next);
        let label = if next { "activado" } else { "desactivado" };
        m.reply_text(format!(
            "> {} Modo *antiprivado* {label}.",
            ctx.personality.emoji("✅")
        ))
        .await?;
        Ok(())
    }
}

pub struct CallTwoCommand;

#[async_trait]
impl Command for CallTwoCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "calltwo",
            &[],
            "Realiza llamadas de voz o video reproduciendo multimedia.",
            "dueños",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let first = ctx.args.first().map(|s| s.to_lowercase());

        if matches!(first.as_deref(), Some("--stop" | "stop")) {
            let removed = ACTIVE_CALLS.remove(&m.chat).is_some();
            if removed {
                m.reply_text(format!(
                    "> {} Agente de voz detenido.",
                    ctx.personality.emoji("✅")
                ))
                .await?;
            } else {
                m.reply_text(format!(
                    "> {marker} No hay ninguna llamada activa en este chat."
                ))
                .await?;
            }
            return Ok(());
        }

        let is_group_flag = ctx.args.iter().any(|a| a.eq_ignore_ascii_case("--group"));
        let voice = ctx
            .args
            .iter()
            .find_map(|a| a.strip_prefix("--voice=").map(str::to_string));

        if let Some(bytes) = m.media_bytes().or_else(|| m.quoted_media_bytes()) {
            if bytes.len() > 32 * 1024 * 1024 {
                m.reply_text(format!("> {marker} El archivo excede el límite de 32 MiB."))
                    .await?;
                return Ok(());
            }
            let _ = m.react("🕓").await;
            // Transcode media to 16kHz mono PCM via ffmpeg to verify pipeline readiness
            let pcm = media::run_ffmpeg_pipe(
                bytes,
                &[
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-i",
                    "pipe:0",
                    "-vn",
                    "-f",
                    "s16le",
                    "-acodec",
                    "pcm_s16le",
                    "-ac",
                    "1",
                    "-ar",
                    "16000",
                    "pipe:1",
                ],
            )
            .await?;
            let duration_s = pcm.len() as f64 / (call_agent::SAMPLE_RATE as f64 * 2.0);
            m.reply_text(format!(
                "> {marker} Audio procesado a PCM 16kHz mono (`{duration_s:.1}s`, {} bytes). Nota: la señalización VoIP directa en llamadas de WhatsApp requiere activar la feature experimental `voip` de `whatsapp-rust` (ver `MIGRATION_NOTES.md`).",
                pcm.len()
            ))
            .await?;
            return Ok(());
        }

        if is_group_flag {
            let prompt_text = ctx
                .args
                .iter()
                .filter(|a| !a.starts_with("--"))
                .cloned()
                .collect::<Vec<_>>()
                .join(" ");
            let greeting = "Hola grupo, ya estoy conectado. ¿En qué les puedo ayudar?";
            let reply_text = if !prompt_text.is_empty() {
                call_agent::ask_chatgpt(&ctx.http, &ctx.config.api_url, &[], &prompt_text, None)
                    .await
                    .unwrap_or_else(|_| greeting.to_string())
            } else {
                greeting.to_string()
            };
            match call_agent::synthesize_tts(
                &ctx.http,
                &ctx.config.api_url,
                &reply_text,
                voice.as_deref(),
                None,
            )
            .await
            {
                Ok(wav) => {
                    let opus = media::transcode_to_opus_ptt(&wav).await?;
                    m.reply(crate::bot::OutgoingMessage::Audio {
                        bytes: opus,
                        mimetype: "audio/ogg; codecs=opus".to_string(),
                        ptt: true,
                        mentions: Vec::new(),
                    })
                    .await?;
                }
                Err(e) => {
                    m.reply_text(format!(
                        "> {marker} Agente de voz: `{reply_text}`\n> (TTS no disponible: {e})"
                    ))
                    .await?;
                }
            }
            return Ok(());
        }

        m.reply_text(format!(
            "> {marker} Uso: *{}calltwo* (respondiendo a audio/video) o *{}calltwo --group [--voice=voz] [prompt]* o *{}calltwo --stop*",
            ctx.prefix, ctx.prefix, ctx.prefix
        ))
        .await?;
        Ok(())
    }
}

/// Safe native Rust runtime inspector replacing JS `AsyncFunction` eval (no Node.js runtime).
pub struct EvalCommand;

#[async_trait]
impl Command for EvalCommand {
    fn meta(&self) -> CommandMeta {
        let mut m = CommandMeta::new(
            "eval",
            &["exec", "e", ">"],
            "Inspector nativo del estado del bot en Rust.",
            "dueños",
        );
        m.owner = true;
        m
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let expr = ctx.text.trim();
        let output = match expr.to_lowercase().as_str() {
            "" | "help" => {
                "Inspector nativo Rust (sin runtime JS):\n• stats — estadísticas del bot\n• config — configuración activa\n• commands — total de comandos y hooks\n• subbots — sub-bots conectados\n• user — datos DB del usuario\n• group — datos DB del grupo actual".to_string()
            }
            "stats" => {
                let s = ctx.bot.stats();
                format!(
                    "uptime: {}\nmessages_in: {}\nmessages_out: {}\nreconnects: {}",
                    utils::format_uptime(s.uptime_ms),
                    s.messages_in,
                    s.messages_out,
                    s.reconnects
                )
            }
            "config" => format!(
                "botName: {}\napiUrl: {}\nprefixes: {:?}\nowners: {:?}",
                ctx.config.bot_name, ctx.config.api_url, ctx.config.prefixes, ctx.config.owners
            ),
            "commands" => format!(
                "commands: {}\nhooks: {}\ncategories: {}",
                ctx.handler.command_count(),
                ctx.handler.hook_count(),
                ctx.handler.categories().len()
            ),
            "subbots" => format!(
                "connected_subbots: {}/{}",
                ctx.subbots.count(),
                ctx.subbots.max_subbots()
            ),
            "user" => serde_json::to_string_pretty(&ctx.db.get_user(&m.sender))
                .unwrap_or_else(|_| "{}".to_string()),
            "group" => {
                if m.is_group {
                    serde_json::to_string_pretty(&ctx.db.get_group(&m.chat))
                        .unwrap_or_else(|_| "{}".to_string())
                } else {
                    "Este chat no es un grupo.".to_string()
                }
            }
            _ => format!(
                "Evaluación arbitraria de JavaScript no disponible en el binario nativo Rust. Expresión recibida: `{expr}`. Usa `{}eval help` para comandos de inspección nativos.",
                ctx.prefix
            ),
        };
        m.reply_text(format!("```\n{output}\n```")).await?;
        Ok(())
    }
}

pub struct PullCommand;

#[async_trait]
impl Command for PullCommand {
    fn meta(&self) -> CommandMeta {
        let mut m = CommandMeta::new(
            "pull",
            &["update", "gitpull"],
            "Actualiza el repositorio con git pull.",
            "dueños",
        );
        m.owner = true;
        m
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let _ = m.react("🕓").await;
        let out = TokioCommand::new("git").arg("pull").output().await?;
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let combined = if stderr.is_empty() {
            stdout
        } else if stdout.is_empty() {
            stderr
        } else {
            format!("{stdout}\n{stderr}")
        };
        let note = if combined.contains("Already up to date")
            || combined.contains("Ya está actualizado")
        {
            String::new()
        } else {
            "\n> Nota: al ser un binario nativo Rust, recompila con `cargo build --release` y reinicia para aplicar cambios de código.".to_string()
        };
        m.reply_text(format!(
            "> {} *Git Pull*\n\n```\n{}\n```{note}",
            ctx.personality.emoji("✅"),
            if combined.is_empty() {
                "Sin salida".to_string()
            } else {
                combined
            }
        ))
        .await?;
        Ok(())
    }
}
