use anyhow::Result;
use bugleys::defaults::ConnectionConfig;
use bugleys::proto::{Message, WebMessageInfo};
use bugleys::socket::make_wa_socket;
use bugleys::types::{BaileysEvent, DisconnectReason, WAPresence};
use bugleys::utils::reconnect::{ReconnectContext, ReconnectInitiator, default_reconnect_policy};
use bugleys::utils::use_multi_file_auth_state::MultiFileAuthState;
use qrcode::{QrCode, render::unicode};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tracing::{debug, error, info, warn};

use crate::bot::{BotClient, IncomingRaw, LiveWhatsAppBot, ParticipantUpdate, QuotedRaw};
use crate::db::DatabaseManager;
use crate::handler::CommandHandler;
use crate::subbots::SubbotManager;
use crate::utils;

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

fn msg_type_of(msg: &Message) -> &'static str {
    if msg.conversation.is_some() {
        "conversation"
    } else if msg.extended_text_message.is_some() {
        "extendedTextMessage"
    } else if msg.image_message.is_some() {
        "imageMessage"
    } else if msg.video_message.is_some() {
        "videoMessage"
    } else if msg.audio_message.is_some() {
        "audioMessage"
    } else if msg.document_message.is_some() {
        "documentMessage"
    } else if msg.reaction_message.is_some() {
        "reactionMessage"
    } else if msg.protocol_message.is_some() {
        "protocolMessage"
    } else {
        "unknown"
    }
}

