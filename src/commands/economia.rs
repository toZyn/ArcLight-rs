use anyhow::Result;
use async_trait::async_trait;
use chrono::Utc;
use rand::Rng;

use crate::bot::OutgoingMessage;
use crate::handler::{Command, CommandContext, CommandMeta};
use crate::serializer::SerializedMessage;
use crate::utils;

const WORK_COOLDOWN_MS: i64 = 3 * 60 * 1000;
const CRIME_COOLDOWN_MS: i64 = 7 * 60 * 1000;
const DAILY_PERIOD_MS: i64 = 24 * 60 * 60 * 1000;
const DAILY_STREAK_RESET_MS: i64 = 48 * 60 * 60 * 1000;

const JOBS: &[&str] = &[
    "Programaste un bot en Rust sin memory leaks",
    "Diseñaste stickers personalizados para un grupo",
    "Reparaste un servidor Linux de madrugada",
    "Entregaste pedidos de ramen en bicicleta",
    "Moderaste un grupo caótico sin perder la paciencia",
    "Optimizaste una base de datos SQLite",
    "Vendiste café helado en la esquina",
    "Tradujiste un manga completo en una noche",
];

const CRIME_WINS: &[&str] = &[
    "Hackeaste la máquina expendedora del centro y sacaste",
    "Encontraste un maletín olvidado en el callejón con",
    "Ganaste una apuesta clandestina de Conecta 4 por",
    "Desbloqueaste una caja fuerte antigua con",
];

const CRIME_LOSSES: &[&str] = &[
    "Te atrapó la policía del grupo y pagaste una multa de",
    "Se te rompió la mochila escapando y perdiste",
    "Tu cómplice te traicionó y se llevó",
    "Pisaste una alarma silenciosa y te descontaron",
];

fn format_remaining(ms: i64) -> String {
    let total_sec = (ms.max(0) + 999) / 1000;
    let hrs = total_sec / 3600;
    let min = (total_sec % 3600) / 60;
    let sec = total_sec % 60;
    let mut parts = Vec::new();
    if hrs > 0 {
        parts.push(format!("{hrs}h"));
    }
    if min > 0 {
        parts.push(format!("{min}m"));
    }
    if sec > 0 || parts.is_empty() {
        parts.push(format!("{sec}s"));
    }
    parts.join(" ")
}

pub struct BalanceCommand;

#[async_trait]
impl Command for BalanceCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "balance",
            &["bal", "coins", "cartera"],
            "Consultar el saldo de tu cartera.",
            "economia",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        if let Some(ref lid) = m.sender_lid {
            ctx.db.link_user(&m.sender, lid);
        }
        let target = ctx
            .serializer
            .resolve_target(&ctx.bot, &ctx.db, m, true)
            .await;
        let (target_jid, mention_jid) = match target {
            Some(t) => (t.jid, t.mention),
            None => (m.sender.clone(), m.sender.clone()),
        };
        let user = ctx.db.get_user(&target_jid);
        let tag = format!("@{}", utils::extract_number(&mention_jid));
        let icon = ctx.personality.emoji("🍙");

        m.reply(OutgoingMessage::text_with_mentions(
            format!(
                "> {icon} *Cartera de {tag}*\n\n• *Saldo:* `¥{}`\n• *Racha diaria:* `{}` días",
                user.coins, user.streak
            ),
            vec![mention_jid],
        ))
        .await?;
        Ok(())
    }
}

pub struct WorkCommand;

#[async_trait]
impl Command for WorkCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "work",
            &["trabajar", "w"],
            "Recibir ingresos por una actividad laboral.",
            "economia",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        if let Some(ref lid) = m.sender_lid {
            ctx.db.link_user(&m.sender, lid);
        }
        let now = Utc::now().timestamp_millis();
        let user = ctx.db.get_user(&m.sender);
        if now < user.work_cooldown {
            let rem = format_remaining(user.work_cooldown - now);
            m.reply_text(format!(
                "> {} Debes esperar *{rem}* antes de volver a trabajar.",
                ctx.personality.emoji("🌳")
            ))
            .await?;
            return Ok(());
        }

        let (reward, job) = {
            let mut rng = rand::thread_rng();
            let reward: i64 = rng.gen_range(2000..4000);
            let job = JOBS[rng.gen_range(0..JOBS.len())];
            (reward, job)
        };
        let updated = ctx.db.update_user(&m.sender, |u| {
            u.coins = u.coins.saturating_add(reward);
            u.work_cooldown = now + WORK_COOLDOWN_MS;
        });

        let icon = ctx.personality.emoji("🍙");
        m.reply_text(format!(
            "> {icon} {job} y ganaste *¥{reward}*.\n> *Saldo actual:* `¥{}`",
            updated.coins
        ))
        .await?;
        Ok(())
    }
}

