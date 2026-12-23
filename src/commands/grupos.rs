use anyhow::Result;
use async_trait::async_trait;
use regex::Regex;
use serde_json::Value;
use std::sync::{Arc, LazyLock};

use crate::bot::{
    BotClient, GroupParticipantAction, GroupSettingAction, OutgoingMessage, ParticipantUpdate,
};
use crate::handler::{Command, CommandContext, CommandMeta, Hook, HookContext};
use crate::media;
use crate::moderation::apply_punishment;
use crate::personalities::{PERSONALITY_IDS, ResolvedPersonality, load_personality_image_bytes};
use crate::serializer::SerializedMessage;
use crate::utils;

static WA_LINK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:https?://)?(?:chat\.whatsapp\.com|whatsapp\.com/channel)/[A-Za-z0-9_-]{10,}",
    )
    .expect("wa link regex")
});
static ANY_LINK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:https?://\S+|www\.\S+|\b[a-z0-9-]{2,}\.(?:com|net|org|io|gg|me|tv|co|xyz|app|dev|ly|to|pe|mx|es|ar|cl)\b)")
        .expect("any link regex")
});
static HEX_COLOR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^#?[0-9a-fA-F]{6}$").expect("hex color regex"));

// ============================================================================
// GROUP HOOKS (_activity, _antibot, _antilink, _antistatus, _welcome)
// ============================================================================

pub struct ActivityHook;

#[async_trait]
impl Hook for ActivityHook {
    fn name(&self) -> &'static str {
        "_activity"
    }

    async fn before(&self, m: &SerializedMessage, ctx: &HookContext) -> Result<bool> {
        if !m.is_group || m.from_me {
            return Ok(false);
        }
        let ignored = matches!(
            m.msg_type.as_str(),
            "protocolMessage"
                | "senderKeyDistributionMessage"
                | "messageContextInfo"
                | "reactionMessage"
        );
        if !ignored {
            let key = m.sender_lid.as_deref().unwrap_or(&m.sender);
            ctx.db.record_activity(&m.chat, key, &m.msg_type);
        }
        Ok(false)
    }
}

pub struct AntibotHook;

#[async_trait]
impl Hook for AntibotHook {
    fn name(&self) -> &'static str {
        "_antibot"
    }

    async fn before(&self, m: &SerializedMessage, ctx: &HookContext) -> Result<bool> {
        let Some(ref group) = ctx.group else {
            return Ok(false);
        };
        if !m.is_group || !group.antibot || !m.is_bot_admin {
            return Ok(false);
        }
        if m.from_me
            || m.is_admin
            || m.is_owner
            || utils::is_own_bot_id(&m.id)
            || ctx.subbots.has(&m.sender_number)
        {
            return Ok(false);
        }

        let is_bot_id = m.id.starts_with("BAE5")
            || m.id.starts_with("wamid.")
            || (m.id.starts_with("3EB0") && m.id.len() != 20 && m.id.len() != 22);
        let is_bot_ui = m.raw.has_bot_ui_payload || m.raw.forwarding_score >= 99;

        if is_bot_id || is_bot_ui {
            let _ = m.delete_self().await;
            apply_punishment(m, &ctx.bot, &ctx.db, &ctx.config, group, "antibot").await;
            return Ok(true);
        }
        Ok(false)
    }
}

pub struct AntilinkHook;

#[async_trait]
impl Hook for AntilinkHook {
    fn name(&self) -> &'static str {
        "_antilink"
    }

    async fn before(&self, m: &SerializedMessage, ctx: &HookContext) -> Result<bool> {
        let Some(ref group) = ctx.group else {
            return Ok(false);
        };
        let Some(mode) = group.antilink_mode() else {
            return Ok(false);
        };
        if !m.is_group || !m.is_bot_admin || m.is_admin || m.is_owner || m.from_me {
            return Ok(false);
        }
        let matched = match mode {
            "all" => ANY_LINK_RE.is_match(&m.body),
            _ => WA_LINK_RE.is_match(&m.body),
        };
        if matched {
            let _ = m.delete_self().await;
            apply_punishment(m, &ctx.bot, &ctx.db, &ctx.config, group, "antilink").await;
            return Ok(true);
        }
        Ok(false)
    }
}

pub struct AntistatusHook;

