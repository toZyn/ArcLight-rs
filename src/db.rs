use anyhow::{Context, Result};
use lru::LruCache;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::utils;

const MAX_CACHE: usize = 500;
const MAX_GROUP_USERS: usize = 1024;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ActivityEntry {
    #[serde(default)]
    pub messages: u64,
    #[serde(default)]
    pub last: i64,
    #[serde(flatten)]
    pub by_type: HashMap<String, u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupSettings {
    #[serde(default)]
    pub antilink: Value,
    #[serde(default)]
    pub antibot: bool,
    #[serde(default)]
    pub antistatus: bool,
    #[serde(default = "default_true")]
    pub welcome: bool,
    #[serde(default)]
    pub welcome_set: bool,
    #[serde(default = "default_true")]
    pub bye: bool,
    #[serde(default)]
    pub bye_set: bool,
    #[serde(default)]
    pub banned: bool,
    #[serde(default)]
    pub bot_disabled: bool,
    #[serde(default)]
    pub subbot_disabled: bool,
    #[serde(default)]
    pub disabled_bots: Vec<String>,
    #[serde(default)]
    pub primary_bot: Option<String>,
    #[serde(default)]
    pub personality: Option<String>,
    #[serde(default)]
    pub advertencias: bool,
    #[serde(default)]
    pub warnings: HashMap<String, u32>,
    #[serde(default)]
    pub users: HashMap<String, ActivityEntry>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn default_true() -> bool {
    true
}

impl Default for GroupSettings {
    fn default() -> Self {
        Self {
            antilink: Value::Bool(false),
            antibot: false,
            antistatus: false,
            welcome: true,
            welcome_set: false,
            bye: true,
            bye_set: false,
            banned: false,
            bot_disabled: false,
            subbot_disabled: false,
            disabled_bots: Vec::new(),
            primary_bot: None,
            personality: None,
            advertencias: false,
            warnings: HashMap::new(),
            users: HashMap::new(),
            extra: Map::new(),
        }
    }
}

impl GroupSettings {
    pub fn antilink_mode(&self) -> Option<&str> {
        match &self.antilink {
            Value::String(s) if s == "base" || s == "all" => Some(s.as_str()),
            Value::Bool(true) => Some("base"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UserData {
    #[serde(default)]
    pub banned: bool,
    #[serde(default)]
    pub warnings: u32,
    #[serde(default)]
    pub commands_used: u64,
    #[serde(default)]
    pub coins: i64,
    #[serde(default)]
    pub streak: u32,
    #[serde(default)]
    pub last_daily: i64,
    #[serde(default)]
    pub work_cooldown: i64,
    #[serde(default)]
    pub crime_cooldown: i64,
    #[serde(default)]
    pub ppt_cd: i64,
    #[serde(default)]
    pub auto_react: bool,
    #[serde(default)]
    pub stickers: HashMap<String, String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SubbotSettings {
    #[serde(default)]
    pub self_mode: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BotSettings {
    #[serde(default)]
    pub antiprivado: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

struct DbInner {
    conn: Connection,
    group_cache: LruCache<String, GroupSettings>,
    user_cache: LruCache<String, UserData>,
    subbot_cache: LruCache<String, SubbotSettings>,
    bot_settings_cache: Option<BotSettings>,
    lid_to_pn: HashMap<String, Option<String>>,
    pn_to_lid: HashMap<String, Option<String>>,
}

/// SQLite-backed persistence manager matching `libreria/db.js` schema and semantics.
#[derive(Clone)]
pub struct DatabaseManager {
    inner: Arc<Mutex<DbInner>>,
}

impl DatabaseManager {
    pub fn open<P: AsRef<Path>>(db_path: P) -> Result<Self> {
        let path = db_path.as_ref();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("failed to create db dir {}", parent.display()))?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("failed to open sqlite db {}", path.display()))?;
        Self::from_connection(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::from_connection(conn)
    }

    fn from_connection(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA cache_size = -4000;
             PRAGMA temp_store = MEMORY;
             CREATE TABLE IF NOT EXISTS auth_state (id TEXT PRIMARY KEY, data TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS groups (jid TEXT PRIMARY KEY, settings TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS users (jid TEXT PRIMARY KEY, data TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS user_aliases (lid TEXT PRIMARY KEY, pn TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS subbots (id TEXT PRIMARY KEY, settings TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
        )?;

        let cap = NonZeroUsize::new(MAX_CACHE).expect("MAX_CACHE > 0");
        Ok(Self {
            inner: Arc::new(Mutex::new(DbInner {
                conn,
                group_cache: LruCache::new(cap),
                user_cache: LruCache::new(cap),
                subbot_cache: LruCache::new(cap),
                bot_settings_cache: None,
                lid_to_pn: HashMap::new(),
                pn_to_lid: HashMap::new(),
            })),
        })
    }

    pub fn sqlite_version() -> &'static str {
        rusqlite::version()
    }

    pub fn get_group(&self, jid: &str) -> GroupSettings {
        let mut guard = self.inner.lock().expect("db mutex poisoned");
        if let Some(cached) = guard.group_cache.get(jid) {
            return cached.clone();
        }
        let row: Option<String> = guard
            .conn
            .query_row(
                "SELECT settings FROM groups WHERE jid = ?1",
                params![jid],
                |r| r.get(0),
            )
            .optional()
            .unwrap_or(None);

        let data: GroupSettings = row
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        guard.group_cache.put(jid.to_string(), data.clone());
        data
    }

    pub fn update_group<F>(&self, jid: &str, f: F) -> GroupSettings
    where
        F: FnOnce(&mut GroupSettings),
    {
        let mut current = self.get_group(jid);
        f(&mut current);
        let mut guard = self.inner.lock().expect("db mutex poisoned");
        if let Ok(json) = serde_json::to_string(&current) {
            let _ = guard.conn.execute(
                "INSERT INTO groups (jid, settings) VALUES (?1, ?2)
                 ON CONFLICT(jid) DO UPDATE SET settings = excluded.settings",
                params![jid, json],
            );
        }
        guard.group_cache.put(jid.to_string(), current.clone());
        current
    }

    pub fn record_activity(&self, group_jid: &str, user_jid: &str, msg_type: &str) {
        let now = chrono::Utc::now().timestamp_millis();
        self.update_group(group_jid, |group| {
            if !group.users.contains_key(user_jid) && group.users.len() >= MAX_GROUP_USERS {
                let victim = group
                    .users
                    .iter()
                    .min_by_key(|(_, e)| (e.last, e.messages))
                    .map(|(k, _)| k.clone());
                if let Some(v) = victim {
                    group.users.remove(&v);
                }
            }
            let entry = group.users.entry(user_jid.to_string()).or_default();
            entry.messages = entry.messages.saturating_add(1);
            *entry.by_type.entry(msg_type.to_string()).or_insert(0) += 1;
            entry.last = now;
        });
    }

    fn get_raw_user_locked(guard: &mut DbInner, key: &str) -> UserData {
        if let Some(cached) = guard.user_cache.get(key) {
            return cached.clone();
        }
        let row: Option<String> = guard
            .conn
            .query_row("SELECT data FROM users WHERE jid = ?1", params![key], |r| {
                r.get(0)
            })
            .optional()
            .unwrap_or(None);

        let data: UserData = row
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        guard.user_cache.put(key.to_string(), data.clone());
        data
    }

    fn merge_users(a: UserData, b: UserData) -> UserData {
        let mut stickers = b.stickers;
        stickers.extend(a.stickers);
        let mut extra = b.extra;
        extra.extend(a.extra);
        UserData {
            banned: a.banned || b.banned,
            warnings: a.warnings.saturating_add(b.warnings),
            commands_used: a.commands_used.saturating_add(b.commands_used),
            coins: a.coins.saturating_add(b.coins),
            streak: a.streak.max(b.streak),
            last_daily: a.last_daily.max(b.last_daily),
            work_cooldown: a.work_cooldown.max(b.work_cooldown),
            crime_cooldown: a.crime_cooldown.max(b.crime_cooldown),
            ppt_cd: a.ppt_cd.max(b.ppt_cd),
            auto_react: a.auto_react || b.auto_react,
            stickers,
            extra,
        }
    }

    pub fn resolve_user_id(&self, jid: &str) -> String {
        let n = utils::normalize_jid(jid);
        if !utils::is_lid(&n) {
            return n;
        }
        let mut guard = self.inner.lock().expect("db mutex poisoned");
        if let Some(cached) = guard.lid_to_pn.get(&n) {
            return cached.clone().unwrap_or(n);
        }
        let pn: Option<String> = guard
            .conn
            .query_row(
                "SELECT pn FROM user_aliases WHERE lid = ?1",
                params![&n],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .unwrap_or(None)
            .map(|p| utils::normalize_jid(&p));

        guard.lid_to_pn.insert(n.clone(), pn.clone());
        if let Some(ref p) = pn {
            guard.pn_to_lid.insert(p.clone(), Some(n.clone()));
        }
        pn.unwrap_or(n)
    }

    pub fn get_lid_for_pn(&self, pn: &str) -> Option<String> {
        let n = utils::normalize_jid(pn);
        if !utils::is_pn(&n) {
            return None;
        }
        let mut guard = self.inner.lock().expect("db mutex poisoned");
        if let Some(cached) = guard.pn_to_lid.get(&n) {
            return cached.clone();
        }
        let lid: Option<String> = guard
            .conn
            .query_row(
                "SELECT lid FROM user_aliases WHERE pn = ?1",
                params![&n],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .unwrap_or(None)
            .map(|l| utils::normalize_jid(&l));

        guard.pn_to_lid.insert(n.clone(), lid.clone());
        if let Some(ref l) = lid {
            guard.lid_to_pn.insert(l.clone(), Some(n));
        }
        lid
    }

    pub fn link_user(&self, pn_raw: &str, lid_raw: &str) -> String {
        let pn = utils::normalize_jid(pn_raw);
        let lid = utils::normalize_jid(lid_raw);
        if !utils::is_pn(&pn) || !utils::is_lid(&lid) {
            return if !pn.is_empty() { pn } else { lid };
        }
        let mut guard = self.inner.lock().expect("db mutex poisoned");
        if guard.lid_to_pn.get(&lid).and_then(|v| v.as_deref()) == Some(pn.as_str()) {
            return pn;
        }
        let _ = guard.conn.execute(
            "INSERT INTO user_aliases (lid, pn) VALUES (?1, ?2)
             ON CONFLICT(lid) DO UPDATE SET pn = excluded.pn",
            params![&lid, &pn],
        );
        guard.lid_to_pn.insert(lid.clone(), Some(pn.clone()));
        guard.pn_to_lid.insert(pn.clone(), Some(lid.clone()));

        let lid_data_opt: Option<UserData> = guard.user_cache.pop(&lid).or_else(|| {
            guard
                .conn
                .query_row(
                    "SELECT data FROM users WHERE jid = ?1",
                    params![&lid],
                    |r| r.get::<_, String>(0),
                )
                .optional()
                .unwrap_or(None)
                .and_then(|s| serde_json::from_str(&s).ok())
        });

        if let Some(lid_data) = lid_data_opt {
            let pn_data = Self::get_raw_user_locked(&mut guard, &pn);
            let merged = Self::merge_users(pn_data, lid_data);
            if let Ok(json) = serde_json::to_string(&merged) {
                let _ = guard.conn.execute(
                    "INSERT INTO users (jid, data) VALUES (?1, ?2)
                     ON CONFLICT(jid) DO UPDATE SET data = excluded.data",
                    params![&pn, json],
                );
            }
            let _ = guard
                .conn
                .execute("DELETE FROM users WHERE jid = ?1", params![&lid]);
            guard.user_cache.put(pn.clone(), merged);
        }
        pn
    }

    pub fn get_user(&self, jid: &str) -> UserData {
        let key = self.resolve_user_id(jid);
        let mut guard = self.inner.lock().expect("db mutex poisoned");
        Self::get_raw_user_locked(&mut guard, &key)
    }

    pub fn update_user<F>(&self, jid: &str, f: F) -> UserData
    where
        F: FnOnce(&mut UserData),
    {
        let key = self.resolve_user_id(jid);
        let mut guard = self.inner.lock().expect("db mutex poisoned");
        let mut current = Self::get_raw_user_locked(&mut guard, &key);
        f(&mut current);
        if let Ok(json) = serde_json::to_string(&current) {
            let _ = guard.conn.execute(
                "INSERT INTO users (jid, data) VALUES (?1, ?2)
                 ON CONFLICT(jid) DO UPDATE SET data = excluded.data",
                params![&key, json],
            );
        }
        guard.user_cache.put(key, current.clone());
        current
    }

    pub fn record_command(&self, jid: &str) {
        self.update_user(jid, |u| {
            u.commands_used = u.commands_used.saturating_add(1);
        });
    }

    pub fn get_subbot(&self, id: &str) -> SubbotSettings {
        if id.is_empty() {
            return SubbotSettings::default();
        }
        let mut guard = self.inner.lock().expect("db mutex poisoned");
        if let Some(cached) = guard.subbot_cache.get(id) {
            return cached.clone();
        }
        let row: Option<String> = guard
            .conn
            .query_row(
                "SELECT settings FROM subbots WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()
            .unwrap_or(None);
        let data: SubbotSettings = row
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        guard.subbot_cache.put(id.to_string(), data.clone());
        data
    }

    pub fn update_subbot<F>(&self, id: &str, f: F) -> SubbotSettings
    where
        F: FnOnce(&mut SubbotSettings),
    {
        if id.is_empty() {
            return SubbotSettings::default();
        }
        let mut current = self.get_subbot(id);
        f(&mut current);
        let mut guard = self.inner.lock().expect("db mutex poisoned");
        if let Ok(json) = serde_json::to_string(&current) {
            let _ = guard.conn.execute(
                "INSERT INTO subbots (id, settings) VALUES (?1, ?2)
                 ON CONFLICT(id) DO UPDATE SET settings = excluded.settings",
                params![id, json],
            );
        }
        guard.subbot_cache.put(id.to_string(), current.clone());
        current
    }

    pub fn get_bot_settings(&self) -> BotSettings {
        let mut guard = self.inner.lock().expect("db mutex poisoned");
        if let Some(ref cached) = guard.bot_settings_cache {
            return cached.clone();
        }
        let row: Option<String> = guard
            .conn
            .query_row("SELECT value FROM settings WHERE key = 'bot'", [], |r| {
                r.get(0)
            })
            .optional()
            .unwrap_or(None);
        let data: BotSettings = row
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        guard.bot_settings_cache = Some(data.clone());
        data
    }

    pub fn update_bot_settings<F>(&self, f: F) -> BotSettings
    where
        F: FnOnce(&mut BotSettings),
    {
        let mut current = self.get_bot_settings();
        f(&mut current);
        let mut guard = self.inner.lock().expect("db mutex poisoned");
        if let Ok(json) = serde_json::to_string(&current) {
            let _ = guard.conn.execute(
                "INSERT INTO settings (key, value) VALUES ('bot', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![json],
            );
        }
        guard.bot_settings_cache = Some(current.clone());
        current
    }
}
