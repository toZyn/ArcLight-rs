use anyhow::Result;
use async_trait::async_trait;
use chrono::Utc;
use dashmap::DashMap;
use image::DynamicImage;
use rand::Rng;
use std::io::Cursor;
use std::path::Path;
use std::sync::LazyLock;

use crate::bot::OutgoingMessage;
use crate::handler::{Command, CommandContext, CommandMeta, Hook, HookContext};
use crate::serializer::SerializedMessage;
use crate::utils;

// ============================================================================
// 1. PIEDRA, PAPEL O TIJERA (ppt / rps)
// ============================================================================

const PPT_COOLDOWN_MS: i64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PptMove {
    Piedra,
    Papel,
    Tijera,
}

impl PptMove {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "piedra" | "rock" | "🪨" => Some(Self::Piedra),
            "papel" | "paper" | "📄" => Some(Self::Papel),
            "tijera" | "tijeras" | "scissors" | "✂️" => Some(Self::Tijera),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Piedra => "🪨 Piedra",
            Self::Papel => "📄 Papel",
            Self::Tijera => "✂️ Tijera",
        }
    }

    /// Returns 1 if `self` beats `other`, -1 if `other` beats `self`, 0 on tie.
    pub fn outcome(self, other: Self) -> i8 {
        match (self, other) {
            (a, b) if a == b => 0,
            (Self::Piedra, Self::Tijera)
            | (Self::Papel, Self::Piedra)
            | (Self::Tijera, Self::Papel) => 1,
            _ => -1,
        }
    }
}

#[derive(Debug, Clone)]
struct PptDuel {
    p1: String,
    p2: String,
    bet: i64,
    accepted: bool,
    m1: Option<PptMove>,
    m2: Option<PptMove>,
}

static PPT_DUELS: LazyLock<DashMap<String, PptDuel>> = LazyLock::new(DashMap::new);

pub struct PptHook;
#[async_trait]
impl Hook for PptHook {
    fn name(&self) -> &'static str {
        "ppt"
    }

    async fn before(&self, m: &SerializedMessage, ctx: &HookContext) -> Result<bool> {
        if !m.is_group || m.from_me {
            return Ok(false);
        }
        let body = m.body.trim().to_lowercase();
        let Some(mut entry) = PPT_DUELS.get_mut(&m.chat) else {
            return Ok(false);
        };
        let duel = entry.value_mut();

        if !duel.accepted {
            if m.sender == duel.p2 && body == "aceptar" {
                duel.accepted = true;
                let _ = m
                    .reply_text("✂️ ¡Duelo aceptado! Ambos escriban `piedra`, `papel` o `tijera`.")
                    .await;
                return Ok(true);
            }
            if m.sender == duel.p2 && body == "rechazar" {
                drop(entry);
                PPT_DUELS.remove(&m.chat);
                let _ = m.reply_text("✂️ Duelo rechazado.").await;
                return Ok(true);
            }
            return Ok(false);
        }

        if let Some(mv) = PptMove::parse(&body) {
            if m.sender == duel.p1 && duel.m1.is_none() {
                duel.m1 = Some(mv);
            } else if m.sender == duel.p2 && duel.m2.is_none() {
                duel.m2 = Some(mv);
            } else {
                return Ok(false);
            }
            if let (Some(m1), Some(m2)) = (duel.m1, duel.m2) {
                let finished = duel.clone();
                drop(entry);
                PPT_DUELS.remove(&m.chat);
                let res = m1.outcome(m2);
                let msg = match res {
                    0 => format!(
                        "✂️ *Empate*\n@{} ({}) vs @{} ({})",
                        utils::extract_number(&finished.p1),
                        m1.label(),
                        utils::extract_number(&finished.p2),
                        m2.label()
                    ),
                    1 => {
                        if finished.bet > 0 {
                            ctx.db
                                .update_user(&finished.p1, |u| u.coins += finished.bet);
                            ctx.db.update_user(&finished.p2, |u| {
                                u.coins = (u.coins - finished.bet).max(0)
                            });
                        }
                        format!(
                            "🏆 Ganó @{} ({}) contra @{} ({})!{}",
                            utils::extract_number(&finished.p1),
                            m1.label(),
                            utils::extract_number(&finished.p2),
                            m2.label(),
                            if finished.bet > 0 {
                                format!(" (+¥{})", finished.bet)
                            } else {
                                String::new()
                            }
                        )
                    }
                    _ => {
                        if finished.bet > 0 {
                            ctx.db
                                .update_user(&finished.p2, |u| u.coins += finished.bet);
                            ctx.db.update_user(&finished.p1, |u| {
                                u.coins = (u.coins - finished.bet).max(0)
                            });
                        }
                        format!(
                            "🏆 Ganó @{} ({}) contra @{} ({})!{}",
                            utils::extract_number(&finished.p2),
                            m2.label(),
                            utils::extract_number(&finished.p1),
                            m1.label(),
                            if finished.bet > 0 {
                                format!(" (+¥{})", finished.bet)
                            } else {
                                String::new()
                            }
                        )
                    }
                };
                let _ = ctx
                    .bot
                    .send(
                        &m.chat,
                        OutgoingMessage::text_with_mentions(msg, vec![finished.p1, finished.p2]),
                        None,
                    )
                    .await;
                return Ok(true);
            }
            return Ok(true);
        }
        Ok(false)
    }
}