fn parse_web_message(val: serde_json::Value) -> Option<IncomingRaw> {
    let web: WebMessageInfo = serde_json::from_value(val).ok()?;
    let chat = web.key.remote_jid.clone()?;
    if chat == "status@broadcast" || chat.ends_with("@newsletter") {
        return None;
    }
    let raw_msg = web.message?;
    let msg = raw_msg.normalize();
    let msg_type = msg_type_of(msg).to_string();
    let body = msg.extract_text().unwrap_or_default().to_string();

    let id = web.key.id.clone().unwrap_or_default();
    let from_me = web.key.from_me.unwrap_or(false);
    let sender = web
        .key
        .participant
        .clone()
        .or(web.participant)
        .unwrap_or_else(|| chat.clone());
    let push_name = web.push_name.unwrap_or_else(|| "Usuario".to_string());

    let ctx_info = msg
        .extended_text_message
        .as_ref()
        .and_then(|e| e.context_info.as_deref())
        .or_else(|| {
            msg.image_message
                .as_ref()
                .and_then(|i| i.context_info.as_deref())
        });

    let mentioned_jid = ctx_info
        .map(|ci| ci.mentioned_jid.clone())
        .unwrap_or_default();

    let quoted = ctx_info.and_then(|ci| {
        let qm = ci.quoted_message.as_deref()?;
        let q_norm = qm.normalize();
        Some(QuotedRaw {
            id: ci.stanza_id.clone().unwrap_or_default(),
            sender: ci.participant.clone().unwrap_or_default(),
            sender_lid: None,
            msg_type: msg_type_of(q_norm).to_string(),
            body: q_norm.extract_text().unwrap_or_default().to_string(),
            mentioned_jid: Vec::new(),
            media_bytes: None,
            mimetype: None,
            is_group_status: false,
            seconds: None,
        })
    });

    let (reaction_emoji, reaction_target_id) = match msg.reaction_message.as_ref() {
        Some(r) => (r.text.clone(), r.key.as_ref().and_then(|k| k.id.clone())),
        None => (None, None),
    };

    Some(IncomingRaw {
        id,
        chat,
        sender,
        sender_alt: None,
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
        is_group_status: false,
        has_bot_ui_payload: false,
        forwarding_score: 0,
        seconds: None,
        timestamp: web
            .message_timestamp
            .map(|t| t as i64)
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
        let mut notify_sent = false;
        let should_reconnect: Option<u64>;
        let signal_dirty = Arc::new(AtomicBool::new(false));
        let mut flush_tick = tokio::time::interval(Duration::from_secs(30));
        flush_tick.tick().await; // consume immediate first tick

        loop {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {
                    println!("\nCerrando conexión (SIGINT)...");
                    let _ = auth.save_signal_state(&sock.export_signal_state().await).await;
                    sock.end(Some(DisconnectReason::ConnectionClosed)).await;
                    return Ok(());
                }
                _ = flush_tick.tick() => {
                    if signal_dirty.swap(false, Ordering::Relaxed) {
                        let sock_s = Arc::clone(&sock);
                        let state_path = auth.folder.join("signal-state.json");
                        tokio::spawn(async move {
                            let snapshot = sock_s.export_signal_state().await;
                            let _ = tokio::task::spawn_blocking(move || {
                                let tmp = state_path.with_extension("json.tmp");
                                if let Ok(bytes) = serde_json::to_vec(&snapshot)
                                    && std::fs::write(&tmp, bytes).is_ok()
                                {
                                    let _ = std::fs::rename(&tmp, &state_path);
                                }
                            })
                            .await;
                        });
                    }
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
                            signal_dirty.store(true, Ordering::Relaxed);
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
                                let needs_prekeys = sock.creds.lock().await.next_pre_key_id <= 1;
                                if needs_prekeys {
                                    match sock.upload_pre_keys(30).await {
                                        Ok(keys) => {
                                            info!("[PreKeys] Subidas {} pre-keys al servidor", keys.len());
                                            let latest = sock.creds.lock().await.clone();
                                            *auth.creds.lock().await = latest;
                                            let _ = auth.save_creds().await;
                                            let _ = auth.save_signal_state(&sock.export_signal_state().await).await;
                                        }
                                        Err(err) => warn!("[PreKeys] Error subiendo pre-keys: {err}"),
                                    }
                                }
                                let _ = sock.send_presence_update(WAPresence::Available, None).await;
                                if !notify_sent
                                    && let (Ok(target_spec), Ok(notify_text)) = (
                                        std::env::var("ARCLIGHT_NOTIFY_GROUP"),
                                        std::env::var("ARCLIGHT_NOTIFY_TEXT"),
                                    )
                                    && !target_spec.trim().is_empty()
                                    && !notify_text.trim().is_empty()
                                {
                                    notify_sent = true;
                                    let sock_n = Arc::clone(&sock);
                                    tokio::spawn(async move {
                                        match sock_n.group_fetch_all_participating().await {
                                            Ok(groups) => {
                                                let spec_l = target_spec.trim().to_lowercase();
                                                for g in groups.values() {
                                                    info!("[Group] {} => {:?}", g.id, g.subject);
                                                }
                                                let chosen = groups
                                                    .values()
                                                    .find(|g| {
                                                        g.id == target_spec.trim()
                                                            || g.subject.trim().to_lowercase() == spec_l
                                                            || g.subject.trim().to_lowercase() == format!("grupo {spec_l}")
                                                    })
                                                    .or_else(|| {
                                                        groups.values().find(|g| {
                                                            g.subject.to_lowercase().contains(&spec_l)
                                                        })
                                                    })
                                                    .or_else(|| {
                                                        spec_l
                                                            .parse::<usize>()
                                                            .ok()
                                                            .and_then(|idx| idx.checked_sub(1))
                                                            .and_then(|i| groups.values().nth(i))
                                                    });
                                                if let Some(g) = chosen {
                                                    match sock_n.send_text(&g.id, notify_text.trim()).await {
                                                        Ok(mid) => info!("[Notify] Enviado a '{}' ({}) id={mid}", g.subject, g.id),
                                                        Err(e) => error!("[Notify] Error enviando a '{}' ({}): {e}", g.subject, g.id),
                                                    }
                                                } else {
                                                    warn!("[Notify] No se encontró el grupo '{target_spec}'");
                                                }
                                            }
                                            Err(e) => error!("[Notify] Error listando grupos: {e}"),
                                        }
                                    });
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
                            signal_dirty.store(true, Ordering::Relaxed);
                            debug!("[EV] MessagesUpsert type={event_type} count={}", messages.len());
                            if event_type != "notify" {
                                continue;
                            }
                            for msg_val in messages {
                                debug!("[RAW MSG] {msg_val}");
                                match parse_web_message(msg_val.clone()) {
                                    Some(raw) => {
                                        info!(
                                            "[MSG] id={} chat={} sender={} from_me={} type={} body={:?}",
                                            raw.id, raw.chat, raw.sender, raw.from_me, raw.msg_type, raw.body
                                        );
                                        if utils::is_own_bot_id(&raw.id) {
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
                                    None => {
                                        warn!("[MSG] No se pudo parsear WebMessageInfo: {msg_val}");
                                    }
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
                        other => {
                            debug!("[EV] {other:?}");
                        }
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