pub struct CrimeCommand;

#[async_trait]
impl Command for CrimeCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "crime",
            &["crimen"],
            "Ganar coins cometiendo crímenes... o perderlos.",
            "economia",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        if let Some(ref lid) = m.sender_lid {
            ctx.db.link_user(&m.sender, lid);
        }
        let now = Utc::now().timestamp_millis();
        let user = ctx.db.get_user(&m.sender);
        if now < user.crime_cooldown {
            let rem = format_remaining(user.crime_cooldown - now);
            m.reply_text(format!(
                "> {} Debes esperar *{rem}* antes de intentar otro crimen.",
                ctx.personality.emoji("🌳")
            ))
            .await?;
            return Ok(());
        }

        let (win, amount, msg_text) = {
            let mut rng = rand::thread_rng();
            let win = rng.gen_bool(0.40);
            if win {
                let amt: i64 = rng.gen_range(5500..7500);
                let phrase = CRIME_WINS[rng.gen_range(0..CRIME_WINS.len())];
                (true, amt, phrase)
            } else {
                let amt: i64 = rng.gen_range(4000..6000);
                let phrase = CRIME_LOSSES[rng.gen_range(0..CRIME_LOSSES.len())];
                (false, amt, phrase)
            }
        };

        let updated = ctx.db.update_user(&m.sender, |u| {
            if win {
                u.coins = u.coins.saturating_add(amount);
            } else {
                u.coins = (u.coins - amount).max(0);
            }
            u.crime_cooldown = now + CRIME_COOLDOWN_MS;
        });

        let icon = ctx.personality.emoji("🍙");
        m.reply_text(format!(
            "> {icon} {msg_text} *¥{amount}*.\n> *Saldo actual:* `¥{}`",
            updated.coins
        ))
        .await?;
        Ok(())
    }
}

pub struct DailyCommand;

#[async_trait]
impl Command for DailyCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "daily",
            &["diario"],
            "Reclamar tu recompensa diaria (con racha).",
            "economia",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        if let Some(ref lid) = m.sender_lid {
            ctx.db.link_user(&m.sender, lid);
        }
        let now = Utc::now().timestamp_millis();
        let user = ctx.db.get_user(&m.sender);
        let elapsed = now - user.last_daily;

        if user.last_daily > 0 && elapsed < DAILY_PERIOD_MS {
            let rem = format_remaining(DAILY_PERIOD_MS - elapsed);
            m.reply_text(format!(
                "> {} Ya reclamaste tu recompensa diaria. Vuelve en *{rem}*.",
                ctx.personality.emoji("🌳")
            ))
            .await?;
            return Ok(());
        }

        let new_streak = if user.last_daily > 0 && elapsed <= DAILY_STREAK_RESET_MS {
            (user.streak + 1).min(200)
        } else {
            1
        };
        let reward = (30_000i64 + (new_streak.saturating_sub(1) as i64) * 5_000).min(200_000);

        let updated = ctx.db.update_user(&m.sender, |u| {
            u.coins = u.coins.saturating_add(reward);
            u.streak = new_streak;
            u.last_daily = now;
        });

        let icon = ctx.personality.emoji("🍙");
        m.reply_text(format!(
            "> {icon} *Recompensa diaria reclamada*\n\n• *Recompensa:* `+¥{reward}`\n• *Racha:* `{new_streak}` día(s)\n• *Saldo actual:* `¥{}`",
            updated.coins
        ))
        .await?;
        Ok(())
    }
}