pub struct PptCommand;
#[async_trait]
impl Command for PptCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "ppt",
            &["rps"],
            "Juega Piedra, Papel o Tijera contra el bot o reta a un usuario.",
            "juegos",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let icon = ctx.personality.emoji("🍙");
        if let Some(target) = ctx
            .serializer
            .resolve_target(&ctx.bot, &ctx.db, m, false)
            .await
            && m.is_group
            && target.jid != m.sender
        {
            let bet: i64 = ctx
                .args
                .iter()
                .find_map(|a| a.parse::<i64>().ok())
                .unwrap_or(0);
            if bet > 0 && bet < 50 {
                m.reply_text(format!("> {icon} La apuesta mínima es de *¥50*."))
                    .await?;
                return Ok(());
            }
            PPT_DUELS.insert(
                m.chat.clone(),
                PptDuel {
                    p1: m.sender.clone(),
                    p2: target.jid.clone(),
                    bet,
                    accepted: false,
                    m1: None,
                    m2: None,
                },
            );
            m.reply(OutgoingMessage::text_with_mentions(
                format!(
                    "> {icon} *Duelo PPT*\n@{} retó a @{}{}.\nEscribe *aceptar* o *rechazar*.",
                    m.sender_number,
                    utils::extract_number(&target.mention),
                    if bet > 0 {
                        format!(" por *¥{bet}*")
                    } else {
                        String::new()
                    }
                ),
                vec![m.sender.clone(), target.mention],
            ))
            .await?;
            return Ok(());
        }

        let Some(player) = ctx.args.first().and_then(|a| PptMove::parse(a)) else {
            m.reply_text(format!(
                "> {icon} Uso: *{}ppt piedra|papel|tijera* o *{}ppt @usuario [apuesta]*",
                ctx.prefix, ctx.prefix
            ))
            .await?;
            return Ok(());
        };

        let now = Utc::now().timestamp_millis();
        let user = ctx.db.get_user(&m.sender);
        if now < user.ppt_cd {
            let sec = ((user.ppt_cd - now) + 999) / 1000;
            m.reply_text(format!("> {icon} Espera *{sec}s* para volver a jugar."))
                .await?;
            return Ok(());
        }

        let (bot_move, delta, label) = {
            let mut rng = rand::thread_rng();
            let all = [PptMove::Piedra, PptMove::Papel, PptMove::Tijera];
            let bm = all[rng.gen_range(0..3)];
            match player.outcome(bm) {
                1 => (bm, rng.gen_range(3000..5500), "¡Ganaste!"),
                0 => (bm, rng.gen_range(800..1500), "¡Empate!"),
                _ => (bm, -rng.gen_range(1000..3000), "Perdiste..."),
            }
        };

        let updated = ctx.db.update_user(&m.sender, |u| {
            u.coins = (u.coins + delta).max(0);
            u.ppt_cd = now + PPT_COOLDOWN_MS;
        });

        let sign = if delta >= 0 {
            format!("+¥{delta}")
        } else {
            format!("-¥{}", -delta)
        };
        m.reply_text(format!(
            "> {icon} *{label}*\n• Tú: {}\n• Bot: {}\n• Cambio: `{sign}` | Saldo: `¥{}`",
            player.label(),
            bot_move.label(),
            updated.coins
        ))
        .await?;
        Ok(())
    }
}

// ============================================================================
// 2. TRES EN RAYA (tresenraya / gato / tictactoe) with exact Minimax
// ============================================================================

const TTT_LINES: [[usize; 3]; 8] = [
    [0, 1, 2],
    [3, 4, 5],
    [6, 7, 8],
    [0, 3, 6],
    [1, 4, 7],
    [2, 5, 8],
    [0, 4, 8],
    [2, 4, 6],
];

