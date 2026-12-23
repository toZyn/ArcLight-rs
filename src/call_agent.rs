use anyhow::{Context, Result, bail};
use regex::Regex;
use reqwest::multipart;
use std::env;
use std::sync::LazyLock;
use std::time::Duration;

pub const SAMPLE_RATE: u32 = 16_000;
pub const FRAME_BYTES: usize = 1920; // 60ms @ 16kHz mono s16le
pub const VAD_RMS: f64 = 0.009;
pub const SILENCE_MS: f64 = 950.0;
pub const MIN_SPEECH_MS: f64 = 350.0;
pub const MAX_SPEECH_MS: f64 = 12_000.0;
pub const ECHO_TAIL_MS: u64 = 350;
pub const IDLE_TIMEOUT_MS: u64 = 180_000;

const CODEX_BASE: &str = "https://codex.authapi.dev/v1/audio";
const STT_MODEL: &str = "codex-transcribe";
const TTS_MODEL: &str = "codex-tts";

static HALLUCINATIONS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(gracias por ver.*|subt[íi]tulos.*|suscr[íi]bete.*|m[úu]sica|aplausos|\[.*\]|\(.*\)|\.+|\s*)$")
        .expect("valid hallucinations regex")
});
static CODE_BLOCK_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"```[\s\S]*?```").expect("valid code block regex"));
static URL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"https?://\S+").expect("valid url regex"));
static MD_CHARS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[*_`~#>\[\]]").expect("valid md regex"));
static WS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").expect("valid ws regex"));

#[derive(Debug, Clone)]
pub struct HistoryTurn {
    pub role: String,
    pub text: String,
}

/// Encode raw 16-bit mono PCM into a standard 44-byte RIFF/WAVE buffer.
pub fn pcm_to_wav(pcm: &[u8], sample_rate: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(44 + pcm.len());
    let data_len = pcm.len() as u32;
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36u32.saturating_add(data_len)).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(pcm);
    out
}

/// Normalize 16-bit LE PCM gain and pad 250ms silence at start/end for STT clarity.
pub fn normalize_pcm(pcm: &[u8]) -> Vec<u8> {
    let n = pcm.len() / 2;
    let pad = (SAMPLE_RATE as f64 * 0.25).round() as usize;
    let mut peak: i32 = 0;
    for i in 0..n {
        let s = i16::from_le_bytes([pcm[i * 2], pcm[i * 2 + 1]]) as i32;
        let a = s.abs();
        if a > peak {
            peak = a;
        }
    }
    let gain = if peak > 500 && peak < 23_000 {
        (28_000.0 / peak as f64).min(8.0)
    } else {
        1.0
    };
    let mut out = vec![0u8; (n + pad * 2) * 2];
    for i in 0..n {
        let s = i16::from_le_bytes([pcm[i * 2], pcm[i * 2 + 1]]) as f64;
        let v = (s * gain).round().clamp(-32768.0, 32767.0) as i16;
        let bytes = v.to_le_bytes();
        let dst = (pad + i) * 2;
        out[dst] = bytes[0];
        out[dst + 1] = bytes[1];
    }
    out
}

/// Decode a 16-bit PCM WAV buffer into mono 16kHz s16le PCM with linear resampling.
pub fn wav_to_pcm16k(wav: &[u8]) -> Result<Vec<u8>> {
    if wav.len() < 44 || &wav[0..4] != b"RIFF" {
        bail!("WAV inválido de Piper TTS.");
    }
    let mut channels: u16 = 1;
    let mut src_rate: u32 = SAMPLE_RATE;
    let mut bits: u16 = 16;
    let mut data_offset: usize = 44;
    let mut data_size: usize = wav.len().saturating_sub(44);

    let mut off = 12usize;
    while off + 8 <= wav.len() {
        let id = &wav[off..off + 4];
        let size =
            u32::from_le_bytes([wav[off + 4], wav[off + 5], wav[off + 6], wav[off + 7]]) as usize;
        if id == b"fmt " && off + 24 <= wav.len() {
            channels = u16::from_le_bytes([wav[off + 10], wav[off + 11]]);
            src_rate =
                u32::from_le_bytes([wav[off + 12], wav[off + 13], wav[off + 14], wav[off + 15]]);
            bits = u16::from_le_bytes([wav[off + 22], wav[off + 23]]);
        } else if id == b"data" {
            data_offset = off + 8;
            data_size = size.min(wav.len().saturating_sub(data_offset));
            break;
        }
        off = off
            .saturating_add(8)
            .saturating_add(size)
            .saturating_add(size & 1);
    }

    if bits != 16 {
        bail!("WAV no soportado ({bits}-bit).");
    }
    if channels == 0 || src_rate == 0 {
        bail!("WAV con parámetros inválidos.");
    }

    let ch = channels as usize;
    let src_frames = data_size / (2 * ch);
    let mut mono = Vec::with_capacity(src_frames);
    for i in 0..src_frames {
        let mut sum: i32 = 0;
        for c in 0..ch {
            let idx = data_offset + (i * ch + c) * 2;
            sum += i16::from_le_bytes([wav[idx], wav[idx + 1]]) as i32;
        }
        mono.push((sum as f64 / ch as f64).round() as i16);
    }

    if src_rate == SAMPLE_RATE {
        let mut out = Vec::with_capacity(mono.len() * 2);
        for s in mono {
            out.extend_from_slice(&s.to_le_bytes());
        }
        return Ok(out);
    }

    let dst_frames =
        ((src_frames as f64 * SAMPLE_RATE as f64 / src_rate as f64).round() as usize).max(1);
    let mut out = Vec::with_capacity(dst_frames * 2);
    let ratio = src_rate as f64 / SAMPLE_RATE as f64;
    for i in 0..dst_frames {
        let pos = i as f64 * ratio;
        let idx = (pos.floor() as usize).min(src_frames.saturating_sub(1));
        let next = (idx + 1).min(src_frames.saturating_sub(1));
        let frac = pos - idx as f64;
        let val = (mono[idx] as f64 + (mono[next] as f64 - mono[idx] as f64) * frac)
            .round()
            .clamp(-32768.0, 32767.0) as i16;
        out.extend_from_slice(&val.to_le_bytes());
    }
    Ok(out)
}

pub fn clean_speech_text(text: &str) -> String {
    let s = CODE_BLOCK_RE.replace_all(text, " ");
    let s = URL_RE.replace_all(&s, "");
    let s = MD_CHARS_RE.replace_all(&s, "");
    let s = WS_RE.replace_all(&s, " ");
    s.trim().chars().take(500).collect()
}

pub fn is_hallucination(text: &str) -> bool {
    HALLUCINATIONS_RE.is_match(text)
}

pub fn pcm_rms(buf: &[u8]) -> f64 {
    let samples = buf.len() / 2;
    if samples == 0 {
        return 0.0;
    }
    let mut sum = 0.0f64;
    for &[lo, hi] in buf.as_chunks::<2>().0 {
        let s = i16::from_le_bytes([lo, hi]) as f64 / 32768.0;
        sum += s * s;
    }
    (sum / samples as f64).sqrt()
}

pub async fn transcribe_audio(
    client: &reqwest::Client,
    pcm_or_wav: &[u8],
    language: &str,
    api_key: Option<&str>,
) -> Result<String> {
    let key = api_key
        .map(str::to_string)
        .or_else(|| env::var("CODEX_STT_KEY").ok())
        .filter(|s| !s.trim().is_empty())
        .context("CODEX_STT_KEY no configurado en el entorno.")?;

    let wav = if pcm_or_wav.len() >= 4 && &pcm_or_wav[0..4] == b"RIFF" {
        pcm_or_wav.to_vec()
    } else {
        pcm_to_wav(&normalize_pcm(pcm_or_wav), SAMPLE_RATE)
    };

    let form = multipart::Form::new()
        .part(
            "file",
            multipart::Part::bytes(wav)
                .file_name("recording.wav")
                .mime_str("audio/wav")?,
        )
        .text("model", STT_MODEL.to_string())
        .text("language", language.to_string());

    let res = client
        .post(format!("{CODEX_BASE}/transcriptions"))
        .bearer_auth(key)
        .multipart(form)
        .timeout(Duration::from_secs(20))
        .send()
        .await?;

    if !res.status().is_success() {
        bail!("STT respondió {}", res.status());
    }
    let data: serde_json::Value = res.json().await?;
    let text = data
        .get("text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if is_hallucination(&text) {
        Ok(String::new())
    } else {
        Ok(text)
    }
}

pub async fn ask_chatgpt(
    client: &reqwest::Client,
    api_base: &str,
    history: &[HistoryTurn],
    user_text: &str,
    system_prompt: Option<&str>,
) -> Result<String> {
    let recent: Vec<String> = history
        .iter()
        .rev()
        .take(6)
        .rev()
        .map(|h| format!("{}: {}", h.role, h.text))
        .collect();

    let mut parts = vec![
        "Eres un asistente de voz en una llamada grupal de WhatsApp. Responde en español, natural y breve (máximo 2 oraciones cortas), sin markdown ni emojis.".to_string(),
    ];
    if let Some(sp) = system_prompt
        && !sp.trim().is_empty()
    {
        parts.push(sp.trim().to_string());
    }
    if !recent.is_empty() {
        parts.push(format!("Conversación reciente:\n{}", recent.join("\n")));
    }
    parts.push(format!("Usuario: {user_text}"));
    parts.push("Asistente:".to_string());
    let prompt = parts.join("\n");

    let base = api_base.trim_end_matches('/').to_string();
    let q = urlencoding::encode(&prompt).into_owned();

    let c1 = client.clone();
    let u1 = format!("{base}/duckai?q={q}");
    let f1 = async move {
        let res = c1.get(&u1).timeout(Duration::from_secs(30)).send().await?;
        if !res.status().is_success() {
            bail!("/duckai respondió {}", res.status());
        }
        let data: serde_json::Value = res.json().await?;
        let out = clean_speech_text(data.get("text").and_then(|v| v.as_str()).unwrap_or(""));
        if out.is_empty() {
            bail!("/duckai devolvió texto vacío");
        }
        Ok::<String, anyhow::Error>(out)
    };

    let c2 = client.clone();
    let u2 = format!("{base}/chatgpt?q={q}");
    let f2 = async move {
        let res = c2.get(&u2).timeout(Duration::from_secs(30)).send().await?;
        if !res.status().is_success() {
            bail!("/chatgpt respondió {}", res.status());
        }
        let data: serde_json::Value = res.json().await?;
        let out = clean_speech_text(data.get("text").and_then(|v| v.as_str()).unwrap_or(""));
        if out.is_empty() {
            bail!("/chatgpt devolvió texto vacío");
        }
        Ok::<String, anyhow::Error>(out)
    };

    tokio::pin!(f1);
    tokio::pin!(f2);
    tokio::select! {
        r1 = &mut f1 => match r1 {
            Ok(v) => Ok(v),
            Err(_) => f2.await,
        },
        r2 = &mut f2 => match r2 {
            Ok(v) => Ok(v),
            Err(_) => f1.await,
        }
    }
}

pub async fn synthesize_tts(
    client: &reqwest::Client,
    api_base: &str,
    text: &str,
    voice: Option<&str>,
    api_key: Option<&str>,
) -> Result<Vec<u8>> {
    let clean = clean_speech_text(text);
    if clean.is_empty() {
        bail!("Texto vacío para TTS.");
    }
    let is_piper_voice = voice.is_some_and(|v| v.contains('_') || v.contains('-'));
    let codex_voice = if !is_piper_voice {
        voice.map(str::to_string)
    } else {
        None
    }
    .or_else(|| env::var("CODEX_TTS_VOICE").ok())
    .unwrap_or_else(|| "cedar".to_string());

    let piper_voice = if is_piper_voice {
        voice.map(str::to_string)
    } else {
        None
    }
    .or_else(|| env::var("PIPER_VOICE").ok())
    .unwrap_or_else(|| "es_MX-ald-medium".to_string());

    let key = api_key
        .map(str::to_string)
        .or_else(|| env::var("CODEX_STT_KEY").ok())
        .filter(|s| !s.trim().is_empty());

    let piper_url = format!("{}/api/piper/tts", api_base.trim_end_matches('/'));
    let c_piper = client.clone();
    let clean_p = clean.clone();
    let f_piper = async move {
        let res = c_piper
            .post(&piper_url)
            .json(&serde_json::json!({
                "text": clean_p,
                "voice": piper_voice,
                "speed": 1.0
            }))
            .timeout(Duration::from_secs(30))
            .send()
            .await?;
        if !res.status().is_success() {
            bail!("piper-tts respondió {}", res.status());
        }
        let bytes = res.bytes().await?.to_vec();
        if bytes.len() <= 44 || &bytes[0..4] != b"RIFF" {
            bail!("piper-tts devolvió WAV inválido");
        }
        Ok::<Vec<u8>, anyhow::Error>(bytes)
    };

    if let Some(k) = key {
        let c_codex = client.clone();
        let f_codex = async move {
            let res = c_codex
                .post(format!("{CODEX_BASE}/speech"))
                .bearer_auth(k)
                .json(&serde_json::json!({
                    "model": TTS_MODEL,
                    "input": clean,
                    "voice": codex_voice,
                    "response_format": "wav"
                }))
                .timeout(Duration::from_secs(30))
                .send()
                .await?;
            if !res.status().is_success() {
                bail!("codex-tts respondió {}", res.status());
            }
            let bytes = res.bytes().await?.to_vec();
            if bytes.len() <= 44 || &bytes[0..4] != b"RIFF" {
                bail!("codex-tts devolvió WAV inválido");
            }
            Ok::<Vec<u8>, anyhow::Error>(bytes)
        };

        tokio::pin!(f_codex);
        tokio::pin!(f_piper);
        tokio::select! {
            r1 = &mut f_codex => match r1 {
                Ok(v) => Ok(v),
                Err(_) => f_piper.await,
            },
            r2 = &mut f_piper => match r2 {
                Ok(v) => Ok(v),
                Err(_) => f_codex.await,
            }
        }
    } else {
        f_piper.await
    }
}
