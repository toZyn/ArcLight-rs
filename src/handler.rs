use anyhow::Result;
use async_trait::async_trait;
use dashmap::DashMap;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::bot::{BotClient, IncomingRaw, ParticipantUpdate};
use crate::config::Config;
use crate::console::{CommandLogEntry, log_command};
use crate::db::{DatabaseManager, GroupSettings};
use crate::personalities::{ResolvedPersonality, resolve_personality};
use crate::serializer::{MessageSerializer, SerializedMessage};
use crate::subbots::SubbotManager;
use crate::utils;

#[derive(Debug, Clone)]
pub struct CommandMeta {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub description: &'static str,
    pub category: &'static str,
    pub hidden: bool,
    pub owner: bool,
    pub group: bool,
    pub private: bool,
    pub admin: bool,
    pub bot_admin: bool,
    pub cooldown_ms: u64,
}

impl CommandMeta {
    pub const fn new(
        name: &'static str,
        aliases: &'static [&'static str],
        description: &'static str,
        category: &'static str,
    ) -> Self {
        Self {
            name,
            aliases,
            description,
            category,
            hidden: false,
            owner: false,
            group: false,
            private: false,
            admin: false,
            bot_admin: false,
            cooldown_ms: 0,
        }
    }
}

pub struct CommandContext {
    pub bot: Arc<dyn BotClient>,
    pub db: DatabaseManager,
    pub config: Config,
    pub http: reqwest::Client,
    pub serializer: Arc<MessageSerializer>,
    pub subbots: Arc<SubbotManager>,
    pub handler: Arc<CommandHandler>,
    pub personality: ResolvedPersonality,
    pub prefix: String,
    pub invoked: String,
    pub command: String,
    pub args: Vec<String>,
    pub text: String,
}

pub struct HookContext {
    pub bot: Arc<dyn BotClient>,
    pub db: DatabaseManager,
    pub config: Config,
    pub http: reqwest::Client,
    pub serializer: Arc<MessageSerializer>,
    pub subbots: Arc<SubbotManager>,
    pub group: Option<GroupSettings>,
}

#[async_trait]
pub trait Command: Send + Sync {
    fn meta(&self) -> CommandMeta;
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()>;
}

#[async_trait]
pub trait Hook: Send + Sync {
    fn name(&self) -> &'static str;

    /// Returns `Ok(true)` to stop further processing of the message.
    async fn before(&self, _m: &SerializedMessage, _ctx: &HookContext) -> Result<bool> {
        Ok(false)
    }

    async fn on_participants(
        &self,
        _bot: &Arc<dyn BotClient>,
        _update: &ParticipantUpdate,
        _ctx: &HookContext,
        _personality: &ResolvedPersonality,
    ) -> Result<()> {
        Ok(())
    }
}

pub struct CommandHandler {
    commands: HashMap<String, Arc<dyn Command>>,
    aliases: HashMap<String, String>,
    hooks: Vec<Arc<dyn Hook>>,
    cooldowns: DashMap<String, Instant>,
    seen_msgs: DashMap<String, Instant>,
    seen_events: DashMap<String, Instant>,
    pub config: Config,
    pub serializer: Arc<MessageSerializer>,
    pub subbots: Arc<SubbotManager>,
    pub http: reqwest::Client,
    pub quiet_logs: bool,
}

impl CommandHandler {
    pub fn new(config: Config, subbots: Arc<SubbotManager>) -> Self {
        let http = reqwest::Client::builder()
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36")
            .timeout(Duration::from_secs(60))
            .build()
            .expect("reqwest client");
        Self {
            commands: HashMap::new(),
            aliases: HashMap::new(),
            hooks: Vec::new(),
            cooldowns: DashMap::new(),
            seen_msgs: DashMap::new(),
            seen_events: DashMap::new(),
            config,
            serializer: Arc::new(MessageSerializer::default()),
            subbots,
            http,
            quiet_logs: false,
        }
    }

    pub fn register_command(&mut self, cmd: Arc<dyn Command>) {
        let meta = cmd.meta();
        let name = meta.name.to_lowercase();
        for &alias in meta.aliases {
            let a = alias.to_lowercase();
            if a != name {
                self.aliases.insert(a, name.clone());
            }
        }
        self.commands.insert(name, cmd);
    }