pub fn ttt_winner(board: &[u8; 9]) -> Option<u8> {
    for [a, b, c] in TTT_LINES {
        if board[a] != 0 && board[a] == board[b] && board[b] == board[c] {
            return Some(board[a]);
        }
    }
    None
}

/// Exact minimax score for Tic-Tac-Toe (`player`: 1 or 2).
pub fn ttt_minimax(board: &mut [u8; 9], turn: u8, depth: i32) -> i32 {
    if let Some(w) = ttt_winner(board) {
        return if w == turn { 10 - depth } else { depth - 10 };
    }
    if board.iter().all(|&c| c != 0) {
        return 0;
    }
    let next = if turn == 1 { 2 } else { 1 };
    let mut best = i32::MIN;
    for i in 0..9 {
        if board[i] == 0 {
            board[i] = turn;
            let val = -ttt_minimax(board, next, depth + 1);
            board[i] = 0;
            if val > best {
                best = val;
            }
        }
    }
    best
}

pub fn ttt_optimal_moves(board: &[u8; 9], turn: u8) -> Vec<usize> {
    let mut copy = *board;
    let next = if turn == 1 { 2 } else { 1 };
    let mut best = i32::MIN;
    let mut moves = Vec::new();
    for i in 0..9 {
        if copy[i] == 0 {
            copy[i] = turn;
            let val = -ttt_minimax(&mut copy, next, 1);
            copy[i] = 0;
            if val > best {
                best = val;
                moves.clear();
                moves.push(i);
            } else if val == best {
                moves.push(i);
            }
        }
    }
    moves
}

#[derive(Debug, Clone)]
struct TttGame {
    p1: String,
    p2: String,
    bet: i64,
    accepted: bool,
    board: [u8; 9],
    turn: u8,
    p1_moves: u32,
    p1_optimal: u32,
    p2_moves: u32,
    p2_optimal: u32,
}

impl TttGame {
    fn render_board(&self) -> String {
        let cell = |i: usize| match self.board[i] {
            1 => "❌",
            2 => "⭕",
            _ => "⬜",
        };
        format!(
            "   0  1  2\nx {} {} {}\ny {} {} {}\nz {} {} {}",
            cell(0),
            cell(1),
            cell(2),
            cell(3),
            cell(4),
            cell(5),
            cell(6),
            cell(7),
            cell(8)
        )
    }
}

static TTT_GAMES: LazyLock<DashMap<String, TttGame>> = LazyLock::new(DashMap::new);

fn parse_ttt_coord(s: &str) -> Option<usize> {
    let b = s.trim().to_lowercase();
    let bytes = b.as_bytes();
    if bytes.len() != 2 {
        return None;
    }
    let row = match bytes[0] {
        b'x' => 0,
        b'y' => 1,
        b'z' => 2,
        _ => return None,
    };
    let col = match bytes[1] {
        b'0' => 0,
        b'1' => 1,
        b'2' => 2,
        _ => return None,
    };
    Some(row * 3 + col)
}

