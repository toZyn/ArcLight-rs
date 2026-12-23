use anyhow::{Result, bail};
use async_trait::async_trait;
use rand::Rng;
use regex::Regex;
use std::sync::LazyLock;
use std::time::Duration;

use crate::bot::OutgoingMessage;
use crate::handler::{Command, CommandContext, CommandMeta};
use crate::media;
use crate::serializer::SerializedMessage;

static YT_ID_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:youtu\.be/|youtube\.com/(?:watch\?v=|shorts/|embed/))([A-Za-z0-9_-]{11})")
        .expect("yt id regex")
});
static YT_SEARCH_ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""videoId":"([A-Za-z0-9_-]{11})""#).expect("yt search regex"));
static FB_HD_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#""(?:browser_native_hd_url|playable_url_quality_hd)":"([^"]+)""#).expect("fb hd")
});
static FB_SD_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#""(?:browser_native_sd_url|playable_url)":"([^"]+)""#).expect("fb sd")
});
static MF_DL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"https://download[0-9]*\.mediafire\.com/[^"'\s<>]+"#).expect("mf dl")
});
static TT_NONCE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"name="tiktok_downloader_nonce"\s+value="([^"]+)""#).expect("tt nonce")
});
static TT_DL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"href="([^"]*admin-post\.php\?action=tiktok_force_download[^"]+)""#)
        .expect("tt dl")
});
static IG_TOKEN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"k_token\s*=\s*["']([^"']+)["']"#).expect("ig token"));
static IG_EXP_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"k_exp\s*=\s*["']([^"']+)["']"#).expect("ig exp"));
static HREF_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"href="(https://[^"]+)""#).expect("href regex"));

fn unescape_js_url(raw: &str) -> String {
    raw.replace("\\/", "/")
        .replace("\\u0026", "&")
        .replace("&amp;", "&")
}

async fn resolve_youtube_url(http: &reqwest::Client, query: &str) -> Result<(String, String)> {
    if let Some(cap) = YT_ID_RE.captures(query) {
        let id = cap[1].to_string();
        let url = format!("https://www.youtube.com/watch?v={id}");
        let title = fetch_yt_oembed_title(http, &url)
            .await
            .unwrap_or(url.clone());
        return Ok((url, title));
    }
    let search_url = format!(
        "https://www.youtube.com/results?search_query={}",
        urlencoding::encode(query)
    );
    let html = http.get(&search_url).send().await?.text().await?;
    let id = YT_SEARCH_ID_RE
        .captures(&html)
        .and_then(|c| c.get(1))
        .map(|g| g.as_str().to_string())
        .ok_or_else(|| anyhow::anyhow!("No se encontraron resultados en YouTube"))?;
    let url = format!("https://www.youtube.com/watch?v={id}");
    let title = fetch_yt_oembed_title(http, &url)
        .await
        .unwrap_or_else(|| query.to_string());
    Ok((url, title))
}

async fn fetch_yt_oembed_title(http: &reqwest::Client, url: &str) -> Option<String> {
    let oembed = format!(
        "https://www.youtube.com/oembed?url={}&format=json",
        urlencoding::encode(url)
    );
    let val: serde_json::Value = http.get(&oembed).send().await.ok()?.json().await.ok()?;
    val.get("title")
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

pub struct FacebookCommand;
#[async_trait]
impl Command for FacebookCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "facebook",
            &["fb", "fbdl"],
            "Descarga videos o fotos de Facebook.",
            "descargas",
        )
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let url = ctx.text.trim();
        if !url.contains("facebook.com") && !url.contains("fb.watch") && !url.contains("fb.me") {
            m.reply_text(format!("> {marker} Envía un enlace válido de Facebook."))
                .await?;
            return Ok(());
        }
        let _ = m.react("🕓").await;
        let html = ctx.http.get(url).send().await?.text().await?;
        let dl_url = FB_HD_RE
            .captures(&html)
            .or_else(|| FB_SD_RE.captures(&html))
            .and_then(|c| c.get(1))
            .map(|g| unescape_js_url(g.as_str()));
        let Some(video_url) = dl_url else {
            m.reply_text(format!(
                "> {marker} No se pudo extraer el video de Facebook (puede ser privado)."
            ))
            .await?;
            return Ok(());
        };
        let bytes = ctx
            .http
            .get(&video_url)
            .send()
            .await?
            .bytes()
            .await?
            .to_vec();
        m.reply(OutgoingMessage::Video {
            bytes,
            caption: Some(format!(
                "> {} Descargado de Facebook",
                ctx.personality.emoji("✅")
            )),
            gif_playback: false,
            mentions: Vec::new(),
        })
        .await?;
        Ok(())
    }
}