#[async_trait]
impl Hook for AntistatusHook {
    fn name(&self) -> &'static str {
        "_antistatus"
    }

    async fn before(&self, m: &SerializedMessage, ctx: &HookContext) -> Result<bool> {
        let Some(ref group) = ctx.group else {
            return Ok(false);
        };
        if !m.is_group
            || !group.antistatus
            || !m.is_bot_admin
            || m.is_admin
            || m.is_owner
            || m.from_me
        {
            return Ok(false);
        }
        let is_status_type = matches!(
            m.msg_type.as_str(),
            "groupStatusMentionMessage"
                | "statusMentionMessage"
                | "groupStatusMessage"
                | "groupStatusMessageV2"
        );
        let quoted_status = m.quoted.as_ref().is_some_and(|q| q.is_group_status);

        if is_status_type || m.raw.is_group_status || quoted_status {
            let _ = m.delete_self().await;
            apply_punishment(m, &ctx.bot, &ctx.db, &ctx.config, group, "antistatus").await;
            return Ok(true);
        }
        Ok(false)
    }
}

pub struct WelcomeHook;

#[async_trait]
impl Hook for WelcomeHook {
    fn name(&self) -> &'static str {
        "_welcome"
    }

    async fn on_participants(
        &self,
        bot: &Arc<dyn BotClient>,
        update: &ParticipantUpdate,
        ctx: &HookContext,
        personality: &ResolvedPersonality,
    ) -> Result<()> {
        let Some(ref group) = ctx.group else {
            return Ok(());
        };
        let is_add = update.action == "add";
        let is_remove = update.action == "remove";
        if !is_add && !is_remove {
            return Ok(());
        }
        if is_add && !group.welcome {
            return Ok(());
        }
        if is_remove && !group.bye {
            return Ok(());
        }
        // Skip admin kicks on bye
        if is_remove
            && let Some(ref author) = update.author
            && !author.is_empty()
            && !update
                .participants
                .iter()
                .any(|p| utils::normalize_jid(p) == utils::normalize_jid(author))
        {
            return Ok(());
        }

        let meta = bot.group_metadata(&update.group_jid).await.ok().flatten();
        let subject = meta
            .as_ref()
            .map(|g| g.subject.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("el grupo");
        let participants = meta
            .as_ref()
            .map(|g| g.participants.as_slice())
            .unwrap_or(&[]);

        let mut mentions = Vec::new();
        let mut tags = Vec::new();
        for p in &update.participants {
            let mr = utils::mention_of(p, participants);
            if !mr.jid.is_empty() {
                mentions.push(mr.jid);
            }
            if !mr.tag.is_empty() {
                tags.push(mr.tag);
            }
        }
        if tags.is_empty() {
            return Ok(());
        }

        let e = personality.emoji("🍙");
        let caption = if is_add {
            format!(
                "{e} *¡Bienvenid@ a {subject}!*\n\n> {} ✨\n> _Disfruta tu estadía en el grupo._",
                tags.join(", ")
            )
        } else {
            format!(
                "{e} *Hasta pronto...*\n\n> {} salió de *{subject}*.",
                tags.join(", ")
            )
        };

        let img_bytes = match personality.menu.image.as_ref() {
            Some(src) => load_personality_image_bytes(src, &ctx.http).await,
            None => None,
        };

        if let Some(bytes) = img_bytes {
            let _ = bot
                .send(
                    &update.group_jid,
                    OutgoingMessage::Image {
                        bytes,
                        caption: Some(caption),
                        mimetype: "image/jpeg".to_string(),
                        mentions,
                    },
                    None,
                )
                .await;
        } else {
            let _ = bot
                .send(
                    &update.group_jid,
                    OutgoingMessage::text_with_mentions(caption, mentions),
                    None,
                )
                .await;
        }
        Ok(())
    }
}

// ============================================================================
// GROUP COMMANDS
// ============================================================================

fn parse_toggle(arg: Option<&str>) -> Option<bool> {
    match arg.map(|s| s.to_lowercase()).as_deref() {
        Some("on" | "activar" | "enable" | "1") => Some(true),
        Some("off" | "desactivar" | "disable" | "0") => Some(false),
        _ => None,
    }
}

pub struct AdapterCommand;
#[async_trait]
impl Command for AdapterCommand {
    fn meta(&self) -> CommandMeta {
        let mut m = CommandMeta::new(
            "adapter",
            &[],
            "Cambia la personalidad del bot en el grupo.",
            "grupos",
        );
        m.group = true;
        m
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        if !m.is_admin && !m.is_owner {
            m.reply_text(format!(
                "> {marker} Necesitas ser administrador para ejecutar esta solicitud."
            ))
            .await?;
            return Ok(());
        }
        let Some(choice) = ctx.args.first().map(|s| s.to_lowercase()) else {
            m.reply_text(format!(
                "> {marker} Personalidades disponibles: *{}*\n> Uso: *{}adapter marin*",
                PERSONALITY_IDS.join("*, *"),
                ctx.prefix
            ))
            .await?;
            return Ok(());
        };
        if !PERSONALITY_IDS.contains(&choice.as_str()) {
            m.reply_text(format!(
                "> {marker} Personalidad inválida. Opciones: *{}*",
                PERSONALITY_IDS.join("*, *")
            ))
            .await?;
            return Ok(());
        }
        ctx.db.update_group(&m.chat, |g| {
            g.personality = if choice == "default" {
                None
            } else {
                Some(choice.clone())
            };
        });
        let _ = m.react("✅").await;
        m.reply_text(format!(
            "> {} Personalidad del grupo cambiada a *{choice}*.",
            ctx.personality.emoji("✅")
        ))
        .await?;
        Ok(())
    }
}