pub struct TresEnRayaHook;
#[async_trait]
impl Hook for TresEnRayaHook {
    fn name(&self) -> &'static str {
        "tresenraya"
    }

    async fn before(&self, m: &SerializedMessage, ctx: &HookContext) -> Result<bool> {
        if !m.is_group || m.from_me {
            return Ok(false);
        }
        let body = m.body.trim().to_lowercase();
        let Some(mut entry) = TTT_GAMES.get_mut(&m.chat) else {
            return Ok(false);
        };
        let game = entry.value_mut();

        if !game.accepted {
            if m.sender == game.p2 && body == "aceptar" {
                game.accepted = true;
                let board = game.render_board();
                let p1_num = utils::extract_number(&game.p1);
                let _ = m
                    .reply_text(format!(
                        "❌⭕ *Tres en Raya*\n\n{board}\n\nTurno de @{p1_num} (❌). Usa `x0..z2`."
                    ))
                    .await;
                return Ok(true);
            }
            if m.sender == game.p2 && body == "rechazar" {
                drop(entry);
                TTT_GAMES.remove(&m.chat);
                let _ = m
                    .reply_text("❌ Invitación de Tres en Raya rechazada.")
                    .await;
                return Ok(true);
            }
            return Ok(false);
        }

        if (body == "rendirse" || body == "salir") && (m.sender == game.p1 || m.sender == game.p2) {
            let winner = if m.sender == game.p1 {
                game.p2.clone()
            } else {
                game.p1.clone()
            };
            drop(entry);
            TTT_GAMES.remove(&m.chat);
            let _ = ctx
                .bot
                .send(
                    &m.chat,
                    OutgoingMessage::text_with_mentions(
                        format!("🏳️ Rendición. ¡Ganó @{}!", utils::extract_number(&winner)),
                        vec![winner],
                    ),
                    None,
                )
                .await;
            return Ok(true);
        }

        let Some(idx) = parse_ttt_coord(&body) else {
            return Ok(false);
        };
        let expected = if game.turn == 1 { &game.p1 } else { &game.p2 };
        if &m.sender != expected || game.board[idx] != 0 {
            return Ok(false);
        }

        let opt = ttt_optimal_moves(&game.board, game.turn);
        let is_opt = opt.contains(&idx);
        if game.turn == 1 {
            game.p1_moves += 1;
            if is_opt {
                game.p1_optimal += 1;
            }
        } else {
            game.p2_moves += 1;
            if is_opt {
                game.p2_optimal += 1;
            }
        }
        game.board[idx] = game.turn;

        if let Some(w) = ttt_winner(&game.board) {
            let finished = game.clone();
            drop(entry);
            TTT_GAMES.remove(&m.chat);
            let (win_jid, lose_jid, lose_moves, lose_opt) = if w == 1 {
                (
                    finished.p1.clone(),
                    finished.p2.clone(),
                    finished.p2_moves,
                    finished.p2_optimal,
                )
            } else {
                (
                    finished.p2.clone(),
                    finished.p1.clone(),
                    finished.p1_moves,
                    finished.p1_optimal,
                )
            };
            let reward = if finished.bet > 0 { finished.bet } else { 200 };
            ctx.db.update_user(&win_jid, |u| u.coins += reward);
            if finished.bet > 0 {
                ctx.db
                    .update_user(&lose_jid, |u| u.coins = (u.coins - finished.bet).max(0));
            }
            let iq_pct = (lose_opt * 100).checked_div(lose_moves).unwrap_or(0);
            let bonus_note = if lose_moves >= 2 && iq_pct >= 60 {
                let bonus = 15 + ((iq_pct - 60) as i64 * 35 / 40).min(35);
                ctx.db.update_user(&lose_jid, |u| u.coins += bonus);
                format!(
                    "\n🧠 Inteligencia de @{}: `{iq_pct}%` (+¥{bonus} bono)",
                    utils::extract_number(&lose_jid)
                )
            } else {
                String::new()
            };
            let _ = ctx
                .bot
                .send(
                    &m.chat,
                    OutgoingMessage::text_with_mentions(
                        format!(
                            "🏆 *¡Ganó @{}!* (+¥{reward})\n\n{}{bonus_note}",
                            utils::extract_number(&win_jid),
                            finished.render_board()
                        ),
                        vec![win_jid, lose_jid],
                    ),
                    None,
                )
                .await;
            return Ok(true);
        }

        if game.board.iter().all(|&c| c != 0) {
            let board = game.render_board();
            drop(entry);
            TTT_GAMES.remove(&m.chat);
            let _ = m.reply_text(format!("🤝 *Empate*\n\n{board}")).await;
            return Ok(true);
        }

        game.turn = if game.turn == 1 { 2 } else { 1 };
        let next_jid = if game.turn == 1 {
            game.p1.clone()
        } else {
            game.p2.clone()
        };
        let sym = if game.turn == 1 { "❌" } else { "⭕" };
        let board = game.render_board();
        let _ = ctx
            .bot
            .send(
                &m.chat,
                OutgoingMessage::text_with_mentions(
                    format!(
                        "{board}\n\nTurno de @{} ({sym})",
                        utils::extract_number(&next_jid)
                    ),
                    vec![next_jid],
                ),
                None,
            )
            .await;
        Ok(true)
    }
}