    pub fn register_hook(&mut self, hook: Arc<dyn Hook>) {
        self.hooks.push(hook);
    }

    pub fn command_count(&self) -> usize {
        self.commands.len()
    }

    pub fn hook_count(&self) -> usize {
        self.hooks.len()
    }

    pub fn all_commands(&self) -> Vec<CommandMeta> {
        let mut list: Vec<CommandMeta> = self.commands.values().map(|c| c.meta()).collect();
        list.sort_by(|a, b| a.name.cmp(b.name));
        list
    }

    pub fn categories(&self) -> BTreeMap<String, Vec<CommandMeta>> {
        let mut grouped: BTreeMap<String, Vec<CommandMeta>> = BTreeMap::new();
        for cmd in self.commands.values() {
            let meta = cmd.meta();
            if meta.hidden {
                continue;
            }
            grouped
                .entry(meta.category.to_string())
                .or_default()
                .push(meta);
        }
        for cmds in grouped.values_mut() {
            cmds.sort_by(|a, b| a.name.cmp(b.name));
        }
        grouped
    }

    pub fn match_prefix<'a>(&'a self, body: &str) -> Option<&'a str> {
        self.config
            .prefixes
            .iter()
            .find(|p| body.starts_with(p.as_str()))
            .map(String::as_str)
    }

    fn parse_quick_cmd(&self, text: &str) -> Option<(String, String, Vec<String>)> {
        let trimmed = text.trim();
        let prefix = self.match_prefix(trimmed)?;
        let rest = trimmed[prefix.len()..].trim();
        let mut parts = rest.split_whitespace();
        let invoked = parts.next()?.to_lowercase();
        let cmd_name = self
            .aliases
            .get(&invoked)
            .cloned()
            .unwrap_or_else(|| invoked.clone());
        if !self.commands.contains_key(&cmd_name) {
            return None;
        }
        let args: Vec<String> = parts.map(str::to_string).collect();
        Some((cmd_name, invoked, args))
    }

    fn claim_key(map: &DashMap<String, Instant>, key: String, ttl: Duration, max: usize) -> bool {
        let now = Instant::now();
        if let Some(exp) = map.get(&key)
            && now < *exp
        {
            return false;
        }
        map.insert(key, now + ttl);
        if map.len() > max {
            map.retain(|_, exp| *exp > now);
        }
        true
    }

    fn check_cooldown(&self, sender: &str, cmd_name: &str, cooldown_ms: u64) -> u64 {
        if cooldown_ms == 0 {
            return 0;
        }
        let key = format!("{sender}:{cmd_name}");
        let now = Instant::now();
        if let Some(exp) = self.cooldowns.get(&key)
            && now < *exp
        {
            return exp.duration_since(now).as_millis() as u64;
        }
        self.cooldowns
            .insert(key, now + Duration::from_millis(cooldown_ms));
        if self.cooldowns.len() > 2000 {
            self.cooldowns.retain(|_, exp| *exp > now);
        }
        0
    }

    pub async fn handle_message(
        self: &Arc<Self>,
        bot: Arc<dyn BotClient>,
        raw: IncomingRaw,
    ) -> Result<()> {
        let chat_id = raw.chat.clone();
        let msg_id = raw.id.clone();
        let is_group_chat = chat_id.ends_with("@g.us");
        let quick = self.parse_quick_cmd(&raw.body);
        let bot_num = bot.number();
        let from_me = raw.from_me;
        let db = bot.db().clone();

        // Main bot yields `.self` to connected subbot
        if quick.as_ref().is_some_and(|(c, _, _)| c == "self") && !bot.is_subbot() && is_group_chat
        {
            let p_raw = raw.sender_alt.as_deref().unwrap_or(&raw.sender);
            let p_num = utils::only_digits(
                p_raw
                    .split(':')
                    .next()
                    .unwrap_or("")
                    .split('@')
                    .next()
                    .unwrap_or(""),
            );
            if !p_num.is_empty() && self.subbots.has(&p_num) {
                return Ok(());
            }
        }

        if is_group_chat {
            let grp = db.get_group(&chat_id);
            let is_group_off = grp.bot_disabled;
            let is_self_off = !bot_num.is_empty() && grp.disabled_bots.contains(&bot_num);
            let is_legacy_sub_off = bot.is_subbot() && grp.subbot_disabled;

            if is_group_off || is_self_off || is_legacy_sub_off {
                let is_bot_on = quick.as_ref().is_some_and(|(c, inv, args)| {
                    c == "bot"
                        && (inv == "boton"
                            || args.first().is_some_and(|a| a.eq_ignore_ascii_case("on")))
                });
                if !is_bot_on {
                    return Ok(());
                }
            }

            if let Some(ref primary) = grp.primary_bot
                && primary != &bot_num
            {
                let is_del_primary = quick.as_ref().is_some_and(|(c, _, _)| c == "delprimary");
                let is_set_primary_offline =
                    quick.as_ref().is_some_and(|(c, _, _)| c == "setprimary")
                        && !self.subbots.is_bot_connected(primary);
                let is_sub_self_control = bot.is_subbot()
                    && from_me
                    && quick
                        .as_ref()
                        .is_some_and(|(c, _, _)| c == "self" || c == "bot");
                if !is_del_primary && !is_set_primary_offline && !is_sub_self_control {
                    return Ok(());
                }
            }
        }

        let is_own_sub_control = is_group_chat
            && bot.is_subbot()
            && from_me
            && quick
                .as_ref()
                .is_some_and(|(c, _, _)| c == "self" || c == "bot");
        let dedup_key = if is_own_sub_control {
            format!("{chat_id}:{msg_id}:{bot_num}")
        } else {
            format!("{chat_id}:{msg_id}")
        };
        if is_group_chat
            && !msg_id.is_empty()
            && !Self::claim_key(&self.seen_msgs, dedup_key, Duration::from_secs(15), 500)
        {
            return Ok(());
        }

        let is_code_exception = quick
            .as_ref()
            .is_some_and(|(c, inv, _)| inv == "code" && c == "subbot");
        let anti_private_on =
            !is_group_chat && !is_code_exception && db.get_bot_settings().antiprivado;
        let mut already_read = false;
        if quick.is_some() && !anti_private_on {
            already_read = true;
            let b_read = Arc::clone(&bot);
            let c_read = chat_id.clone();
            let m_read = msg_id.clone();
            let s_read = raw.sender.clone();
            tokio::spawn(async move {
                let _ = b_read.read_message(&c_read, &m_read, Some(&s_read)).await;
            });
        }

        let m = self.serializer.serialize(&bot, &self.config, raw).await;

        if !m.is_group && db.get_bot_settings().antiprivado && !m.is_owner && !m.is_subbot_owner {
            let late = self.parse_quick_cmd(&m.body);
            if !late.is_some_and(|(c, inv, _)| inv == "code" && c == "subbot") {
                return Ok(());
            }
        }

        let group = if m.is_group {
            Some(db.get_group(&m.chat))
        } else {
            None
        };

        let hook_ctx = HookContext {
            bot: Arc::clone(&bot),
            db: db.clone(),
            config: self.config.clone(),
            http: self.http.clone(),
            serializer: Arc::clone(&self.serializer),
            subbots: Arc::clone(&self.subbots),
            group: group.clone(),
        };

        for hook in &self.hooks {
            if hook.before(&m, &hook_ctx).await? {
                return Ok(());
            }
        }

        let Some(prefix) = self.match_prefix(&m.body).map(str::to_string) else {
            return Ok(());
        };
        let rest = m.body[prefix.len()..].trim();
        let mut parts = rest.split_whitespace();
        let Some(invoked_raw) = parts.next() else {
            return Ok(());
        };
        let invoked = invoked_raw.to_lowercase();
        let args: Vec<String> = parts.map(str::to_string).collect();
        let cmd_name = self
            .aliases
            .get(&invoked)
            .cloned()
            .unwrap_or_else(|| invoked.clone());
        let Some(cmd) = self.commands.get(&cmd_name).cloned() else {
            return Ok(());
        };

        let user = db.get_user(&m.sender);
        if !m.is_owner && (user.banned || group.as_ref().is_some_and(|g| g.banned)) {
            return Ok(());
        }

        if !already_read {
            let b_read = Arc::clone(&bot);
            let c_read = m.chat.clone();
            let m_read = m.id.clone();
            let s_read = m.raw.sender.clone();
            tokio::spawn(async move {
                let _ = b_read.read_message(&c_read, &m_read, Some(&s_read)).await;
            });
        }

        let meta = cmd.meta();
        let personality = resolve_personality(
            group.as_ref().and_then(|g| g.personality.as_deref()),
            meta.name,
            &self.config,
        );
        let m = m.with_personality(personality.clone());
        let marker = personality.emoji("🌳");

        if meta.owner && !m.is_owner {
            let _ = m
                .reply_text(format!(
                    "> {marker} El comando está reservado para el dueño."
                ))
                .await;
            return Ok(());
        }
        if meta.group && !m.is_group {
            let _ = m
                .reply_text(format!("> {marker} Este comando solo funciona en grupos."))
                .await;
            return Ok(());
        }
        if meta.private && m.is_group {
            let _ = m
                .reply_text(format!(
                    "> {marker} Este comando actualmente no funciona en grupos."
                ))
                .await;
            return Ok(());
        }
        if meta.admin && !m.is_admin {
            let _ = m
                .reply_text(format!(
                    "> {marker} Necesitas ser administrador para ejecutar esta solicitud."
                ))
                .await;
            return Ok(());
        }
        if meta.bot_admin && !m.is_bot_admin {
            let _ = m
                .reply_text(format!("> {marker} El bot necesita ser administrador."))
                .await;
            return Ok(());
        }
        if !m.is_owner && self.check_cooldown(&m.sender, meta.name, meta.cooldown_ms) > 0 {
            return Ok(());
        }

        db.record_command(&m.sender);
        let started = Instant::now();
        let text = args.join(" ");
        let ctx = CommandContext {
            bot: Arc::clone(&bot),
            db,
            config: self.config.clone(),
            http: self.http.clone(),
            serializer: Arc::clone(&self.serializer),
            subbots: Arc::clone(&self.subbots),
            handler: Arc::clone(self),
            personality,
            prefix: prefix.clone(),
            invoked: invoked.clone(),
            command: meta.name.to_string(),
            args,
            text,
        };

        let res = cmd.execute(&m, &ctx).await;
        let err_str = res.as_ref().err().map(|e| e.to_string());

        if !self.quiet_logs {
            let chat_label = if m.is_group {
                m.group_metadata
                    .as_ref()
                    .map(|g| g.subject.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&m.chat)
            } else {
                &m.push_name
            };
            log_command(&CommandLogEntry {
                bot_name: &bot.bot_name(),
                bot_number: &bot.number(),
                is_subbot: bot.is_subbot(),
                sender_number: &m.sender_number,
                push_name: &m.push_name,
                is_owner: m.is_owner,
                is_admin: m.is_admin,
                chat_label,
                is_group: m.is_group,
                prefix: &prefix,
                invoked: &invoked,
                command: meta.name,
                msg_type: &m.msg_type,
                body: &m.body,
                duration_ms: started.elapsed().as_millis(),
                error: err_str.as_deref(),
            });
        }

        res
    }

    pub async fn handle_participants(
        self: &Arc<Self>,
        bot: Arc<dyn BotClient>,
        update: ParticipantUpdate,
    ) -> Result<()> {
        self.serializer.invalidate_group(&update.group_jid);
        let db = bot.db().clone();
        let group = db.get_group(&update.group_jid);
        let bot_num = bot.number();

        if group.bot_disabled {
            return Ok(());
        }
        if !bot_num.is_empty() && group.disabled_bots.contains(&bot_num) {
            return Ok(());
        }
        if bot.is_subbot() && group.subbot_disabled {
            return Ok(());
        }
        if let Some(ref primary) = group.primary_bot
            && primary != &bot_num
        {
            return Ok(());
        }

        let mut sorted = update.participants.clone();
        sorted.sort();
        let ev_key = format!(
            "{}:{}:{}",
            update.group_jid,
            update.action,
            sorted.join(",")
        );
        if !Self::claim_key(&self.seen_events, ev_key, Duration::from_secs(10), 200) {
            return Ok(());
        }

        let personality =
            resolve_personality(group.personality.as_deref(), "welcome", &self.config);
        let hook_ctx = HookContext {
            bot: Arc::clone(&bot),
            db,
            config: self.config.clone(),
            http: self.http.clone(),
            serializer: Arc::clone(&self.serializer),
            subbots: Arc::clone(&self.subbots),
            group: Some(group),
        };

        for hook in &self.hooks {
            hook.on_participants(&bot, &update, &hook_ctx, &personality)
                .await?;
        }
        Ok(())
    }
}
