use anyhow::Result;
use async_trait::async_trait;
use regex::Regex;
use reqwest::multipart;
use std::env;
use std::sync::LazyLock;
use std::time::Duration;

use crate::bot::OutgoingMessage;
use crate::handler::{Command, CommandContext, CommandMeta};
use crate::media;
use crate::serializer::SerializedMessage;

static INVITE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"chat\.whatsapp\.com/([A-Za-z0-9]{20,24})").expect("valid invite regex")
});
static HTML_TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<[^>]+>").expect("valid html tag regex"));

pub struct FetchCommand;

#[async_trait]
impl Command for FetchCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "fetch",
            &["download"],
            "Descarga un recurso HTTP con protección SSRF y conversión multimedia.",
            "herramientas",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let url = ctx.text.trim();
        if url.is_empty() {
            m.reply_text(format!("> {marker} Uso: *{}fetch <url>*", ctx.prefix))
                .await?;
            return Ok(());
        }
        let _ = m.react("🕓").await;
        let (bytes, ct, final_url) =
            media::safe_fetch_bytes(&ctx.http, url, 64 * 1024 * 1024, Duration::from_secs(60))
                .await?;
        let mime = media::sniff_mime(&bytes, &ct);

        if mime == "image/gif" {
            let mp4 = media::run_ffmpeg_pipe(
                &bytes,
                &[
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-f",
                    "gif",
                    "-i",
                    "pipe:0",
                    "-movflags",
                    "frag_keyframe+empty_moov",
                    "-pix_fmt",
                    "yuv420p",
                    "-vf",
                    "scale=trunc(iw/2)*2:trunc(ih/2)*2",
                    "-f",
                    "mp4",
                    "pipe:1",
                ],
            )
            .await
            .unwrap_or(bytes);
            m.reply(OutgoingMessage::Video {
                bytes: mp4,
                caption: None,
                gif_playback: true,
                mentions: Vec::new(),
            })
            .await?;
        } else if mime.starts_with("image/") {
            m.reply(OutgoingMessage::Image {
                bytes,
                caption: None,
                mimetype: mime.to_string(),
                mentions: Vec::new(),
            })
            .await?;
        } else if mime.starts_with("video/") {
            m.reply(OutgoingMessage::Video {
                bytes,
                caption: None,
                gif_playback: false,
                mentions: Vec::new(),
            })
            .await?;
        } else if mime.starts_with("audio/") {
            m.reply(OutgoingMessage::Audio {
                bytes,
                mimetype: mime.to_string(),
                ptt: false,
                mentions: Vec::new(),
            })
            .await?;
        } else if mime.starts_with("text/") || mime == "application/json" {
            let text = String::from_utf8_lossy(&bytes);
            let cleaned = if mime == "text/html" {
                HTML_TAG_RE.replace_all(&text, " ").into_owned()
            } else {
                text.into_owned()
            };
            let preview: String = cleaned.trim().chars().take(4000).collect();
            m.reply_text(format!("> *URL:* {final_url}\n\n{preview}"))
                .await?;
        } else {
            let filename = final_url
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("archivo.bin")
                .to_string();
            m.reply(OutgoingMessage::Document {
                bytes,
                filename,
                mimetype: mime.to_string(),
                caption: None,
                mentions: Vec::new(),
            })
            .await?;
        }
        let _ = m.react("✅").await;
        Ok(())
    }
}

pub struct GetCommand;

#[async_trait]
impl Command for GetCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "get",
            &[],
            "Descarga contenido directo desde una URL.",
            "herramientas",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        FetchCommand.execute(m, ctx).await
    }
}

pub struct JoinCommand;

#[async_trait]
impl Command for JoinCommand {
    fn meta(&self) -> CommandMeta {
        let mut m = CommandMeta::new(
            "join",
            &["unirse", "entrar"],
            "Une el bot a un grupo mediante enlace de invitación.",
            "herramientas",
        );
        m.owner = true;
        m
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let Some(code) = INVITE_RE
            .captures(&ctx.text)
            .and_then(|c| c.get(1))
            .map(|g| g.as_str().to_string())
        else {
            m.reply_text(format!(
                "> {marker} Envía un enlace válido de WhatsApp (`https://chat.whatsapp.com/...`)."
            ))
            .await?;
            return Ok(());
        };
        let info = ctx.bot.group_get_invite_info(&code).await.ok().flatten();
        let joined = ctx.bot.group_accept_invite(&code).await?;
        let name = info
            .map(|g| g.subject)
            .filter(|s| !s.is_empty())
            .unwrap_or(joined);
        m.reply_text(format!(
            "> {} Bot unido correctamente a *{name}*.",
            ctx.personality.emoji("✅")
        ))
        .await?;
        Ok(())
    }
}