pub struct TresEnRayaCommand;
#[async_trait]
impl Command for TresEnRayaCommand {
    fn meta(&self) -> CommandMeta {
        let mut m = CommandMeta::new(
            "tresenraya",
            &["gato", "tictactoe"],
            "Juega Tres en Raya en grupo contra otro usuario.",
            "juegos",
        );
        m.group = true;
        m
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let icon = ctx.personality.emoji("🍙");
        let Some(target) = ctx
            .serializer
            .resolve_target(&ctx.bot, &ctx.db, m, false)
            .await
        else {
            m.reply_text(format!(
                "> {icon} Uso: *{}tresenraya @usuario [apuesta]*",
                ctx.prefix
            ))
            .await?;
            return Ok(());
        };
        if target.jid == m.sender {
            m.reply_text(format!("> {icon} No puedes retarte a ti mismo."))
                .await?;
            return Ok(());
        }
        let bet: i64 = ctx
            .args
            .iter()
            .find_map(|a| a.parse::<i64>().ok())
            .unwrap_or(0);
        if bet > 0 && bet < 50 {
            m.reply_text(format!("> {icon} La apuesta mínima es de *¥50*."))
                .await?;
            return Ok(());
        }
        TTT_GAMES.insert(
            m.chat.clone(),
            TttGame {
                p1: m.sender.clone(),
                p2: target.jid.clone(),
                bet,
                accepted: false,
                board: [0; 9],
                turn: 1,
                p1_moves: 0,
                p1_optimal: 0,
                p2_moves: 0,
                p2_optimal: 0,
            },
        );
        m.reply(OutgoingMessage::text_with_mentions(
            format!(
                "> {icon} *Tres en Raya*\n@{} retó a @{}{}.\nEscribe *aceptar* o *rechazar*.",
                m.sender_number,
                utils::extract_number(&target.mention),
                if bet > 0 {
                    format!(" por *¥{bet}*")
                } else {
                    String::new()
                }
            ),
            vec![m.sender.clone(), target.mention],
        ))
        .await?;
        Ok(())
    }
}

// ============================================================================
// 3. CONECTA 4 (conecta4 / connect4 / c4) with Alpha-Beta AI & Native Renderer
// ============================================================================

pub const C4_ROWS: usize = 6;
pub const C4_COLS: usize = 7;

#[derive(Debug, Clone)]
pub struct C4Board {
    pub grid: [[u8; C4_COLS]; C4_ROWS], // 0=empty, 1=red, 2=yellow
    pub last_move: Option<(usize, usize)>,
}

impl Default for C4Board {
    fn default() -> Self {
        Self {
            grid: [[0; C4_COLS]; C4_ROWS],
            last_move: None,
        }
    }
}

impl C4Board {
    pub fn drop_disc(&mut self, col: usize, player: u8) -> Option<usize> {
        if col >= C4_COLS {
            return None;
        }
        for row in (0..C4_ROWS).rev() {
            if self.grid[row][col] == 0 {
                self.grid[row][col] = player;
                self.last_move = Some((row, col));
                return Some(row);
            }
        }
        None
    }

    pub fn undo(&mut self, row: usize, col: usize) {
        self.grid[row][col] = 0;
    }

    pub fn winning_cells(&self) -> Option<(u8, Vec<(usize, usize)>)> {
        let dirs = [(0isize, 1isize), (1, 0), (1, 1), (1, -1)];
        for (r, row) in self.grid.iter().enumerate() {
            for (c, &p) in row.iter().enumerate() {
                if p == 0 {
                    continue;
                }
                for (dr, dc) in dirs {
                    let mut cells = vec![(r, c)];
                    for k in 1..4isize {
                        let nr = r as isize + dr * k;
                        let nc = c as isize + dc * k;
                        if nr >= 0
                            && nr < C4_ROWS as isize
                            && nc >= 0
                            && nc < C4_COLS as isize
                            && self.grid[nr as usize][nc as usize] == p
                        {
                            cells.push((nr as usize, nc as usize));
                        } else {
                            break;
                        }
                    }
                    if cells.len() == 4 {
                        return Some((p, cells));
                    }
                }
            }
        }
        None
    }

    pub fn is_full(&self) -> bool {
        (0..C4_COLS).all(|c| self.grid[0][c] != 0)
    }

    fn evaluate(&self, ai: u8) -> i32 {
        let opp = if ai == 1 { 2 } else { 1 };
        let mut score = 0;
        // Center column preference
        for row in &self.grid {
            if row[3] == ai {
                score += 4;
            } else if row[3] == opp {
                score -= 4;
            }
        }
        let score_window = |w: [u8; 4]| -> i32 {
            let a = w.iter().filter(|&&x| x == ai).count();
            let o = w.iter().filter(|&&x| x == opp).count();
            let e = w.iter().filter(|&&x| x == 0).count();
            if a == 4 {
                10_000
            } else if a == 3 && e == 1 {
                12
            } else if a == 2 && e == 2 {
                3
            } else if o == 3 && e == 1 {
                -15
            } else if o == 2 && e == 2 {
                -3
            } else {
                0
            }
        };
        for row in &self.grid {
            for c in 0..=C4_COLS - 4 {
                score += score_window([row[c], row[c + 1], row[c + 2], row[c + 3]]);
            }
        }
        for c in 0..C4_COLS {
            for r in 0..=C4_ROWS - 4 {
                score += score_window([
                    self.grid[r][c],
                    self.grid[r + 1][c],
                    self.grid[r + 2][c],
                    self.grid[r + 3][c],
                ]);
            }
        }
        for r in 0..=C4_ROWS - 4 {
            for c in 0..=C4_COLS - 4 {
                score += score_window([
                    self.grid[r][c],
                    self.grid[r + 1][c + 1],
                    self.grid[r + 2][c + 2],
                    self.grid[r + 3][c + 3],
                ]);
                score += score_window([
                    self.grid[r + 3][c],
                    self.grid[r + 2][c + 1],
                    self.grid[r + 1][c + 2],
                    self.grid[r][c + 3],
                ]);
            }
        }
        score
    }

