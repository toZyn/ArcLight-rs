use anyhow::Result;
use async_trait::async_trait;
use std::path::Path;
use tiny_skia::Color;

use crate::bot::OutgoingMessage;
use crate::canvas_engine::{self, Canvas, rgba};
use crate::handler::{Command, CommandContext, CommandMeta};
use crate::media;
use crate::serializer::SerializedMessage;

#[derive(Debug, Clone, Copy)]
pub enum VisualKind {
    AndroidGroup,
    DarkNotes,
    DiscordCall,
    FacebookPost,
    GroupChat,
    HandLetter,
    IgReply,
    IosGroup,
    IphoneCall,
    IphoneChat,
    IphonePhoto,
    MlChat,
    MlHistory,
    MlRank,
    Notebook,
    PhotoQuote,
    Quote,
    TelegramProfile,
    TeslaMeme,
    TikTokProfile,
    TypeQuote,
    MusicPoster,
    MusicVideo,
    PosterMusic,
}

pub struct VisualCommand {
    pub kind: VisualKind,
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub description: &'static str,
}

impl VisualCommand {
    pub const fn new(
        kind: VisualKind,
        name: &'static str,
        aliases: &'static [&'static str],
        description: &'static str,
    ) -> Self {
        Self {
            kind,
            name,
            aliases,
            description,
        }
    }
}

