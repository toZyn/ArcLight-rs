use anyhow::{Context, Result, bail};
use crc32fast::Hasher as Crc32;
use image::{DynamicImage, GenericImageView, ImageFormat, imageops::FilterType};
use std::io::Cursor;
use std::net::{IpAddr, Ipv4Addr};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use url::Url;

/// Check whether an IP address is strictly global/public (blocks SSRF to loopback, RFC1918, link-local, ULA, multicast).
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public_v4(v4);
            }
            let seg0 = v6.segments()[0];
            !v6.is_loopback()
                && !v6.is_unspecified()
                && !v6.is_multicast()
                && (seg0 & 0xfe00) != 0xfc00 // fc00::/7 ULA
                && (seg0 & 0xffc0) != 0xfe80 // fe80::/10 link-local
                && (seg0 & 0xffc0) != 0xfec0 // site-local
        }
    }
}

fn is_public_v4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    !v4.is_private()
        && !v4.is_loopback()
        && !v4.is_link_local()
        && !v4.is_broadcast()
        && !v4.is_documentation()
        && !v4.is_unspecified()
        && !v4.is_multicast()
        && !(o[0] == 100 && (o[1] & 0xc0) == 64) // 100.64.0.0/10 CGNAT
        && !(o[0] == 192 && o[1] == 0 && o[2] == 0)
        && !(o[0] == 198 && (o[1] == 18 || o[1] == 19)) // benchmarking
        && o[0] < 224
}

/// Validate a URL for SSRF safety (scheme http/https, DNS resolves exclusively to public IPs).
pub async fn validate_public_url(raw: &str) -> Result<Url> {
    let url = Url::parse(raw).context("URL inválida")?;
    match url.scheme() {
        "http" | "https" => {}
        s => bail!("Esquema no permitido: {s}"),
    }
    let host = url.host_str().context("URL sin host")?;
    let host_lower = host.to_ascii_lowercase();
    if host_lower == "localhost"
        || host_lower.ends_with(".local")
        || host_lower.ends_with(".internal")
    {
        bail!("Host privado no permitido: {host}");
    }
    let port = url.port_or_known_default().unwrap_or(80);
    let addrs = tokio::net::lookup_host((host, port))
        .await
        .with_context(|| format!("No se pudo resolver el host {host}"))?;
    let mut found = false;
    for addr in addrs {
        found = true;
        if !is_public_ip(addr.ip()) {
            bail!("Dirección IP privada bloqueada: {}", addr.ip());
        }
    }
    if !found {
        bail!("Sin registros DNS para {host}");
    }
    Ok(url)
}

/// Download a URL safely with SSRF checks, redirect limits, and a byte cap.
pub async fn safe_fetch_bytes(
    client: &reqwest::Client,
    raw_url: &str,
    max_bytes: usize,
    timeout: Duration,
) -> Result<(Vec<u8>, String, String)> {
    let mut current = validate_public_url(raw_url).await?;
    let no_redirect = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(timeout)
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36")
        .build()?;
    let _ = client;

    for _ in 0..=5 {
        let res = no_redirect.get(current.clone()).send().await?;
        let status = res.status();
        if status.is_redirection() {
            let loc = res
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .context("Redirección sin cabecera Location")?;
            let next = current.join(loc)?;
            current = validate_public_url(next.as_str()).await?;
            continue;
        }
        if !status.is_success() {
            bail!("HTTP {status}");
        }
        let ct = res
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("application/octet-stream")
            .split(';')
            .next()
            .unwrap_or("application/octet-stream")
            .trim()
            .to_string();

        if let Some(cl) = res.content_length()
            && cl as usize > max_bytes
        {
            bail!("Archivo excede el límite permitido ({cl} bytes > {max_bytes})");
        }

        let mut buf = Vec::new();
        let mut resp = res;
        while let Some(chunk) = resp.chunk().await? {
            if buf.len() + chunk.len() > max_bytes {
                bail!("Archivo excede el límite permitido ({max_bytes} bytes)");
            }
            buf.extend_from_slice(&chunk);
        }
        return Ok((buf, ct, current.to_string()));
    }
    bail!("Demasiadas redirecciones")
}