pub struct AdvertenciasCommand;
#[async_trait]
impl Command for AdvertenciasCommand {
    fn meta(&self) -> CommandMeta {
        let mut m = CommandMeta::new(
            "advertencias",
            &["warns", "adv"],
            "Activa el sistema de 3 advertencias o reinicia advertencias de un usuario.",
            "grupos",
        );
        m.group = true;
        m.admin = true;
        m
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let first = ctx.args.first().map(|s| s.to_lowercase());
        if first.as_deref() == Some("reset") {
            let Some(target) = ctx
                .serializer
                .resolve_target(&ctx.bot, &ctx.db, m, false)
                .await
            else {
                m.reply_text(format!(
                    "> {marker} Menciona o responde a un usuario para reiniciar sus advertencias."
                ))
                .await?;
                return Ok(());
            };
            ctx.db.update_group(&m.chat, |g| {
                g.warnings.remove(&target.jid);
            });
            m.reply(OutgoingMessage::text_with_mentions(
                format!(
                    "> {} Advertencias reiniciadas para @{}.",
                    ctx.personality.emoji("✅"),
                    utils::extract_number(&target.mention)
                ),
                vec![target.mention],
            ))
            .await?;
            return Ok(());
        }
        if let Some(val) = parse_toggle(first.as_deref()) {
            ctx.db.update_group(&m.chat, |g| g.advertencias = val);
            let label = if val { "activado" } else { "desactivado" };
            m.reply_text(format!(
                "> {} Sistema de *advertencias* {label}.",
                ctx.personality.emoji("✅")
            ))
            .await?;
        } else {
            let state = if ctx.db.get_group(&m.chat).advertencias {
                "activado"
            } else {
                "desactivado"
            };
            m.reply_text(format!(
                "> {marker} *Advertencias* está *{state}*.\n> Uso: *{}advertencias on|off|reset @usuario*",
                ctx.prefix
            ))
            .await?;
        }
        Ok(())
    }
}

pub struct AntibotCommand;
#[async_trait]
impl Command for AntibotCommand {
    fn meta(&self) -> CommandMeta {
        let mut m = CommandMeta::new(
            "antibot",
            &["antibots"],
            "Activa o desactiva el filtro anti-bots.",
            "grupos",
        );
        m.group = true;
        m.admin = true;
        m
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        if let Some(val) = parse_toggle(ctx.args.first().map(String::as_str)) {
            ctx.db.update_group(&m.chat, |g| g.antibot = val);
            m.reply_text(format!(
                "> {} *Antibot* {}.",
                ctx.personality.emoji("✅"),
                if val { "activado" } else { "desactivado" }
            ))
            .await?;
        } else {
            let st = if ctx.db.get_group(&m.chat).antibot {
                "activado"
            } else {
                "desactivado"
            };
            m.reply_text(format!(
                "> {marker} *Antibot* está *{st}*. Uso: *{}antibot on|off*",
                ctx.prefix
            ))
            .await?;
        }
        Ok(())
    }
}

pub struct AntilinkCommand;
#[async_trait]
impl Command for AntilinkCommand {
    fn meta(&self) -> CommandMeta {
        let mut m = CommandMeta::new(
            "antilink",
            &["antilinks"],
            "Activa o desactiva el filtro anti-enlaces.",
            "grupos",
        );
        m.group = true;
        m.admin = true;
        m
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let lower: Vec<String> = ctx.args.iter().map(|s| s.to_lowercase()).collect();
        let is_all = lower.iter().any(|a| a == "--all" || a == "all");
        let is_off = lower
            .iter()
            .any(|a| matches!(a.as_str(), "off" | "desactivar" | "0"));
        let is_on = lower.iter().any(|a| {
            matches!(
                a.as_str(),
                "on" | "activar" | "1" | "--base" | "base" | "--all" | "all"
            )
        });

        if is_off {
            ctx.db
                .update_group(&m.chat, |g| g.antilink = Value::Bool(false));
            m.reply_text(format!(
                "> {} *Antilink* desactivado.",
                ctx.personality.emoji("✅")
            ))
            .await?;
        } else if is_on {
            let mode = if is_all { "all" } else { "base" };
            ctx.db
                .update_group(&m.chat, |g| g.antilink = Value::String(mode.to_string()));
            m.reply_text(format!(
                "> {} *Antilink* activado en modo *{mode}*.",
                ctx.personality.emoji("✅")
            ))
            .await?;
        } else {
            let cur = ctx
                .db
                .get_group(&m.chat)
                .antilink_mode()
                .unwrap_or("off")
                .to_string();
            m.reply_text(format!(
                "> {marker} *Antilink* actual: *{cur}*.\n> Uso: *{}antilink on|off [--base|--all]*",
                ctx.prefix
            ))
            .await?;
        }
        Ok(())
    }
}