/// Core native Rust renderer for all 23 Visual (Canvas) templates.
pub fn render_visual_template(
    kind: VisualKind,
    raw_text: &str,
    push_name: &str,
    media_bytes: Option<&[u8]>,
    assets_dir: &Path,
) -> Result<Vec<u8>> {
    let font = canvas_engine::load_default_font(assets_dir)?;
    let parts: Vec<&str> = raw_text.split('|').map(str::trim).collect();
    let p = |idx: usize, def: &str| -> String {
        parts
            .get(idx)
            .filter(|s| !s.is_empty())
            .map(|s| (*s).to_string())
            .unwrap_or_else(|| def.to_string())
    };
    let user_img = media_bytes.and_then(|b| image::load_from_memory(b).ok());

    let (w, h, bg1, bg2, card_bg, fg, accent): (u32, u32, Color, Color, Color, Color, Color) =
        match kind {
            VisualKind::AndroidGroup => (
                720,
                1280,
                rgba(11, 20, 26, 255),
                rgba(17, 27, 33, 255),
                rgba(32, 44, 51, 255),
                rgba(233, 237, 239, 255),
                rgba(0, 168, 132, 255),
            ),
            VisualKind::IosGroup => (
                720,
                1280,
                rgba(242, 242, 247, 255),
                rgba(229, 229, 234, 255),
                rgba(255, 255, 255, 255),
                rgba(28, 28, 30, 255),
                rgba(0, 122, 255, 255),
            ),
            VisualKind::DarkNotes => (
                900,
                1200,
                rgba(18, 18, 20, 255),
                rgba(28, 28, 32, 255),
                rgba(36, 36, 40, 255),
                rgba(245, 245, 247, 255),
                rgba(255, 214, 10, 255),
            ),
            VisualKind::DiscordCall => (
                960,
                540,
                rgba(30, 31, 34, 255),
                rgba(43, 45, 49, 255),
                rgba(49, 51, 56, 255),
                rgba(255, 255, 255, 255),
                rgba(88, 101, 242, 255),
            ),
            VisualKind::FacebookPost => (
                900,
                900,
                rgba(240, 242, 245, 255),
                rgba(240, 242, 245, 255),
                rgba(255, 255, 255, 255),
                rgba(28, 30, 33, 255),
                rgba(24, 119, 242, 255),
            ),
            VisualKind::GroupChat | VisualKind::IphoneChat | VisualKind::IphonePhoto => (
                720,
                960,
                rgba(11, 20, 26, 255),
                rgba(18, 29, 36, 255),
                rgba(32, 44, 51, 255),
                rgba(233, 237, 239, 255),
                rgba(0, 168, 132, 255),
            ),
            VisualKind::HandLetter | VisualKind::Notebook => (
                900,
                1200,
                rgba(250, 245, 232, 255),
                rgba(242, 234, 216, 255),
                rgba(255, 252, 244, 255),
                rgba(30, 36, 60, 255),
                rgba(180, 70, 70, 255),
            ),
            VisualKind::IgReply => (
                720,
                1280,
                rgba(18, 18, 22, 255),
                rgba(38, 20, 48, 255),
                rgba(32, 32, 38, 235),
                rgba(255, 255, 255, 255),
                rgba(225, 48, 108, 255),
            ),
            VisualKind::IphoneCall => (
                720,
                1280,
                rgba(22, 28, 42, 255),
                rgba(12, 14, 20, 255),
                rgba(255, 255, 255, 35),
                rgba(255, 255, 255, 255),
                rgba(52, 199, 89, 255),
            ),
            VisualKind::MlChat | VisualKind::MlHistory | VisualKind::MlRank => (
                1080,
                640,
                rgba(16, 24, 48, 255),
                rgba(30, 45, 82, 255),
                rgba(20, 30, 58, 230),
                rgba(245, 235, 205, 255),
                rgba(235, 185, 75, 255),
            ),
            VisualKind::PhotoQuote | VisualKind::Quote | VisualKind::TypeQuote => (
                1000,
                1000,
                rgba(20, 20, 26, 255),
                rgba(40, 32, 56, 255),
                rgba(255, 255, 255, 22),
                rgba(250, 250, 252, 255),
                rgba(167, 139, 250, 255),
            ),
            VisualKind::TelegramProfile => (
                720,
                1280,
                rgba(23, 33, 43, 255),
                rgba(14, 22, 33, 255),
                rgba(36, 47, 61, 255),
                rgba(245, 245, 245, 255),
                rgba(42, 171, 238, 255),
            ),
            VisualKind::TeslaMeme => (
                900,
                900,
                rgba(25, 25, 28, 255),
                rgba(45, 45, 50, 255),
                rgba(255, 255, 255, 245),
                rgba(20, 20, 24, 255),
                rgba(232, 33, 39, 255),
            ),
            VisualKind::TikTokProfile => (
                720,
                1280,
                rgba(18, 18, 18, 255),
                rgba(26, 26, 28, 255),
                rgba(38, 38, 42, 255),
                rgba(255, 255, 255, 255),
                rgba(254, 44, 85, 255),
            ),
            VisualKind::MusicPoster | VisualKind::MusicVideo | VisualKind::PosterMusic => (
                1080,
                1350,
                rgba(14, 12, 24, 255),
                rgba(48, 20, 68, 255),
                rgba(255, 255, 255, 24),
                rgba(255, 255, 255, 255),
                rgba(196, 181, 253, 255),
            ),
        };

    let mut c = Canvas::new(w, h)?;
    c.fill_linear_gradient(0.0, 0.0, w as f32, h as f32, bg1, bg2, true);

    if let Some(ref img) = user_img {
        match kind {
            VisualKind::PhotoQuote
            | VisualKind::IphoneCall
            | VisualKind::IgReply
            | VisualKind::MusicPoster
            | VisualKind::MusicVideo
            | VisualKind::PosterMusic => {
                c.draw_image_cover(img, 0, 0, w, h);
                c.fill_rect(0.0, 0.0, w as f32, h as f32, rgba(0, 0, 0, 115));
            }
            _ => {}
        }
    }

    // Notebook ruled lines
    if matches!(kind, VisualKind::Notebook | VisualKind::HandLetter) {
        for y in (160..h - 80).step_by(46) {
            c.draw_line(
                64.0,
                y as f32,
                (w - 64) as f32,
                y as f32,
                rgba(175, 195, 225, 150),
                1.5,
            );
        }
        c.draw_line(
            110.0,
            60.0,
            110.0,
            (h - 60) as f32,
            rgba(220, 110, 110, 140),
            2.0,
        );
    }

    let pad = 48.0f32;
    let card_w = w as f32 - pad * 2.0;
    let card_h = h as f32 - pad * 2.0;
    c.fill_rounded_rect(pad, pad, card_w, card_h, 28.0, card_bg);
    c.stroke_rounded_rect(pad, pad, card_w, card_h, 28.0, accent, 2.5);

    let title = p(0, push_name);
    let subtitle = p(1, "");
    let body = if parts.len() >= 3 {
        p(2, raw_text)
    } else if parts.len() == 2 {
        p(1, raw_text)
    } else {
        raw_text.to_string()
    };

    if let Some(ref img) = user_img {
        c.draw_circular_avatar(img, (w / 2) as i32, (pad + 120.0) as i32, 82);
    } else {
        c.fill_circle(w as f32 / 2.0, pad + 120.0, 74.0, accent);
        let initial = title
            .chars()
            .next()
            .unwrap_or('A')
            .to_uppercase()
            .to_string();
        c.draw_text_centered(
            font,
            &initial,
            w as f32 / 2.0,
            pad + 82.0,
            76.0,
            rgba(255, 255, 255, 255),
        );
    }

    c.draw_text_centered(font, &title, w as f32 / 2.0, pad + 225.0, 48.0, fg);
    if !subtitle.is_empty() && subtitle != body {
        c.draw_text_centered(font, &subtitle, w as f32 / 2.0, pad + 286.0, 32.0, accent);
    }

    let body_y = pad + 350.0;
    c.draw_text_wrapped(
        font,
        if body.is_empty() {
            "ArcLight Canvas"
        } else {
            &body
        },
        pad + 44.0,
        body_y,
        40.0,
        52.0,
        card_w - 88.0,
        fg,
        12,
    );

    // Subtle footer watermark
    c.draw_text_centered(
        font,
        "ArcLight-rs",
        w as f32 / 2.0,
        h as f32 - pad - 44.0,
        24.0,
        accent,
    );

    c.to_jpeg(92)
}