pub struct InstagramCommand;
#[async_trait]
impl Command for InstagramCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "instagram",
            &["ig", "igdl", "reel"],
            "Descarga reels, fotos o carruseles de Instagram.",
            "descargas",
        )
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let url = ctx.text.trim();
        if !url.contains("instagram.com") {
            m.reply_text(format!("> {marker} Envía un enlace válido de Instagram."))
                .await?;
            return Ok(());
        }
        let _ = m.react("🕓").await;
        let page = ctx
            .http
            .get("https://snapvideo.app/en")
            .send()
            .await?
            .text()
            .await?;
        let k_exp = IG_EXP_RE
            .captures(&page)
            .and_then(|c| c.get(1))
            .map(|g| g.as_str())
            .unwrap_or("");
        let k_token = IG_TOKEN_RE
            .captures(&page)
            .and_then(|c| c.get(1))
            .map(|g| g.as_str())
            .unwrap_or("");
        let res = ctx
            .http
            .post("https://snapvideo.app/api/ajaxSearch")
            .form(&[
                ("q", url),
                ("t", "media"),
                ("v", "v2"),
                ("k_exp", k_exp),
                ("k_token", k_token),
            ])
            .send()
            .await?;
        let data: serde_json::Value = res.json().await?;
        let html = data.get("data").and_then(|v| v.as_str()).unwrap_or("");
        let links: Vec<String> = HREF_RE
            .captures_iter(html)
            .filter_map(|c| c.get(1).map(|g| unescape_js_url(g.as_str())))
            .filter(|u| !u.contains("snapvideo.app"))
            .take(6)
            .collect();
        let Some(first) = links.first() else {
            m.reply_text(format!(
                "> {marker} No se encontró media descargable en Instagram."
            ))
            .await?;
            return Ok(());
        };
        let bytes = ctx.http.get(first).send().await?.bytes().await?.to_vec();
        let mime = media::sniff_mime(&bytes, "video/mp4");
        if mime.starts_with("image/") {
            m.reply(OutgoingMessage::Image {
                bytes,
                caption: None,
                mimetype: mime.to_string(),
                mentions: Vec::new(),
            })
            .await?;
        } else {
            m.reply(OutgoingMessage::Video {
                bytes,
                caption: None,
                gif_playback: false,
                mentions: Vec::new(),
            })
            .await?;
        }
        Ok(())
    }
}

pub struct MediafireCommand;
#[async_trait]
impl Command for MediafireCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "mediafire",
            &["mf", "mfdl"],
            "Descarga archivos desde MediaFire.",
            "descargas",
        )
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let url = ctx.text.trim();
        if !url.contains("mediafire.com") {
            m.reply_text(format!("> {marker} Envía un enlace válido de MediaFire."))
                .await?;
            return Ok(());
        }
        let _ = m.react("🕓").await;
        let html = ctx.http.get(url).send().await?.text().await?;
        let Some(dl_url) = MF_DL_RE.find(&html).map(|m| m.as_str().to_string()) else {
            m.reply_text(format!(
                "> {marker} No se encontró enlace directo en MediaFire."
            ))
            .await?;
            return Ok(());
        };
        let filename = dl_url
            .rsplit('/')
            .next()
            .map(|s| {
                urlencoding::decode(s)
                    .map(|c| c.into_owned())
                    .unwrap_or_else(|_| s.to_string())
            })
            .unwrap_or_else(|| "mediafire_file".to_string());
        let bytes = ctx.http.get(&dl_url).send().await?.bytes().await?.to_vec();
        let mime = media::sniff_mime(&bytes, "application/octet-stream");
        m.reply(OutgoingMessage::Document {
            bytes,
            filename,
            mimetype: mime.to_string(),
            caption: Some(format!(
                "> {} Descargado de MediaFire",
                ctx.personality.emoji("✅")
            )),
            mentions: Vec::new(),
        })
        .await?;
        Ok(())
    }
}

