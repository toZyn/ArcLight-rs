use chrono::Local;

const BORDER: &str = "\x1b[38;2;124;58;237m";
const LABEL: &str = "\x1b[1;38;2;196;181;253m";
const VALUE: &str = "\x1b[38;2;237;233;254m";
const MUTED: &str = "\x1b[38;2;148;163;184m";
const ACCENT: &str = "\x1b[38;2;167;139;250m";
const GREEN: &str = "\x1b[32m";
const RED: &str = "\x1b[31m";
const YELLOW: &str = "\x1b[33m";
const BOLD: &str = "\x1b[1m";
const RESET: &str = "\x1b[0m";

pub struct CommandLogEntry<'a> {
    pub bot_name: &'a str,
    pub bot_number: &'a str,
    pub is_subbot: bool,
    pub sender_number: &'a str,
    pub push_name: &'a str,
    pub is_owner: bool,
    pub is_admin: bool,
    pub chat_label: &'a str,
    pub is_group: bool,
    pub prefix: &'a str,
    pub invoked: &'a str,
    pub command: &'a str,
    pub msg_type: &'a str,
    pub body: &'a str,
    pub duration_ms: u128,
    pub error: Option<&'a str>,
}

fn clean(v: &str) -> String {
    v.chars()
        .filter(|&c| {
            let code = c as u32;
            !(code <= 0x09
                || (0x0B..=0x1F).contains(&code)
                || (0x7F..=0x9F).contains(&code)
                || code == 0x200E
                || code == 0x200F)
        })
        .collect()
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".to_string();
    }
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut val = bytes as f64;
    let mut idx = 0;
    while val >= 1024.0 && idx < units.len() - 1 {
        val /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{bytes} B")
    } else {
        format!("{val:.1} {}", units[idx])
    }
}

pub fn log_command(entry: &CommandLogEntry<'_>) {
    let width: usize = 32;
    let bar = format!("{BORDER}│{RESET}");
    let line = "─".repeat(width - 1);
    let header_dash = "─".repeat(width.saturating_sub(13));

    let bot_num = if entry.bot_number.is_empty() {
        "Desconocido".to_string()
    } else {
        format!("+{}", clean(entry.bot_number))
    };
    let bot_role = if entry.is_subbot {
        format!("{ACCENT}[ Sub-Bot ]{RESET}")
    } else {
        format!("{GREEN}[ Principal ]{RESET}")
    };
    let role = if entry.is_owner {
        format!("{YELLOW}[ Owner ]{RESET}")
    } else if entry.is_admin {
        format!("{ACCENT}[ Admin ]{RESET}")
    } else {
        String::new()
    };
    let cmd = clean(&format!("{}{}", entry.prefix, entry.invoked));
    let alias = if !entry.invoked.is_empty() && entry.invoked != entry.command {
        format!("{MUTED} → {}{RESET}", clean(entry.command))
    } else {
        String::new()
    };
    let status = if entry.error.is_some() {
        format!("{RED}✕ {}ms{RESET}", entry.duration_ms)
    } else {
        format!("{GREEN}✓ {}ms{RESET}", entry.duration_ms)
    };
    let time = Local::now().format("%d/%m/%Y %H:%M:%S").to_string();
    let size = format_bytes(entry.body.len() as u64);

    let row = |k: &str, v: &str| format!("{bar} {LABEL}{k:<5}{RESET} {VALUE}{v}{RESET}");

    let mut lines = vec![
        format!("{BORDER}╭── {ACCENT}{BOLD}ARCLIGHT{RESET}{BORDER} {header_dash}{RESET}"),
        row("CMD", &format!("{BOLD}{cmd}{RESET}{alias}  {status}")),
        row(
            "BOT",
            &format!(
                "{} {MUTED}{bot_num}{RESET} {bot_role}",
                clean(entry.bot_name)
            ),
        ),
        row(
            "USER",
            &format!(
                "+{} {MUTED}{}{RESET} {role}",
                clean(entry.sender_number),
                clean(entry.push_name)
            ),
        ),
        row(
            "CHAT",
            &format!(
                "{} {ACCENT}{}{RESET}",
                clean(entry.chat_label),
                if entry.is_group {
                    "[ Grupo ]"
                } else {
                    "[ Privado ]"
                }
            ),
        ),
        row("TIME", &time),
        row(
            "TYPE",
            &format!("{} {MUTED}· {size}{RESET}", clean(entry.msg_type)),
        ),
    ];

    if !entry.body.is_empty() {
        let truncated: String = clean(entry.body).chars().take(600).collect();
        lines.push(format!("{BORDER}├{line}{RESET}"));
        for l in truncated.lines() {
            lines.push(format!("{bar} {VALUE}{l}{RESET}"));
        }
    }
    if let Some(err) = entry.error {
        lines.push(row("ERROR", &format!("{RED}{}{RESET}", clean(err))));
    }

    println!("\n{}\n{BORDER}╰{line}{RESET}\n", lines.join("\n"));
}
