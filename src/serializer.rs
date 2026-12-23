use lru::LruCache;
use std::collections::HashSet;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::bot::{BotClient, GroupMetadata, IncomingRaw, OutgoingMessage, QuotedRaw, SentMessage};
use crate::config::Config;
use crate::db::DatabaseManager;
use crate::personalities::ResolvedPersonality;
use crate::utils::{self, ParticipantInfo};

#[derive(Debug, Clone)]
pub struct ResolvedUser {
    pub jid: String,
    pub pn: Option<String>,
    pub lid: Option<String>,
    pub number: String,
}

#[derive(Debug, Clone)]
pub struct ResolvedTarget {
    pub jid: String,
    pub pn: Option<String>,
    pub lid: Option<String>,
    pub mention: String,
    pub nums: HashSet<String>,
}

#[derive(Clone)]
pub struct SerializedMessage {
    pub raw: IncomingRaw,
    pub id: String,
    pub chat: String,
    pub is_group: bool,
    pub sender: String,
    pub sender_jid: String,
    pub sender_lid: Option<String>,
    pub sender_number: String,
    pub push_name: String,
    pub msg_type: String,
    pub body: String,
    pub mentioned_jid: Vec<String>,
    pub from_me: bool,
    pub is_owner: bool,
    pub is_subbot_owner: bool,
    pub is_admin: bool,
    pub is_bot_admin: bool,
    pub group_metadata: Option<GroupMetadata>,
    pub quoted: Option<QuotedRaw>,
    bot: Arc<dyn BotClient>,
    personality: Option<ResolvedPersonality>,
}

impl SerializedMessage {
    pub fn with_personality(mut self, p: ResolvedPersonality) -> Self {
        self.personality = Some(p);
        self
    }

    pub async fn reply_text(&self, text: impl Into<String>) -> anyhow::Result<SentMessage> {
        self.bot
            .send(&self.chat, OutgoingMessage::text(text), Some(&self.id))
            .await
    }

    pub async fn reply(&self, msg: OutgoingMessage) -> anyhow::Result<SentMessage> {
        self.bot.send(&self.chat, msg, Some(&self.id)).await
    }

    pub async fn react(&self, emoji: &str) -> anyhow::Result<SentMessage> {
        let mapped = self
            .personality
            .as_ref()
            .map(|p| p.emoji(emoji))
            .unwrap_or_else(|| emoji.to_string());
        self.bot
            .send(
                &self.chat,
                OutgoingMessage::React {
                    emoji: mapped,
                    target_id: self.id.clone(),
                    target_sender: if self.is_group {
                        Some(self.raw.sender.clone())
                    } else {
                        None
                    },
                    from_me: self.from_me,
                },
                None,
            )
            .await
    }

    pub async fn delete_self(&self) -> anyhow::Result<SentMessage> {
        self.bot
            .send(
                &self.chat,
                OutgoingMessage::Delete {
                    target_id: self.id.clone(),
                    target_sender: if self.is_group {
                        Some(self.raw.sender.clone())
                    } else {
                        None
                    },
                    from_me: self.from_me,
                },
                None,
            )
            .await
    }

    pub fn media_bytes(&self) -> Option<&[u8]> {
        self.raw.media_bytes.as_deref()
    }

    pub fn quoted_media_bytes(&self) -> Option<&[u8]> {
        self.quoted.as_ref().and_then(|q| q.media_bytes.as_deref())
    }
}

struct CachedGroup {
    data: GroupMetadata,
    ts: Instant,
}

pub struct MessageSerializer {
    group_cache: Mutex<LruCache<String, CachedGroup>>,
    lid_cache: Mutex<LruCache<String, String>>,
    cache_ttl: Duration,
}

impl Default for MessageSerializer {
    fn default() -> Self {
        Self::new(Duration::from_secs(120))
    }
}

impl MessageSerializer {
    pub fn new(cache_ttl: Duration) -> Self {
        Self {
            group_cache: Mutex::new(LruCache::new(NonZeroUsize::new(64).expect("64 > 0"))),
            lid_cache: Mutex::new(LruCache::new(NonZeroUsize::new(1000).expect("1000 > 0"))),
            cache_ttl,
        }
    }

    pub fn invalidate_group(&self, jid: &str) {
        self.group_cache.lock().expect("group_cache").pop(jid);
    }

