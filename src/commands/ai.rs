use anyhow::{Result, bail};
use async_trait::async_trait;
use base64::Engine;
use std::env;
use std::time::{Duration, Instant};

use crate::bot::OutgoingMessage;
use crate::canvas_engine::{self, Canvas};
use crate::handler::{Command, CommandContext, CommandMeta};
use crate::serializer::SerializedMessage;

pub struct ChatGptCommand;

#[async_trait]
impl Command for ChatGptCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "chatgpt",
            &["gpt", "ia"],
            "Consulta a ChatGPT mediante la API.",
            "Inteligencia Artificial",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let prompt = if !ctx.text.is_empty() {
            ctx.text.clone()
        } else if let Some(ref q) = m.quoted {
            q.body.clone()
        } else {
            String::new()
        };
        if prompt.trim().is_empty() {
            m.reply_text(format!(
                "> {marker} Escribe una pregunta. Ejemplo: *{}gpt ¿Qué es Rust?*",
                ctx.prefix
            ))
            .await?;
            return Ok(());
        }
        let _ = m.react("🕓").await;
        let res = ctx
            .config
            .api_get(
                &ctx.http,
                "/chatgpt",
                &[("q", &prompt)],
                Some(Duration::from_secs(60)),
            )
            .await?;
        if !res.status().is_success() {
            bail!("API /chatgpt respondió {}", res.status());
        }
        let data: serde_json::Value = res.json().await?;
        let text = data
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or("Sin respuesta.")
            .trim();
        m.reply_text(text).await?;
        let _ = m.react("✅").await;
        Ok(())
    }
}

pub struct GeminiCommand;

#[async_trait]
impl Command for GeminiCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "gemini",
            &["gem", "bard"],
            "Consulta a Gemini mediante la API.",
            "Inteligencia Artificial",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let prompt = if !ctx.text.is_empty() {
            ctx.text.clone()
        } else if let Some(ref q) = m.quoted {
            q.body.clone()
        } else {
            String::new()
        };
        if prompt.trim().is_empty() {
            m.reply_text(format!(
                "> {marker} Escribe una pregunta. Ejemplo: *{}gemini Explica async/await*",
                ctx.prefix
            ))
            .await?;
            return Ok(());
        }
        let _ = m.react("🕓").await;
        let res = ctx
            .config
            .api_get(
                &ctx.http,
                "/gemini",
                &[("q", &prompt)],
                Some(Duration::from_secs(60)),
            )
            .await?;
        if !res.status().is_success() {
            bail!("API /gemini respondió {}", res.status());
        }
        let data: serde_json::Value = res.json().await?;
        let text = data
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or("Sin respuesta.")
            .trim();
        m.reply_text(text).await?;
        let _ = m.react("✅").await;
        Ok(())
    }
}

pub struct ImgIaCommand;

#[async_trait]
impl Command for ImgIaCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "imgia",
            &["imagine"],
            "Genera imágenes con inteligencia artificial.",
            "Inteligencia Artificial",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        if ctx.text.trim().is_empty() {
            m.reply_text(format!(
                "> {marker} Describe la imagen que deseas generar. Ej: *{}imgia paisaje cyberpunk*",
                ctx.prefix
            ))
            .await?;
            return Ok(());
        }
        let _ = m.react("🕓").await;
        let started = Instant::now();
        let res = ctx
            .config
            .api_get(
                &ctx.http,
                "/txt2img",
                &[("text", ctx.text.trim())],
                Some(Duration::from_secs(120)),
            )
            .await?;
        if !res.status().is_success() {
            bail!("API /txt2img respondió {}", res.status());
        }
        let data: serde_json::Value = res.json().await?;
        let b64 = data
            .get("buffer")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("La API no devolvió imagen"))?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(b64)?;
        let elapsed_ms = started.elapsed().as_millis();
        m.reply(OutgoingMessage::Image {
            bytes,
            caption: Some(format!(
                "> {} Generado en `{elapsed_ms}ms`",
                ctx.personality.emoji("🍙")
            )),
            mimetype: "image/jpeg".to_string(),
            mentions: Vec::new(),
        })
        .await?;
        let _ = m.react("✅").await;
        Ok(())
    }
}

/// Agentic AI Canvas Editor (reads `CODEX_API_KEY` from environment; never hardcodes credentials).
pub struct CanvasAiCommand;

