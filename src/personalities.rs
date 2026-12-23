use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::config::Config;

#[derive(Debug, Clone)]
pub enum PersonalityImageSource {
    LocalFile(PathBuf),
    Url(String),
    Bytes(Vec<u8>),
}

#[derive(Debug, Clone, Default)]
pub struct PersonalityMenu {
    pub title: Option<String>,
    pub divider: Option<String>,
    pub quote: Option<String>,
    pub image: Option<PersonalityImageSource>,
    pub report: Option<String>,
    pub greetings: HashMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct ResolvedPersonality {
    pub id: String,
    pub name: String,
    pub menu: PersonalityMenu,
    pub command_greetings: HashMap<String, String>,
    emojis: HashMap<String, String>,
}

impl ResolvedPersonality {
    pub fn emoji(&self, original: &str) -> String {
        self.emojis
            .get(original)
            .cloned()
            .unwrap_or_else(|| original.to_string())
    }
}

pub const PERSONALITY_IDS: &[&str] = &["default", "marin"];

pub fn resolve_personality(
    id: Option<&str>,
    command: &str,
    config: &Config,
) -> ResolvedPersonality {
    let key = match id {
        Some("marin") => "marin",
        _ => "default",
    };

    if key == "default" {
        return ResolvedPersonality {
            id: "default".to_string(),
            name: config.bot_name.clone(),
            menu: PersonalityMenu {
                image: Some(PersonalityImageSource::Url(config.img.clone())),
                ..Default::default()
            },
            command_greetings: HashMap::new(),
            emojis: HashMap::new(),
        };
    }

    // Marin Kitagawa personality (exact match to libreria/personalidades.js)
    let mut emojis: HashMap<String, String> = [
        ("🕓", "🌸"),
        ("✅", "💖"),
        ("❌", "💔"),
        ("🌳", "✿"),
        ("🍙", "🎀"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();

    let cmd_overrides: &[(&str, &str)] = match command {
        "adapter" => &[("✅", "🌸")],
        "menu" => &[("🕓", "📖")],
        "ping" => &[("🕓", "⚡")],
        "play" => &[("🕓", "🎧"), ("🍙", "🎵")],
        "play2" => &[("🕓", "🎬"), ("🍙", "🎞️")],
        "ppt" => &[("🍙", "✂️"), ("✅", "🌸")],
        "tresenraya" => &[("🍙", "❌"), ("✅", "🌸")],
        "work" => &[("🍙", "🧰")],
        "crime" => &[("🍙", "💸")],
        "balance" => &[("🍙", "💳")],
        "daily" => &[("🍙", "📅")],
        "tema" => &[("🕓", "🎨")],
        "s" => &[("🕓", "🎀")],
        "canvas" => &[("🕓", "🖌️")],
        "pull" => &[("🕓", "📦")],
        _ => &[],
    };
    for &(k, v) in cmd_overrides {
        emojis.insert(k.to_string(), v.to_string());
    }

    let marin_path = config.assets_dir.join("marin.jpg");

    ResolvedPersonality {
        id: "marin".to_string(),
        name: "Marin Kitagawa".to_string(),
        menu: PersonalityMenu {
            title: Some("ᎷᏗᏒᎥᏁ ᏦᎥᏖᏗᎶᏗᏇᏗ".to_string()),
            divider: Some("•——————•°•✿•°•——————•".to_string()),
            quote: Some(
                "Tienes que decir lo que sientes de verdad por tu propio bien.".to_string(),
            ),
            image: Some(PersonalityImageSource::LocalFile(marin_path)),
            report: Some(
                "> ✎ Si deseas crear un reporte, ejecute el comando \"report\" o \"reporte\" y la organización le atenderá.".to_string(),
            ),
            greetings: HashMap::new(),
        },
        command_greetings: HashMap::new(),
        emojis,
    }
}

pub async fn load_personality_image_bytes(
    source: &PersonalityImageSource,
    client: &reqwest::Client,
) -> Option<Vec<u8>> {
    match source {
        PersonalityImageSource::Bytes(b) => Some(b.clone()),
        PersonalityImageSource::LocalFile(p) => read_local_image(p).await,
        PersonalityImageSource::Url(u) => client
            .get(u)
            .send()
            .await
            .ok()?
            .bytes()
            .await
            .ok()
            .map(|b| b.to_vec()),
    }
}

async fn read_local_image(path: &Path) -> Option<Vec<u8>> {
    tokio::fs::read(path).await.ok()
}