    fn alphabeta(
        &mut self,
        depth: u8,
        mut alpha: i32,
        mut beta: i32,
        maximizing: bool,
        ai: u8,
    ) -> i32 {
        let opp = if ai == 1 { 2 } else { 1 };
        if let Some((w, _)) = self.winning_cells() {
            return if w == ai {
                100_000 + depth as i32
            } else {
                -100_000 - depth as i32
            };
        }
        if depth == 0 || self.is_full() {
            return self.evaluate(ai);
        }
        let order = [3, 2, 4, 1, 5, 0, 6];
        if maximizing {
            let mut val = i32::MIN;
            for col in order {
                if let Some(row) = self.drop_disc(col, ai) {
                    val = val.max(self.alphabeta(depth - 1, alpha, beta, false, ai));
                    self.undo(row, col);
                    alpha = alpha.max(val);
                    if alpha >= beta {
                        break;
                    }
                }
            }
            val
        } else {
            let mut val = i32::MAX;
            for col in order {
                if let Some(row) = self.drop_disc(col, opp) {
                    val = val.min(self.alphabeta(depth - 1, alpha, beta, true, ai));
                    self.undo(row, col);
                    beta = beta.min(val);
                    if alpha >= beta {
                        break;
                    }
                }
            }
            val
        }
    }

    pub fn best_ai_move(&mut self, ai: u8, difficulty: &str) -> Option<usize> {
        let depth = match difficulty {
            "facil" | "fácil" => 2,
            "dificil" | "difícil" => 5,
            _ => 4,
        };
        let order = [3, 2, 4, 1, 5, 0, 6];
        let mut best_col = None;
        let mut best_score = i32::MIN;
        for col in order {
            if let Some(row) = self.drop_disc(col, ai) {
                let s = self.alphabeta(depth - 1, i32::MIN + 1, i32::MAX, false, ai);
                self.undo(row, col);
                if s > best_score {
                    best_score = s;
                    best_col = Some(col);
                }
            }
        }
        best_col
    }

    /// Composite the Connect 4 board onto the extracted wooden board raster assets.
    pub fn render_jpeg(&self, assets_dir: &Path) -> Result<Vec<u8>> {
        let dir = assets_dir.join("conecta4");
        let base_bytes = std::fs::read(dir.join("base.jpg"))
            .or_else(|_| std::fs::read("./assets/conecta4/base.jpg"))?;
        let red_bytes = std::fs::read(dir.join("red.png"))
            .or_else(|_| std::fs::read("./assets/conecta4/red.png"))?;
        let yellow_bytes = std::fs::read(dir.join("yellow.png"))
            .or_else(|_| std::fs::read("./assets/conecta4/yellow.png"))?;
        let win_bytes = std::fs::read(dir.join("winning.png"))
            .or_else(|_| std::fs::read("./assets/conecta4/winning.png"))?;

        let mut base = image::load_from_memory(&base_bytes)?.to_rgba8();
        let red = image::load_from_memory(&red_bytes)?.to_rgba8();
        let yellow = image::load_from_memory(&yellow_bytes)?.to_rgba8();
        let winning = image::load_from_memory(&win_bytes)?.to_rgba8();

        let (bw, bh) = base.dimensions();
        let (dw, dh) = red.dimensions();
        let win_cells = self.winning_cells().map(|(_, c)| c).unwrap_or_default();

        // Compute cell grid geometry proportional to base.jpg
        let pad_x = (bw as f32 * 0.085) as i64;
        let pad_y = (bh as f32 * 0.145) as i64;
        let step_x = ((bw as f32 * 0.83) / C4_COLS as f32) as i64;
        let step_y = ((bh as f32 * 0.74) / C4_ROWS as f32) as i64;

        for (r, row) in self.grid.iter().enumerate() {
            for (c, &p) in row.iter().enumerate() {
                if p == 0 {
                    continue;
                }
                let cx = pad_x + (c as i64) * step_x + (step_x - dw as i64) / 2;
                let cy = pad_y + (r as i64) * step_y + (step_y - dh as i64) / 2;
                let disc = if p == 1 { &red } else { &yellow };
                image::imageops::overlay(&mut base, disc, cx, cy);
                if win_cells.contains(&(r, c)) {
                    image::imageops::overlay(&mut base, &winning, cx, cy);
                }
            }
        }

        let mut out = Cursor::new(Vec::new());
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88);
        enc.encode_image(&DynamicImage::ImageRgba8(base).to_rgb8())?;
        Ok(out.into_inner())
    }
}