pub struct PinterestCommand;
#[async_trait]
impl Command for PinterestCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "pinterest",
            &["pin", "pinsearch"],
            "Busca y envía imágenes de Pinterest.",
            "descargas",
        )
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        if ctx.text.trim().is_empty() {
            m.reply_text(format!("> {marker} Uso: *{}pin <búsqueda>*", ctx.prefix))
                .await?;
            return Ok(());
        }
        let _ = m.react("🕓").await;
        let res = ctx
            .config
            .api_get(&ctx.http, "/pin", &[("q", ctx.text.trim())], None)
            .await?;
        let data: serde_json::Value = res.json().await?;
        let urls: Vec<String> = data
            .get("results")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|i| {
                        i.get("descarga")
                            .and_then(|u| u.as_str())
                            .map(str::to_string)
                    })
                    .take(5)
                    .collect()
            })
            .unwrap_or_default();
        if urls.is_empty() {
            m.reply_text(format!("> {marker} Sin resultados en Pinterest."))
                .await?;
            return Ok(());
        }
        let mut items = Vec::new();
        for u in urls {
            if let Ok(resp) = ctx.http.get(&u).send().await
                && let Ok(b) = resp.bytes().await
            {
                items.push((b.to_vec(), false, None));
            }
        }
        m.reply(OutgoingMessage::Album { items }).await?;
        Ok(())
    }
}

pub struct PlayCommand;
#[async_trait]
impl Command for PlayCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "play",
            &["ytmp3"],
            "Busca y descarga audio MP3 de YouTube.",
            "descargas",
        )
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        if ctx.text.trim().is_empty() {
            m.reply_text(format!(
                "> {marker} Uso: *{}play <canción o URL de YouTube>*",
                ctx.prefix
            ))
            .await?;
            return Ok(());
        }
        let _ = m.react("🕓").await;
        let (yt_url, title) = resolve_youtube_url(&ctx.http, ctx.text.trim()).await?;
        let res = ctx
            .config
            .api_get(
                &ctx.http,
                "/yta",
                &[("url", &yt_url), ("quality", "128")],
                Some(Duration::from_secs(180)),
            )
            .await?;
        let data: serde_json::Value = res.json().await?;
        let Some(dl_url) = data.get("url").and_then(|v| v.as_str()) else {
            bail!("API /yta no devolvió enlace de descarga");
        };
        let audio_bytes = ctx.http.get(dl_url).send().await?.bytes().await?.to_vec();
        m.reply_text(format!(
            "> {} *{}*\n> {yt_url}",
            ctx.personality.emoji("🍙"),
            title
        ))
        .await?;
        m.reply(OutgoingMessage::Audio {
            bytes: audio_bytes,
            mimetype: "audio/mpeg".to_string(),
            ptt: false,
            mentions: Vec::new(),
        })
        .await?;
        let _ = m.react("✅").await;
        Ok(())
    }
}

pub struct Play2Command;
#[async_trait]
impl Command for Play2Command {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "play2",
            &["ytmp4", "video"],
            "Busca y descarga video MP4 de YouTube.",
            "descargas",
        )
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        if ctx.text.trim().is_empty() {
            m.reply_text(format!(
                "> {marker} Uso: *{}play2 <video o URL de YouTube>*",
                ctx.prefix
            ))
            .await?;
            return Ok(());
        }
        let _ = m.react("🕓").await;
        let (yt_url, title) = resolve_youtube_url(&ctx.http, ctx.text.trim()).await?;
        let qualities = ["720", "480", "360"];
        let q = qualities[rand::thread_rng().gen_range(0..qualities.len())];
        let res = ctx
            .config
            .api_get(
                &ctx.http,
                "/ytv",
                &[("url", &yt_url), ("quality", q)],
                Some(Duration::from_secs(180)),
            )
            .await?;
        let data: serde_json::Value = res.json().await?;
        let Some(dl_url) = data.get("url").and_then(|v| v.as_str()) else {
            bail!("API /ytv no devolvió enlace de descarga");
        };
        let video_bytes = ctx.http.get(dl_url).send().await?.bytes().await?.to_vec();
        m.reply(OutgoingMessage::Video {
            bytes: video_bytes,
            caption: Some(format!(
                "> {} *{title}* ({q}p)",
                ctx.personality.emoji("🍙")
            )),
            gif_playback: false,
            mentions: Vec::new(),
        })
        .await?;
        let _ = m.react("✅").await;
        Ok(())
    }
}

