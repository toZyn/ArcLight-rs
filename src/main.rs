use anyhow::Result;
use bugleys::utils::MultiFileAuthState;
use bugleys::{BaileysEvent, ConnectionConfig, DisconnectReason, make_wa_socket};
use std::io::{self, Write};
use std::sync::Arc;
use tracing::{error, info, warn};

use arclight_rs::bot::{BotClient, IncomingRaw, LiveWhatsAppBot, ParticipantUpdate, QuotedRaw};
use arclight_rs::commands;
use arclight_rs::config::Config;
use arclight_rs::db::DatabaseManager;
use arclight_rs::handler::CommandHandler;
use arclight_rs::subbots::SubbotManager;
use arclight_rs::utils;

fn parse_incoming_json(val: &serde_json::Value) -> Option<IncomingRaw> {
    let key = val.get("key")?;
    let chat = key.get("remoteJid").and_then(|v| v.as_str())?.to_string();
    if chat == "status@broadcast" || chat.ends_with("@newsletter") {
        return None;
    }
    let id = key
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let from_me = key.get("fromMe").and_then(|v| v.as_bool()).unwrap_or(false);
    let sender = key
        .get("participant")
        .and_then(|v| v.as_str())
        .unwrap_or(&chat)
        .to_string();
    let sender_alt = key
        .get("participantAlt")
        .or_else(|| key.get("remoteJidAlt"))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let push_name = val
        .get("pushName")
        .and_then(|v| v.as_str())
        .unwrap_or("Usuario")
        .to_string();

    let msg = val.get("message")?;
    let body = msg
        .get("conversation")
        .or_else(|| msg.pointer("/extendedTextMessage/text"))
        .or_else(|| msg.pointer("/imageMessage/caption"))
        .or_else(|| msg.pointer("/videoMessage/caption"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let msg_type = msg
        .as_object()
        .and_then(|o| o.keys().next())
        .cloned()
        .unwrap_or_else(|| "conversation".to_string());

    let mentioned_jid: Vec<String> = msg
        .pointer("/extendedTextMessage/contextInfo/mentionedJid")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    let reaction_emoji = msg
        .pointer("/reactionMessage/text")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let reaction_target_id = msg
        .pointer("/reactionMessage/key/id")
        .and_then(|v| v.as_str())
        .map(str::to_string);

    let quoted = msg
        .pointer("/extendedTextMessage/contextInfo/quotedMessage")
        .map(|qm| {
            let q_body = qm
                .get("conversation")
                .or_else(|| qm.pointer("/extendedTextMessage/text"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            QuotedRaw {
                id: msg
                    .pointer("/extendedTextMessage/contextInfo/stanzaId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                sender: msg
                    .pointer("/extendedTextMessage/contextInfo/participant")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                sender_lid: None,
                msg_type: "conversation".to_string(),
                body: q_body,
                mentioned_jid: Vec::new(),
                media_bytes: None,
                mimetype: None,
                is_group_status: false,
                seconds: None,
            }
        });

    let has_bot_ui_payload = msg.get("buttonsMessage").is_some()
        || msg.get("listMessage").is_some()
        || msg.get("templateMessage").is_some()
        || msg.get("interactiveMessage").is_some();

    Some(IncomingRaw {
        id,
        chat,
        sender,
        sender_alt,
        from_me,
        push_name,
        msg_type,
        body,
        mentioned_jid,
        media_bytes: None,
        mimetype: None,
        reaction_emoji,
        reaction_target_id,
        quoted,
        is_group_status: msg.get("groupStatusMessage").is_some()
            || msg.get("groupStatusMessageV2").is_some(),
        has_bot_ui_payload,
        forwarding_score: msg
            .pointer("/extendedTextMessage/contextInfo/forwardingScore")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32,
        seconds: None,
        timestamp: val
            .get("messageTimestamp")
            .and_then(|v| v.as_i64())
            .unwrap_or_else(|| chrono::Utc::now().timestamp()),
    })
}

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
    let creds = auth.creds.lock().await.clone();

    let phone = config
        .phone_number
        .clone()
        .or_else(prompt_phone_if_interactive)
        .unwrap_or_default();

    let conn_cfg = ConnectionConfig {
        mark_online_on_connect: config.connection.mark_online_on_connect,
        sync_full_history: false,
        fire_init_queries: false,
        emit_own_events: false,
        ..Default::default()
    };

    let sock = Arc::new(make_wa_socket(conn_cfg, Some(creds)));
    let live_bot = Arc::new(LiveWhatsAppBot::new(
        Arc::clone(&sock),
        db.clone(),
        config.bot_name.clone(),
        false,
        phone,
    ));
    subbots.attach_main(Arc::clone(&live_bot) as Arc<dyn BotClient>);

    let mut rx = sock.subscribe();
    let sock_connect = Arc::clone(&sock);
    let connect_task = tokio::spawn(async move {
        if let Err(e) = sock_connect.connect().await {
            error!("[Socket] Error de conexión: {e}");
        }
    });

    let bot_name = config.bot_name.clone();
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                println!("\nCerrando conexión (SIGINT)...");
                sock.end(Some(DisconnectReason::ConnectionClosed)).await;
                break;
            }
            ev = rx.recv() => {
                let Ok(event) = ev else {
                    break;
                };
                match event {
                    BaileysEvent::CredsUpdate => {
                        let current = sock.creds.lock().await.clone();
                        if let Err(e) = auth.write_data("creds.json", &current).await {
                            warn!("[Auth] Error guardando creds.json: {e}");
                        }
                    }
                    BaileysEvent::ConnectionUpdate(upd) => {
                        if let Some(ref qr) = upd.qr {
                            info!("QR recibido:\n{qr}");
                        }
                        if upd.connection.as_deref() == Some("open") {
                            println!("[{bot_name}] Conectado ✔️");
                        }
                        if upd.connection.as_deref() == Some("close") {
                            warn!("[Socket] Desconectado ({:?}): {:?}", upd.status_code, upd.error);
                        }
                    }
                    BaileysEvent::MessagesUpsert { messages, event_type } => {
                        if event_type != "notify" {
                            continue;
                        }
                        for msg_val in messages {
                            if let Some(raw) = parse_incoming_json(&msg_val) {
                                if raw.from_me {
                                    continue;
                                }
                                live_bot.inc_in();
                                let h = Arc::clone(&handler);
                                let b: Arc<dyn BotClient> = Arc::clone(&live_bot) as Arc<dyn BotClient>;
                                tokio::spawn(async move {
                                    if let Err(e) = h.handle_message(b, raw).await {
                                        error!("[Handler Error] {e:#}");
                                    }
                                });
                            }
                        }
                    }
                    BaileysEvent::GroupParticipantsUpdate { id, author, participants, action } => {
                        let h = Arc::clone(&handler);
                        let b: Arc<dyn BotClient> = Arc::clone(&live_bot) as Arc<dyn BotClient>;
                        let update = ParticipantUpdate {
                            group_jid: id,
                            action,
                            participants,
                            author,
                        };
                        tokio::spawn(async move {
                            if let Err(e) = h.handle_participants(b, update).await {
                                error!("[GroupEvent Error] {e:#}");
                            }
                        });
                    }
                    BaileysEvent::GroupsUpdate(updates) => {
                        for u in updates {
                            if let Some(gid) = u.get("id").and_then(|v| v.as_str()) {
                                handler.serializer.invalidate_group(gid);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    connect_task.abort();
    Ok(())
}
