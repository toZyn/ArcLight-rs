pub mod ai;
pub mod descargas;
pub mod duenos;
pub mod economia;
pub mod general;
pub mod grupos;
pub mod herramientas;
pub mod juegos;
pub mod stickers;
pub mod subbots;
pub mod visual;

use std::sync::Arc;

use crate::handler::CommandHandler;

/// Register all migrated ArcLight commands and hooks onto the `CommandHandler`.
pub fn register_all(handler: &mut CommandHandler) {
    // Hooks (order preserved: activity -> moderation -> games -> reactstickers)
    handler.register_hook(Arc::new(grupos::ActivityHook));
    handler.register_hook(Arc::new(grupos::AntibotHook));
    handler.register_hook(Arc::new(grupos::AntilinkHook));
    handler.register_hook(Arc::new(grupos::AntistatusHook));
    handler.register_hook(Arc::new(grupos::WelcomeHook));
    handler.register_hook(Arc::new(juegos::PptHook));
    handler.register_hook(Arc::new(juegos::TresEnRayaHook));
    handler.register_hook(Arc::new(juegos::Conecta4Hook));
    handler.register_hook(Arc::new(stickers::ReactStickersHook));

    // General
    handler.register_command(Arc::new(general::MenuCommand));
    handler.register_command(Arc::new(general::PingCommand));

    // Economía
    handler.register_command(Arc::new(economia::BalanceCommand));
    handler.register_command(Arc::new(economia::WorkCommand));
    handler.register_command(Arc::new(economia::CrimeCommand));
    handler.register_command(Arc::new(economia::DailyCommand));

    // Dueños
    handler.register_command(Arc::new(duenos::AntiprivadoCommand));
    handler.register_command(Arc::new(duenos::CallTwoCommand));
    handler.register_command(Arc::new(duenos::EvalCommand));
    handler.register_command(Arc::new(duenos::PullCommand));

    // Sub-Bots
    handler.register_command(Arc::new(subbots::BotsCommand));
    handler.register_command(Arc::new(subbots::LogoutCommand));
    handler.register_command(Arc::new(subbots::SelfCommand));
    handler.register_command(Arc::new(subbots::SubbotCommand));

    // Inteligencia Artificial
    handler.register_command(Arc::new(ai::ChatGptCommand));
    handler.register_command(Arc::new(ai::GeminiCommand));
    handler.register_command(Arc::new(ai::ImgIaCommand));
    handler.register_command(Arc::new(ai::CanvasAiCommand));

    // Juegos
    handler.register_command(Arc::new(juegos::PptCommand));
    handler.register_command(Arc::new(juegos::TresEnRayaCommand));
    handler.register_command(Arc::new(juegos::Conecta4Command));

    // Grupos (18 commands)
    handler.register_command(Arc::new(grupos::AdapterCommand));
    handler.register_command(Arc::new(grupos::AdvertenciasCommand));
    handler.register_command(Arc::new(grupos::AntibotCommand));
    handler.register_command(Arc::new(grupos::AntilinkCommand));
    handler.register_command(Arc::new(grupos::AntistatusCommand));
    handler.register_command(Arc::new(grupos::BotToggleCommand));
    handler.register_command(Arc::new(grupos::ByeCommand));
    handler.register_command(Arc::new(grupos::DelPrimaryCommand));
    handler.register_command(Arc::new(grupos::GhostsCommand));
    handler.register_command(Arc::new(grupos::GrupoCommand));
    handler.register_command(Arc::new(grupos::HidetagCommand));
    handler.register_command(Arc::new(grupos::KickCommand));
    handler.register_command(Arc::new(grupos::PromoteCommand));
    handler.register_command(Arc::new(grupos::SetPpCommand));
    handler.register_command(Arc::new(grupos::SetPrimaryCommand));
    handler.register_command(Arc::new(grupos::TagAllCommand));
    handler.register_command(Arc::new(grupos::TemaCommand));
    handler.register_command(Arc::new(grupos::WelcomeCommand));

    // Descargas (8 commands)
    handler.register_command(Arc::new(descargas::FacebookCommand));
    handler.register_command(Arc::new(descargas::InstagramCommand));
    handler.register_command(Arc::new(descargas::MediafireCommand));
    handler.register_command(Arc::new(descargas::PinterestCommand));
    handler.register_command(Arc::new(descargas::PlayCommand));
    handler.register_command(Arc::new(descargas::Play2Command));
    handler.register_command(Arc::new(descargas::TikTokCommand));
    handler.register_command(Arc::new(descargas::YtSearchCommand));

    // Herramientas (6 commands)
    handler.register_command(Arc::new(herramientas::FetchCommand));
    handler.register_command(Arc::new(herramientas::GetCommand));
    handler.register_command(Arc::new(herramientas::JoinCommand));
    handler.register_command(Arc::new(herramientas::StickerCommand));
    handler.register_command(Arc::new(herramientas::StepsCommand));
    handler.register_command(Arc::new(herramientas::ToUrlCommand));

    // Stickers (4 commands)
    handler.register_command(Arc::new(stickers::BratCommand));
    handler.register_command(Arc::new(stickers::ReactStickersCommand));
    handler.register_command(Arc::new(stickers::StickerAudioCommand));
    handler.register_command(Arc::new(stickers::StickerPackCommand));

    // Visual (Canvas) (24 commands)
    for cmd in visual::all_visual_commands() {
        handler.register_command(Arc::new(cmd));
    }
}