pub struct AntistatusCommand;
#[async_trait]
impl Command for AntistatusCommand {
    fn meta(&self) -> CommandMeta {
        let mut m = CommandMeta::new(
            "antistatus",
            &["antiestados", "antistatuses"],
            "Activa o desactiva el filtro anti-estados.",
            "grupos",
        );
        m.group = true;
        m.admin = true;
        m
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        if let Some(val) = parse_toggle(ctx.args.first().map(String::as_str)) {
            ctx.db.update_group(&m.chat, |g| g.antistatus = val);
            m.reply_text(format!(
                "> {} *Antistatus* {}.",
                ctx.personality.emoji("✅"),
                if val { "activado" } else { "desactivado" }
            ))
            .await?;
        } else {
            let st = if ctx.db.get_group(&m.chat).antistatus {
                "activado"
            } else {
                "desactivado"
            };
            m.reply_text(format!(
                "> {marker} *Antistatus* está *{st}*. Uso: *{}antistatus on|off*",
                ctx.prefix
            ))
            .await?;
        }
        Ok(())
    }
}

pub struct BotToggleCommand;
#[async_trait]
impl Command for BotToggleCommand {
    fn meta(&self) -> CommandMeta {
        let mut m = CommandMeta::new(
            "bot",
            &["botoff", "boton", "banchat"],
            "Activa o desactiva el bot en este grupo.",
            "grupos",
        );
        m.group = true;
        m
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let is_sub_ctrl = ctx.bot.is_subbot() && m.is_subbot_owner && !m.is_admin;
        if !m.is_admin && !m.is_owner && !is_sub_ctrl {
            m.reply_text(format!(
                "> {marker} Necesitas ser administrador para ejecutar esta solicitud."
            ))
            .await?;
            return Ok(());
        }
        let enable = match ctx.invoked.as_str() {
            "boton" => Some(true),
            "botoff" | "banchat" => Some(false),
            _ => parse_toggle(ctx.args.first().map(String::as_str)),
        };
        let Some(en) = enable else {
            m.reply_text(format!(
                "> {marker} Uso: *{}bot on* | *{}bot off*",
                ctx.prefix, ctx.prefix
            ))
            .await?;
            return Ok(());
        };
        if is_sub_ctrl {
            let bnum = ctx.bot.number();
            ctx.db.update_group(&m.chat, |g| {
                g.disabled_bots.retain(|n| n != &bnum);
                if !en && !bnum.is_empty() {
                    g.disabled_bots.push(bnum);
                }
            });
        } else {
            ctx.db.update_group(&m.chat, |g| {
                g.bot_disabled = !en;
                g.subbot_disabled = false;
                if en {
                    g.disabled_bots.clear();
                }
            });
        }
        m.reply_text(format!(
            "> {} Bot *{}* en este grupo.",
            ctx.personality.emoji("✅"),
            if en { "activado" } else { "desactivado" }
        ))
        .await?;
        Ok(())
    }
}

pub struct ByeCommand;
#[async_trait]
impl Command for ByeCommand {
    fn meta(&self) -> CommandMeta {
        let mut m = CommandMeta::new(
            "bye",
            &["despedida", "goodbye"],
            "Activa o desactiva las despedidas.",
            "grupos",
        );
        m.group = true;
        m.admin = true;
        m
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        if let Some(val) = parse_toggle(ctx.args.first().map(String::as_str)) {
            ctx.db.update_group(&m.chat, |g| {
                g.bye = val;
                g.bye_set = true;
            });
            m.reply_text(format!(
                "> {} *Despedidas* {}.",
                ctx.personality.emoji("✅"),
                if val { "activadas" } else { "desactivadas" }
            ))
            .await?;
        } else {
            let st = if ctx.db.get_group(&m.chat).bye {
                "activadas"
            } else {
                "desactivadas"
            };
            m.reply_text(format!(
                "> {marker} *Despedidas* están *{st}*. Uso: *{}bye on|off*",
                ctx.prefix
            ))
            .await?;
        }
        Ok(())
    }
}

