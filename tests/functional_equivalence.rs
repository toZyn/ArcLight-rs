use chrono::{TimeZone, Utc};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;
use std::sync::Arc;

use arclight_rs::bot::{
    BotClient, GroupMetadata, GroupParticipantAction, GroupSettingAction, IncomingRaw, MockBot,
    OutgoingMessage, ParticipantUpdate,
};
use arclight_rs::call_agent;
use arclight_rs::canvas_engine;
use arclight_rs::commands;
use arclight_rs::commands::juegos::{C4Board, PptMove, ttt_optimal_moves, ttt_winner};
use arclight_rs::commands::visual::{all_visual_commands, render_visual_template};
use arclight_rs::config::Config;
use arclight_rs::db::DatabaseManager;
use arclight_rs::handler::CommandHandler;
use arclight_rs::media;
use arclight_rs::menu_horario::{get_menu_clock, phone_region};
use arclight_rs::personalities::resolve_personality;
use arclight_rs::subbots::SubbotManager;
use arclight_rs::utils::{self, ParticipantInfo};

fn make_test_env() -> (Arc<CommandHandler>, Arc<MockBot>, DatabaseManager, Config) {
    let cfg = Config {
        assets_dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets"),
        ..Default::default()
    };
    let db = DatabaseManager::open_in_memory().expect("in-memory sqlite");
    let subbots = Arc::new(SubbotManager::new(
        std::env::temp_dir().join("arclight_test_subs"),
        50,
    ));
    let bot = Arc::new(MockBot::new(db.clone(), "51900000000", false));
    subbots.attach_main(Arc::clone(&bot) as Arc<dyn BotClient>);

    let mut handler = CommandHandler::new(cfg.clone(), subbots);
    handler.quiet_logs = true;
    commands::register_all(&mut handler);
    (Arc::new(handler), bot, db, cfg)
}

fn raw_msg(id: &str, chat: &str, sender: &str, body: &str) -> IncomingRaw {
    IncomingRaw {
        id: id.to_string(),
        chat: chat.to_string(),
        sender: sender.to_string(),
        sender_alt: None,
        from_me: false,
        push_name: "Tester".to_string(),
        msg_type: "conversation".to_string(),
        body: body.to_string(),
        mentioned_jid: Vec::new(),
        media_bytes: None,
        mimetype: None,
        reaction_emoji: None,
        reaction_target_id: None,
        quoted: None,
        is_group_status: false,
        has_bot_ui_payload: false,
        forwarding_score: 0,
        seconds: None,
        timestamp: Utc::now().timestamp(),
    }
}

fn sample_group(
    group_jid: &str,
    bot_num: &str,
    admin_num: &str,
    member_num: &str,
) -> GroupMetadata {
    GroupMetadata {
        id: group_jid.to_string(),
        subject: "Grupo de Prueba".to_string(),
        desc: Some("Descripción".to_string()),
        restrict: false,
        announce: false,
        participants: vec![
            ParticipantInfo {
                id: format!("{bot_num}@s.whatsapp.net"),
                jid: Some(format!("{bot_num}@s.whatsapp.net")),
                phone_number: Some(format!("{bot_num}@s.whatsapp.net")),
                pn: None,
                lid: None,
                admin: Some("admin".to_string()),
            },
            ParticipantInfo {
                id: format!("{admin_num}@s.whatsapp.net"),
                jid: Some(format!("{admin_num}@s.whatsapp.net")),
                phone_number: Some(format!("{admin_num}@s.whatsapp.net")),
                pn: None,
                lid: None,
                admin: Some("admin".to_string()),
            },
            ParticipantInfo {
                id: format!("{member_num}@s.whatsapp.net"),
                jid: Some(format!("{member_num}@s.whatsapp.net")),
                phone_number: Some(format!("{member_num}@s.whatsapp.net")),
                pn: None,
                lid: None,
                admin: None,
            },
        ],
    }
}

#[test]
fn test_registry_completeness() {
    let (handler, _, _, _) = make_test_env();
    assert!(
        handler.command_count() >= 76,
        "expected >=76 commands, got {}",
        handler.command_count()
    );
    assert_eq!(handler.hook_count(), 9);
    let cats = handler.categories();
    for expected in [
        "general",
        "economia",
        "dueños",
        "subbots",
        "Inteligencia Artificial",
        "juegos",
        "Juegos",
        "grupos",
        "descargas",
        "herramientas",
        "stickers",
        "Visual (Canvas)",
    ] {
        assert!(cats.contains_key(expected), "missing category {expected}");
    }
}

