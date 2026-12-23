use anyhow::Result;
use bugleys::defaults::ConnectionConfig;
use bugleys::socket::make_wa_socket;
use bugleys::types::{BaileysEvent, DisconnectReason};
use bugleys::utils::reconnect::{ReconnectContext, ReconnectInitiator, default_reconnect_policy};
use bugleys::utils::use_multi_file_auth_state::MultiFileAuthState;
use qrcode::{QrCode, render::unicode};
use std::sync::Arc;
use std::time::Duration;
use tracing::{error, info, warn};

use crate::bot::{BotClient, IncomingRaw, LiveWhatsAppBot, ParticipantUpdate, QuotedRaw};
use crate::db::DatabaseManager;
use crate::handler::CommandHandler;
use crate::subbots::SubbotManager;

fn print_qr_terminal(qr_data: &str) {
    if let Ok(code) = QrCode::new(qr_data.as_bytes()) {
        let rendered = code
            .render::<unicode::Dense1x2>()
            .dark_color(unicode::Dense1x2::Light)
            .light_color(unicode::Dense1x2::Dark)
            .quiet_zone(true)
            .build();
        println!("\n{rendered}\n");
    } else {
        println!("\nQR: {qr_data}\n");
    }
}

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

/// Runs the live WhatsApp Web session via `naut21/bugleys-rs` (Noise XX, XEdDSA, WAWapDict v3,
/// Signal v3 E2E, QR + 8-char Pairing Code, auto-reconnect, and CommandHandler dispatch).
pub async fn run_live_session(
    bot_name: &str,
    conn_cfg: ConnectionConfig,
    auth: MultiFileAuthState,
    db: DatabaseManager,
    handler: Arc<CommandHandler>,
    subbots: Arc<SubbotManager>,
    phone: Option<String>,
) -> Result<()> {
    let mut attempt: u32 = 0;

    loop {
        let creds = auth.creds.lock().await.clone();
        let is_registered = creds.registered;
        let sock = Arc::new(make_wa_socket(conn_cfg.clone(), Some(creds)));
        if let Ok(Some(snapshot)) = auth.load_signal_state().await {
            sock.import_signal_state(snapshot).await;
        }

        let live_bot = Arc::new(LiveWhatsAppBot::new(
            Arc::clone(&sock),
            db.clone(),
            bot_name.to_string(),
            false,
            phone.clone().unwrap_or_default(),
        ));
        subbots.attach_main(Arc::clone(&live_bot) as Arc<dyn BotClient>);

        let mut rx = sock.subscribe();
        info!("Conectando a {}...", sock.config.wa_web_socket_url);
        if let Err(e) = sock.connect().await {
            attempt += 1;
            let wait = (2u64.pow(attempt.min(5))).min(30);
            warn!("[Socket] Error conectando: {e}. Reintentando en {wait}s...");
            tokio::time::sleep(Duration::from_secs(wait)).await;
            continue;
        }

        let mut requested_code = false;
        let should_reconnect: Option<u64>;

        loop {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {
                    println!("\nCerrando conexión (SIGINT)...");
                    sock.end(Some(DisconnectReason::ConnectionClosed)).await;
                    return Ok(());
                }
                ev = rx.recv() => {
                    let Ok(event) = ev else {
                        should_reconnect = Some(2000);
                        break;
                    };
                    match event {
                        BaileysEvent::CredsUpdate => {
                            let latest = sock.creds.lock().await.clone();
                            *auth.creds.lock().await = latest;
                            let _ = auth.save_creds().await;
                            let _ = auth.save_signal_state(&sock.export_signal_state().await).await;
                        }
                        BaileysEvent::ConnectionUpdate(update) => {
                            if let Some(ref qr) = update.qr {
                                if let Some(ref phone_num) = phone
                                    && !is_registered
                                    && !requested_code
                                {
                                    requested_code = true;
                                    match sock.request_pairing_code(phone_num, None).await {
                                        Ok(code) => {
                                            let formatted = if code.len() == 8 {
                                                format!("{}-{}", &code[..4], &code[4..])
                                            } else {
                                                code
                                            };
                                            println!(
                                                "\n🍙 Código: {formatted}\n(WhatsApp > Dispositivos vinculados > Vincular con número de teléfono)\n"
                                            );
                                        }
                                        Err(err) => {
                                            error!("[Pairing] Error solicitando código: {err}");
                                        }
                                    }
                                } else if phone.is_none() {
                                    println!("📱 Escanea este código QR desde WhatsApp > Dispositivos vinculados:");
                                    print_qr_terminal(qr);
                                }
                            }
                            if update.connection.as_deref() == Some("open") {
                                attempt = 0;
                                println!("[{bot_name}] Conectado ✔️");
                                if let Err(err) = sock.send_passive_iq("active").await {
                                    warn!("[Socket] send_passive_iq(active): {err}");
                                }
                            }
                            if update.connection.as_deref() == Some("close") {
                                let status = update.status_code;
                                warn!("[Socket] Desconectado (status={status:?}, error={:?})", update.error);
                                let is_logged_in = sock.creds.lock().await.me.is_some();
                                if status == Some(DisconnectReason::RestartRequired.code()) {
                                    attempt = 0;
                                    should_reconnect = Some(0);
                                } else {
                                    attempt += 1;
                                    should_reconnect = default_reconnect_policy(ReconnectContext {
                                        status_code: status,
                                        initiated_by: ReconnectInitiator::Remote,
                                        attempt,
                                        is_logged_in,
                                    });
                                }
                                break;
                            }
                        }
                        BaileysEvent::MessagesUpsert { messages, event_type } => {
                            let _ = auth.save_signal_state(&sock.export_signal_state().await).await;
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
                                    let b: Arc<dyn BotClient> =
                                        Arc::clone(&live_bot) as Arc<dyn BotClient>;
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
                            let b: Arc<dyn BotClient> =
                                Arc::clone(&live_bot) as Arc<dyn BotClient>;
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

        match should_reconnect {
            Some(delay_ms) => {
                if delay_ms > 0 {
                    warn!("🧁 Reconectando en {delay_ms}ms (intento {attempt})...");
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                }
            }
            None => {
                warn!("Sesión finalizada (desconexión no recuperable).");
                break;
            }
        }
    }

    Ok(())
}
