use anyhow::Result;
use bugleys::ConnectionConfig;
use bugleys::utils::MultiFileAuthState;
use std::io::{self, Write};
use std::sync::Arc;
use tracing::info;

use arclight_rs::commands;
use arclight_rs::config::Config;
use arclight_rs::db::DatabaseManager;
use arclight_rs::handler::CommandHandler;
use arclight_rs::subbots::SubbotManager;
use arclight_rs::utils;
use arclight_rs::wa_transport;

fn prompt_phone_if_interactive() -> Option<String> {
    if !std::io::IsTerminal::is_terminal(&io::stdin()) {
        return None;
    }
    print!("☃️ Número con código de país (ej. 51999999999, Enter para QR): ");
    let _ = io::stdout().flush();
    let mut line = String::new();
    if io::stdin().read_line(&mut line).is_ok() {
        let digits = utils::only_digits(&line);
        if digits.len() >= 8 {
            return Some(digits);
        }
    }
    None
}

#[tokio::main]
async fn main() -> Result<()> {
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,bugleys=warn")),
        )
        .init();

    let config = Config::from_env();
    let db = DatabaseManager::open(&config.db_path)?;
    let subbots = Arc::new(SubbotManager::new(config.subs_dir.clone(), 50));

    let mut handler = CommandHandler::new(config.clone(), Arc::clone(&subbots));
    commands::register_all(&mut handler);
    let handler = Arc::new(handler);

    info!(
        "[ Handler ] {} comandos y {} hooks cargados",
        handler.command_count(),
        handler.hook_count()
    );

    let auth = MultiFileAuthState::open(&config.session_dir)
        .await
        .map_err(|e| anyhow::anyhow!("Error abriendo auth state: {e}"))?;

    let is_linked = {
        let c = auth.creds.lock().await;
        c.registered || c.account.is_some()
    };

    let phone = if is_linked {
        None
    } else {
        config
            .phone_number
            .clone()
            .or_else(prompt_phone_if_interactive)
    };

    let conn_cfg = ConnectionConfig {
        mark_online_on_connect: config.connection.mark_online_on_connect,
        sync_full_history: false,
        fire_init_queries: false,
        emit_own_events: false,
        ..Default::default()
    };

    wa_transport::run_live_session(
        &config.bot_name,
        conn_cfg,
        auth,
        db,
        handler,
        subbots,
        phone,
    )
    .await
}