    pub async fn get_group_meta(
        &self,
        bot: &Arc<dyn BotClient>,
        jid: &str,
    ) -> Option<GroupMetadata> {
        {
            let mut cache = self.group_cache.lock().expect("group_cache");
            if let Some(entry) = cache.get(jid)
                && entry.ts.elapsed() < self.cache_ttl
            {
                return Some(entry.data.clone());
            }
        }
        match bot.group_metadata(jid).await {
            Ok(Some(meta)) => {
                let mut cache = self.group_cache.lock().expect("group_cache");
                cache.put(
                    jid.to_string(),
                    CachedGroup {
                        data: meta.clone(),
                        ts: Instant::now(),
                    },
                );
                Some(meta)
            }
            _ => self
                .group_cache
                .lock()
                .expect("group_cache")
                .peek(jid)
                .map(|c| c.data.clone()),
        }
    }

    pub fn match_participant<'a>(
        participants: &'a [ParticipantInfo],
        jid: Option<&str>,
        lid: Option<&str>,
    ) -> Option<&'a ParticipantInfo> {
        for p in participants {
            for raw in p.raw_ids() {
                let n = utils::normalize_jid(raw);
                if jid.is_some_and(|j| !j.is_empty() && n == j)
                    || lid.is_some_and(|l| !l.is_empty() && n == l)
                {
                    return Some(p);
                }
            }
        }
        None
    }

    fn cache_lid_pair(&self, k: &str, v: &str) {
        if k.is_empty() || v.is_empty() {
            return;
        }
        let mut cache = self.lid_cache.lock().expect("lid_cache");
        cache.put(k.to_string(), v.to_string());
    }

    pub async fn resolve_user(
        &self,
        bot: &Arc<dyn BotClient>,
        db: &DatabaseManager,
        primary: &str,
        alt: &str,
        participants: &[ParticipantInfo],
    ) -> ResolvedUser {
        let cands: Vec<String> = [primary, alt]
            .into_iter()
            .filter(|s| !s.is_empty())
            .map(utils::normalize_jid)
            .collect();
        let mut jid = cands
            .iter()
            .find(|x| utils::is_pn(x))
            .cloned()
            .unwrap_or_default();
        let mut lid = cands
            .iter()
            .find(|x| utils::is_lid(x))
            .cloned()
            .unwrap_or_default();

        {
            let mut cache = self.lid_cache.lock().expect("lid_cache");
            if jid.is_empty()
                && !lid.is_empty()
                && let Some(v) = cache.get(&lid)
            {
                jid = v.clone();
            }
            if lid.is_empty()
                && !jid.is_empty()
                && let Some(v) = cache.get(&jid)
            {
                lid = v.clone();
            }
        }

        if jid.is_empty() && !lid.is_empty() {
            let p = db.resolve_user_id(&lid);
            if utils::is_pn(&p) {
                jid = p;
            }
        }
        if lid.is_empty()
            && !jid.is_empty()
            && let Some(l) = db.get_lid_for_pn(&jid)
        {
            lid = l;
        }

        if (jid.is_empty() || lid.is_empty())
            && !participants.is_empty()
            && let Some(part) = Self::match_participant(
                participants,
                (!jid.is_empty()).then_some(jid.as_str()),
                (!lid.is_empty()).then_some(lid.as_str()),
            )
        {
            for raw in part.raw_ids() {
                let n = utils::normalize_jid(raw);
                if jid.is_empty() && utils::is_pn(&n) {
                    jid = n;
                } else if lid.is_empty() && utils::is_lid(&n) {
                    lid = n;
                }
            }
        }

        if jid.is_empty()
            && !lid.is_empty()
            && let Some(pn) = bot.lookup_pn_for_lid(&lid).await
        {
            jid = utils::normalize_jid(&pn);
        }
        if lid.is_empty()
            && !jid.is_empty()
            && let Some(l) = bot.lookup_lid_for_pn(&jid).await
        {
            lid = utils::normalize_jid(&l);
        }

        if !jid.is_empty() && !lid.is_empty() {
            self.cache_lid_pair(&jid, &lid);
            self.cache_lid_pair(&lid, &jid);
            db.link_user(&jid, &lid);
        }

        let resolved = if !jid.is_empty() {
            jid.clone()
        } else if !lid.is_empty() {
            lid.clone()
        } else {
            utils::normalize_jid(primary)
        };
        let number = utils::extract_number(&resolved);
        ResolvedUser {
            jid: resolved,
            pn: (!jid.is_empty()).then_some(jid),
            lid: (!lid.is_empty()).then_some(lid),
            number,
        }
    }

    pub async fn resolve_target(
        &self,
        bot: &Arc<dyn BotClient>,
        db: &DatabaseManager,
        m: &SerializedMessage,
        fallback_self: bool,
    ) -> Option<ResolvedTarget> {
        let participants = m
            .group_metadata
            .as_ref()
            .map(|g| g.participants.as_slice())
            .unwrap_or(&[]);

        let (primary, alt) = if let Some(ref q) = m.quoted {
            (q.sender.clone(), q.sender_lid.clone().unwrap_or_default())
        } else if let Some(first) = m.mentioned_jid.first() {
            (first.clone(), String::new())
        } else if fallback_self {
            (m.sender.clone(), m.sender_lid.clone().unwrap_or_default())
        } else {
            return None;
        };

        let res = self
            .resolve_user(bot, db, &primary, &alt, participants)
            .await;
        let part = Self::match_participant(
            participants,
            res.pn.as_deref().or(Some(res.jid.as_str())),
            res.lid.as_deref().or(Some(res.jid.as_str())),
        );

        let mut nums = HashSet::new();
        for raw in [
            Some(res.jid.as_str()),
            res.lid.as_deref(),
            Some(primary.as_str()),
            (!alt.is_empty()).then_some(alt.as_str()),
        ]
        .into_iter()
        .flatten()
        {
            let n = utils::extract_number(raw);
            if !n.is_empty() {
                nums.insert(n);
            }
        }
        if let Some(p) = part {
            for raw in p.raw_ids() {
                let n = utils::extract_number(raw);
                if !n.is_empty() {
                    nums.insert(n);
                }
            }
        }

        let mention = if m.quoted.is_none()
            && let Some(first) = m.mentioned_jid.first()
        {
            utils::normalize_jid(first)
        } else if let Some(p) = part {
            utils::normalize_jid(&p.id)
        } else if !primary.is_empty() {
            utils::normalize_jid(&primary)
        } else {
            res.jid.clone()
        };

        Some(ResolvedTarget {
            jid: res.jid,
            pn: res.pn,
            lid: res.lid,
            mention,
            nums,
        })
    }

    pub async fn serialize(
        &self,
        bot: &Arc<dyn BotClient>,
        config: &Config,
        raw: IncomingRaw,
    ) -> SerializedMessage {
        let is_group = raw.chat.ends_with("@g.us");
        let group_metadata = if is_group {
            self.get_group_meta(bot, &raw.chat).await
        } else {
            None
        };
        let participants = group_metadata
            .as_ref()
            .map(|g| g.participants.as_slice())
            .unwrap_or(&[]);

        let bot_jid = bot.jid();
        let bot_lid = bot.lid().unwrap_or_default();
        let bot_user = self
            .resolve_user(bot, bot.db(), &bot_jid, &bot_lid, participants)
            .await;

        let sender_info = if raw.from_me {
            bot_user.clone()
        } else {
            let primary = if is_group {
                raw.sender.as_str()
            } else {
                raw.chat.as_str()
            };
            let alt = raw.sender_alt.as_deref().unwrap_or("");
            self.resolve_user(bot, bot.db(), primary, alt, participants)
                .await
        };

        let is_owner =
            config.owners.contains(&sender_info.number) || (!bot.is_subbot() && raw.from_me);
        let bot_num = bot.number();
        let is_subbot_owner = bot.is_subbot()
            && (raw.from_me || (!bot_num.is_empty() && sender_info.number == bot_num));

        let mut is_admin = false;
        let mut is_bot_admin = false;
        if is_group && !participants.is_empty() {
            let sender_part = Self::match_participant(
                participants,
                Some(sender_info.jid.as_str()),
                sender_info.lid.as_deref(),
            );
            let bot_part = Self::match_participant(
                participants,
                Some(bot_user.jid.as_str()),
                bot_user.lid.as_deref(),
            );
            is_admin = sender_part.is_some_and(|p| p.is_admin()) || is_owner;
            is_bot_admin = bot_part.is_some_and(|p| p.is_admin());
        }

        SerializedMessage {
            id: raw.id.clone(),
            chat: raw.chat.clone(),
            is_group,
            sender: sender_info.jid.clone(),
            sender_jid: sender_info.jid,
            sender_lid: sender_info.lid,
            sender_number: sender_info.number,
            push_name: if raw.push_name.is_empty() {
                "Usuario".to_string()
            } else {
                raw.push_name.clone()
            },
            msg_type: raw.msg_type.clone(),
            body: raw.body.trim().to_string(),
            mentioned_jid: raw.mentioned_jid.clone(),
            from_me: raw.from_me,
            is_owner,
            is_subbot_owner,
            is_admin,
            is_bot_admin,
            group_metadata,
            quoted: raw.quoted.clone(),
            raw,
            bot: Arc::clone(bot),
            personality: None,
        }
    }
}
