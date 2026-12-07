//! Just enough chess rules to replay games: positions, legal move generation
//! and reading moves in standard algebraic notation (SAN).

use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Color {
    White,
    Black,
}

impl Color {
    fn other(self) -> Color {
        match self {
            Color::White => Color::Black,
            Color::Black => Color::White,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Pawn,
    Knight,
    Bishop,
    Rook,
    Queen,
    King,
}

impl Role {
    fn from_letter(c: char) -> Option<Role> {
        Some(match c {
            'N' => Role::Knight,
            'B' => Role::Bishop,
            'R' => Role::Rook,
            'Q' => Role::Queen,
            'K' => Role::King,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Role::Pawn => "pawn",
            Role::Knight => "knight",
            Role::Bishop => "bishop",
            Role::Rook => "rook",
            Role::Queen => "queen",
            Role::King => "king",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Piece {
    pub color: Color,
    pub role: Role,
}

/// Squares are numbered 0 (a1) to 63 (h8), file by file within each rank.
pub type Square = u8;

pub fn file_of(sq: Square) -> u8 {
    sq % 8
}

pub fn rank_of(sq: Square) -> u8 {
    sq / 8
}

fn square(file: i8, rank: i8) -> Option<Square> {
    ((0..8).contains(&file) && (0..8).contains(&rank)).then(|| (rank * 8 + file) as Square)
}

fn parse_square(s: &str) -> Option<Square> {
    let mut chars = s.chars();
    let (f, r) = (chars.next()?, chars.next()?);
    if chars.next().is_some() || !('a'..='h').contains(&f) || !('1'..='8').contains(&r) {
        return None;
    }
    Some((r as u8 - b'1') * 8 + (f as u8 - b'a'))
}

pub fn square_name(sq: Square) -> String {
    format!("{}{}", (b'a' + file_of(sq)) as char, rank_of(sq) + 1)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MoveKind {
    Normal,
    DoublePush,
    EnPassant,
    CastleKingside,
    CastleQueenside,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Move {
    pub from: Square,
    pub to: Square,
    pub promotion: Option<Role>,
    pub kind: MoveKind,
}

const KNIGHT_STEPS: [(i8, i8); 8] = [
    (1, 2),
    (2, 1),
    (2, -1),
    (1, -2),
    (-1, -2),
    (-2, -1),
    (-2, 1),
    (-1, 2),
];
const KING_STEPS: [(i8, i8); 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];
const ROOK_DIRS: [(i8, i8); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
const BISHOP_DIRS: [(i8, i8); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];

// Castling rights, indexed by these constants.
const WHITE_KINGSIDE: usize = 0;
const WHITE_QUEENSIDE: usize = 1;
const BLACK_KINGSIDE: usize = 2;
const BLACK_QUEENSIDE: usize = 3;

pub const STARTING_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Position {
    board: [Option<Piece>; 64],
    pub turn: Color,
    castling: [bool; 4],
    en_passant: Option<Square>,
    pub halfmove_clock: u32,
    pub fullmove_number: u32,
}

impl Default for Position {
    fn default() -> Self {
        Position::from_fen(STARTING_FEN).expect("starting FEN is valid")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SanError(pub String);

impl fmt::Display for SanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Position {
    pub fn from_fen(fen: &str) -> Result<Position, String> {
        let mut fields = fen.split_whitespace();
        let placement = fields.next().ok_or("empty FEN")?;
        let mut board = [None; 64];
        let ranks: Vec<&str> = placement.split('/').collect();
        if ranks.len() != 8 {
            return Err(format!("FEN board needs 8 ranks, found {}", ranks.len()));
        }
        for (i, rank_text) in ranks.iter().enumerate() {
            let rank = 7 - i as i8;
            let mut file = 0i8;
            for c in rank_text.chars() {
                if let Some(n) = c.to_digit(10) {
                    file += n as i8;
                    continue;
                }
                let color = if c.is_ascii_uppercase() {
                    Color::White
                } else {
                    Color::Black
                };
                let upper = c.to_ascii_uppercase();
                let role = if upper == 'P' {
                    Role::Pawn
                } else {
                    Role::from_letter(upper).ok_or(format!("unknown piece '{c}' in FEN"))?
                };
                let sq = square(file, rank).ok_or(format!("rank {} is too long", rank + 1))?;
                board[sq as usize] = Some(Piece { color, role });
                file += 1;
            }
            if file != 8 {
                return Err(format!("rank {} doesn't have 8 squares", rank + 1));
            }
        }

        let turn = match fields.next().unwrap_or("w") {
            "w" => Color::White,
            "b" => Color::Black,
            other => return Err(format!("side to move should be w or b, not '{other}'")),
        };
        let rights = fields.next().unwrap_or("-");
        let castling = [
            rights.contains('K'),
            rights.contains('Q'),
            rights.contains('k'),
            rights.contains('q'),
        ];
        let en_passant = match fields.next().unwrap_or("-") {
            "-" => None,
            s => Some(parse_square(s).ok_or(format!("bad en passant square '{s}'"))?),
        };
        let halfmove_clock = fields.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let fullmove_number = fields
            .next()
            .and_then(|s| s.parse().ok())
            .unwrap_or(1)
            .max(1);

        let pos = Position {
            board,
            turn,
            castling,
            en_passant,
            halfmove_clock,
            fullmove_number,
        };
        for color in [Color::White, Color::Black] {
            let kings = pos
                .pieces()
                .filter(|(_, p)| p.color == color && p.role == Role::King)
                .count();
            if kings != 1 {
                return Err(format!("FEN needs one {color:?} king, found {kings}").to_lowercase());
            }
        }
        Ok(pos)
    }

    /// Identifies the position for telling whether two move orders reach the
    /// same one: the pieces, the side to move and the castling rights. The
    /// en passant square and the move counters are left out.
    pub fn key(&self) -> String {
        let mut key: String = self
            .board
            .iter()
            .map(|sq| match sq {
                None => '.',
                Some(Piece { color, role }) => {
                    let c = match role {
                        Role::Pawn => 'p',
                        Role::Knight => 'n',
                        Role::Bishop => 'b',
                        Role::Rook => 'r',
                        Role::Queen => 'q',
                        Role::King => 'k',
                    };
                    if *color == Color::White {
                        c.to_ascii_uppercase()
                    } else {
                        c
                    }
                }
            })
            .collect();
        key.push(if self.turn == Color::White { 'w' } else { 'b' });
        for (right, c) in self.castling.iter().zip(['K', 'Q', 'k', 'q']) {
            if *right {
                key.push(c);
            }
        }
        key
    }

    pub fn piece_at(&self, sq: Square) -> Option<Piece> {
        self.board[sq as usize]
    }

    fn pieces(&self) -> impl Iterator<Item = (Square, Piece)> + '_ {
        self.board
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.map(|p| (i as Square, p)))
    }

    fn king_square(&self, color: Color) -> Square {
        self.pieces()
            .find(|(_, p)| p.color == color && p.role == Role::King)
            .map(|(sq, _)| sq)
            .expect("positions always have both kings")
    }

    pub fn in_check(&self) -> bool {
        self.is_attacked(self.king_square(self.turn), self.turn.other())
    }

    /// Whether any piece of colour `by` attacks `sq`.
    fn is_attacked(&self, sq: Square, by: Color) -> bool {
        let (f, r) = (file_of(sq) as i8, rank_of(sq) as i8);
        let has = |target: Option<Square>, roles: &[Role]| {
            target
                .and_then(|t| self.piece_at(t))
                .is_some_and(|p| p.color == by && roles.contains(&p.role))
        };
        // A pawn of colour `by` attacks from one rank behind, in its direction of travel.
        let pawn_rank = match by {
            Color::White => r - 1,
            Color::Black => r + 1,
        };
        if has(square(f - 1, pawn_rank), &[Role::Pawn])
            || has(square(f + 1, pawn_rank), &[Role::Pawn])
        {
            return true;
        }
        if KNIGHT_STEPS
            .iter()
            .any(|(df, dr)| has(square(f + df, r + dr), &[Role::Knight]))
        {
            return true;
        }
        if KING_STEPS
            .iter()
            .any(|(df, dr)| has(square(f + df, r + dr), &[Role::King]))
        {
            return true;
        }
        let slides = |dirs: &[(i8, i8)], roles: &[Role]| {
            dirs.iter().any(|&(df, dr)| {
                let (mut cf, mut cr) = (f + df, r + dr);
                while let Some(t) = square(cf, cr) {
                    if let Some(p) = self.piece_at(t) {
                        return p.color == by && roles.contains(&p.role);
                    }
                    cf += df;
                    cr += dr;
                }
                false
            })
        };
        slides(&ROOK_DIRS, &[Role::Rook, Role::Queen])
            || slides(&BISHOP_DIRS, &[Role::Bishop, Role::Queen])
    }

    pub fn legal_moves(&self) -> Vec<Move> {
        let mut moves = self.pseudo_legal_moves();
        moves.retain(|mv| {
            let mut after = self.clone();
            after.apply(*mv);
            !after.is_attacked(after.king_square(self.turn), after.turn)
        });
        moves
    }

    fn pseudo_legal_moves(&self) -> Vec<Move> {
        let mut moves = Vec::with_capacity(48);
        let us = self.turn;
        let push = |moves: &mut Vec<Move>, from, to, kind| {
            moves.push(Move {
                from,
                to,
                promotion: None,
                kind,
            })
        };
        for (from, piece) in self.pieces().filter(|(_, p)| p.color == us) {
            let (f, r) = (file_of(from) as i8, rank_of(from) as i8);
            match piece.role {
                Role::Pawn => self.pawn_moves(from, &mut moves),
                Role::Knight | Role::King => {
                    let steps = if piece.role == Role::Knight {
                        &KNIGHT_STEPS
                    } else {
                        &KING_STEPS
                    };
                    for (df, dr) in steps {
                        if let Some(to) = square(f + df, r + dr)
                            && self.piece_at(to).is_none_or(|p| p.color != us)
                        {
                            push(&mut moves, from, to, MoveKind::Normal);
                        }
                    }
                }
                Role::Bishop | Role::Rook | Role::Queen => {
                    let dirs: &[(i8, i8)] = match piece.role {
                        Role::Bishop => &BISHOP_DIRS,
                        Role::Rook => &ROOK_DIRS,
                        _ => &KING_STEPS,
                    };
                    for (df, dr) in dirs {
                        let (mut cf, mut cr) = (f + df, r + dr);
                        while let Some(to) = square(cf, cr) {
                            match self.piece_at(to) {
                                None => push(&mut moves, from, to, MoveKind::Normal),
                                Some(p) => {
                                    if p.color != us {
                                        push(&mut moves, from, to, MoveKind::Normal);
                                    }
                                    break;
                                }
                            }
                            cf += df;
                            cr += dr;
                        }
                    }
                }
            }
        }
        self.castling_moves(&mut moves);
        moves
    }

    fn pawn_moves(&self, from: Square, moves: &mut Vec<Move>) {
        let us = self.turn;
        let (f, r) = (file_of(from) as i8, rank_of(from) as i8);
        let (dir, start_rank, last_rank) = match us {
            Color::White => (1, 1, 7),
            Color::Black => (-1, 6, 0),
        };
        let mut add = |to: Square, kind| {
            if rank_of(to) as i8 == last_rank {
                for role in [Role::Queen, Role::Rook, Role::Bishop, Role::Knight] {
                    moves.push(Move {
                        from,
                        to,
                        promotion: Some(role),
                        kind,
                    });
                }
            } else {
                moves.push(Move {
                    from,
                    to,
                    promotion: None,
                    kind,
                });
            }
        };
        if let Some(one) = square(f, r + dir)
            && self.piece_at(one).is_none()
        {
            add(one, MoveKind::Normal);
            if r == start_rank
                && let Some(two) = square(f, r + 2 * dir)
                && self.piece_at(two).is_none()
            {
                add(two, MoveKind::DoublePush);
            }
        }
        for df in [-1, 1] {
            let Some(to) = square(f + df, r + dir) else {
                continue;
            };
            if self.piece_at(to).is_some_and(|p| p.color != us) {
                add(to, MoveKind::Normal);
            } else if self.en_passant == Some(to) {
                add(to, MoveKind::EnPassant);
            }
        }
    }

    fn castling_moves(&self, moves: &mut Vec<Move>) {
        let us = self.turn;
        let (rank, kingside, queenside) = match us {
            Color::White => (0, WHITE_KINGSIDE, WHITE_QUEENSIDE),
            Color::Black => (7, BLACK_KINGSIDE, BLACK_QUEENSIDE),
        };
        let sq = |file| rank * 8 + file;
        let king = Some(Piece {
            color: us,
            role: Role::King,
        });
        let rook = Some(Piece {
            color: us,
            role: Role::Rook,
        });
        if self.piece_at(sq(4)) != king {
            return;
        }
        let empty = |files: &[u8]| files.iter().all(|&f| self.piece_at(sq(f)).is_none());
        let safe = |files: &[u8]| files.iter().all(|&f| !self.is_attacked(sq(f), us.other()));
        if self.castling[kingside]
            && self.piece_at(sq(7)) == rook
            && empty(&[5, 6])
            && safe(&[4, 5])
        {
            moves.push(Move {
                from: sq(4),
                to: sq(6),
                promotion: None,
                kind: MoveKind::CastleKingside,
            });
        }
        if self.castling[queenside]
            && self.piece_at(sq(0)) == rook
            && empty(&[1, 2, 3])
            && safe(&[4, 3])
        {
            moves.push(Move {
                from: sq(4),
                to: sq(2),
                promotion: None,
                kind: MoveKind::CastleQueenside,
            });
        }
    }

    /// Plays a move, which must come from `legal_moves`.
    pub fn apply(&mut self, mv: Move) {
        let piece = self.board[mv.from as usize]
            .take()
            .expect("a move starts from an occupied square");
        let captured = self.board[mv.to as usize].is_some() || mv.kind == MoveKind::EnPassant;
        self.board[mv.to as usize] = Some(match mv.promotion {
            Some(role) => Piece { role, ..piece },
            None => piece,
        });

        let rank = rank_of(mv.from);
        match mv.kind {
            MoveKind::EnPassant => {
                self.board[(rank * 8 + file_of(mv.to)) as usize] = None;
            }
            MoveKind::CastleKingside => {
                self.board[(rank * 8 + 5) as usize] = self.board[(rank * 8 + 7) as usize].take();
            }
            MoveKind::CastleQueenside => {
                self.board[(rank * 8 + 3) as usize] = self.board[(rank * 8) as usize].take();
            }
            MoveKind::Normal | MoveKind::DoublePush => {}
        }

        for sq in [mv.from, mv.to] {
            match sq {
                0 => self.castling[WHITE_QUEENSIDE] = false,
                7 => self.castling[WHITE_KINGSIDE] = false,
                56 => self.castling[BLACK_QUEENSIDE] = false,
                63 => self.castling[BLACK_KINGSIDE] = false,
                4 => {
                    self.castling[WHITE_KINGSIDE] = false;
                    self.castling[WHITE_QUEENSIDE] = false;
                }
                60 => {
                    self.castling[BLACK_KINGSIDE] = false;
                    self.castling[BLACK_QUEENSIDE] = false;
                }
                _ => {}
            }
        }

        self.en_passant = (mv.kind == MoveKind::DoublePush).then(|| (mv.from + mv.to) / 2);
        if piece.role == Role::Pawn || captured {
            self.halfmove_clock = 0;
        } else {
            self.halfmove_clock += 1;
        }
        if self.turn == Color::Black {
            self.fullmove_number += 1;
        }
        self.turn = self.turn.other();
    }

    /// Finds the legal move a SAN string such as `Nbd2`, `exd6`, `e8=Q+` or
    /// `O-O` describes. Also accepts common variations: zeros for castling,
    /// promotions without `=`, and long forms like `Ng1-f3`.
    pub fn parse_san(&self, san: &str) -> Result<Move, SanError> {
        let text = san.trim_end_matches(['+', '#', '!', '?']);
        let legal = self.legal_moves();
        let err = |msg: String| Err(SanError(msg));

        let castle = match text {
            "O-O" | "0-0" => Some(MoveKind::CastleKingside),
            "O-O-O" | "0-0-0" => Some(MoveKind::CastleQueenside),
            _ => None,
        };
        if let Some(kind) = castle {
            return match legal.iter().find(|m| m.kind == kind) {
                Some(m) => Ok(*m),
                None => err("castling isn't legal here".into()),
            };
        }

        let mut chars: Vec<char> = text
            .chars()
            .filter(|c| !matches!(c, 'x' | '-' | ':'))
            .collect();
        let role = match chars.first().copied().and_then(Role::from_letter) {
            Some(role) => {
                chars.remove(0);
                role
            }
            None => {
                if chars.first() == Some(&'P') {
                    chars.remove(0);
                }
                Role::Pawn
            }
        };
        let mut promotion = None;
        if role == Role::Pawn
            && let Some(&last) = chars.last()
            && let Some(promo) = Role::from_letter(last)
        {
            promotion = Some(promo);
            chars.pop();
            if chars.last() == Some(&'=') {
                chars.pop();
            }
        }
        if chars.len() < 2 {
            return err(format!("can't read the move '{san}'"));
        }
        let dest_text: String = chars[chars.len() - 2..].iter().collect();
        let Some(to) = parse_square(&dest_text) else {
            return err(format!("can't read the move '{san}'"));
        };
        let mut from_file = None;
        let mut from_rank = None;
        for &c in &chars[..chars.len() - 2] {
            match c {
                'a'..='h' => from_file = Some(c as u8 - b'a'),
                '1'..='8' => from_rank = Some(c as u8 - b'1'),
                _ => return err(format!("can't read the move '{san}'")),
            }
        }
        // A pawn move without a starting file (`e4`) is a push along its own file.
        if role == Role::Pawn && from_file.is_none() {
            from_file = Some(file_of(to));
        }

        let candidates: Vec<&Move> = legal
            .iter()
            .filter(|m| {
                m.to == to
                    && self.piece_at(m.from).is_some_and(|p| p.role == role)
                    && from_file.is_none_or(|f| file_of(m.from) == f)
                    && from_rank.is_none_or(|r| rank_of(m.from) == r)
                    && m.promotion == promotion
            })
            .collect();
        match candidates.as_slice() {
            [m] => Ok(**m),
            [] => {
                let promotes = legal.iter().any(|m| {
                    m.to == to
                        && m.promotion.is_some()
                        && self.piece_at(m.from).is_some_and(|p| p.role == role)
                });
                if promotes && promotion.is_none() {
                    err(format!("'{san}' doesn't say what the pawn promotes to"))
                } else {
                    err(format!(
                        "no {} can legally move to {}",
                        role.name(),
                        square_name(to)
                    ))
                }
            }
            _ => err(format!(
                "'{san}' is ambiguous: more than one {} can move to {}",
                role.name(),
                square_name(to)
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn perft(pos: &Position, depth: u32) -> u64 {
        if depth == 0 {
            return 1;
        }
        let moves = pos.legal_moves();
        if depth == 1 {
            return moves.len() as u64;
        }
        moves
            .iter()
            .map(|mv| {
                let mut next = pos.clone();
                next.apply(*mv);
                perft(&next, depth - 1)
            })
            .sum()
    }

    fn pos(fen: &str) -> Position {
        Position::from_fen(fen).unwrap()
    }

    // Reference counts from https://www.chessprogramming.org/Perft_Results
    #[test]
    fn perft_starting_position() {
        let start = Position::default();
        assert_eq!(perft(&start, 1), 20);
        assert_eq!(perft(&start, 2), 400);
        assert_eq!(perft(&start, 3), 8902);
        assert_eq!(perft(&start, 4), 197_281);
    }

    #[test]
    fn perft_kiwipete() {
        let p = pos("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1");
        assert_eq!(perft(&p, 1), 48);
        assert_eq!(perft(&p, 2), 2039);
        assert_eq!(perft(&p, 3), 97_862);
    }

    #[test]
    fn perft_en_passant_and_pins() {
        let p = pos("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1");
        assert_eq!(perft(&p, 4), 43_238);
    }

    #[test]
    fn perft_promotions_and_castling() {
        let p = pos("r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1");
        assert_eq!(perft(&p, 3), 9467);
        let p = pos("rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8");
        assert_eq!(perft(&p, 3), 62_379);
    }

    fn play(fen: &str, sans: &[&str]) -> Position {
        let mut p = pos(fen);
        for san in sans {
            let mv = p.parse_san(san).unwrap_or_else(|e| panic!("{san}: {e}"));
            p.apply(mv);
        }
        p
    }

    fn at(p: &Position, sq: &str) -> Option<(Color, Role)> {
        p.piece_at(parse_square(sq).unwrap())
            .map(|p| (p.color, p.role))
    }

    #[test]
    fn san_plays_an_opening() {
        let p = play(
            STARTING_FEN,
            &["e4", "e5", "Nf3", "Nc6", "Bb5", "a6", "O-O", "Nf6"],
        );
        assert_eq!(at(&p, "g1"), Some((Color::White, Role::King)));
        assert_eq!(at(&p, "f1"), Some((Color::White, Role::Rook)));
        assert_eq!(at(&p, "h1"), None);
        assert_eq!(p.turn, Color::White);
        assert_eq!(p.fullmove_number, 5);
    }

    #[test]
    fn san_queenside_castling_with_zeros_and_check_marks() {
        let p = play("r3k3/8/8/8/8/8/8/R3K3 w Qq - 0 1", &["0-0-0+"]);
        assert_eq!(at(&p, "c1"), Some((Color::White, Role::King)));
        assert_eq!(at(&p, "d1"), Some((Color::White, Role::Rook)));
        // The white rook on d1 now covers d8, which the black king would pass.
        assert!(p.parse_san("O-O-O").is_err());
        let p = play("r3k3/8/8/8/8/8/8/4K2R w Kq - 0 1", &["O-O", "O-O-O"]);
        assert_eq!(at(&p, "g1"), Some((Color::White, Role::King)));
        assert_eq!(at(&p, "c8"), Some((Color::Black, Role::King)));
        assert_eq!(at(&p, "d8"), Some((Color::Black, Role::Rook)));
    }

    #[test]
    fn san_en_passant_removes_the_captured_pawn() {
        let p = play(STARTING_FEN, &["e4", "a6", "e5", "d5", "exd6"]);
        assert_eq!(at(&p, "d6"), Some((Color::White, Role::Pawn)));
        assert_eq!(at(&p, "d5"), None);
    }

    #[test]
    fn san_promotion_forms() {
        let capture = "1r2k3/P7/8/8/8/8/8/4K3 w - - 0 1";
        for san in ["axb8=N", "axb8N+"] {
            let p = play(capture, &[san]);
            assert_eq!(at(&p, "b8"), Some((Color::White, Role::Knight)), "{san}");
        }
        assert!(pos(capture).parse_san("b8=N").is_err());
        let p = play("4k3/P7/8/8/8/8/8/4K3 w - - 0 1", &["a8=Q"]);
        assert_eq!(at(&p, "a8"), Some((Color::White, Role::Queen)));
        let err = pos("4k3/P7/8/8/8/8/8/4K3 w - - 0 1")
            .parse_san("a8")
            .unwrap_err();
        assert!(err.0.contains("promotes"), "{err}");
    }

    #[test]
    fn san_disambiguation() {
        // Knights on b1 and f3 can both reach d2; rooks on a1 and a5 can both reach a3.
        let fen = "4k3/8/8/R7/8/5N2/8/RN2K3 w - - 0 1";
        let p = pos(fen);
        assert!(p.parse_san("Nd2").unwrap_err().0.contains("ambiguous"));
        assert_eq!(square_name(p.parse_san("Nbd2").unwrap().from), "b1");
        assert_eq!(square_name(p.parse_san("Nfd2").unwrap().from), "f3");
        assert_eq!(square_name(p.parse_san("R5a3").unwrap().from), "a5");
        assert_eq!(square_name(p.parse_san("R1a3").unwrap().from), "a1");
        assert_eq!(square_name(p.parse_san("Nb1-d2").unwrap().from), "b1");
        assert_eq!(square_name(p.parse_san("Nf3xd2").unwrap().from), "f3");
    }

    #[test]
    fn san_ignores_pinned_pieces_when_disambiguating() {
        // The knight on c3 is pinned by the bishop on b4, so `Ne2` means the g1 knight.
        let p = pos("4k3/8/8/8/1b6/2N5/8/4K1N1 w - - 0 1");
        assert_eq!(square_name(p.parse_san("Ne2").unwrap().from), "g1");
    }

    #[test]
    fn san_rejects_illegal_and_garbage_moves() {
        let p = Position::default();
        assert!(p.parse_san("e5").is_err());
        assert!(p.parse_san("Nf6").is_err());
        assert!(p.parse_san("O-O").is_err());
        assert!(p.parse_san("hello").is_err());
        assert!(p.parse_san("").is_err());
    }

    #[test]
    fn fen_errors() {
        assert!(Position::from_fen("8/8/8 w - - 0 1").is_err());
        assert!(Position::from_fen("8/8/8/8/8/8/8/8 w - - 0 1").is_err());
        assert!(
            Position::from_fen("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNX w KQkq - 0 1").is_err()
        );
    }
}
