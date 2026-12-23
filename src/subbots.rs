use anyhow::{Result, bail};
use dashmap::DashMap;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use crate::bot::BotClient;
use crate::serializer::SerializedMessage;
use crate::utils;

#[derive(Debug, Clone)]
pub struct ActiveBotEntry {
    pub number: String,
    pub jid: String,
    pub is_main: bool,
    pub self_mode: bool,
    pub uptime_ms: u64,
}

pub struct SubbotManager {
    main_bot: RwLock<Option<Arc<dyn BotClient>>>,
    clients: DashMap<String, Arc<dyn BotClient>>,
    subs_dir: PathBuf,
    max_subbots: usize,
}

impl SubbotManager {
    pub fn new(subs_dir: PathBuf, max_subbots: usize) -> Self {
        Self {
            main_bot: RwLock::new(None),
            clients: DashMap::new(),
            subs_dir,
            max_subbots,
        }
    }

    pub fn attach_main(&self, bot: Arc<dyn BotClient>) {
        *self.main_bot.write().expect("main_bot lock") = Some(bot);
    }

    pub fn register_subbot(&self, phone: &str, bot: Arc<dyn BotClient>) -> Result<()> {
        let id = utils::only_digits(phone);
        if id.len() < 8 || id.len() > 15 {
            bail!("Número inválido.");
        }
        if self.clients.contains_key(&id) {
            bail!("Ya existe una sesión activa para ese número.");
        }
        if self.clients.len() >= self.max_subbots {
            bail!("Límite máximo de {} Sub-Bots alcanzado.", self.max_subbots);
        }
        self.clients.insert(id, bot);
        Ok(())
    }

    pub fn has(&self, phone: &str) -> bool {
        self.clients.contains_key(&utils::only_digits(phone))
    }

    pub fn get(&self, phone: &str) -> Option<Arc<dyn BotClient>> {
        self.clients
            .get(&utils::only_digits(phone))
            .map(|r| Arc::clone(r.value()))
    }

    pub fn count(&self) -> usize {
        self.clients.len()
    }

    pub fn max_subbots(&self) -> usize {
        self.max_subbots
    }

    pub fn subs_dir(&self) -> &PathBuf {
        &self.subs_dir
    }

    pub fn main_number(&self) -> String {
        self.main_bot
            .read()
            .expect("main_bot lock")
            .as_ref()
            .map(|b| b.number())
            .unwrap_or_default()
    }

    pub fn is_bot_connected(&self, num: &str) -> bool {
        let clean = utils::only_digits(num);
        if clean.is_empty() {
            return false;
        }
        if clean == self.main_number() && !clean.is_empty() {
            return true;
        }
        if self.clients.contains_key(&clean) {
            return true;
        }
        self.clients.iter().any(|e| e.value().number() == clean)
    }

    pub fn get_group_numbers(m: &SerializedMessage) -> HashSet<String> {
        let mut set = HashSet::new();
        if !m.is_group {
            return set;
        }
        if let Some(ref meta) = m.group_metadata {
            for p in &meta.participants {
                for raw in p.raw_ids() {
                    let n = utils::only_digits(
                        raw.split(':')
                            .next()
                            .unwrap_or("")
                            .split('@')
                            .next()
                            .unwrap_or(""),
                    );
                    if !n.is_empty() {
                        set.insert(n);
                    }
                }
            }
        }
        set
    }

    pub fn resolve_target_number(&self, m: &SerializedMessage, raw: &str) -> String {
        let s = raw.trim();
        if s.is_empty() {
            return String::new();
        }
        let digits = utils::only_digits(
            s.split(':')
                .next()
                .unwrap_or("")
                .split('@')
                .next()
                .unwrap_or(""),
        );
        if digits.is_empty() {
            return String::new();
        }
        if m.is_group
            && let Some(ref meta) = m.group_metadata
            && let Some(part) = meta.participants.iter().find(|p| {
                p.raw_ids().into_iter().any(|v| {
                    utils::only_digits(
                        v.split(':')
                            .next()
                            .unwrap_or("")
                            .split('@')
                            .next()
                            .unwrap_or(""),
                    ) == digits
                })
            })
        {
            for cand in [part.phone_number.as_deref(), Some(part.id.as_str())]
                .into_iter()
                .flatten()
            {
                if cand.ends_with("@s.whatsapp.net") {
                    let pn = utils::only_digits(
                        cand.split(':')
                            .next()
                            .unwrap_or("")
                            .split('@')
                            .next()
                            .unwrap_or(""),
                    );
                    if !pn.is_empty() {
                        return pn;
                    }
                }
            }
        }
        digits
    }

    pub fn get_active_bots(
        &self,
        m: Option<&SerializedMessage>,
        show_all: bool,
    ) -> Vec<ActiveBotEntry> {
        let group_nums = match m {
            Some(msg) if msg.is_group && !show_all => Some(Self::get_group_numbers(msg)),
            _ => None,
        };
        let mut result = Vec::new();
        if let Some(ref main) = *self.main_bot.read().expect("main_bot lock") {
            let num = main.number();
            if !num.is_empty() && group_nums.as_ref().is_none_or(|g| g.contains(&num)) {
                result.push(ActiveBotEntry {
                    jid: format!("{num}@s.whatsapp.net"),
                    number: num,
                    is_main: true,
                    self_mode: false,
                    uptime_ms: main.stats().uptime_ms,
                });
            }
        }
        for entry in self.clients.iter() {
            let bot = entry.value();
            let num = bot.number();
            if group_nums.as_ref().is_none_or(|g| g.contains(&num)) {
                result.push(ActiveBotEntry {
                    jid: format!("{num}@s.whatsapp.net"),
                    number: num,
                    is_main: false,
                    self_mode: bot.self_mode(),
                    uptime_ms: bot.stats().uptime_ms,
                });
            }
        }
        result
    }

    pub async fn stop(&self, phone: &str, delete_session: bool) -> bool {
        let id = utils::only_digits(phone);
        let existed = self.clients.remove(&id).is_some();
        if delete_session {
            let dir = self.subs_dir.join(&id);
            if dir.exists() {
                let _ = tokio::fs::remove_dir_all(&dir).await;
                return true;
            }
        }
        existed
    }

    pub fn list_saved_session_ids(&self) -> Vec<String> {
        let Ok(rd) = std::fs::read_dir(&self.subs_dir) else {
            return Vec::new();
        };
        rd.flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().into_string().ok())
            .map(|n| utils::only_digits(&n))
            .filter(|id| id.len() >= 8 && id.len() <= 15 && !self.clients.contains_key(id))
            .collect()
    }
}