#[test]
fn test_utils_and_config_equivalence() {
    let cfg = Config::default();
    assert_eq!(cfg.bot_name, "ArcLight");
    assert_eq!(cfg.prefixes, vec!["!", ".", "/"]);
    assert_eq!(
        cfg.api_url_for("/chatgpt", &[("q", "hola mundo")]),
        "https://intapi.duckdns.org/chatgpt?q=hola%20mundo"
    );

    assert_eq!(
        utils::normalize_jid("51921826291:14@s.whatsapp.net"),
        "51921826291@s.whatsapp.net"
    );
    assert_eq!(utils::normalize_jid("123456789:0@lid"), "123456789@lid");
    assert_eq!(utils::normalize_jid("12036300000@g.us"), "12036300000@g.us");
    assert_eq!(
        utils::extract_number("51921826291:2@s.whatsapp.net"),
        "51921826291"
    );
    assert!(utils::is_url("Mira https://github.com/toZyn/ArcLight-rs"));
    assert!(!utils::is_url("texto sin enlaces"));
    assert_eq!(utils::format_uptime(90_061_000), "1d 1h 1m 1s");
    assert_eq!(utils::format_uptime(5_000), "5s");

    let id = utils::generate_bot_id();
    assert!(utils::is_own_bot_id(&id));
    assert_eq!(id.len(), utils::BOT_ID_PREFIX.len() + 14);
}

#[test]
fn test_db_persistence_and_lid_pn_merge() {
    let db = DatabaseManager::open_in_memory().unwrap();
    let lid = "9988776655@lid";
    let pn = "51911112222@s.whatsapp.net";

    db.update_user(lid, |u| {
        u.coins = 5000;
        u.warnings = 1;
        u.commands_used = 4;
        u.streak = 3;
    });
    db.update_user(pn, |u| {
        u.coins = 2500;
        u.warnings = 2;
        u.commands_used = 6;
        u.streak = 2;
    });

    let resolved = db.link_user(pn, lid);
    assert_eq!(resolved, pn);
    assert_eq!(db.resolve_user_id(lid), pn);
    assert_eq!(db.get_lid_for_pn(pn).as_deref(), Some(lid));

    let merged = db.get_user(lid);
    assert_eq!(merged.coins, 7500);
    assert_eq!(merged.warnings, 3);
    assert_eq!(merged.commands_used, 10);
    assert_eq!(merged.streak, 3);
}

#[test]
fn test_personalities_and_menu_horario() {
    let cfg = Config::default();
    let def = resolve_personality(None, "ping", &cfg);
    assert_eq!(def.id, "default");
    assert_eq!(def.emoji("🕓"), "🕓");

    let marin_ping = resolve_personality(Some("marin"), "ping", &cfg);
    assert_eq!(marin_ping.id, "marin");
    assert_eq!(marin_ping.name, "Marin Kitagawa");
    assert_eq!(marin_ping.emoji("🕓"), "⚡");
    assert_eq!(marin_ping.emoji("🌳"), "✿");

    let marin_play = resolve_personality(Some("marin"), "play", &cfg);
    assert_eq!(marin_play.emoji("🕓"), "🎧");
    assert_eq!(marin_play.emoji("🍙"), "🎵");

    let pe = phone_region("51921826291@s.whatsapp.net").unwrap();
    assert_eq!(pe.country, "Perú");
    assert!(phone_region("12345678@lid").is_none());

    // 14:30 UTC -> 09:30 in America/Lima (UTC-5) => "manana"
    let dt = Utc.with_ymd_and_hms(2026, 6, 15, 14, 30, 0).unwrap();
    let clock = get_menu_clock(
        "51921826291@s.whatsapp.net",
        "51921826291@s.whatsapp.net",
        &def,
        dt,
        None,
    );
    assert_eq!(clock.time, "09:30");
    assert_eq!(clock.period, "manana");
    assert_eq!(clock.source, "estimada");
    assert!(clock.greeting.contains("Hola buenos días"));
}