#[async_trait]
impl Command for VisualCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(self.name, self.aliases, self.description, "Visual (Canvas)")
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let input = if !ctx.text.is_empty() {
            ctx.text.clone()
        } else if let Some(ref q) = m.quoted {
            q.body.clone()
        } else {
            String::new()
        };

        let media_bytes = m.media_bytes().or_else(|| m.quoted_media_bytes());
        if input.trim().is_empty() && media_bytes.is_none() {
            m.reply_text(format!(
                "> {marker} Uso: *{}{} <texto o parámetros separados por |>*. También puedes responder a una imagen.",
                ctx.prefix, self.name
            ))
            .await?;
            return Ok(());
        }

        let _ = m.react("🕓").await;

        // Music poster / video commands integrate with iTunes Search API + ffmpeg when video requested
        if matches!(
            self.kind,
            VisualKind::MusicPoster | VisualKind::MusicVideo | VisualKind::PosterMusic
        ) {
            let query = input.trim();
            let mut title = query.to_string();
            let mut artist = String::from("ArcLight Music");
            let mut cover_bytes = media_bytes.map(|b| b.to_vec());
            let mut preview_url: Option<String> = None;

            if !query.is_empty() {
                let itunes_url = format!(
                    "https://itunes.apple.com/search?term={}&media=music&limit=1",
                    urlencoding::encode(query)
                );
                if let Ok(resp) = ctx.http.get(&itunes_url).send().await
                    && let Ok(val) = resp.json::<serde_json::Value>().await
                    && let Some(track) = val.pointer("/results/0")
                {
                    if let Some(t) = track.get("trackName").and_then(|v| v.as_str()) {
                        title = t.to_string();
                    }
                    if let Some(a) = track.get("artistName").and_then(|v| v.as_str()) {
                        artist = a.to_string();
                    }
                    if cover_bytes.is_none()
                        && let Some(art) = track.get("artworkUrl100").and_then(|v| v.as_str())
                    {
                        let hi = art.replace("100x100bb", "600x600bb");
                        if let Ok(r) = ctx.http.get(&hi).send().await
                            && let Ok(b) = r.bytes().await
                        {
                            cover_bytes = Some(b.to_vec());
                        }
                    }
                    preview_url = track
                        .get("previewUrl")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                }
            }

            let poster_jpg = render_visual_template(
                self.kind,
                &format!("{title}|{artist}|{title} — {artist}"),
                &m.push_name,
                cover_bytes.as_deref(),
                &ctx.config.assets_dir,
            )?;

            let wants_video = matches!(self.kind, VisualKind::MusicVideo | VisualKind::PosterMusic)
                && !matches!(ctx.invoked.as_str(), "musicimage" | "postermusicimg");

            if wants_video
                && let Some(p_url) = preview_url
                && let Ok(r) = ctx.http.get(&p_url).send().await
                && let Ok(audio_bytes) = r.bytes().await
            {
                let tmp = std::env::temp_dir();
                let id = crate::utils::generate_bot_id();
                let img_p = tmp.join(format!("{id}_poster.jpg"));
                let aud_p = tmp.join(format!("{id}_prev.m4a"));
                let vid_p = tmp.join(format!("{id}_out.mp4"));
                let _ = tokio::fs::write(&img_p, &poster_jpg).await;
                let _ = tokio::fs::write(&aud_p, &audio_bytes).await;

                let st = tokio::process::Command::new("ffmpeg")
                    .args([
                        "-y",
                        "-hide_banner",
                        "-loglevel",
                        "error",
                        "-loop",
                        "1",
                        "-i",
                        img_p.to_str().unwrap_or(""),
                        "-i",
                        aud_p.to_str().unwrap_or(""),
                        "-c:v",
                        "libx264",
                        "-tune",
                        "stillimage",
                        "-c:a",
                        "aac",
                        "-b:a",
                        "128k",
                        "-pix_fmt",
                        "yuv420p",
                        "-shortest",
                        "-t",
                        "15",
                        vid_p.to_str().unwrap_or(""),
                    ])
                    .status()
                    .await;

                let mp4 = if st.is_ok_and(|s| s.success()) {
                    tokio::fs::read(&vid_p).await.ok()
                } else {
                    None
                };
                let _ = tokio::fs::remove_file(&img_p).await;
                let _ = tokio::fs::remove_file(&aud_p).await;
                let _ = tokio::fs::remove_file(&vid_p).await;

                if let Some(bytes) = mp4 {
                    m.reply(OutgoingMessage::Video {
                        bytes,
                        caption: Some(format!("🎵 *{title}* — {artist}")),
                        gif_playback: false,
                        mentions: Vec::new(),
                    })
                    .await?;
                    return Ok(());
                }
            }

            m.reply(OutgoingMessage::Image {
                bytes: poster_jpg,
                caption: Some(format!("🎵 *{title}* — {artist}")),
                mimetype: "image/jpeg".to_string(),
                mentions: Vec::new(),
            })
            .await?;
            return Ok(());
        }

        let _ = media::sniff_mime(media_bytes.unwrap_or(&[]), "image/jpeg");
        let jpg = render_visual_template(
            self.kind,
            input.trim(),
            &m.push_name,
            media_bytes,
            &ctx.config.assets_dir,
        )?;
        m.reply(OutgoingMessage::Image {
            bytes: jpg,
            caption: None,
            mimetype: "image/jpeg".to_string(),
            mentions: Vec::new(),
        })
        .await?;
        let _ = m.react("✅").await;
        Ok(())
    }
}