#[async_trait]
impl Command for CanvasAiCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "canvas",
            &[],
            "Crea y edita imágenes con IA.",
            "Inteligencia Artificial",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let prompt = ctx.text.trim();
        if prompt.is_empty() {
            m.reply_text(format!(
                "> {marker} Describe qué deseas crear o editar. Ejemplo: *{}canvas poster minimalista con texto Hola*",
                ctx.prefix
            ))
            .await?;
            return Ok(());
        }
        let _ = m.react("🕓").await;

        let api_key = env::var("CODEX_API_KEY")
            .or_else(|_| env::var("CODEX_STT_KEY"))
            .ok()
            .filter(|s| !s.trim().is_empty());

        if let Some(key) = api_key {
            let sys = "Eres un diseñador gráfico SVG. Responde SOLO con un documento <svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1024 1024\"> limpio y sin scripts ni enlaces externos.";
            let res = ctx
                .http
                .post("https://codex.authapi.dev/v1/chat/completions")
                .bearer_auth(key)
                .json(&serde_json::json!({
                    "model": "gpt-5.6-terra",
                    "messages": [
                        { "role": "system", "content": sys },
                        { "role": "user", "content": prompt }
                    ]
                }))
                .timeout(Duration::from_secs(90))
                .send()
                .await;

            if let Ok(resp) = res
                && resp.status().is_success()
                && let Ok(val) = resp.json::<serde_json::Value>().await
                && let Some(content) = val["choices"][0]["message"]["content"].as_str()
                && let Some(start) = content.find("<svg")
                && let Some(end) = content.rfind("</svg>")
            {
                let svg = &content[start..end + 6];
                canvas_engine::sanitize_svg(svg)?;
                let rgba = canvas_engine::render_svg_to_rgba(svg, 1024, 1024)?;
                let mut c = Canvas::new(1024, 1024)?;
                if let Some(bg_bytes) = m.media_bytes().or_else(|| m.quoted_media_bytes())
                    && let Ok(img) = image::load_from_memory(bg_bytes)
                {
                    c.draw_image_cover(&img, 0, 0, 1024, 1024);
                }
                c.draw_rgba(&rgba, 0, 0);
                let jpg = c.to_jpeg(94)?;
                m.reply(OutgoingMessage::Image {
                    bytes: jpg,
                    caption: Some(format!(
                        "> {} Canvas IA listo.",
                        ctx.personality.emoji("✅")
                    )),
                    mimetype: "image/jpeg".to_string(),
                    mentions: Vec::new(),
                })
                .await?;
                return Ok(());
            }
        }

        // Local native Rust fallback canvas render when CODEX_API_KEY is unset
        let font = canvas_engine::load_default_font(&ctx.config.assets_dir)?;
        let mut c = Canvas::new(1024, 1024)?;
        if let Some(bg_bytes) = m.media_bytes().or_else(|| m.quoted_media_bytes())
            && let Ok(img) = image::load_from_memory(bg_bytes)
        {
            c.draw_image_cover(&img, 0, 0, 1024, 1024);
            c.fill_rect(0.0, 0.0, 1024.0, 1024.0, canvas_engine::rgba(0, 0, 0, 110));
        } else {
            c.fill_linear_gradient(
                0.0,
                0.0,
                1024.0,
                1024.0,
                canvas_engine::rgba(24, 24, 48, 255),
                canvas_engine::rgba(92, 45, 145, 255),
                true,
            );
        }
        c.fill_rounded_rect(
            72.0,
            72.0,
            880.0,
            880.0,
            36.0,
            canvas_engine::rgba(15, 15, 28, 180),
        );
        c.draw_text_wrapped(
            font,
            prompt,
            120.0,
            260.0,
            56.0,
            68.0,
            780.0,
            canvas_engine::rgba(255, 255, 255, 255),
            8,
        );
        let jpg = c.to_jpeg(94)?;
        m.reply(OutgoingMessage::Image {
            bytes: jpg,
            caption: Some(format!(
                "> {} Canvas renderizado (configura `CODEX_API_KEY` para edición generativa completa).",
                ctx.personality.emoji("🍙")
            )),
            mimetype: "image/jpeg".to_string(),
            mentions: Vec::new(),
        })
        .await?;
        Ok(())
    }
}