/// Detect MIME type from magic bytes with fallback.
pub fn sniff_mime(data: &[u8], fallback: &str) -> &'static str {
    if data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        return "image/webp";
    }
    if data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WAVE" {
        return "audio/wav";
    }
    if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return "image/jpeg";
    }
    if data.starts_with(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) {
        return "image/png";
    }
    if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        return "image/gif";
    }
    if data.starts_with(b"OggS") {
        return "audio/ogg";
    }
    if data.starts_with(b"ID3") || (data.len() >= 2 && data[0] == 0xFF && (data[1] & 0xE0) == 0xE0)
    {
        return "audio/mpeg";
    }
    if data.len() >= 8 && &data[4..8] == b"ftyp" {
        return "video/mp4";
    }
    if data.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return "video/webm";
    }
    if data.starts_with(b"%PDF-") {
        return "application/pdf";
    }
    if data.starts_with(&[0x50, 0x4B, 0x03, 0x04]) {
        return "application/zip";
    }
    match fallback {
        "image/jpeg" => "image/jpeg",
        "image/png" => "image/png",
        "image/webp" => "image/webp",
        "image/gif" => "image/gif",
        "video/mp4" => "video/mp4",
        "audio/mpeg" => "audio/mpeg",
        "audio/ogg" => "audio/ogg",
        "text/html" => "text/html",
        "text/plain" => "text/plain",
        "application/json" => "application/json",
        _ => "application/octet-stream",
    }
}

/// Build WhatsApp sticker EXIF payload (TIFF little-endian header + UTF-8 JSON metadata).
pub fn build_sticker_exif(pack_name: &str, publisher: &str, emojis: &[&str]) -> Vec<u8> {
    let json = serde_json::json!({
        "sticker-pack-id": "com.arclight.stickerpack",
        "sticker-pack-name": pack_name,
        "sticker-pack-publisher": publisher,
        "emojis": emojis,
    })
    .to_string();
    let json_bytes = json.as_bytes();
    let mut exif = vec![
        0x49, 0x49, 0x2A, 0x00, 0x08, 0x00, 0x00, 0x00, 0x01, 0x00, 0x41, 0x57, 0x07, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x16, 0x00, 0x00, 0x00,
    ];
    let len = (json_bytes.len() as u32).to_le_bytes();
    exif[14..18].copy_from_slice(&len);
    exif.extend_from_slice(json_bytes);
    exif
}