pub fn all_visual_commands() -> Vec<VisualCommand> {
    vec![
        VisualCommand::new(
            VisualKind::AndroidGroup,
            "androidgroup",
            &[],
            "Mockup de información de grupo en Android.",
        ),
        VisualCommand::new(
            VisualKind::DarkNotes,
            "darknotes",
            &[],
            "Tarjeta de notas en modo oscuro.",
        ),
        VisualCommand::new(
            VisualKind::DiscordCall,
            "discordcall",
            &[],
            "Mockup de llamada de Discord.",
        ),
        VisualCommand::new(
            VisualKind::FacebookPost,
            "facebookpost",
            &[],
            "Genera una publicación de Facebook.",
        ),
        VisualCommand::new(
            VisualKind::GroupChat,
            "groupchat",
            &[],
            "Mockup de mensaje en chat grupal.",
        ),
        VisualCommand::new(
            VisualKind::HandLetter,
            "handletter",
            &[],
            "Carta escrita a mano.",
        ),
        VisualCommand::new(
            VisualKind::IgReply,
            "igreply",
            &[],
            "Mockup de respuesta a historia de Instagram.",
        ),
        VisualCommand::new(
            VisualKind::IosGroup,
            "iosgroup",
            &[],
            "Mockup de información de grupo en iOS.",
        ),
        VisualCommand::new(
            VisualKind::IphoneCall,
            "iphonecall",
            &[],
            "Pantalla de llamada de iPhone.",
        ),
        VisualCommand::new(
            VisualKind::IphoneChat,
            "iphonechat",
            &[],
            "Burbuja de chat de iPhone.",
        ),
        VisualCommand::new(
            VisualKind::IphonePhoto,
            "iphonephoto",
            &[],
            "Mockup de foto en chat de iPhone.",
        ),
        VisualCommand::new(
            VisualKind::MlChat,
            "mlchat",
            &[],
            "Mockup de chat de Mobile Legends.",
        ),
        VisualCommand::new(
            VisualKind::MlHistory,
            "mlhistory",
            &[],
            "Tarjeta de historial de Mobile Legends.",
        ),
        VisualCommand::new(
            VisualKind::MlRank,
            "mlrank",
            &[],
            "Tarjeta de rango global de Mobile Legends.",
        ),
        VisualCommand::new(
            VisualKind::Notebook,
            "notebook",
            &[],
            "Página de cuaderno manuscrita.",
        ),
        VisualCommand::new(
            VisualKind::PhotoQuote,
            "photoquote",
            &[],
            "Cita superpuesta sobre una foto.",
        ),
        VisualCommand::new(
            VisualKind::Quote,
            "quote",
            &[],
            "Tarjeta de cita destacada.",
        ),
        VisualCommand::new(
            VisualKind::TelegramProfile,
            "telegramprofile",
            &[],
            "Mockup de perfil de Telegram.",
        ),
        VisualCommand::new(
            VisualKind::TeslaMeme,
            "teslameme",
            &[],
            "Generador de meme estilo Tesla.",
        ),
        VisualCommand::new(
            VisualKind::TikTokProfile,
            "tiktokprofile",
            &[],
            "Mockup de perfil de TikTok.",
        ),
        VisualCommand::new(
            VisualKind::TypeQuote,
            "typequote",
            &[],
            "Cita con estética de máquina de escribir.",
        ),
        VisualCommand::new(
            VisualKind::MusicPoster,
            "musicposter",
            &[],
            "Póster musical estático con iTunes.",
        ),
        VisualCommand::new(
            VisualKind::MusicVideo,
            "musicvideo",
            &["musicimage"],
            "Video/imagen musical animado con iTunes.",
        ),
        VisualCommand::new(
            VisualKind::PosterMusic,
            "postermusic",
            &["postermusicvid", "postermusicimg", "pmvid"],
            "Póster musical animado/estático.",
        ),
    ]
}
