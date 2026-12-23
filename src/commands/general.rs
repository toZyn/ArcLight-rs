use anyhow::Result;
use async_trait::async_trait;
use chrono::Utc;
use std::env;
use std::time::Instant;

use crate::bot::{InteractiveButton, OutgoingMessage};
use crate::db::DatabaseManager;
use crate::handler::{Command, CommandContext, CommandMeta};
use crate::menu_horario::get_menu_clock;
use crate::personalities::load_personality_image_bytes;
use crate::serializer::SerializedMessage;
use crate::utils;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const DIVIDER: &str = "•——————•°•✿•°•——————•";
const DEFAULT_TITLE: &str = "█▓▒\u{ad}░⡷⠂ᴀʀᴄ ʟɪɢʜᴛ⠐⢾░▒▓█";
const FOOTER: &str = "Tiny Orca, Our Owner ୧ ‧₊˚ 🍓 ⋅ ☆";
const MEMBER_URL: &str = "https://chat.whatsapp.com/DxcssI6424qHBr0jOoS3Zb";
const REPO_URL: &str = "https://github.com/Tiny-Orca/Arc-Light";
const CATEGORY_LABEL: &str = "𝘊𝘢𝘵𝘦𝘨𝘰𝘳𝘪𝘢𝘴";

fn title_case(value: &str) -> String {
    let mut chars = value.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
    }
}

fn count_label(n: usize) -> String {
    format!(
        "Contiene {n} {}",
        if n == 1 { "comando" } else { "comandos" }
    )
}

pub struct MenuCommand;