#[derive(Debug, Clone)]
struct C4Game {
    p1: String,
    p2: Option<String>, // None = vs AI
    difficulty: String,
    accepted: bool,
    board: C4Board,
    turn: u8,
}

static C4_GAMES: LazyLock<DashMap<String, C4Game>> = LazyLock::new(DashMap::new);

pub struct Conecta4Hook;
#[async_trait]
impl Hook for Conecta4Hook {
    fn name(&self) -> &'static str {
        "conecta4"
    }

    async fn before(&self, m: &SerializedMessage, ctx: &HookContext) -> Result<bool> {
        if m.from_me {
            return Ok(false);
        }
        let body = m.body.trim().to_lowercase();
        let Some(mut entry) = C4_GAMES.get_mut(&m.chat) else {
            return Ok(false);
        };
        let game = entry.value_mut();

        if !game.accepted {
            if game.p2.as_deref() == Some(m.sender.as_str()) && body == "aceptar" {
                game.accepted = true;
                let jpg = game.board.render_jpeg(&ctx.config.assets_dir)?;
                let _ = m
                    .reply(OutgoingMessage::Image {
                        bytes: jpg,
                        caption: Some(
                            "🔴🟡 *Conecta 4 iniciado!* Envía un número del `1` al `7`."
                                .to_string(),
                        ),
                        mimetype: "image/jpeg".to_string(),
                        mentions: Vec::new(),
                    })
                    .await;
                return Ok(true);
            }
            if game.p2.as_deref() == Some(m.sender.as_str()) && body == "rechazar" {
                drop(entry);
                C4_GAMES.remove(&m.chat);
                let _ = m.reply_text("🔴 Invitación de Conecta 4 rechazada.").await;
                return Ok(true);
            }
            return Ok(false);
        }

        if let Ok(col_1based) = body.parse::<usize>()
            && (1..=7).contains(&col_1based)
        {
            let expected = if game.turn == 1 {
                Some(game.p1.as_str())
            } else {
                game.p2.as_deref()
            };
            if expected != Some(m.sender.as_str()) {
                return Ok(false);
            }
            let col = col_1based - 1;
            if game.board.drop_disc(col, game.turn).is_none() {
                let _ = m.reply_text("> Columna llena. Elige otra (`1-7`).").await;
                return Ok(true);
            }
            if let Some((w, _)) = game.board.winning_cells() {
                let jpg = game.board.render_jpeg(&ctx.config.assets_dir)?;
                let winner_str = if w == 1 {
                    &game.p1
                } else {
                    game.p2.as_deref().unwrap_or("IA")
                }
                .to_string();
                drop(entry);
                C4_GAMES.remove(&m.chat);
                let _ = m
                    .reply(OutgoingMessage::Image {
                        bytes: jpg,
                        caption: Some(format!(
                            "🏆 *¡Conecta 4! Ganó @{}*",
                            utils::extract_number(&winner_str)
                        )),
                        mimetype: "image/jpeg".to_string(),
                        mentions: Vec::new(),
                    })
                    .await;
                return Ok(true);
            }
            if game.board.is_full() {
                let jpg = game.board.render_jpeg(&ctx.config.assets_dir)?;
                drop(entry);
                C4_GAMES.remove(&m.chat);
                let _ = m
                    .reply(OutgoingMessage::Image {
                        bytes: jpg,
                        caption: Some("🤝 *Empate en Conecta 4*".to_string()),
                        mimetype: "image/jpeg".to_string(),
                        mentions: Vec::new(),
                    })
                    .await;
                return Ok(true);
            }

            if game.p2.is_none() {
                // AI turn
                if let Some(ai_col) = game.board.best_ai_move(2, &game.difficulty) {
                    game.board.drop_disc(ai_col, 2);
                }
                let jpg = game.board.render_jpeg(&ctx.config.assets_dir)?;
                if game.board.winning_cells().is_some() {
                    drop(entry);
                    C4_GAMES.remove(&m.chat);
                    let _ = m
                        .reply(OutgoingMessage::Image {
                            bytes: jpg,
                            caption: Some("🤖 *¡La IA ganó en Conecta 4!*".to_string()),
                            mimetype: "image/jpeg".to_string(),
                            mentions: Vec::new(),
                        })
                        .await;
                    return Ok(true);
                }
                let _ = m
                    .reply(OutgoingMessage::Image {
                        bytes: jpg,
                        caption: Some("🔴 Tu turno (`1-7`).".to_string()),
                        mimetype: "image/jpeg".to_string(),
                        mentions: Vec::new(),
                    })
                    .await;
                return Ok(true);
            }

            game.turn = if game.turn == 1 { 2 } else { 1 };
            let jpg = game.board.render_jpeg(&ctx.config.assets_dir)?;
            let next_sym = if game.turn == 1 { "🔴" } else { "🟡" };
            let _ = m
                .reply(OutgoingMessage::Image {
                    bytes: jpg,
                    caption: Some(format!("{next_sym} Siguiente turno (`1-7`).")),
                    mimetype: "image/jpeg".to_string(),
                    mentions: Vec::new(),
                })
                .await;
            return Ok(true);
        }
        Ok(false)
    }
}