#[tokio::test]
async fn test_handler_commands_permissions_and_gating() {
    let (handler, bot, db, _) = make_test_env();
    let bot_dyn: Arc<dyn BotClient> = bot.clone();
    let owner = "50498273976@s.whatsapp.net";
    let user = "51988887777@s.whatsapp.net";

    // Ping via alias `!p`
    handler
        .handle_message(bot_dyn.clone(), raw_msg("m1", user, user, "!p"))
        .await
        .unwrap();
    let texts = bot.sent_texts();
    assert!(
        texts
            .iter()
            .any(|t| t.contains("Estado de ArcLight") && t.contains("Latencia"))
    );
    bot.take_sent();

    // Owner-only command blocked for normal user
    handler
        .handle_message(
            bot_dyn.clone(),
            raw_msg("m2", user, user, "!antiprivado on"),
        )
        .await
        .unwrap();
    assert!(
        bot.sent_texts()
            .iter()
            .any(|t| t.contains("reservado para el dueño"))
    );
    assert!(!db.get_bot_settings().antiprivado);
    bot.take_sent();

    // Owner enables antiprivado -> blocks normal DM `!ping`, allows `!code`
    handler
        .handle_message(
            bot_dyn.clone(),
            raw_msg("m3", owner, owner, "!antiprivado on"),
        )
        .await
        .unwrap();
    assert!(db.get_bot_settings().antiprivado);
    bot.take_sent();

    handler
        .handle_message(bot_dyn.clone(), raw_msg("m4", user, user, "!ping"))
        .await
        .unwrap();
    assert!(
        bot.take_sent().is_empty(),
        "antiprivado must block non-owner DM"
    );

    handler
        .handle_message(
            bot_dyn.clone(),
            raw_msg("m5", user, user, "!code 51988887777"),
        )
        .await
        .unwrap();
    assert!(bot.sent_texts().iter().any(|t| t.contains("Sub-Bot")));
    bot.take_sent();

    // Menu and menu categoria
    handler
        .handle_message(bot_dyn.clone(), raw_msg("m6", owner, owner, "!menu"))
        .await
        .unwrap();
    assert!(
        bot.sent_texts()
            .iter()
            .any(|t| t.contains("Versión") && t.contains("Database"))
    );
    bot.take_sent();

    handler
        .handle_message(
            bot_dyn.clone(),
            raw_msg("m7", owner, owner, "!menu categoria economia"),
        )
        .await
        .unwrap();
    assert!(
        bot.sent_texts()
            .iter()
            .any(|t| t.contains("!balance") && t.contains("!daily"))
    );
    bot.take_sent();
}

#[tokio::test]
async fn test_economy_flow() {
    let (handler, bot, db, _) = make_test_env();
    let bot_dyn: Arc<dyn BotClient> = bot.clone();
    let user = "51944445555@s.whatsapp.net";

    handler
        .handle_message(bot_dyn.clone(), raw_msg("e1", user, user, "!daily"))
        .await
        .unwrap();
    let u = db.get_user(user);
    assert_eq!(u.coins, 30_000);
    assert_eq!(u.streak, 1);
    bot.take_sent();

    // Second daily immediately blocked by 24h cooldown
    handler
        .handle_message(bot_dyn.clone(), raw_msg("e2", user, user, "!daily"))
        .await
        .unwrap();
    assert!(bot.sent_texts().iter().any(|t| t.contains("Ya reclamaste")));
    bot.take_sent();

    // Work adds 2000..3999
    handler
        .handle_message(bot_dyn.clone(), raw_msg("e3", user, user, "!work"))
        .await
        .unwrap();
    let u2 = db.get_user(user);
    assert!(u2.coins >= 32_000 && u2.coins < 34_000);
    bot.take_sent();

    // Balance displays updated coins
    handler
        .handle_message(bot_dyn.clone(), raw_msg("e4", user, user, "!bal"))
        .await
        .unwrap();
    assert!(
        bot.sent_texts()
            .iter()
            .any(|t| t.contains(&format!("¥{}", u2.coins)))
    );
}

