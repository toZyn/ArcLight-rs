use anyhow::Result;
use async_trait::async_trait;
use dashmap::DashMap;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use crate::bot::OutgoingMessage;
use crate::handler::{Command, CommandContext, CommandMeta};
use crate::serializer::SerializedMessage;
use crate::utils;

static SUBBOT_COOLDOWNS: LazyLock<DashMap<String, Instant>> = LazyLock::new(DashMap::new);

pub struct BotsCommand;

#[async_trait]
impl Command for BotsCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "bots",
            &["sockets", "listbots"],
            "Lista los bots y sub-bots conectados.",
            "subbots",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let show_all = ctx
            .args
            .first()
            .is_some_and(|a| a.eq_ignore_ascii_case("all"));
        let active = ctx.subbots.get_active_bots(Some(m), show_all);
        let primary = if m.is_group {
            ctx.db.get_group(&m.chat).primary_bot
        } else {
            None
        };

        if active.is_empty() {
            m.reply_text(format!(
                "> {} No hay bots activos en este contexto.",
                ctx.personality.emoji("🌳")
            ))
            .await?;
            return Ok(());
        }

        let mut mentions = Vec::new();
        let mut lines = Vec::new();
        for (i, b) in active.iter().enumerate() {
            mentions.push(b.jid.clone());
            let role = if b.is_main { "Principal" } else { "Sub-Bot" };
            let prim = if primary.as_deref() == Some(b.number.as_str()) {
                " ★ Primario"
            } else {
                ""
            };
            let self_tag = if b.self_mode { " [Self]" } else { "" };
            lines.push(format!(
                "{}. @{} — *{}*{}{} (`{}`)",
                i + 1,
                b.number,
                role,
                prim,
                self_tag,
                utils::format_uptime(b.uptime_ms)
            ));
        }

        m.reply(OutgoingMessage::text_with_mentions(
            format!(
                "> {} *Bots conectados ({})*\n\n{}",
                ctx.personality.emoji("🍙"),
                active.len(),
                lines.join("\n")
            ),
            mentions,
        ))
        .await?;
        Ok(())
    }
}

pub struct LogoutCommand;

#[async_trait]
impl Command for LogoutCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "logout",
            &["delbot", "stopbot"],
            "Cierra y elimina una sesión de Sub-Bot.",
            "subbots",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let target_num = if let Some(arg) = ctx.args.first() {
            let resolved = ctx.subbots.resolve_target_number(m, arg);
            if !m.is_owner && resolved != m.sender_number {
                m.reply_text(format!(
                    "> {marker} Solo el dueño puede desconectar el Sub-Bot de otro usuario."
                ))
                .await?;
                return Ok(());
            }
            resolved
        } else if ctx.bot.is_subbot() && (m.is_subbot_owner || m.is_owner) {
            ctx.bot.number()
        } else {
            m.sender_number.clone()
        };

        if target_num.is_empty() {
            m.reply_text(format!(
                "> {marker} No se pudo identificar el número del Sub-Bot."
            ))
            .await?;
            return Ok(());
        }

        let stopped = ctx.subbots.stop(&target_num, true).await;
        if stopped {
            m.reply_text(format!(
                "> {} Sub-Bot `+{target_num}` desconectado y sesión eliminada.",
                ctx.personality.emoji("✅")
            ))
            .await?;
        } else {
            m.reply_text(format!(
                "> {marker} No existe una sesión activa o guardada para `+{target_num}`."
            ))
            .await?;
        }
        Ok(())
    }
}

pub struct SelfCommand;

