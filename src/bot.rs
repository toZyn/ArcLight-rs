use anyhow::Result;
use async_trait::async_trait;
use bugleys::proto;
use bugleys::socket::messages_send::build_receipt_node;
use bugleys::wa_binary::{BinaryNode, BinaryNodeContent};
use bugleys::{
    GroupParticipantAction as BugleysParticipantAction, GroupSetting as BugleysGroupSetting,
    WASocket,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::db::DatabaseManager;
use crate::utils::{self, ParticipantInfo};

#[derive(Debug, Clone, Default)]
pub struct GroupMetadata {
    pub id: String,
    pub subject: String,
    pub desc: Option<String>,
    pub restrict: bool,
    pub announce: bool,
    pub participants: Vec<ParticipantInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InteractiveButton {
    pub kind: String,
    pub text: String,
    pub url: Option<String>,
    pub id: Option<String>,
}

#[derive(Debug, Clone)]
pub enum OutgoingMessage {
    Text {
        text: String,
        mentions: Vec<String>,
    },
    Image {
        bytes: Vec<u8>,
        caption: Option<String>,
        mimetype: String,
        mentions: Vec<String>,
    },
    Video {
        bytes: Vec<u8>,
        caption: Option<String>,
        gif_playback: bool,
        mentions: Vec<String>,
    },
    Audio {
        bytes: Vec<u8>,
        mimetype: String,
        ptt: bool,
        mentions: Vec<String>,
    },
    Sticker {
        bytes: Vec<u8>,
        is_animated: bool,
        mentions: Vec<String>,
    },
    Document {
        bytes: Vec<u8>,
        filename: String,
        mimetype: String,
        caption: Option<String>,
        mentions: Vec<String>,
    },
    React {
        emoji: String,
        target_id: String,
        target_sender: Option<String>,
        from_me: bool,
    },
    Delete {
        target_id: String,
        target_sender: Option<String>,
        from_me: bool,
    },
    Interactive {
        header_image: Option<Vec<u8>>,
        body: String,
        footer: Option<String>,
        buttons: Vec<InteractiveButton>,
        mentions: Vec<String>,
    },
    Album {
        items: Vec<(Vec<u8>, bool, Option<String>)>, // (bytes, is_video, caption)
    },
}

impl OutgoingMessage {
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text {
            text: text.into(),
            mentions: Vec::new(),
        }
    }

    pub fn text_with_mentions(text: impl Into<String>, mentions: Vec<String>) -> Self {
        Self::Text {
            text: text.into(),
            mentions,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SentMessage {
    pub id: String,
    pub chat: String,
}

#[derive(Debug, Clone)]
pub struct QuotedRaw {
    pub id: String,
    pub sender: String,
    pub sender_lid: Option<String>,
    pub msg_type: String,
    pub body: String,
    pub mentioned_jid: Vec<String>,
    pub media_bytes: Option<Vec<u8>>,
    pub mimetype: Option<String>,
    pub is_group_status: bool,
    pub seconds: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct IncomingRaw {
    pub id: String,
    pub chat: String,
    pub sender: String,
    pub sender_alt: Option<String>,
    pub from_me: bool,
    pub push_name: String,
    pub msg_type: String,
    pub body: String,
    pub mentioned_jid: Vec<String>,
    pub media_bytes: Option<Vec<u8>>,
    pub mimetype: Option<String>,
    pub reaction_emoji: Option<String>,
    pub reaction_target_id: Option<String>,
    pub quoted: Option<QuotedRaw>,
    pub is_group_status: bool,
    pub has_bot_ui_payload: bool,
    pub forwarding_score: u32,
    pub seconds: Option<u32>,
    pub timestamp: i64,
}

#[derive(Debug, Clone)]
pub struct ParticipantUpdate {
    pub group_jid: String,
    pub action: String, // "add" | "remove" | "promote" | "demote"
    pub participants: Vec<String>,
    pub author: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupParticipantAction {
    Remove,
    Promote,
    Demote,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupSettingAction {
    Open,
    Close,
    Lock,
    Unlock,
}

#[derive(Debug, Clone, Default)]
pub struct BotStats {
    pub uptime_ms: u64,
    pub messages_in: u64,
    pub messages_out: u64,
    pub reconnects: u64,
}

#[async_trait]
pub trait BotClient: Send + Sync {
    fn is_subbot(&self) -> bool;
    fn number(&self) -> String;
    fn jid(&self) -> String {
        let num = self.number();
        if num.is_empty() {
            String::new()
        } else {
            format!("{num}@s.whatsapp.net")
        }
    }
    fn lid(&self) -> Option<String> {
        None
    }
    fn bot_name(&self) -> String;
    fn stats(&self) -> BotStats;
    fn db(&self) -> &DatabaseManager;

    fn self_mode(&self) -> bool {
        if !self.is_subbot() {
            return false;
        }
        self.db().get_subbot(&self.number()).self_mode
    }

    fn set_self_mode(&self, enabled: bool) -> bool {
        if !self.is_subbot() {
            return false;
        }
        self.db()
            .update_subbot(&self.number(), |s| s.self_mode = enabled)
            .self_mode
    }

    async fn send(
        &self,
        chat: &str,
        msg: OutgoingMessage,
        quoted_id: Option<&str>,
    ) -> Result<SentMessage>;

    async fn read_message(&self, _chat: &str, _msg_id: &str, _sender: Option<&str>) -> Result<()> {
        Ok(())
    }

    async fn group_metadata(&self, chat: &str) -> Result<Option<GroupMetadata>>;

    async fn group_participants_update(
        &self,
        chat: &str,
        participants: &[String],
        action: GroupParticipantAction,
    ) -> Result<()>;

    async fn group_setting_update(&self, chat: &str, action: GroupSettingAction) -> Result<()>;

    async fn update_profile_picture(&self, target_jid: &str, image_bytes: &[u8]) -> Result<()>;

    async fn profile_picture_url(&self, _target_jid: &str) -> Result<Option<String>> {
        Ok(None)
    }

    async fn group_accept_invite(&self, code: &str) -> Result<String>;

    async fn group_get_invite_info(&self, code: &str) -> Result<Option<GroupMetadata>>;

    async fn lookup_pn_for_lid(&self, _lid: &str) -> Option<String> {
        None
    }

    async fn lookup_lid_for_pn(&self, _pn: &str) -> Option<String> {
        None
    }
}

/// Live WhatsApp Multi-Device bot backed natively by `naut21/bugleys-rs` (Baileys 7.3.0 in Rust).
pub struct LiveWhatsAppBot {
    sock: Arc<WASocket>,
    db: DatabaseManager,
    bot_name: String,
    is_subbot: bool,
    fallback_number: String,
    started_at: Instant,
    messages_in: AtomicU64,
    messages_out: AtomicU64,
    reconnects: AtomicU64,
}

impl LiveWhatsAppBot {
    pub fn new(
        sock: Arc<WASocket>,
        db: DatabaseManager,
        bot_name: String,
        is_subbot: bool,
        fallback_number: String,
    ) -> Self {
        Self {
            sock,
            db,
            bot_name,
            is_subbot,
            fallback_number,
            started_at: Instant::now(),
            messages_in: AtomicU64::new(0),
            messages_out: AtomicU64::new(0),
            reconnects: AtomicU64::new(0),
        }
    }

    pub fn sock(&self) -> &Arc<WASocket> {
        &self.sock
    }

    pub fn inc_in(&self) {
        self.messages_in.fetch_add(1, Ordering::Relaxed);
    }

    pub fn inc_reconnect(&self) {
        self.reconnects.fetch_add(1, Ordering::Relaxed);
    }

    fn convert_group_meta(meta: bugleys::GroupMetadata) -> GroupMetadata {
        let participants = meta
            .participants
            .into_iter()
            .map(|p| ParticipantInfo {
                id: p.id.clone(),
                jid: Some(p.id),
                phone_number: p.phone_number,
                pn: None,
                lid: p.lid,
                admin: p.admin,
            })
            .collect();
        GroupMetadata {
            id: meta.id,
            subject: meta.subject,
            desc: meta.desc,
            restrict: meta.restrict.unwrap_or(false),
            announce: meta.announce.unwrap_or(false),
            participants,
        }
    }
}

#[async_trait]
impl BotClient for LiveWhatsAppBot {
    fn is_subbot(&self) -> bool {
        self.is_subbot
    }

    fn number(&self) -> String {
        if let Ok(creds) = self.sock.creds.try_lock()
            && let Some(ref me) = creds.me
        {
            let digits = utils::only_digits(me.id.split(':').next().unwrap_or(&me.id));
            if !digits.is_empty() {
                return digits;
            }
        }
        self.fallback_number.clone()
    }

    fn lid(&self) -> Option<String> {
        self.sock
            .creds
            .try_lock()
            .ok()
            .and_then(|c| c.me.as_ref().and_then(|m| m.lid.clone()))
    }

    fn bot_name(&self) -> String {
        if let Ok(creds) = self.sock.creds.try_lock()
            && let Some(ref me) = creds.me
            && let Some(ref name) = me.name
            && !name.is_empty()
        {
            return name.clone();
        }
        self.bot_name.clone()
    }

    fn stats(&self) -> BotStats {
        BotStats {
            uptime_ms: self.started_at.elapsed().as_millis() as u64,
            messages_in: self.messages_in.load(Ordering::Relaxed),
            messages_out: self.messages_out.load(Ordering::Relaxed),
            reconnects: self.reconnects.load(Ordering::Relaxed),
        }
    }

    fn db(&self) -> &DatabaseManager {
        &self.db
    }

    async fn send(
        &self,
        chat: &str,
        msg: OutgoingMessage,
        quoted_id: Option<&str>,
    ) -> Result<SentMessage> {
        let sent_id = match msg {
            OutgoingMessage::Text { text, mentions } => {
                if mentions.is_empty() && quoted_id.is_none() {
                    self.sock
                        .send_text(chat, &text)
                        .await
                        .map_err(|e| anyhow::anyhow!("{e}"))?
                } else {
                    let proto_msg = proto::Message {
                        extended_text_message: Some(proto::ExtendedTextMessage {
                            text: Some(text),
                            ..Default::default()
                        }),
                        ..Default::default()
                    };
                    self.sock
                        .send_message(chat, proto_msg)
                        .await
                        .map_err(|e| anyhow::anyhow!("{e}"))?
                }
            }
            OutgoingMessage::Image {
                bytes,
                caption,
                mimetype,
                ..
            } => {
                let up = self
                    .sock
                    .upload_media(&bytes, "image")
                    .await
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                let proto_msg = proto::Message {
                    image_message: Some(proto::ImageMessage {
                        url: Some(up.url),
                        direct_path: Some(up.direct_path),
                        media_key: Some(up.media_key),
                        file_sha256: Some(up.file_sha256),
                        file_enc_sha256: Some(up.file_enc_sha256),
                        file_length: Some(up.file_length as u64),
                        mimetype: Some(mimetype),
                        caption,
                        ..Default::default()
                    }),
                    ..Default::default()
                };
                self.sock
                    .send_message(chat, proto_msg)
                    .await
                    .map_err(|e| anyhow::anyhow!("{e}"))?
            }
            OutgoingMessage::Video {
                bytes,
                caption,
                gif_playback,
                ..
            } => {
                let up = self
                    .sock
                    .upload_media(&bytes, "video")
                    .await
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                let proto_msg = proto::Message {
                    video_message: Some(proto::VideoMessage {
                        url: Some(up.url),
                        direct_path: Some(up.direct_path),
                        media_key: Some(up.media_key),
                        file_sha256: Some(up.file_sha256),
                        file_enc_sha256: Some(up.file_enc_sha256),
                        file_length: Some(up.file_length as u64),
                        mimetype: Some("video/mp4".to_string()),
                        caption,
                        gif_playback: Some(gif_playback),
                        ..Default::default()
                    }),
                    ..Default::default()
                };
                self.sock
                    .send_message(chat, proto_msg)
                    .await
                    .map_err(|e| anyhow::anyhow!("{e}"))?
            }
            OutgoingMessage::Audio {
                bytes,
                mimetype,
                ptt,
                ..
            } => {
                let up = self
                    .sock
                    .upload_media(&bytes, "audio")
                    .await
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                let proto_msg = proto::Message {
                    audio_message: Some(proto::AudioMessage {
                        url: Some(up.url),
                        direct_path: Some(up.direct_path),
                        media_key: Some(up.media_key),
                        file_sha256: Some(up.file_sha256),
                        file_enc_sha256: Some(up.file_enc_sha256),
                        file_length: Some(up.file_length as u64),
                        mimetype: Some(mimetype),
                        ptt: Some(ptt),
                        ..Default::default()
                    }),
                    ..Default::default()
                };
                self.sock
                    .send_message(chat, proto_msg)
                    .await
                    .map_err(|e| anyhow::anyhow!("{e}"))?
            }
            OutgoingMessage::Sticker { bytes, .. } => {
                let up = self
                    .sock
                    .upload_media(&bytes, "sticker")
                    .await
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                let proto_msg = proto::Message {
                    image_message: Some(proto::ImageMessage {
                        url: Some(up.url),
                        direct_path: Some(up.direct_path),
                        media_key: Some(up.media_key),
                        file_sha256: Some(up.file_sha256),
                        file_enc_sha256: Some(up.file_enc_sha256),
                        file_length: Some(up.file_length as u64),
                        mimetype: Some("image/webp".to_string()),
                        ..Default::default()
                    }),
                    ..Default::default()
                };
                self.sock
                    .send_message(chat, proto_msg)
                    .await
                    .map_err(|e| anyhow::anyhow!("{e}"))?
            }
            OutgoingMessage::Document {
                bytes,
                filename,
                mimetype,
                caption,
                ..
            } => {
                let up = self
                    .sock
                    .upload_media(&bytes, "document")
                    .await
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                let proto_msg = proto::Message {
                    document_message: Some(proto::DocumentMessage {
                        url: Some(up.url),
                        direct_path: Some(up.direct_path),
                        media_key: Some(up.media_key),
                        file_sha256: Some(up.file_sha256),
                        file_enc_sha256: Some(up.file_enc_sha256),
                        file_length: Some(up.file_length as u64),
                        mimetype: Some(mimetype),
                        file_name: Some(filename),
                        caption,
                        ..Default::default()
                    }),
                    ..Default::default()
                };
                self.sock
                    .send_message(chat, proto_msg)
                    .await
                    .map_err(|e| anyhow::anyhow!("{e}"))?
            }
            OutgoingMessage::React {
                emoji,
                target_id,
                target_sender,
                from_me,
            } => {
                let proto_msg = proto::Message {
                    reaction_message: Some(proto::ReactionMessage {
                        key: Some(proto::ProtoMessageKey {
                            remote_jid: Some(chat.to_string()),
                            from_me: Some(from_me),
                            id: Some(target_id),
                            participant: target_sender,
                        }),
                        text: Some(emoji),
                        sender_timestamp_ms: Some(chrono::Utc::now().timestamp_millis() as u64),
                    }),
                    ..Default::default()
                };
                self.sock
                    .send_message(chat, proto_msg)
                    .await
                    .map_err(|e| anyhow::anyhow!("{e}"))?
            }
            OutgoingMessage::Delete {
                target_id,
                target_sender,
                from_me,
            } => {
                let proto_msg = proto::Message {
                    protocol_message: Some(proto::ProtocolMessage {
                        key: Some(proto::ProtoMessageKey {
                            remote_jid: Some(chat.to_string()),
                            from_me: Some(from_me),
                            id: Some(target_id),
                            participant: target_sender,
                        }),
                        msg_type: Some(0), // REVOKE
                        ..Default::default()
                    }),
                    ..Default::default()
                };
                self.sock
                    .send_message(chat, proto_msg)
                    .await
                    .map_err(|e| anyhow::anyhow!("{e}"))?
            }
            OutgoingMessage::Interactive {
                header_image,
                body,
                footer,
                buttons,
                mentions,
            } => {
                let mut full_text = body;
                let links: Vec<String> = buttons
                    .iter()
                    .filter_map(|b| b.url.as_ref().map(|u| format!("• {}: {u}", b.text)))
                    .collect();
                if !links.is_empty() {
                    full_text.push_str("\n\n");
                    full_text.push_str(&links.join("\n"));
                }
                if let Some(f) = footer {
                    full_text.push_str(&format!("\n\n_{f}_"));
                }
                if let Some(bytes) = header_image {
                    return self
                        .send(
                            chat,
                            OutgoingMessage::Image {
                                bytes,
                                caption: Some(full_text),
                                mimetype: "image/jpeg".to_string(),
                                mentions,
                            },
                            quoted_id,
                        )
                        .await;
                }
                return self
                    .send(
                        chat,
                        OutgoingMessage::Text {
                            text: full_text,
                            mentions,
                        },
                        quoted_id,
                    )
                    .await;
            }
            OutgoingMessage::Album { items } => {
                let mut last = SentMessage {
                    id: utils::generate_bot_id(),
                    chat: chat.to_string(),
                };
                for (bytes, is_video, caption) in items {
                    let sub = if is_video {
                        OutgoingMessage::Video {
                            bytes,
                            caption,
                            gif_playback: false,
                            mentions: Vec::new(),
                        }
                    } else {
                        OutgoingMessage::Image {
                            bytes,
                            caption,
                            mimetype: "image/jpeg".to_string(),
                            mentions: Vec::new(),
                        }
                    };
                    last = self.send(chat, sub, quoted_id).await?;
                }
                return Ok(last);
            }
        };

        self.messages_out.fetch_add(1, Ordering::Relaxed);
        Ok(SentMessage {
            id: sent_id,
            chat: chat.to_string(),
        })
    }

    async fn read_message(&self, chat: &str, msg_id: &str, sender: Option<&str>) -> Result<()> {
        let receipt = build_receipt_node(chat, &[msg_id.to_string()], sender, Some("read"));
        let _ = self.sock.send_node(&receipt).await;
        Ok(())
    }

    async fn group_metadata(&self, chat: &str) -> Result<Option<GroupMetadata>> {
        let meta = self
            .sock
            .group_metadata(chat)
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(meta.map(Self::convert_group_meta))
    }

    async fn group_participants_update(
        &self,
        chat: &str,
        participants: &[String],
        action: GroupParticipantAction,
    ) -> Result<()> {
        let act = match action {
            GroupParticipantAction::Remove => BugleysParticipantAction::Remove,
            GroupParticipantAction::Promote => BugleysParticipantAction::Promote,
            GroupParticipantAction::Demote => BugleysParticipantAction::Demote,
        };
        let _ = self
            .sock
            .group_participants_update(chat, participants, act)
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(())
    }

    async fn group_setting_update(&self, chat: &str, action: GroupSettingAction) -> Result<()> {
        let setting = match action {
            GroupSettingAction::Open => BugleysGroupSetting::NotAnnouncement,
            GroupSettingAction::Close => BugleysGroupSetting::Announcement,
            GroupSettingAction::Lock => BugleysGroupSetting::Locked,
            GroupSettingAction::Unlock => BugleysGroupSetting::Unlocked,
        };
        let _ = self
            .sock
            .group_setting_update(chat, setting)
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(())
    }

    async fn update_profile_picture(&self, target_jid: &str, image_bytes: &[u8]) -> Result<()> {
        let tag = self.sock.generate_message_tag();
        let mut pic = BinaryNode::new("picture");
        pic.attrs.insert("type".to_string(), "image".to_string());
        pic.content = Some(BinaryNodeContent::Bytes(image_bytes.to_vec()));

        let mut iq = BinaryNode::new("iq");
        iq.attrs.insert("id".to_string(), tag);
        iq.attrs.insert("to".to_string(), target_jid.to_string());
        iq.attrs.insert("type".to_string(), "set".to_string());
        iq.attrs
            .insert("xmlns".to_string(), "w:profile:picture".to_string());
        iq.content = Some(BinaryNodeContent::Nodes(vec![pic]));

        let _ = self
            .sock
            .query(iq, Some(15_000))
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(())
    }

    async fn group_accept_invite(&self, code: &str) -> Result<String> {
        let tag = self.sock.generate_message_tag();
        let mut inv = BinaryNode::new("invite");
        inv.attrs.insert("code".to_string(), code.to_string());
        let mut iq = BinaryNode::new("iq");
        iq.attrs.insert("id".to_string(), tag);
        iq.attrs.insert("to".to_string(), "@g.us".to_string());
        iq.attrs.insert("type".to_string(), "set".to_string());
        iq.attrs.insert("xmlns".to_string(), "w:g2".to_string());
        iq.content = Some(BinaryNodeContent::Nodes(vec![inv]));

        let res = self
            .sock
            .query(iq, Some(15_000))
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(res
            .attrs
            .get("from")
            .cloned()
            .unwrap_or_else(|| format!("{code}@g.us")))
    }

    async fn group_get_invite_info(&self, code: &str) -> Result<Option<GroupMetadata>> {
        let tag = self.sock.generate_message_tag();
        let mut inv = BinaryNode::new("invite");
        inv.attrs.insert("code".to_string(), code.to_string());
        let mut iq = BinaryNode::new("iq");
        iq.attrs.insert("id".to_string(), tag);
        iq.attrs.insert("to".to_string(), "@g.us".to_string());
        iq.attrs.insert("type".to_string(), "get".to_string());
        iq.attrs.insert("xmlns".to_string(), "w:g2".to_string());
        iq.content = Some(BinaryNodeContent::Nodes(vec![inv]));

        let res = self
            .sock
            .query(iq, Some(15_000))
            .await
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(bugleys::socket::groups::extract_group_metadata(&res).map(Self::convert_group_meta))
    }

    async fn lookup_pn_for_lid(&self, lid: &str) -> Option<String> {
        self.sock.signal_repository.lid_mapping.get_pn_for_lid(lid)
    }

    async fn lookup_lid_for_pn(&self, pn: &str) -> Option<String> {
        self.sock.signal_repository.lid_mapping.get_lid_for_pn(pn)
    }
}

/// Recorded outbound action for deterministic automated equivalence tests.
#[derive(Debug, Clone)]
pub struct RecordedSend {
    pub chat: String,
    pub msg: OutgoingMessage,
    pub quoted_id: Option<String>,
}

/// Deterministic in-memory mock implementation of `BotClient` for automated testing.
pub struct MockBot {
    pub db: DatabaseManager,
    pub bot_name: String,
    pub number: String,
    pub is_subbot: bool,
    pub started_at: Instant,
    pub sent: Mutex<Vec<RecordedSend>>,
    pub groups: Mutex<HashMap<String, GroupMetadata>>,
    pub participant_ops: Mutex<Vec<(String, Vec<String>, GroupParticipantAction)>>,
    pub setting_ops: Mutex<Vec<(String, GroupSettingAction)>>,
    pub joined_invites: Mutex<Vec<String>>,
    pub profile_pics: Mutex<Vec<(String, usize)>>,
}

impl MockBot {
    pub fn new(db: DatabaseManager, number: &str, is_subbot: bool) -> Self {
        Self {
            db,
            bot_name: "ArcLight".to_string(),
            number: number.to_string(),
            is_subbot,
            started_at: Instant::now(),
            sent: Mutex::new(Vec::new()),
            groups: Mutex::new(HashMap::new()),
            participant_ops: Mutex::new(Vec::new()),
            setting_ops: Mutex::new(Vec::new()),
            joined_invites: Mutex::new(Vec::new()),
            profile_pics: Mutex::new(Vec::new()),
        }
    }

    pub fn set_group(&self, meta: GroupMetadata) {
        self.groups
            .lock()
            .expect("mock groups")
            .insert(meta.id.clone(), meta);
    }

    pub fn take_sent(&self) -> Vec<RecordedSend> {
        std::mem::take(&mut *self.sent.lock().expect("mock sent"))
    }

    pub fn sent_texts(&self) -> Vec<String> {
        self.sent
            .lock()
            .expect("mock sent")
            .iter()
            .filter_map(|s| match &s.msg {
                OutgoingMessage::Text { text, .. } => Some(text.clone()),
                OutgoingMessage::Interactive { body, .. } => Some(body.clone()),
                OutgoingMessage::Image { caption, .. } => caption.clone(),
                _ => None,
            })
            .collect()
    }
}

#[async_trait]
impl BotClient for MockBot {
    fn is_subbot(&self) -> bool {
        self.is_subbot
    }

    fn number(&self) -> String {
        self.number.clone()
    }

    fn bot_name(&self) -> String {
        self.bot_name.clone()
    }

    fn stats(&self) -> BotStats {
        BotStats {
            uptime_ms: self.started_at.elapsed().as_millis() as u64,
            messages_in: 0,
            messages_out: self.sent.lock().expect("mock sent").len() as u64,
            reconnects: 0,
        }
    }

    fn db(&self) -> &DatabaseManager {
        &self.db
    }

    async fn send(
        &self,
        chat: &str,
        msg: OutgoingMessage,
        quoted_id: Option<&str>,
    ) -> Result<SentMessage> {
        let id = utils::generate_bot_id();
        self.sent.lock().expect("mock sent").push(RecordedSend {
            chat: chat.to_string(),
            msg,
            quoted_id: quoted_id.map(str::to_string),
        });
        Ok(SentMessage {
            id,
            chat: chat.to_string(),
        })
    }

    async fn group_metadata(&self, chat: &str) -> Result<Option<GroupMetadata>> {
        Ok(self.groups.lock().expect("mock groups").get(chat).cloned())
    }

    async fn group_participants_update(
        &self,
        chat: &str,
        participants: &[String],
        action: GroupParticipantAction,
    ) -> Result<()> {
        self.participant_ops.lock().expect("mock ops").push((
            chat.to_string(),
            participants.to_vec(),
            action,
        ));
        Ok(())
    }

    async fn group_setting_update(&self, chat: &str, action: GroupSettingAction) -> Result<()> {
        self.setting_ops
            .lock()
            .expect("mock settings")
            .push((chat.to_string(), action));
        Ok(())
    }

    async fn update_profile_picture(&self, target_jid: &str, image_bytes: &[u8]) -> Result<()> {
        self.profile_pics
            .lock()
            .expect("mock pics")
            .push((target_jid.to_string(), image_bytes.len()));
        Ok(())
    }

    async fn group_accept_invite(&self, code: &str) -> Result<String> {
        self.joined_invites
            .lock()
            .expect("mock invites")
            .push(code.to_string());
        Ok(format!("{code}@g.us"))
    }

    async fn group_get_invite_info(&self, code: &str) -> Result<Option<GroupMetadata>> {
        Ok(Some(GroupMetadata {
            id: format!("{code}@g.us"),
            subject: format!("Grupo {code}"),
            ..Default::default()
        }))
    }
}
