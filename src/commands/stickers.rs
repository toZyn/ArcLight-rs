use anyhow::Result;
use async_trait::async_trait;
use base64::Engine;
use std::time::Duration;

use crate::bot::OutgoingMessage;
use crate::canvas_engine::{self, Canvas};
use crate::handler::{Command, CommandContext, CommandMeta, Hook, HookContext};
use crate::media;
use crate::serializer::SerializedMessage;

pub struct BratCommand;

#[async_trait]
impl Command for BratCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "brat",
            &["bratsticker"],
            "Genera un sticker o imagen estilo Brat.",
            "stickers",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let as_img = ctx.args.iter().any(|a| a.eq_ignore_ascii_case("-img"));
        let text: String = ctx
            .args
            .iter()
            .filter(|a| !a.eq_ignore_ascii_case("-img"))
            .cloned()
            .collect::<Vec<_>>()
            .join(" ");
        if text.trim().is_empty() {
            m.reply_text(format!(
                "> {marker} Uso: *{}brat [-img] <texto>*",
                ctx.prefix
            ))
            .await?;
            return Ok(());
        }
        let _ = m.react("🕓").await;

        let font = canvas_engine::load_default_font(&ctx.config.assets_dir)?;
        let mut c = Canvas::new(512, 512)?;
        c.fill(canvas_engine::rgba(255, 255, 255, 255));

        let char_count = text.chars().count();
        let font_size = if char_count < 16 {
            92.0
        } else if char_count < 40 {
            68.0
        } else if char_count < 80 {
            52.0
        } else {
            40.0
        };
        c.draw_text_wrapped(
            font,
            text.trim(),
            28.0,
            40.0,
            font_size,
            font_size * 1.15,
            456.0,
            canvas_engine::rgba(0, 0, 0, 255),
            10,
        );

        let blurred = image::DynamicImage::ImageRgba8(c.to_rgba_image()).blur(1.8);
        let mut crushed = std::io::Cursor::new(Vec::new());
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut crushed, 12);
        enc.encode_image(&blurred.to_rgb8())?;
        let jpg_bytes = crushed.into_inner();

        if as_img {
            m.reply(OutgoingMessage::Image {
                bytes: jpg_bytes,
                caption: None,
                mimetype: "image/jpeg".to_string(),
                mentions: Vec::new(),
            })
            .await?;
        } else {
            let webp = media::image_to_sticker_webp(&jpg_bytes, "Brat", &ctx.personality.name)?;
            m.reply(OutgoingMessage::Sticker {
                bytes: webp,
                is_animated: false,
                mentions: Vec::new(),
            })
            .await?;
        }
        Ok(())
    }
}

pub struct ReactStickersHook;

#[async_trait]
impl Hook for ReactStickersHook {
    fn name(&self) -> &'static str {
        "reactstickers"
    }

    async fn before(&self, m: &SerializedMessage, ctx: &HookContext) -> Result<bool> {
        if m.msg_type != "reactionMessage" {
            return Ok(false);
        }
        let Some(ref emoji) = m.raw.reaction_emoji else {
            return Ok(false);
        };
        let user = ctx.db.get_user(&m.sender);
        if !user.auto_react {
            return Ok(false);
        }
        let Some(b64) = user.stickers.get(emoji) else {
            return Ok(false);
        };
        if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) {
            let _ = ctx
                .bot
                .send(
                    &m.chat,
                    OutgoingMessage::Sticker {
                        bytes,
                        is_animated: false,
                        mentions: Vec::new(),
                    },
                    m.raw.reaction_target_id.as_deref(),
                )
                .await;
        }
        Ok(false)
    }
}

pub struct ReactStickersCommand;