pub struct TikTokCommand;
#[async_trait]
impl Command for TikTokCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "tiktok",
            &["tt", "ttdl"],
            "Descarga videos de TikTok sin marca de agua.",
            "descargas",
        )
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let url = ctx.text.trim();
        if !url.contains("tiktok.com") {
            m.reply_text(format!("> {marker} Envía un enlace válido de TikTok."))
                .await?;
            return Ok(());
        }
        let _ = m.react("🕓").await;
        let home = ctx
            .http
            .get("https://ttkdownloader.com/")
            .send()
            .await?
            .text()
            .await?;
        let nonce = TT_NONCE_RE
            .captures(&home)
            .and_then(|c| c.get(1))
            .map(|g| g.as_str())
            .unwrap_or("");
        let page = ctx
            .http
            .post("https://ttkdownloader.com/")
            .form(&[("tiktok_url", url), ("tiktok_downloader_nonce", nonce)])
            .send()
            .await?
            .text()
            .await?;
        let links: Vec<String> = TT_DL_RE
            .captures_iter(&page)
            .filter_map(|c| c.get(1).map(|g| unescape_js_url(g.as_str())))
            .collect();
        let chosen = links
            .iter()
            .find(|u| u.contains("q=hd"))
            .or_else(|| links.first())
            .cloned();
        let Some(dl_url) = chosen else {
            m.reply_text(format!("> {marker} No se pudo extraer el video de TikTok."))
                .await?;
            return Ok(());
        };
        let bytes = ctx.http.get(&dl_url).send().await?.bytes().await?.to_vec();
        m.reply(OutgoingMessage::Video {
            bytes,
            caption: Some(format!(
                "> {} Descargado de TikTok",
                ctx.personality.emoji("✅")
            )),
            gif_playback: false,
            mentions: Vec::new(),
        })
        .await?;
        Ok(())
    }
}

pub struct YtSearchCommand;
#[async_trait]
impl Command for YtSearchCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "ytsearch",
            &["yts", "ytbuscar"],
            "Busca videos en YouTube.",
            "descargas",
        )
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        if ctx.text.trim().is_empty() {
            m.reply_text(format!("> {marker} Uso: *{}yts <búsqueda>*", ctx.prefix))
                .await?;
            return Ok(());
        }
        let _ = m.react("🕓").await;
        let res = ctx
            .config
            .api_get(&ctx.http, "/yt", &[("q", ctx.text.trim())], None)
            .await?;
        let data: serde_json::Value = res.json().await?;
        let videos = data
            .pointer("/results/videos")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        if videos.is_empty() {
            m.reply_text(format!("> {marker} No se encontraron videos."))
                .await?;
            return Ok(());
        }
        let lines: Vec<String> = videos
            .iter()
            .take(10)
            .enumerate()
            .map(|(i, v)| {
                let title = v
                    .get("title")
                    .and_then(|s| s.as_str())
                    .unwrap_or("Sin título");
                let url = v.get("url").and_then(|s| s.as_str()).unwrap_or("");
                let dur = v.get("timestamp").and_then(|s| s.as_str()).unwrap_or("?");
                format!("{}. *{}* (`{}`)\n   {}", i + 1, title, dur, url)
            })
            .collect();
        m.reply_text(format!(
            "> {} *Resultados de YouTube*\n\n{}",
            ctx.personality.emoji("🍙"),
            lines.join("\n\n")
        ))
        .await?;
        Ok(())
    }
}
