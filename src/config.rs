use std::env;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct ConnectionConfig {
    pub max_retries: u32,
    pub mark_online_on_connect: bool,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub bot_name: String,
    pub img: String,
    pub api_url: String,
    pub db_path: PathBuf,
    pub session_dir: PathBuf,
    pub subs_dir: PathBuf,
    pub assets_dir: PathBuf,
    pub prefixes: Vec<String>,
    pub owners: Vec<String>,
    pub phone_number: Option<String>,
    pub connection: ConnectionConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bot_name: "ArcLight".to_string(),
            img: "https://i.ibb.co/Xrk0HwJN/IMG-20261129-WA0010.jpg".to_string(),
            api_url: "https://intapi.duckdns.org".to_string(),
            db_path: PathBuf::from("./patiu.db"),
            session_dir: PathBuf::from("./Sessions/Owner"),
            subs_dir: PathBuf::from("./Sessions/Subs"),
            assets_dir: PathBuf::from("./assets"),
            prefixes: vec!["!".to_string(), ".".to_string(), "/".to_string()],
            owners: vec!["50498273976".to_string(), "51921826291".to_string()],
            phone_number: None,
            connection: ConnectionConfig {
                max_retries: 10,
                mark_online_on_connect: true,
            },
        }
    }
}

impl Config {
    /// Load configuration with optional environment variable overrides.
    pub fn from_env() -> Self {
        let mut cfg = Self::default();
        if let Ok(v) = env::var("ARCLIGHT_BOT_NAME")
            && !v.trim().is_empty()
        {
            cfg.bot_name = v.trim().to_string();
        }
        if let Ok(v) = env::var("ARCLIGHT_IMG")
            && !v.trim().is_empty()
        {
            cfg.img = v.trim().to_string();
        }
        if let Ok(v) = env::var("ARCLIGHT_API_URL")
            && !v.trim().is_empty()
        {
            cfg.api_url = v.trim().trim_end_matches('/').to_string();
        }
        if let Ok(v) = env::var("ARCLIGHT_DB_PATH")
            && !v.trim().is_empty()
        {
            cfg.db_path = PathBuf::from(v.trim());
        }
        if let Ok(v) = env::var("ARCLIGHT_SESSION_DIR")
            && !v.trim().is_empty()
        {
            cfg.session_dir = PathBuf::from(v.trim());
        }
        if let Ok(v) = env::var("ARCLIGHT_SUBS_DIR")
            && !v.trim().is_empty()
        {
            cfg.subs_dir = PathBuf::from(v.trim());
        }
        if let Ok(v) = env::var("ARCLIGHT_ASSETS_DIR")
            && !v.trim().is_empty()
        {
            cfg.assets_dir = PathBuf::from(v.trim());
        }
        if let Ok(v) = env::var("ARCLIGHT_PREFIXES") {
            let list: Vec<String> = v
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if !list.is_empty() {
                cfg.prefixes = list;
            }
        }
        if let Ok(v) = env::var("ARCLIGHT_OWNERS") {
            let list: Vec<String> = v
                .split(',')
                .map(|s| s.chars().filter(|c| c.is_ascii_digit()).collect::<String>())
                .filter(|s| !s.is_empty())
                .collect();
            if !list.is_empty() {
                cfg.owners = list;
            }
        }
        if let Ok(v) = env::var("ARCLIGHT_PHONE") {
            let digits: String = v.chars().filter(|c| c.is_ascii_digit()).collect();
            if digits.len() >= 8 {
                cfg.phone_number = Some(digits);
            }
        }
        cfg
    }

    /// Build a full API URL equivalent to JS `globalThis.api(path, params)`.
    pub fn api_url_for(&self, path: &str, params: &[(&str, &str)]) -> String {
        let base = self.api_url.trim_end_matches('/');
        let path = if path.starts_with('/') {
            path.to_string()
        } else {
            format!("/{path}")
        };
        if params.is_empty() {
            format!("{base}{path}")
        } else {
            let query: String = params
                .iter()
                .map(|(k, v)| format!("{}={}", urlencoding::encode(k), urlencoding::encode(v)))
                .collect::<Vec<_>>()
                .join("&");
            format!("{base}{path}?{query}")
        }
    }

    pub async fn api_get(
        &self,
        client: &reqwest::Client,
        path: &str,
        params: &[(&str, &str)],
        timeout: Option<Duration>,
    ) -> Result<reqwest::Response, reqwest::Error> {
        let url = self.api_url_for(path, params);
        client
            .get(url)
            .timeout(timeout.unwrap_or(Duration::from_secs(60)))
            .send()
            .await
    }
}