#[async_trait]
impl Command for ReactStickersCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "reacts",
            &["sreaccion", "stickreact"],
            "Guarda stickers asociados a emojis o nombres para enviarlos al reaccionar.",
            "stickers",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let sub = ctx.args.first().map(|s| s.to_lowercase());

        match sub.as_deref() {
            Some("on") => {
                ctx.db.update_user(&m.sender, |u| u.auto_react = true);
                m.reply_text(format!(
                    "> {} Auto-reacción con stickers *activada*.",
                    ctx.personality.emoji("✅")
                ))
                .await?;
            }
            Some("off") => {
                ctx.db.update_user(&m.sender, |u| u.auto_react = false);
                m.reply_text(format!(
                    "> {} Auto-reacción con stickers *desactivada*.",
                    ctx.personality.emoji("✅")
                ))
                .await?;
            }
            Some("list" | "lista") => {
                let user = ctx.db.get_user(&m.sender);
                if user.stickers.is_empty() {
                    m.reply_text(format!("> {marker} No tienes stickers guardados."))
                        .await?;
                } else {
                    let mut keys: Vec<&String> = user.stickers.keys().collect();
                    keys.sort();
                    let list = keys
                        .into_iter()
                        .map(|k| format!("• {k}"))
                        .collect::<Vec<_>>()
                        .join("\n");
                    m.reply_text(format!(
                        "> {} *Tus stickers ({})*\n\n{list}",
                        ctx.personality.emoji("🍙"),
                        user.stickers.len()
                    ))
                    .await?;
                }
            }
            Some("save" | "add") => {
                let Some(key) = ctx.args.get(1) else {
                    m.reply_text(format!(
                        "> {marker} Indica un emoji o nombre: *{}reacts save 😂*",
                        ctx.prefix
                    ))
                    .await?;
                    return Ok(());
                };
                let Some(bytes) = m.media_bytes().or_else(|| m.quoted_media_bytes()) else {
                    m.reply_text(format!("> {marker} Responde a un sticker para guardarlo."))
                        .await?;
                    return Ok(());
                };
                let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
                ctx.db.update_user(&m.sender, |u| {
                    u.stickers.insert(key.clone(), b64);
                });
                m.reply_text(format!(
                    "> {} Sticker guardado bajo `{key}`.",
                    ctx.personality.emoji("✅")
                ))
                .await?;
            }
            Some("del" | "delete" | "remove") => {
                let Some(key) = ctx.args.get(1) else {
                    m.reply_text(format!("> {marker} Indica el nombre o emoji a eliminar."))
                        .await?;
                    return Ok(());
                };
                let mut existed = false;
                ctx.db.update_user(&m.sender, |u| {
                    existed = u.stickers.remove(key).is_some();
                });
                m.reply_text(if existed {
                    format!(
                        "> {} Sticker `{key}` eliminado.",
                        ctx.personality.emoji("✅")
                    )
                } else {
                    format!("> {marker} No existe un sticker guardado bajo `{key}`.")
                })
                .await?;
            }
            Some(key) => {
                let user = ctx.db.get_user(&m.sender);
                if let Some(b64) = user.stickers.get(key)
                    && let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64)
                {
                    m.reply(OutgoingMessage::Sticker {
                        bytes,
                        is_animated: false,
                        mentions: Vec::new(),
                    })
                    .await?;
                } else {
                    m.reply_text(format!(
                        "> {marker} Uso: *{}reacts save|list|del|on|off*",
                        ctx.prefix
                    ))
                    .await?;
                }
            }
            None => {
                m.reply_text(format!(
                    "> {marker} Uso: *{}reacts save <emoji>*, *list*, *del <emoji>*, *on*, *off*",
                    ctx.prefix
                ))
                .await?;
            }
        }
        Ok(())
    }
}

pub struct StickerAudioCommand;

#[async_trait]
impl Command for StickerAudioCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "stickeraudio",
            &["saudio", "asticker", "sa"],
            "Extrae el audio incrustado de un sticker con audio.",
            "stickers",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let Some(bytes) = m.quoted_media_bytes().or_else(|| m.media_bytes()) else {
            m.reply_text(format!("> {marker} Responde a un sticker con audio."))
                .await?;
            return Ok(());
        };
        if let Some(pos) = bytes.windows(4).position(|w| w == b"OggS") {
            let ogg = bytes[pos..].to_vec();
            m.reply(OutgoingMessage::Audio {
                bytes: ogg,
                mimetype: "audio/ogg; codecs=opus".to_string(),
                ptt: false,
                mentions: Vec::new(),
            })
            .await?;
            return Ok(());
        }
        m.reply_text(format!(
            "> {marker} El sticker citado no contiene una pista OggS incrustada."
        ))
        .await?;
        Ok(())
    }
}

pub struct StickerPackCommand;

#[async_trait]
impl Command for StickerPackCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "stickers",
            &["stickerpack", "spack"],
            "Busca y descarga paquetes de stickers.",
            "stickers",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let use_stickerly = ctx
            .args
            .iter()
            .any(|a| a.eq_ignore_ascii_case("--stickerly"));
        let use_tiktok = ctx.args.iter().any(|a| a.eq_ignore_ascii_case("--tiktok"));
        let query = ctx
            .args
            .iter()
            .filter(|a| !a.starts_with("--"))
            .cloned()
            .collect::<Vec<_>>()
            .join(" ");

        if query.trim().is_empty() {
            m.reply_text(format!(
                "> {marker} Uso: *{}stickers [--stickerly|--getstickerpack|--tiktok] <búsqueda>*",
                ctx.prefix
            ))
            .await?;
            return Ok(());
        }

        let _ = m.react("🕓").await;
        let (endpoint, param_key) = if use_stickerly {
            ("/stickerly", "q")
        } else if use_tiktok {
            ("/ttstickers", "url")
        } else {
            ("/stickers", "q")
        };

        let res = ctx
            .config
            .api_get(
                &ctx.http,
                endpoint,
                &[(param_key, query.trim())],
                Some(Duration::from_secs(60)),
            )
            .await?;
        let data: serde_json::Value = res.json().await?;
        let urls: Vec<String> = data
            .pointer("/results")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| {
                        item.as_str()
                            .or_else(|| item.get("url").and_then(|u| u.as_str()))
                            .or_else(|| item.get("sticker").and_then(|u| u.as_str()))
                            .map(str::to_string)
                    })
                    .take(15)
                    .collect()
            })
            .unwrap_or_default();

        if urls.is_empty() {
            m.reply_text(format!(
                "> {marker} No se encontraron stickers para *{query}*."
            ))
            .await?;
            return Ok(());
        }

        let mut sent = 0usize;
        for u in urls.iter().take(6) {
            if let Ok(resp) = ctx.http.get(u).send().await
                && let Ok(bytes) = resp.bytes().await
                && let Ok(webp) =
                    media::image_to_sticker_webp(&bytes, &query, &ctx.personality.name)
            {
                let _ = m
                    .reply(OutgoingMessage::Sticker {
                        bytes: webp,
                        is_animated: false,
                        mentions: Vec::new(),
                    })
                    .await;
                sent += 1;
            }
        }
        if sent == 0 {
            m.reply_text(format!(
                "> {marker} No se pudieron descargar los stickers del paquete."
            ))
            .await?;
        }
        Ok(())
    }
}
