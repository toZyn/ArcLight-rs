use rand::RngCore;
use regex::Regex;
use std::sync::LazyLock;
use std::time::Duration;

pub const BOT_ID_PREFIX: &str = "ARCLIGHT";

static URL_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)https?://[^\s/$.?#].[^\s]*").expect("valid URL regex"));

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParticipantInfo {
    pub id: String,
    pub jid: Option<String>,
    pub phone_number: Option<String>,
    pub pn: Option<String>,
    pub lid: Option<String>,
    pub admin: Option<String>,
}

impl ParticipantInfo {
    pub fn is_admin(&self) -> bool {
        matches!(
            self.admin.as_deref(),
            Some("admin") | Some("superadmin") | Some("true")
        )
    }

    pub fn is_superadmin(&self) -> bool {
        matches!(self.admin.as_deref(), Some("superadmin"))
    }

    pub fn raw_ids(&self) -> Vec<&str> {
        [
            Some(self.id.as_str()),
            self.jid.as_deref(),
            self.phone_number.as_deref(),
            self.pn.as_deref(),
            self.lid.as_deref(),
        ]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MentionResult {
    pub jid: String,
    pub tag: String,
    pub participant: Option<ParticipantInfo>,
}

pub fn only_digits(value: &str) -> String {
    value.chars().filter(|c| c.is_ascii_digit()).collect()
}

pub fn is_lid(jid: &str) -> bool {
    jid.ends_with("@lid")
}

pub fn is_pn(jid: &str) -> bool {
    jid.ends_with("@s.whatsapp.net")
}

pub fn normalize_jid(jid: &str) -> String {
    if jid.is_empty() {
        return String::new();
    }
    if jid.ends_with("@lid") {
        let prefix = jid.split(':').next().unwrap_or(jid);
        let clean = only_digits(prefix);
        return if clean.is_empty() {
            jid.to_string()
        } else {
            format!("{clean}@lid")
        };
    }
    if jid.ends_with("@g.us") || jid.ends_with("@broadcast") {
        return jid.to_string();
    }
    let prefix = jid.split(':').next().unwrap_or(jid);
    let clean = only_digits(prefix);
    if clean.is_empty() {
        jid.to_string()
    } else {
        format!("{clean}@s.whatsapp.net")
    }
}

pub fn extract_number(jid: &str) -> String {
    normalize_jid(jid)
        .split('@')
        .next()
        .unwrap_or("")
        .to_string()
}

pub fn mention_of(target: &str, participants: &[ParticipantInfo]) -> MentionResult {
    let clean = normalize_jid(target);
    let mut matched: Option<ParticipantInfo> = None;
    if !clean.is_empty() && !participants.is_empty() {
        let num = clean.split('@').next().unwrap_or("");
        matched = participants
            .iter()
            .find(|p| {
                p.raw_ids()
                    .into_iter()
                    .any(|v| normalize_jid(v).split('@').next().unwrap_or("") == num)
            })
            .cloned();
    }
    let jid = matched
        .as_ref()
        .map(|p| normalize_jid(&p.id))
        .filter(|s| !s.is_empty())
        .unwrap_or(clean);
    let tag = if jid.is_empty() {
        String::new()
    } else {
        format!("@{}", jid.split('@').next().unwrap_or(""))
    };
    MentionResult {
        jid,
        tag,
        participant: matched,
    }
}

pub fn is_url(text: &str) -> bool {
    URL_PATTERN.is_match(text)
}

pub fn format_uptime(ms: u64) -> String {
    let sec = (ms / 1000) % 60;
    let min = (ms / (1000 * 60)) % 60;
    let hrs = (ms / (1000 * 60 * 60)) % 24;
    let days = ms / (1000 * 60 * 60 * 24);

    let mut parts = Vec::with_capacity(4);
    if days > 0 {
        parts.push(format!("{days}d"));
    }
    if hrs > 0 {
        parts.push(format!("{hrs}h"));
    }
    if min > 0 {
        parts.push(format!("{min}m"));
    }
    parts.push(format!("{sec}s"));
    parts.join(" ")
}

pub fn generate_bot_id() -> String {
    let mut bytes = [0u8; 7];
    rand::thread_rng().fill_bytes(&mut bytes);
    format!("{BOT_ID_PREFIX}{}", hex::encode_upper(bytes))
}

pub fn is_own_bot_id(id: &str) -> bool {
    id.starts_with(BOT_ID_PREFIX)
}

pub async fn delay(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}