/// Inject an EXIF chunk into a RIFF WEBP container natively in Rust (replacing `node-webpmux`).
pub fn inject_webp_exif(webp: &[u8], pack_name: &str, publisher: &str) -> Result<Vec<u8>> {
    if webp.len() < 12 || &webp[0..4] != b"RIFF" || &webp[8..12] != b"WEBP" {
        bail!("Buffer no es un archivo WebP válido");
    }
    let exif_payload = build_sticker_exif(pack_name, publisher, &["✨"]);

    let mut chunks: Vec<([u8; 4], Vec<u8>)> = Vec::new();
    let mut has_vp8x = false;
    let mut is_animated = false;
    let mut has_alpha = false;
    let mut width: u32 = 512;
    let mut height: u32 = 512;

    let mut off = 12usize;
    while off + 8 <= webp.len() {
        let mut tag = [0u8; 4];
        tag.copy_from_slice(&webp[off..off + 4]);
        let size = u32::from_le_bytes([webp[off + 4], webp[off + 5], webp[off + 6], webp[off + 7]])
            as usize;
        let data_end = (off + 8 + size).min(webp.len());
        let data = webp[off + 8..data_end].to_vec();

        if &tag == b"VP8X" && data.len() >= 10 {
            has_vp8x = true;
            width = (data[4] as u32 | ((data[5] as u32) << 8) | ((data[6] as u32) << 16)) + 1;
            height = (data[7] as u32 | ((data[8] as u32) << 8) | ((data[9] as u32) << 16)) + 1;
            is_animated = (data[0] & 0x02) != 0;
            has_alpha = (data[0] & 0x10) != 0;
        } else if &tag == b"ANIM" || &tag == b"ANMF" {
            is_animated = true;
        } else if &tag == b"ALPH" {
            has_alpha = true;
        } else if &tag == b"VP8L" && data.len() >= 5 && data[0] == 0x2F {
            let bits = u32::from_le_bytes([data[1], data[2], data[3], data[4]]);
            width = (bits & 0x3FFF) + 1;
            height = ((bits >> 14) & 0x3FFF) + 1;
            has_alpha = true;
        } else if &tag == b"VP8 " && data.len() >= 10 {
            let w = u16::from_le_bytes([data[6], data[7]]) & 0x3FFF;
            let h = u16::from_le_bytes([data[8], data[9]]) & 0x3FFF;
            if w > 0 && h > 0 {
                width = w as u32;
                height = h as u32;
            }
        }

        if &tag != b"EXIF" && &tag != b"VP8X" {
            chunks.push((tag, data));
        }

        off = off + 8 + size + (size & 1);
    }

    let mut vp8x = [0u8; 10];
    let mut flags: u8 = 0x08; // EXIF bit
    if has_alpha || !has_vp8x {
        flags |= 0x10;
    }
    if is_animated {
        flags |= 0x02;
    }
    vp8x[0] = flags;
    let w1 = width.saturating_sub(1);
    let h1 = height.saturating_sub(1);
    vp8x[4] = (w1 & 0xFF) as u8;
    vp8x[5] = ((w1 >> 8) & 0xFF) as u8;
    vp8x[6] = ((w1 >> 16) & 0xFF) as u8;
    vp8x[7] = (h1 & 0xFF) as u8;
    vp8x[8] = ((h1 >> 8) & 0xFF) as u8;
    vp8x[9] = ((h1 >> 16) & 0xFF) as u8;

    let mut body = Vec::with_capacity(webp.len() + exif_payload.len() + 32);
    body.extend_from_slice(b"WEBP");
    write_riff_chunk(&mut body, *b"VP8X", &vp8x);
    for (tag, data) in chunks {
        write_riff_chunk(&mut body, tag, &data);
    }
    write_riff_chunk(&mut body, *b"EXIF", &exif_payload);

    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

fn write_riff_chunk(buf: &mut Vec<u8>, tag: [u8; 4], data: &[u8]) {
    buf.extend_from_slice(&tag);
    buf.extend_from_slice(&(data.len() as u32).to_le_bytes());
    buf.extend_from_slice(data);
    if data.len() % 2 == 1 {
        buf.push(0);
    }
}

/// Convert any image buffer to a 512x512 transparent-padded WebP sticker with EXIF metadata.
pub fn image_to_sticker_webp(input: &[u8], pack_name: &str, publisher: &str) -> Result<Vec<u8>> {
    let img = image::load_from_memory(input).context("No se pudo decodificar la imagen")?;
    let (w, h) = img.dimensions();
    let scale = (512.0 / w as f32).min(512.0 / h as f32);
    let nw = ((w as f32 * scale).round() as u32).clamp(1, 512);
    let nh = ((h as f32 * scale).round() as u32).clamp(1, 512);
    let resized = img.resize_exact(nw, nh, FilterType::Lanczos3).to_rgba8();

    let mut canvas = image::RgbaImage::new(512, 512);
    let ox = (512 - nw) / 2;
    let oy = (512 - nh) / 2;
    image::imageops::overlay(&mut canvas, &resized, ox as i64, oy as i64);

    let mut webp_buf = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(canvas).write_to(&mut webp_buf, ImageFormat::WebP)?;
    inject_webp_exif(&webp_buf.into_inner(), pack_name, publisher)
}

/// Run ffmpeg with piped stdin and stdout.
pub async fn run_ffmpeg_pipe(input: &[u8], args: &[&str]) -> Result<Vec<u8>> {
    let mut child = Command::new("ffmpeg")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("No se pudo ejecutar ffmpeg")?;

    if let Some(mut stdin) = child.stdin.take() {
        let data = input.to_vec();
        tokio::spawn(async move {
            let _ = stdin.write_all(&data).await;
            let _ = stdin.shutdown().await;
        });
    }

    let output = child.wait_with_output().await?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        bail!(
            "ffmpeg falló: {}",
            err.chars().take(300).collect::<String>()
        );
    }
    Ok(output.stdout)
}

