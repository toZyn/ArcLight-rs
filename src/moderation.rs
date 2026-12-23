use std::sync::Arc;

use crate::bot::{BotClient, GroupParticipantAction, OutgoingMessage};
use crate::config::Config;
use crate::db::{DatabaseManager, GroupSettings};
use crate::personalities::resolve_personality;
use crate::serializer::SerializedMessage;
use crate::utils;

pub async fn apply_punishment(
    m: &SerializedMessage,
    bot: &Arc<dyn BotClient>,
    db: &DatabaseManager,
    config: &Config,
    group: &GroupSettings,
    reason: &str,
) {
    let personality = resolve_personality(group.personality.as_deref(), "antilink", config);
    let e1 = personality.emoji("🍙");
    let e2 = personality.emoji("🌳");
    let e3 = personality.emoji("🍁");

    let candidates: Vec<String> = [
        Some(m.sender.as_str()),
        Some(m.sender_jid.as_str()),
        m.sender_lid.as_deref(),
        Some(m.raw.sender.as_str()),
        m.raw.sender_alt.as_deref(),
    ]
    .into_iter()
    .flatten()
    .filter(|s| !s.is_empty())
    .map(utils::normalize_jid)
    .collect();

    let participants = m
        .group_metadata
        .as_ref()
        .map(|g| g.participants.as_slice())
        .unwrap_or(&[]);

    let part = participants.iter().find(|p| {
        p.raw_ids()
            .into_iter()
            .any(|id| candidates.contains(&utils::normalize_jid(id)))
    });

    let kick_id = part
        .map(|p| p.id.clone())
        .unwrap_or_else(|| m.sender.clone());
    let mention_id = utils::normalize_jid(&kick_id);
    let tag = format!("@{}", mention_id.split('@').next().unwrap_or(""));

    if group.advertencias {
        let mut count = 0u32;
        db.update_group(&m.chat, |g| {
            let next = g.warnings.get(&m.sender).copied().unwrap_or(0) + 1;
            count = next;
            if next > 3 {
                g.warnings.remove(&m.sender);
            } else {
                g.warnings.insert(m.sender.clone(), next);
            }
        });

        if count > 3 {
            let _ = bot
                .send(
                    &m.chat,
                    OutgoingMessage::text_with_mentions(
                        format!(
                            "{e1} {tag} superaste las *3* advertencias por `{reason}`\n> _Fuiste expulsado del grupo_ {e3}"
                        ),
                        vec![mention_id],
                    ),
                    None,
                )
                .await;
            let _ = bot
                .group_participants_update(&m.chat, &[kick_id], GroupParticipantAction::Remove)
                .await;
            return;
        }

        let _ = bot
            .send(
                &m.chat,
                OutgoingMessage::text_with_mentions(
                    format!(
                        "{e2} {tag} esta es tu advertencia *#{count}* por `{reason}`\n> _Al superar las *3* advertencias serás expulsado del grupo_ {e3}"
                    ),
                    vec![mention_id],
                ),
                None,
            )
            .await;
        return;
    }

    let _ = bot
        .send(
            &m.chat,
            OutgoingMessage::text_with_mentions(
                format!("{e1} {tag} fuiste expulsado por `{reason}` {e3}"),
                vec![mention_id],
            ),
            None,
        )
        .await;
    let _ = bot
        .group_participants_update(&m.chat, &[kick_id], GroupParticipantAction::Remove)
        .await;
}