#[tokio::test]
async fn test_group_moderation_hooks_and_warnings() {
    let (handler, bot, db, _) = make_test_env();
    let bot_dyn: Arc<dyn BotClient> = bot.clone();
    let group_jid = "120363011112222@g.us";
    let admin = "51911110000@s.whatsapp.net";
    let member = "51922220000@s.whatsapp.net";
    bot.set_group(sample_group(
        group_jid,
        "51900000000",
        "51911110000",
        "51922220000",
    ));

    // Enable antilink + advertencias (3-warning escalation)
    handler
        .handle_message(
            bot_dyn.clone(),
            raw_msg("g1", group_jid, admin, "!antilink on"),
        )
        .await
        .unwrap();
    handler
        .handle_message(
            bot_dyn.clone(),
            raw_msg("g2", group_jid, admin, "!advertencias on"),
        )
        .await
        .unwrap();
    bot.take_sent();

    // Member sends WhatsApp group link 4 times -> 3 warnings then kick on 4th
    for i in 1..=4 {
        handler
            .handle_message(
                bot_dyn.clone(),
                raw_msg(
                    &format!("link{i}"),
                    group_jid,
                    member,
                    "Únanse https://chat.whatsapp.com/ABCDEF1234567890",
                ),
            )
            .await
            .unwrap();
    }
    {
        let ops = bot.participant_ops.lock().unwrap();
        assert_eq!(ops.len(), 1);
        assert_eq!(ops[0].2, GroupParticipantAction::Remove);
    }

    // Group settings: !cerrar / !abrir
    handler
        .handle_message(bot_dyn.clone(), raw_msg("g3", group_jid, admin, "!cerrar"))
        .await
        .unwrap();
    handler
        .handle_message(bot_dyn.clone(), raw_msg("g4", group_jid, admin, "!abrir"))
        .await
        .unwrap();
    {
        let sops = bot.setting_ops.lock().unwrap();
        assert_eq!(sops[0].1, GroupSettingAction::Close);
        assert_eq!(sops[1].1, GroupSettingAction::Open);
    }

    // Welcome hook on participant join
    bot.take_sent();
    handler
        .handle_participants(
            bot_dyn.clone(),
            ParticipantUpdate {
                group_jid: group_jid.to_string(),
                action: "add".to_string(),
                participants: vec![member.to_string()],
                author: None,
            },
        )
        .await
        .unwrap();
    assert!(bot.sent_texts().iter().any(|t| t.contains("Bienvenid@")));

    // Activity hook recorded messages
    assert!(db.get_group(group_jid).users.contains_key(member));
}

#[test]
fn test_games_logic_and_conecta4_render() {
    // PPT outcomes
    assert_eq!(PptMove::Piedra.outcome(PptMove::Tijera), 1);
    assert_eq!(PptMove::Papel.outcome(PptMove::Piedra), 1);
    assert_eq!(PptMove::Tijera.outcome(PptMove::Papel), 1);
    assert_eq!(PptMove::Piedra.outcome(PptMove::Piedra), 0);
    assert_eq!(PptMove::Piedra.outcome(PptMove::Papel), -1);

    // Tic-Tac-Toe minimax must block immediate opponent win
    let board = [1, 1, 0, 0, 2, 0, 0, 0, 0];
    assert_eq!(ttt_winner(&board), None);
    let optimal = ttt_optimal_moves(&board, 2);
    assert_eq!(optimal, vec![2], "minimax must block position 2");

    // Connect 4 AI takes winning column and renders JPEG natively
    let mut c4 = C4Board::default();
    c4.drop_disc(0, 2);
    c4.drop_disc(1, 2);
    c4.drop_disc(2, 2);
    let ai_move = c4.best_ai_move(2, "medio");
    assert_eq!(ai_move, Some(3), "Conecta4 AI must take winning column 3");
    c4.drop_disc(3, 2);
    assert!(c4.winning_cells().is_some());

    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
    let jpg = c4.render_jpeg(&assets).expect("render conecta4 jpeg");
    assert!(
        jpg.starts_with(&[0xFF, 0xD8, 0xFF]),
        "output must be valid JPEG"
    );
    assert!(jpg.len() > 5_000);
}

#[test]
fn test_call_agent_audio_pipeline() {
    let mut pcm = Vec::new();
    for i in 0..1600i16 {
        let sample = ((i as f64 * 0.1).sin() * 12000.0) as i16;
        pcm.extend_from_slice(&sample.to_le_bytes());
    }
    let wav = call_agent::pcm_to_wav(&pcm, call_agent::SAMPLE_RATE);
    assert_eq!(&wav[0..4], b"RIFF");
    let decoded = call_agent::wav_to_pcm16k(&wav).unwrap();
    assert_eq!(decoded.len(), pcm.len());
    assert!(call_agent::pcm_rms(&decoded) > call_agent::VAD_RMS);

    let norm = call_agent::normalize_pcm(&pcm);
    assert!(norm.len() > pcm.len());
    assert_eq!(
        call_agent::clean_speech_text("```rs\ncode\n``` Hola *mundo* https://example.com"),
        "Hola mundo"
    );
    assert!(call_agent::is_hallucination("Gracias por ver este video"));
    assert!(!call_agent::is_hallucination("Hola grupo"));
}