#[async_trait]
impl Command for SelfCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "self",
            &["selfmode"],
            "Activa o desactiva el modo privado (self) de un Sub-Bot.",
            "subbots",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        if !ctx.bot.is_subbot() {
            m.reply_text(format!(
                "> {marker} Este comando solo funciona en un Sub-Bot."
            ))
            .await?;
            return Ok(());
        }
        if !m.is_owner && !m.is_subbot_owner {
            m.reply_text(format!(
                "> {marker} Solo el dueño del Sub-Bot puede cambiar el modo self."
            ))
            .await?;
            return Ok(());
        }

        let arg = ctx.args.first().map(|s| s.to_lowercase());
        let next = match arg.as_deref() {
            Some("on" | "1" | "activar") => true,
            Some("off" | "0" | "desactivar") => false,
            _ => {
                let state = if ctx.bot.self_mode() {
                    "activado"
                } else {
                    "desactivado"
                };
                m.reply_text(format!(
                    "> {marker} Modo *self* está *{state}*.\n> Uso: *{}self on* | *off*",
                    ctx.prefix
                ))
                .await?;
                return Ok(());
            }
        };

        ctx.bot.set_self_mode(next);
        let label = if next { "activado" } else { "desactivado" };
        m.reply_text(format!(
            "> {} Modo *self* {label}.",
            ctx.personality.emoji("✅")
        ))
        .await?;
        Ok(())
    }
}

pub struct SubbotCommand;

#[async_trait]
impl Command for SubbotCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "subbot",
            &["serbot", "jadibot", "code"],
            "Vincula un nuevo Sub-Bot mediante código de emparejamiento.",
            "subbots",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let marker = ctx.personality.emoji("🌳");
        let first = ctx.args.first().map(|s| s.to_lowercase());

        if matches!(first.as_deref(), Some("stop" | "del" | "delete")) {
            let num = ctx
                .args
                .get(1)
                .map(|a| ctx.subbots.resolve_target_number(m, a))
                .unwrap_or_else(|| m.sender_number.clone());
            if !m.is_owner && num != m.sender_number {
                m.reply_text(format!(
                    "> {marker} Solo puedes detener tu propia sesión de Sub-Bot."
                ))
                .await?;
                return Ok(());
            }
            let stopped = ctx.subbots.stop(&num, true).await;
            m.reply_text(if stopped {
                format!(
                    "> {} Sesión de Sub-Bot `+{num}` eliminada.",
                    ctx.personality.emoji("✅")
                )
            } else {
                format!("> {marker} No hay sesión activa para `+{num}`.")
            })
            .await?;
            return Ok(());
        }

        if !m.is_owner
            && let Some(exp) = SUBBOT_COOLDOWNS.get(&m.sender)
            && Instant::now() < *exp
        {
            let rem = exp.duration_since(Instant::now()).as_secs();
            m.reply_text(format!(
                "> {marker} Espera *{rem}s* antes de solicitar otro código."
            ))
            .await?;
            return Ok(());
        }

        let phone = ctx
            .args
            .first()
            .map(|a| utils::only_digits(a))
            .filter(|d| d.len() >= 8)
            .unwrap_or_else(|| m.sender_number.clone());

        if phone.len() < 8 || phone.len() > 15 {
            m.reply_text(format!(
                "> {marker} Número inválido. Usa *{}code 51999999999*",
                ctx.prefix
            ))
            .await?;
            return Ok(());
        }
        if ctx.subbots.has(&phone) {
            m.reply_text(format!(
                "> {marker} Ya existe una sesión activa para `+{phone}`."
            ))
            .await?;
            return Ok(());
        }
        if ctx.subbots.count() >= ctx.subbots.max_subbots() {
            m.reply_text(format!(
                "> {marker} Límite máximo de {} Sub-Bots alcanzado.",
                ctx.subbots.max_subbots()
            ))
            .await?;
            return Ok(());
        }

        SUBBOT_COOLDOWNS.insert(m.sender.clone(), Instant::now() + Duration::from_secs(60));
        let session_dir = ctx.subbots.subs_dir().join(&phone);
        let _ = tokio::fs::create_dir_all(&session_dir).await;

        m.reply_text(format!(
            "> {} Preparando sesión de Sub-Bot para `+{phone}` en `{}`.\n> Vincula el número desde WhatsApp > Dispositivos vinculados > Vincular con número de teléfono.",
            ctx.personality.emoji("🍙"),
            session_dir.display()
        ))
        .await?;
        Ok(())
    }
}