#[async_trait]
impl Command for MenuCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "menu",
            &["help", "menu"],
            "Muestra el menú interactivo y los comandos por categoría",
            "general",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let _ = m.react("🕓").await;

        let categories = ctx.handler.categories();
        let heading = ctx.personality.menu.title.clone().unwrap_or_else(|| {
            if ctx.personality.id == "default" {
                DEFAULT_TITLE.to_string()
            } else {
                ctx.personality.name.clone()
            }
        });
        let separator = ctx.personality.menu.divider.as_deref().unwrap_or(DIVIDER);

        let selection = ctx.args.first().map(|s| s.to_lowercase());

        if selection.as_deref() == Some("categoria") {
            let raw_cat = ctx.args[1..].join(" ");
            let category = urlencoding::decode(&raw_cat)
                .map(|c| c.into_owned())
                .unwrap_or(raw_cat);

            let matched = categories
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(&category));
            let Some((cat_name, cmds)) = matched else {
                m.reply_text(format!(
                    "> {} Categoría no disponible. Usa *{}menu*.",
                    ctx.personality.emoji("🌳"),
                    ctx.prefix
                ))
                .await?;
                return Ok(());
            };

            let cmd_lines = cmds
                .iter()
                .map(|c| format!("> ◦ {}{}", ctx.prefix, c.name))
                .collect::<Vec<_>>()
                .join("\n");

            let mut parts = vec![
                separator.to_string(),
                format!("_*{heading}*_"),
                format!("*{}*", title_case(cat_name)),
                format!("> {}", count_label(cmds.len())),
                cmd_lines,
            ];
            if let Some(ref rep) = ctx.personality.menu.report {
                parts.push(rep.clone());
            }
            m.reply_text(parts.join("\n\n")).await?;
            return Ok(());
        }

        if selection.as_deref() == Some("categorias") {
            if categories.is_empty() {
                m.reply_text("No hay categorías disponibles.").await?;
                return Ok(());
            }
            let fallback = categories
                .iter()
                .map(|(cat, cmds)| {
                    format!(
                        "> *{}* ({})\n> {}menu categoria {}",
                        title_case(cat),
                        cmds.len(),
                        ctx.prefix,
                        urlencoding::encode(cat)
                    )
                })
                .collect::<Vec<_>>()
                .join("\n\n");
            m.reply_text(fallback).await?;
            return Ok(());
        }

        let tz_env = env::var("MENU_TIME_ZONE").ok();
        let clock = get_menu_clock(
            &m.sender_jid,
            &m.sender,
            &ctx.personality,
            Utc::now(),
            tz_env.as_deref(),
        );
        let participants = m
            .group_metadata
            .as_ref()
            .map(|g| g.participants.as_slice())
            .unwrap_or(&[]);
        let mention = utils::mention_of(m.sender_lid.as_deref().unwrap_or(&m.sender), participants);
        let sender_tag = if mention.tag.is_empty() {
            format!("@{}", m.sender_number)
        } else {
            mention.tag
        };
        let sender_mention = if mention.jid.is_empty() {
            m.sender.clone()
        } else {
            mention.jid
        };

        let database = format!("SQLite {}", DatabaseManager::sqlite_version());
        let mut parts = vec![
            separator.to_string(),
            format!("   _*{heading}*_"),
            format!("> *{}* {} ⋆ ☄.", clock.greeting, sender_tag),
            [
                format!("✎ *Versión* : {VERSION}"),
                format!("✎ *Database* : {database}"),
                "✎ *Librería* : bugleys-rs (Rust)".to_string(),
                format!("✎ *Origen del número* : {}", clock.country),
                format!("✎ *Hora {}* : {}", clock.source, clock.time),
            ]
            .join("\n"),
        ];
        if let Some(ref quote) = ctx.personality.menu.quote {
            parts.push(format!("> _\"{quote}\"_"));
        }
        let cat_summary = categories
            .iter()
            .map(|(cat, cmds)| {
                format!(
                    "> ◦ *{}* ({}) — `{}menu categoria {}`",
                    title_case(cat),
                    cmds.len(),
                    ctx.prefix,
                    cat
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        if !cat_summary.is_empty() {
            parts.push(format!("*{CATEGORY_LABEL}*\n{cat_summary}"));
        }
        parts.push(
            "_*ᯓ★ Si encuentras un fallo o algo similar, contacta con los creadores.*_".to_string(),
        );

        let body = parts.join("\n\n");
        let image_bytes = match ctx.personality.menu.image.as_ref() {
            Some(src) => load_personality_image_bytes(src, &ctx.http).await,
            None => None,
        };

        let buttons = vec![
            InteractiveButton {
                kind: "cta_url".to_string(),
                text: "𝘎𝘳𝘶𝘱𝘰".to_string(),
                url: Some(MEMBER_URL.to_string()),
                id: None,
            },
            InteractiveButton {
                kind: "cta_url".to_string(),
                text: "𝘙𝘦𝘱𝘰𝘴𝘪𝘵𝘰𝘳𝘪𝘰".to_string(),
                url: Some(REPO_URL.to_string()),
                id: None,
            },
        ];

        m.reply(OutgoingMessage::Interactive {
            header_image: image_bytes,
            body,
            footer: Some(FOOTER.to_string()),
            buttons,
            mentions: vec![sender_mention],
        })
        .await?;
        Ok(())
    }
}

pub struct PingCommand;

#[async_trait]
impl Command for PingCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "ping",
            &["p", "latencia"],
            "Muestra una mínima información del estado del bot.",
            "general",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let start = Instant::now();
        let m_react = m.clone();
        tokio::spawn(async move {
            let _ = m_react.react("🕓").await;
        });

        let stats = ctx.bot.stats();
        let uptime = utils::format_uptime(stats.uptime_ms);

        let rss_mb = read_rss_mb();
        let latency_ms = start.elapsed().as_secs_f64() * 1000.0;

        let text = format!(
            "> {} *Estado de {}*\n\n• *Latencia:* `{latency_ms:.2}ms`\n• *Tiempo activo:* `{uptime}`\n• *RAM (RSS):* `{rss_mb:.2} MB`\n• *Motor:* `Rust nativo (sin Node.js)`",
            ctx.personality.emoji("🌳"),
            ctx.personality.name
        );
        m.reply_text(text).await?;
        Ok(())
    }
}

fn read_rss_mb() -> f64 {
    std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|s| s.split_whitespace().nth(1)?.parse::<u64>().ok())
        .map(|pages| (pages * 4096) as f64 / 1024.0 / 1024.0)
        .unwrap_or(0.0)
}