#[test]
fn test_media_ssrf_webp_exif_and_zip() {
    assert!(!media::is_public_ip(IpAddr::V4(Ipv4Addr::new(
        127, 0, 0, 1
    ))));
    assert!(!media::is_public_ip(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1))));
    assert!(!media::is_public_ip(IpAddr::V4(Ipv4Addr::new(
        192, 168, 1, 1
    ))));
    assert!(!media::is_public_ip(IpAddr::V4(Ipv4Addr::new(
        169, 254, 169, 254
    ))));
    assert!(!media::is_public_ip(IpAddr::V4(Ipv4Addr::new(
        100, 64, 0, 1
    ))));
    assert!(!media::is_public_ip(IpAddr::V6(Ipv6Addr::LOCALHOST)));
    assert!(media::is_public_ip(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8))));
    assert!(media::is_public_ip(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1))));

    // Create a PNG in memory, convert to WebP sticker with EXIF, verify RIFF/WEBP/EXIF
    let img = image::RgbaImage::from_pixel(64, 64, image::Rgba([120, 40, 220, 255]));
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let sticker = media::image_to_sticker_webp(&png.into_inner(), "TestPack", "ArcLight").unwrap();
    assert_eq!(&sticker[0..4], b"RIFF");
    assert_eq!(&sticker[8..12], b"WEBP");
    assert!(sticker.windows(4).any(|w| w == b"EXIF"));
    assert!(sticker.windows(8).any(|w| w == b"TestPack"));

    // Verify pure-Rust ZIP store writer
    let zip = media::build_zip_store(&[("tray.png", b"PNGDATA"), ("1.webp", b"WEBPDATA")]);
    assert_eq!(&zip[0..4], &[0x50, 0x4B, 0x03, 0x04]);
    assert!(zip.windows(4).any(|w| w == [0x50, 0x4B, 0x05, 0x06]));
}

#[test]
fn test_svg_sanitizer_and_all_24_visual_canvas_templates() {
    assert!(canvas_engine::sanitize_svg("<svg><rect width='10' height='10'/></svg>").is_ok());
    assert!(canvas_engine::sanitize_svg("<svg><script>alert(1)</script></svg>").is_err());
    assert!(canvas_engine::sanitize_svg("<svg><foreignObject/></svg>").is_err());

    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
    let cmds = all_visual_commands();
    assert_eq!(cmds.len(), 24);
    for cmd in cmds {
        let jpg = render_visual_template(
            cmd.kind,
            "Titulo|Subtitulo|Cuerpo de prueba",
            "Tester",
            None,
            &assets,
        )
        .unwrap_or_else(|e| panic!("Visual {} failed: {e}", cmd.name));
        assert!(
            jpg.starts_with(&[0xFF, 0xD8, 0xFF]),
            "{} did not produce valid JPEG",
            cmd.name
        );
        assert!(jpg.len() > 2_000);
    }
}

#[tokio::test]
async fn test_brat_sticker_and_image_command() {
    let (handler, bot, _, _) = make_test_env();
    let bot_dyn: Arc<dyn BotClient> = bot.clone();
    let user = "51977776666@s.whatsapp.net";

    handler
        .handle_message(
            bot_dyn.clone(),
            raw_msg("b1", user, user, "!brat hola arclight"),
        )
        .await
        .unwrap();
    let sent = bot.take_sent();
    assert!(sent.iter().any(
        |s| matches!(&s.msg, OutgoingMessage::Sticker { bytes, .. } if bytes.starts_with(b"RIFF"))
    ));

    handler
        .handle_message(
            bot_dyn.clone(),
            raw_msg("b2", user, user, "!brat -img hola arclight"),
        )
        .await
        .unwrap();
    let sent2 = bot.take_sent();
    assert!(sent2.iter().any(|s| matches!(&s.msg, OutgoingMessage::Image { bytes, .. } if bytes.starts_with(&[0xFF, 0xD8, 0xFF]))));
}