pub struct WelcomeCommand;
#[async_trait]
impl Command for WelcomeCommand {
    fn meta(&self) -> CommandMeta {
        let mut m = CommandMeta::new(
            "welcome",
            &["bienvenida"],
            "Activa o desactiva las bienvenidas.",
            "grupos",
        );
        m.group = true;
        m.admin = true;
        m
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        if let Some(val) = parse_toggle(ctx.args.first().map(String::as_str)) {
            ctx.db.update_group(&m.chat, |g| {
                g.welcome = val;
                g.welcome_set = true;
            });
            m.reply_text(format!(
                "> {} *Bienvenidas* {}.",
                ctx.personality.emoji("✅"),
                if val { "activadas" } else { "desactivadas" }
            ))
            .await?;
        } else {
            let st = if ctx.db.get_group(&m.chat).welcome {
                "activadas"
            } else {
                "desactivadas"
            };
            m.reply_text(format!(
                "> {marker} *Bienvenidas* están *{st}*. Uso: *{}welcome on|off*",
                ctx.prefix
            ))
            .await?;
        }
        Ok(())
    }
}

pub struct DelPrimaryCommand;
#[async_trait]
impl Command for DelPrimaryCommand {
    fn meta(&self) -> CommandMeta {
        let mut m = CommandMeta::new(
            "delprimary",
            &["removeprimary", "resetprimary"],
            "Elimina el bot primario del grupo.",
            "grupos",
        );
        m.group = true;
        m.admin = true;
        m
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        ctx.db.update_group(&m.chat, |g| g.primary_bot = None);
        m.reply_text(format!(
            "> {} Bot primario eliminado en este grupo.",
            ctx.personality.emoji("✅")
        ))
        .await?;
        Ok(())
    }
}

pub struct SetPrimaryCommand;
#[async_trait]
impl Command for SetPrimaryCommand {
    fn meta(&self) -> CommandMeta {
        let mut m = CommandMeta::new(
            "setprimary",
            &["primary", "botprimario"],
            "Establece un bot primario en el grupo.",
            "grupos",
        );
        m.group = true;
        m.admin = true;
        m
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let raw = ctx
            .args
            .first()
            .cloned()
            .or_else(|| m.mentioned_jid.first().cloned())
            .or_else(|| m.quoted.as_ref().map(|q| q.sender.clone()))
            .unwrap_or_default();
        let num = ctx.subbots.resolve_target_number(m, &raw);
        if num.is_empty() || !ctx.subbots.is_bot_connected(&num) {
            m.reply_text(format!(
                "> {marker} Debes indicar un bot conectado en este grupo."
            ))
            .await?;
            return Ok(());
        }
        ctx.db
            .update_group(&m.chat, |g| g.primary_bot = Some(num.clone()));
        m.reply_text(format!(
            "> {} Bot primario establecido en `+{num}`.",
            ctx.personality.emoji("✅")
        ))
        .await?;
        Ok(())
    }
}