/// Transcode audio buffer to WhatsApp PTT Opus OGG (48kHz mono).
pub async fn transcode_to_opus_ptt(input: &[u8]) -> Result<Vec<u8>> {
    run_ffmpeg_pipe(
        input,
        &[
            "-hide_banner",
            "-loglevel",
            "error",
            "-i",
            "pipe:0",
            "-vn",
            "-c:a",
            "libopus",
            "-b:a",
            "64k",
            "-ac",
            "1",
            "-ar",
            "48000",
            "-f",
            "ogg",
            "pipe:1",
        ],
    )
    .await
}

/// Convert video buffer into an animated 512x512 WebP sticker (<=15s) with EXIF metadata.
pub async fn video_to_sticker_webp(
    input: &[u8],
    pack_name: &str,
    publisher: &str,
) -> Result<Vec<u8>> {
    let tmp_dir = std::env::temp_dir();
    let id = crate::utils::generate_bot_id();
    let in_path = tmp_dir.join(format!("{id}_in.mp4"));
    let out_path = tmp_dir.join(format!("{id}_out.webp"));
    tokio::fs::write(&in_path, input).await?;

    let stages: &[(u32, u32, u32)] = &[(15, 512, 65), (12, 384, 55), (10, 256, 45), (8, 192, 35)];

    let mut result_bytes: Option<Vec<u8>> = None;
    for &(fps, size, quality) in stages {
        let vf = format!(
            "fps={fps},scale={size}:{size}:force_original_aspect_ratio=decrease,pad={size}:{size}:(ow-iw)/2:(oh-ih)/2:color=0x00000000"
        );
        let status = Command::new("ffmpeg")
            .args([
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-t",
                "15",
                "-i",
                in_path.to_str().unwrap_or(""),
                "-vf",
                &vf,
                "-vcodec",
                "libwebp",
                "-lossless",
                "0",
                "-compression_level",
                "6",
                "-q:v",
                &quality.to_string(),
                "-loop",
                "0",
                "-preset",
                "default",
                "-an",
                out_path.to_str().unwrap_or(""),
            ])
            .status()
            .await;

        if let Ok(st) = status
            && st.success()
            && let Ok(bytes) = tokio::fs::read(&out_path).await
        {
            if bytes.len() <= 850_000 {
                result_bytes = Some(bytes);
                break;
            }
            result_bytes = Some(bytes);
        }
    }

    let _ = tokio::fs::remove_file(&in_path).await;
    let _ = tokio::fs::remove_file(&out_path).await;

    let raw = result_bytes.context("No se pudo convertir el video a sticker WebP")?;
    inject_webp_exif(&raw, pack_name, publisher)
}

/// Build an uncompressed (STORE) ZIP archive in pure Rust for WhatsApp `stickerPackMessage`.
pub fn build_zip_store(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();

    for &(name, data) in entries {
        let name_bytes = name.as_bytes();
        let offset = out.len() as u32;
        let mut hasher = Crc32::new();
        hasher.update(data);
        let crc = hasher.finalize();
        let size = data.len() as u32;

        // Local file header
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // STORE
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        // Central directory header
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }

    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);

    // End of central directory
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}