pub struct StickerCommand;

#[async_trait]
impl Command for StickerCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "s",
            &["sticker"],
            "Crea stickers animados o estáticos con metadatos EXIF.",
            "herramientas",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let Some(bytes) = m.media_bytes().or_else(|| m.quoted_media_bytes()) else {
            m.reply_text(format!(
                "> {marker} Envía o responde a una imagen, video o sticker."
            ))
            .await?;
            return Ok(());
        };
        let _ = m.react("🕓").await;

        let clean_text = ctx.text.replace("-noaudio", "").trim().to_string();
        let (pack, author) = if let Some((p, a)) = clean_text.split_once('|') {
            (p.trim(), a.trim())
        } else if !clean_text.is_empty() {
            (clean_text.as_str(), ctx.personality.name.as_str())
        } else {
            (ctx.personality.name.as_str(), "ArcLight-rs")
        };

        let mime = media::sniff_mime(bytes, "application/octet-stream");
        let (webp, is_animated) = if mime == "image/webp" {
            (media::inject_webp_exif(bytes, pack, author)?, false)
        } else if mime.starts_with("video/") || mime == "image/gif" {
            (
                media::video_to_sticker_webp(bytes, pack, author).await?,
                true,
            )
        } else {
            (media::image_to_sticker_webp(bytes, pack, author)?, false)
        };

        m.reply(OutgoingMessage::Sticker {
            bytes: webp,
            is_animated,
            mentions: Vec::new(),
        })
        .await?;
        let _ = m.react("✅").await;
        Ok(())
    }
}

pub struct StepsCommand;

#[async_trait]
impl Command for StepsCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "steps",
            &["pasos"],
            "Prueba el mensaje de respuesta enriquecida con pasos (variante 1 o 2).",
            "herramientas",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let variant = ctx.args.first().map(String::as_str).unwrap_or("1");
        let text = if variant == "2" {
            "> 🍙 *Pasos (Variante 2)*\n1. Analizando consulta\n2. Consultando fuentes\n3. Generando respuesta final"
        } else {
            "> 🍙 *Pasos (Variante 1)*\n• Paso 1: Inicialización completada\n• Paso 2: Verificación completada\n• Paso 3: Respuesta lista"
        };
        m.reply_text(text).await?;
        Ok(())
    }
}

pub struct ToUrlCommand;

#[async_trait]
impl Command for ToUrlCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "tourl",
            &["upload", "url"],
            "Sube un archivo multimedia y devuelve su URL pública.",
            "herramientas",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let Some(bytes) = m.media_bytes().or_else(|| m.quoted_media_bytes()) else {
            m.reply_text(format!(
                "> {marker} Envía o responde a un archivo multimedia."
            ))
            .await?;
            return Ok(());
        };
        let _ = m.react("🕓").await;

        let force_tmp = ctx.args.iter().any(|a| a.eq_ignore_ascii_case("--tmp"));
        let beacon_key = env::var("BEACON_API_KEY")
            .ok()
            .filter(|s| !s.trim().is_empty());

        let mime = media::sniff_mime(bytes, "application/octet-stream");
        let ext = match mime {
            "image/jpeg" => "jpg",
            "image/png" => "png",
            "image/webp" => "webp",
            "image/gif" => "gif",
            "video/mp4" => "mp4",
            "audio/mpeg" => "mp3",
            "audio/ogg" => "ogg",
            "application/pdf" => "pdf",
            _ => "bin",
        };
        let filename = format!("upload.{ext}");

        let url = if !force_tmp && let Some(key) = beacon_key {
            let form = multipart::Form::new().part(
                "file",
                multipart::Part::bytes(bytes.to_vec())
                    .file_name(filename)
                    .mime_str(mime)?,
            );
            let res = ctx
                .http
                .post("https://beacon.host/v1/upload")
                .bearer_auth(key)
                .multipart(form)
                .send()
                .await?;
            let data: serde_json::Value = res.json().await?;
            data.get("url")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("beacon.host no devolvió URL"))?
                .to_string()
        } else {
            let form = multipart::Form::new().part(
                "file",
                multipart::Part::bytes(bytes.to_vec())
                    .file_name(filename)
                    .mime_str(mime)?,
            );
            let res = ctx
                .http
                .post("https://temp.sh/upload")
                .multipart(form)
                .send()
                .await?;
            res.text().await?.trim().to_string()
        };

        m.reply_text(format!(
            "> {} *Archivo subido:*\n{url}",
            ctx.personality.emoji("✅")
        ))
        .await?;
        Ok(())
    }
}