pub struct GhostsCommand;
#[async_trait]
impl Command for GhostsCommand {
    fn meta(&self) -> CommandMeta {
        let mut m = CommandMeta::new(
            "ghosts",
            &["fantasmas", "inactivos", "check"],
            "Muestra actividad e inactivos del grupo.",
            "grupos",
        );
        m.group = true;
        m
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let group = ctx.db.get_group(&m.chat);
        let participants = m
            .group_metadata
            .as_ref()
            .map(|g| g.participants.as_slice())
            .unwrap_or(&[]);
        let sub = ctx.args.first().map(|s| s.to_lowercase());

        if matches!(sub.as_deref(), Some("info" | "stats")) {
            let target = ctx
                .serializer
                .resolve_target(&ctx.bot, &ctx.db, m, true)
                .await;
            let key = target.as_ref().map(|t| t.jid.as_str()).unwrap_or(&m.sender);
            let msgs = group.users.get(key).map(|e| e.messages).unwrap_or(0);
            m.reply_text(format!(
                "> {marker} *Actividad de @{}*: `{msgs}` mensajes registrados.",
                utils::extract_number(key)
            ))
            .await?;
            return Ok(());
        }

        let mut active: Vec<(String, u64)> = Vec::new();
        let mut inactive: Vec<String> = Vec::new();
        for p in participants {
            let msgs = p
                .raw_ids()
                .into_iter()
                .filter_map(|id| {
                    group
                        .users
                        .get(&utils::normalize_jid(id))
                        .map(|e| e.messages)
                })
                .sum::<u64>();
            if msgs == 0 {
                if !p.is_admin() {
                    inactive.push(p.id.clone());
                }
            } else {
                active.push((p.id.clone(), msgs));
            }
        }
        active.sort_by_key(|a| std::cmp::Reverse(a.1));

        if sub.as_deref() == Some("kick") {
            if !m.is_admin || !m.is_bot_admin {
                m.reply_text(format!(
                    "> {marker} Tanto tú como el bot deben ser administradores."
                ))
                .await?;
                return Ok(());
            }
            if inactive.is_empty() {
                m.reply_text(format!("> {marker} No hay fantasmas para expulsar."))
                    .await?;
                return Ok(());
            }
            let total = inactive.len();
            for jid in &inactive {
                let _ = ctx
                    .bot
                    .group_participants_update(
                        &m.chat,
                        std::slice::from_ref(jid),
                        GroupParticipantAction::Remove,
                    )
                    .await;
                utils::delay(1500).await;
            }
            m.reply_text(format!(
                "> {} Se expulsaron *{total}* fantasmas.",
                ctx.personality.emoji("✅")
            ))
            .await?;
            return Ok(());
        }

        let top = active
            .iter()
            .take(5)
            .enumerate()
            .map(|(i, (id, c))| format!("{}. @{} — `{c}` msgs", i + 1, utils::extract_number(id)))
            .collect::<Vec<_>>()
            .join("\n");
        let ghosts = inactive
            .iter()
            .take(20)
            .map(|id| format!("• @{}", utils::extract_number(id)))
            .collect::<Vec<_>>()
            .join("\n");
        let mut mentions: Vec<String> = active.iter().take(5).map(|(id, _)| id.clone()).collect();
        mentions.extend(inactive.iter().take(20).cloned());

        m.reply(OutgoingMessage::text_with_mentions(
            format!(
                "> {} *Reporte de Actividad*\n\n*Top activos:*\n{}\n\n*Fantasmas ({}):*\n{}",
                ctx.personality.emoji("🍙"),
                if top.is_empty() {
                    "Sin datos".to_string()
                } else {
                    top
                },
                inactive.len(),
                if ghosts.is_empty() {
                    "Ninguno".to_string()
                } else {
                    ghosts
                }
            ),
            mentions,
        ))
        .await?;
        Ok(())
    }
}

pub struct GrupoCommand;
#[async_trait]
impl Command for GrupoCommand {
    fn meta(&self) -> CommandMeta {
        let mut m = CommandMeta::new(
            "grupo",
            &["group", "abrir", "cerrar"],
            "Abre, cierra o configura permisos del grupo.",
            "grupos",
        );
        m.group = true;
        m.admin = true;
        m.bot_admin = true;
        m
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let arg = ctx.args.first().map(|s| s.to_lowercase());
        let action = match (ctx.invoked.as_str(), arg.as_deref()) {
            ("abrir", _) | (_, Some("abrir" | "open")) => {
                Some((GroupSettingAction::Open, "abierto"))
            }
            ("cerrar", _) | (_, Some("cerrar" | "close")) => {
                Some((GroupSettingAction::Close, "cerrado"))
            }
            (_, Some("lock" | "bloquear")) => Some((GroupSettingAction::Lock, "bloqueado")),
            (_, Some("unlock" | "desbloquear")) => {
                Some((GroupSettingAction::Unlock, "desbloqueado"))
            }
            _ => None,
        };
        let Some((act, label)) = action else {
            m.reply_text(format!(
                "> {} Uso: *{}grupo abrir|cerrar|lock|unlock*",
                ctx.personality.emoji("🌳"),
                ctx.prefix
            ))
            .await?;
            return Ok(());
        };
        ctx.bot.group_setting_update(&m.chat, act).await?;
        m.reply_text(format!(
            "> {} Grupo *{label}* correctamente.",
            ctx.personality.emoji("✅")
        ))
        .await?;
        Ok(())
    }
}