pub struct Conecta4Command;
#[async_trait]
impl Command for Conecta4Command {
    fn meta(&self) -> CommandMeta {
        CommandMeta::new(
            "conecta4",
            &["connect4", "c4"],
            "Juega Conecta 4 contra la IA o reta a otro usuario.",
            "Juegos",
        )
    }

    async fn execute(&self, m: &SerializedMessage, ctx: &CommandContext) -> Result<()> {
        let icon = ctx.personality.emoji("🍙");
        let first = ctx.args.first().map(|s| s.to_lowercase());
        if first.as_deref() == Some("ayuda") {
            m.reply_text(format!(
                "> {icon} *Conecta 4*\n• *{}c4 [fácil|medio|difícil]* — juega contra la IA\n• *{}c4 @usuario* — reta a un amigo en grupo\n• Envía `1` a `7` para soltar ficha, o *{}c4 rendirse*.",
                ctx.prefix, ctx.prefix, ctx.prefix
            ))
            .await?;
            return Ok(());
        }
        if first.as_deref() == Some("rendirse") {
            C4_GAMES.remove(&m.chat);
            m.reply_text("🏳️ Partida de Conecta 4 finalizada.").await?;
            return Ok(());
        }

        let target = ctx
            .serializer
            .resolve_target(&ctx.bot, &ctx.db, m, false)
            .await;
        let difficulty = ctx
            .args
            .iter()
            .find(|a| {
                matches!(
                    a.to_lowercase().as_str(),
                    "facil" | "fácil" | "medio" | "dificil" | "difícil"
                )
            })
            .cloned()
            .unwrap_or_else(|| "medio".to_string());

        if let Some(t) = target
            && m.is_group
            && t.jid != m.sender
        {
            C4_GAMES.insert(
                m.chat.clone(),
                C4Game {
                    p1: m.sender.clone(),
                    p2: Some(t.jid.clone()),
                    difficulty,
                    accepted: false,
                    board: C4Board::default(),
                    turn: 1,
                },
            );
            m.reply(OutgoingMessage::text_with_mentions(
                format!(
                    "{icon} *Conecta 4 — Invitación*\n@{} retó a @{}.\nEscribe *Aceptar* o *Rechazar*.",
                    m.sender_number,
                    utils::extract_number(&t.mention)
                ),
                vec![m.sender.clone(), t.mention],
            ))
            .await?;
            return Ok(());
        }

        let board = C4Board::default();
        let jpg = board.render_jpeg(&ctx.config.assets_dir)?;
        C4_GAMES.insert(
            m.chat.clone(),
            C4Game {
                p1: m.sender.clone(),
                p2: None,
                difficulty: difficulty.clone(),
                accepted: true,
                board,
                turn: 1,
            },
        );
        m.reply(OutgoingMessage::Image {
            bytes: jpg,
            caption: Some(format!(
                "{icon} *Conecta 4 vs IA ({difficulty})*\nEnvía un número del `1` al `7`."
            )),
            mimetype: "image/jpeg".to_string(),
            mentions: Vec::new(),
        })
        .await?;
        Ok(())
    }
}