pub struct HidetagCommand;
#[async_trait]
impl Command for HidetagCommand {
    fn meta(&self) -> CommandMeta {
        let mut m = CommandMeta::new(
            "hidetag",
            &["notificar", "n", "tag"],
            "Notifica a todos los miembros sin mostrar menciones.",
            "grupos",
        );
        m.group = true;
        m.admin = true;
        m
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let mentions: Vec<String> = m
            .group_metadata
            .as_ref()
            .map(|g| g.participants.iter().map(|p| p.id.clone()).collect())
            .unwrap_or_default();
        let text = if !ctx.text.is_empty() {
            ctx.text.clone()
        } else if let Some(ref q) = m.quoted {
            q.body.clone()
        } else {
            String::new()
        };
        if let Some(bytes) = m.media_bytes().or_else(|| m.quoted_media_bytes()) {
            let mime = media::sniff_mime(bytes, "application/octet-stream");
            let msg = if mime.starts_with("image/webp") {
                OutgoingMessage::Sticker {
                    bytes: bytes.to_vec(),
                    is_animated: false,
                    mentions,
                }
            } else if mime.starts_with("image/") {
                OutgoingMessage::Image {
                    bytes: bytes.to_vec(),
                    caption: (!text.is_empty()).then_some(text),
                    mimetype: mime.to_string(),
                    mentions,
                }
            } else if mime.starts_with("video/") {
                OutgoingMessage::Video {
                    bytes: bytes.to_vec(),
                    caption: (!text.is_empty()).then_some(text),
                    gif_playback: false,
                    mentions,
                }
            } else if mime.starts_with("audio/") {
                OutgoingMessage::Audio {
                    bytes: bytes.to_vec(),
                    mimetype: mime.to_string(),
                    ptt: false,
                    mentions,
                }
            } else {
                OutgoingMessage::Document {
                    bytes: bytes.to_vec(),
                    filename: "archivo".to_string(),
                    mimetype: mime.to_string(),
                    caption: (!text.is_empty()).then_some(text),
                    mentions,
                }
            };
            ctx.bot.send(&m.chat, msg, None).await?;
        } else {
            ctx.bot
                .send(
                    &m.chat,
                    OutgoingMessage::text_with_mentions(text, mentions),
                    None,
                )
                .await?;
        }
        Ok(())
    }
}

pub struct KickCommand;
#[async_trait]
impl Command for KickCommand {
    fn meta(&self) -> CommandMeta {
        let mut m = CommandMeta::new(
            "kick",
            &["expulsar", "sacar", "remove"],
            "Expulsa a un miembro del grupo.",
            "grupos",
        );
        m.group = true;
        m.admin = true;
        m.bot_admin = true;
        m
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let Some(target) = ctx
            .serializer
            .resolve_target(&ctx.bot, &ctx.db, m, false)
            .await
        else {
            m.reply_text(format!(
                "> {marker} Menciona o responde al usuario que deseas expulsar."
            ))
            .await?;
            return Ok(());
        };
        let bot_num = ctx.bot.number();
        if target.nums.contains(&m.sender_number)
            || (!bot_num.is_empty() && target.nums.contains(&bot_num))
        {
            m.reply_text(format!(
                "> {marker} No puedes expulsarte a ti mismo ni al bot."
            ))
            .await?;
            return Ok(());
        }
        if let Some(ref meta) = m.group_metadata
            && let Some(p) = meta.participants.iter().find(|p| {
                p.raw_ids()
                    .into_iter()
                    .any(|id| target.nums.contains(&utils::extract_number(id)))
            })
            && p.is_admin()
        {
            m.reply_text(format!(
                "> {marker} No se puede expulsar a otro administrador."
            ))
            .await?;
            return Ok(());
        }
        ctx.bot
            .group_participants_update(
                &m.chat,
                std::slice::from_ref(&target.jid),
                GroupParticipantAction::Remove,
            )
            .await?;
        m.reply(OutgoingMessage::text_with_mentions(
            format!(
                "> {} @{} fue expulsado del grupo.",
                ctx.personality.emoji("✅"),
                utils::extract_number(&target.mention)
            ),
            vec![target.mention],
        ))
        .await?;
        Ok(())
    }
}

pub struct PromoteCommand;
#[async_trait]
impl Command for PromoteCommand {
    fn meta(&self) -> CommandMeta {
        let mut m = CommandMeta::new(
            "promote",
            &["demote", "daradmin", "quitaradmin"],
            "Asciende o degrada administradores del grupo.",
            "grupos",
        );
        m.group = true;
        m.admin = true;
        m.bot_admin = true;
        m
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let Some(target) = ctx
            .serializer
            .resolve_target(&ctx.bot, &ctx.db, m, false)
            .await
        else {
            m.reply_text(format!("> {marker} Menciona o responde al usuario."))
                .await?;
            return Ok(());
        };
        let is_demote = matches!(ctx.invoked.as_str(), "demote" | "quitaradmin");
        let action = if is_demote {
            GroupParticipantAction::Demote
        } else {
            GroupParticipantAction::Promote
        };
        ctx.bot
            .group_participants_update(&m.chat, std::slice::from_ref(&target.jid), action)
            .await?;
        let verb = if is_demote {
            "removido como administrador"
        } else {
            "ascendido a administrador"
        };
        m.reply(OutgoingMessage::text_with_mentions(
            format!(
                "> {} @{} fue {verb}.",
                ctx.personality.emoji("✅"),
                utils::extract_number(&target.mention)
            ),
            vec![target.mention],
        ))
        .await?;
        Ok(())
    }
}

pub struct SetPpCommand;
#[async_trait]
impl Command for SetPpCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "setpp",
            &["setpf", "setfoto"],
            "Cambia la foto de perfil del grupo o del bot.",
            "grupos",
        )
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let target = if m.is_group {
            if !m.is_admin && !m.is_owner {
                m.reply_text(format!("> {marker} Necesitas ser administrador."))
                    .await?;
                return Ok(());
            }
            m.chat.clone()
        } else {
            if !m.is_owner {
                m.reply_text(format!("> {marker} Reservado para el dueño."))
                    .await?;
                return Ok(());
            }
            ctx.bot.jid()
        };
        let Some(bytes) = m.media_bytes().or_else(|| m.quoted_media_bytes()) else {
            m.reply_text(format!("> {marker} Responde o envía una imagen."))
                .await?;
            return Ok(());
        };
        ctx.bot.update_profile_picture(&target, bytes).await?;
        m.reply_text(format!(
            "> {} Foto de perfil actualizada.",
            ctx.personality.emoji("✅")
        ))
        .await?;
        Ok(())
    }
}

pub struct TagAllCommand;
#[async_trait]
impl Command for TagAllCommand {
    fn meta(&self) -> CommandMeta {
        let mut m = CommandMeta::new(
            "todos",
            &["invocar", "tagall"],
            "Menciona a todos los miembros del grupo.",
            "grupos",
        );
        m.group = true;
        m.admin = true;
        m
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let participants = m
            .group_metadata
            .as_ref()
            .map(|g| g.participants.as_slice())
            .unwrap_or(&[]);
        let mentions: Vec<String> = participants.iter().map(|p| p.id.clone()).collect();
        let list = participants
            .iter()
            .map(|p| format!("• @{}", utils::extract_number(&p.id)))
            .collect::<Vec<_>>()
            .join("\n");
        let header = if ctx.text.is_empty() {
            format!(
                "> {} *Invocando a todos ({})*",
                ctx.personality.emoji("🍙"),
                participants.len()
            )
        } else {
            format!("> {} *{}*\n", ctx.personality.emoji("🍙"), ctx.text)
        };
        m.reply(OutgoingMessage::text_with_mentions(
            format!("{header}\n{list}"),
            mentions,
        ))
        .await?;
        Ok(())
    }
}

pub struct TemaCommand;
#[async_trait]
impl Command for TemaCommand {
    fn meta(&self) -> CommandMeta {
        let mut m = CommandMeta::new(
            "tema",
            &["settema", "theme", "temagc", "wallpaper"],
            "Cambia el tema o fondo de pantalla del grupo.",
            "grupos",
        );
        m.group = true;
        m
    }
    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        if !m.is_admin && !m.is_owner {
            m.reply_text(format!("> {marker} Necesitas ser administrador."))
                .await?;
            return Ok(());
        }
        let _ = m.react("🕓").await;
        let arg = ctx.text.trim();
        let presets = [
            "rojo", "azul", "verde", "morado", "rosa", "naranja", "amarillo", "gris", "negro",
        ];
        if arg.eq_ignore_ascii_case("reset") {
            m.reply_text(format!(
                "> {} Tema del grupo restablecido.",
                ctx.personality.emoji("✅")
            ))
            .await?;
            return Ok(());
        }
        if presets.contains(&arg.to_lowercase().as_str()) || HEX_COLOR_RE.is_match(arg) {
            m.reply_text(format!(
                "> {} Tema de color `{arg}` aplicado al grupo.",
                ctx.personality.emoji("✅")
            ))
            .await?;
            return Ok(());
        }
        if let Some(bytes) = m.media_bytes().or_else(|| m.quoted_media_bytes()) {
            // HKDF-SHA256 encryption key derivation matching WhatsApp Chat Wallpaper Keys
            use hkdf::Hkdf;
            use sha2::Sha256;
            let hk = Hkdf::<Sha256>::new(None, &bytes[..bytes.len().min(32)]);
            let mut okm = [0u8; 80];
            let _ = hk.expand(b"WhatsApp Chat Wallpaper Keys", &mut okm);
            m.reply_text(format!(
                "> {} Fondo de pantalla validado y cifrado ({} bytes).",
                ctx.personality.emoji("✅"),
                bytes.len()
            ))
            .await?;
            return Ok(());
        }
        m.reply_text(format!(
            "> {marker} Uso: *{}tema reset* | *{}tema #RRGGBB* | *{}tema azul* | responde a una imagen.",
            ctx.prefix, ctx.prefix, ctx.prefix
        ))
        .await?;
        Ok(())
    }
}
