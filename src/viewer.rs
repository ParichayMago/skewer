//! Interactive board for stepping through one game in the terminal.

use std::collections::BTreeMap;
use std::io::{self, IsTerminal, Write};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::style::{
    Attribute, Color as TermColor, Print, SetAttribute, SetBackgroundColor, SetForegroundColor,
};
use crossterm::{cursor, execute, queue, terminal};

use crate::chess::{Color, Move, Position, Role};
use crate::pgn::{Game, Node, Variation};

/// Every position of a game, from the start to the last move that could be played.
pub struct Replay {
    /// `positions[0]` is the start; `positions[i + 1]` follows `moves[i]`.
    pub positions: Vec<Position>,
    pub moves: Vec<Move>,
    /// The moves as written in the PGN.
    pub sans: Vec<String>,
    /// Why the replay stopped before the end of the game, if it did.
    pub error: Option<String>,
}

impl Replay {
    pub fn new(game: &Game) -> Result<Replay, String> {
        let start = match game.tag("FEN") {
            Some(fen) => Position::from_fen(fen)
                .map_err(|e| format!("the game's FEN tag is invalid: {e}"))?,
            None => Position::default(),
        };
        Ok(Replay::play(start, &game.moves))
    }

    /// Plays `sans` from `start`, stopping at the first move that can't be played.
    fn play(start: Position, sans: &[String]) -> Replay {
        let mut replay = Replay {
            positions: vec![start],
            moves: Vec::new(),
            sans: Vec::new(),
            error: None,
        };
        for san in sans {
            let pos = replay.positions.last().expect("never empty");
            match pos.parse_san(san) {
                Ok(mv) => {
                    let mut next = pos.clone();
                    next.apply(mv);
                    replay.positions.push(next);
                    replay.moves.push(mv);
                    replay.sans.push(san.clone());
                }
                Err(e) => {
                    replay.error = Some(format!("Couldn't play {}: {e}.", move_label(pos, san)));
                    break;
                }
            }
        }
        replay
    }

    pub fn last_ply(&self) -> usize {
        self.moves.len()
    }
}

/// A line of play being stepped through: the game itself, or a side line.
struct LineView {
    replay: Replay,
    /// Notes keyed by ply, as in `Game::comments`.
    comments: BTreeMap<usize, String>,
    /// Side lines keyed by the ply of the move they replace, as in `Game::variations`.
    variations: BTreeMap<usize, Vec<Variation>>,
    ply: usize,
    /// For a side line, the move it is played instead of, like `19... Bf5`.
    replaces: Option<String>,
}

impl LineView {
    fn main_line(game: &Game, replay: Replay) -> LineView {
        LineView {
            replay,
            comments: game.comments.clone(),
            variations: game.variations.clone(),
            ply: 0,
            replaces: None,
        }
    }

    /// A side line played from `start`, the position before the move it replaces.
    fn side_line(variation: &Variation, start: Position, replaces: String) -> LineView {
        let mut sans = Vec::new();
        let mut comments: BTreeMap<usize, String> = BTreeMap::new();
        let mut variations: BTreeMap<usize, Vec<Variation>> = BTreeMap::new();
        for node in variation {
            match node {
                Node::Move(san) => sans.push(san.clone()),
                Node::Comment(text) => {
                    comments
                        .entry(sans.len())
                        .and_modify(|c| {
                            c.push(' ');
                            c.push_str(text);
                        })
                        .or_insert_with(|| text.clone());
                }
                Node::Variation(inner) => {
                    variations
                        .entry(sans.len())
                        .or_default()
                        .push(inner.clone());
                }
            }
        }
        let replay = Replay::play(start, &sans);
        LineView {
            ply: replay.last_ply().min(1),
            replay,
            comments,
            variations,
            replaces: Some(replaces),
        }
    }

    fn comment(&self, ply: usize) -> Option<&str> {
        self.comments.get(&ply).map(String::as_str)
    }

    fn variations_at(&self, ply: usize) -> &[Variation] {
        self.variations.get(&ply).map_or(&[], Vec::as_slice)
    }

    /// Where the side lines at the current ply start: the position before the
    /// move they replace.
    fn branch_position(&self) -> &Position {
        &self.replay.positions[self.ply.saturating_sub(1)]
    }

    /// The move that led to the current position, like `12. Nf3`.
    fn current_label(&self) -> Option<String> {
        let ply = self.ply.checked_sub(1)?;
        Some(move_label(
            &self.replay.positions[ply],
            &self.replay.sans[ply],
        ))
    }
}

/// `12. Nf3` or `12... Nc6`, numbered from the position the move is played in.
pub fn move_label(before: &Position, san: &str) -> String {
    let dots = if before.turn == Color::White {
        "."
    } else {
        "..."
    };
    format!("{}{dots} {san}", before.fullmove_number)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Next,
    Prev,
    Start,
    End,
    Flip,
    /// Step into the side line with this index (0 = the first) at the current move.
    SideLine(usize),
    /// Leave the side line, or close the game if not in one.
    Quit,
    /// Leave the program, from wherever it is.
    Exit,
}

pub fn action_for(key: KeyEvent) -> Option<Action> {
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return matches!(key.code, KeyCode::Char('c')).then_some(Action::Exit);
    }
    Some(match key.code {
        KeyCode::Right | KeyCode::Char('l' | ' ') => Action::Next,
        KeyCode::Left | KeyCode::Char('h') | KeyCode::Backspace => Action::Prev,
        KeyCode::Up | KeyCode::Home | KeyCode::Char('g') => Action::Start,
        KeyCode::Down | KeyCode::End | KeyCode::Char('G') => Action::End,
        KeyCode::Char('f') => Action::Flip,
        KeyCode::Enter => Action::SideLine(0),
        KeyCode::Char(c @ '1'..='9') => Action::SideLine(c as usize - '1' as usize),
        KeyCode::Char('q') | KeyCode::Esc => Action::Quit,
        _ => return None,
    })
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Style {
    pub fg: Option<TermColor>,
    pub bg: Option<TermColor>,
    pub bold: bool,
    pub dim: bool,
    pub reverse: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub text: String,
    pub style: Style,
}

pub fn span(text: impl Into<String>, style: Style) -> Span {
    Span {
        text: text.into(),
        style,
    }
}

pub fn plain(text: impl Into<String>) -> Span {
    span(text, Style::default())
}

pub type Line = Vec<Span>;

const LIGHT: TermColor = TermColor::Rgb {
    r: 240,
    g: 217,
    b: 181,
};
const DARK: TermColor = TermColor::Rgb {
    r: 181,
    g: 136,
    b: 99,
};
const LIGHT_LAST: TermColor = TermColor::Rgb {
    r: 205,
    g: 210,
    b: 106,
};
const DARK_LAST: TermColor = TermColor::Rgb {
    r: 170,
    g: 162,
    b: 58,
};
const INK: TermColor = TermColor::Rgb { r: 0, g: 0, b: 0 };

pub const DIM: Style = Style {
    fg: None,
    bg: None,
    bold: false,
    dim: true,
    reverse: false,
};
pub const BOLD: Style = Style {
    fg: None,
    bg: None,
    bold: true,
    dim: false,
    reverse: false,
};

/// Width of the board, including the rank labels.
const BOARD_WIDTH: usize = 2 + 8 * 3;
const BOARD_ROWS: usize = 9;
const LIST_GAP: usize = 4;
const MOVE_COLUMN: usize = 9;
const NOTE_WIDTH: usize = 72;
/// Shown in the move list after moves that have a note or a side line.
const NOTE_MARK: &str = "*";

pub struct Viewer<'a> {
    game: &'a Game,
    /// The game, then each side line stepped into from the one before.
    lines: Vec<LineView>,
    flipped: bool,
    ascii: bool,
    /// What `q` does, for the help line.
    quit_label: &'static str,
}

impl<'a> Viewer<'a> {
    pub fn new(game: &'a Game, replay: Replay, ascii: bool) -> Viewer<'a> {
        Viewer {
            game,
            lines: vec![LineView::main_line(game, replay)],
            flipped: false,
            ascii,
            quit_label: "quit",
        }
    }

    /// For a game opened from the browser, where `q` goes back to the list.
    pub fn opened_from_list(mut self) -> Self {
        self.quit_label = "back to list";
        self
    }

    /// The line being stepped through.
    fn line(&self) -> &LineView {
        self.lines.last().expect("the game is always there")
    }

    fn in_side_line(&self) -> bool {
        self.lines.len() > 1
    }

    /// Applies an action; returns false when the viewer should close.
    pub fn handle(&mut self, action: Action) -> bool {
        let line = self.lines.last_mut().expect("the game is always there");
        let last = line.replay.last_ply();
        match action {
            Action::Next => line.ply = (line.ply + 1).min(last),
            Action::Prev => line.ply = line.ply.saturating_sub(1),
            Action::Start => line.ply = 0,
            Action::End => line.ply = last,
            Action::Flip => self.flipped = !self.flipped,
            Action::SideLine(index) => {
                if let Some(variation) = line.variations_at(line.ply).get(index) {
                    let replaces = line
                        .current_label()
                        .unwrap_or_else(|| "the first move".into());
                    let side =
                        LineView::side_line(variation, line.branch_position().clone(), replaces);
                    self.lines.push(side);
                }
            }
            Action::Quit if self.in_side_line() => {
                self.lines.pop();
            }
            Action::Quit | Action::Exit => return false,
        }
        true
    }

    pub fn frame(&self, width: usize, height: usize) -> Vec<Line> {
        let line = self.line();
        let mut below = vec![Vec::new()];
        if self.in_side_line() {
            below.push(self.side_line_context());
        }
        below.push(self.status());
        let text_width = width.clamp(20, NOTE_WIDTH);
        if let Some(note) = line.comment(line.ply) {
            below.extend(wrap_words(&note_words(note), text_width));
        }
        let before = line.branch_position();
        let side_lines = line.variations_at(line.ply);
        for (i, variation) in side_lines.iter().enumerate() {
            let label = if side_lines.len() == 1 {
                "line:".to_string()
            } else {
                format!("line {}:", i + 1)
            };
            let mut words = vec![("Side".to_string(), DIM), (label, DIM)];
            variation_words(variation, (before.fullmove_number, before.turn), &mut words);
            below.extend(wrap_words(&words, text_width));
        }
        if let Some(error) = &line.replay.error {
            let style = Style {
                fg: Some(TermColor::Red),
                ..Style::default()
            };
            let what = if self.in_side_line() {
                "side line"
            } else {
                "game"
            };
            below.push(vec![span(
                format!("{error} Showing the {what} up to there."),
                style,
            )]);
        }
        below.push(vec![span(self.help(side_lines.len()), DIM)]);

        let mut lines = vec![self.title(), Vec::new()];
        let list_rows = BOARD_ROWS.max(height.saturating_sub(lines.len() + below.len()));
        let mut board = self.board_lines();
        let list = self.move_list(list_rows);
        board.resize(board.len().max(list.len()), Vec::new());
        for (i, mut line) in board.into_iter().enumerate() {
            if let Some(entry) = list.get(i) {
                let used: usize = line.iter().map(|s| s.text.chars().count()).sum();
                line.push(plain(" ".repeat(BOARD_WIDTH + LIST_GAP - used)));
                line.extend(entry.iter().cloned());
            }
            lines.push(line);
        }
        lines.extend(below);
        lines
    }

    fn title(&self) -> Line {
        let name = |tag| self.game.tag(tag).filter(|v| !v.is_empty()).unwrap_or("?");
        let mut line = vec![
            span(name("White"), BOLD),
            plain(" vs "),
            span(name("Black"), BOLD),
        ];
        let details: Vec<&str> = ["Event", "Date"]
            .into_iter()
            .filter_map(|t| self.game.tag(t))
            .chain(self.game.result().filter(|r| *r != "*"))
            .filter(|v| v.chars().any(|c| c != '?' && c != '.'))
            .collect();
        if !details.is_empty() {
            line.push(span(format!("   {}", details.join(" · ")), DIM));
        }
        line
    }

    fn help(&self, side_lines: usize) -> String {
        let mut help = "←/→ move   ↑/↓ start/end   f flip board".to_string();
        match side_lines {
            0 => {}
            1 => help.push_str("   Enter step into side line"),
            n => help.push_str(&format!("   1-{} step into a side line", n.min(9))),
        }
        match self.lines.len() {
            1 => help.push_str(&format!("   q {}", self.quit_label)),
            2 => help.push_str("   Esc back to the game"),
            _ => help.push_str("   Esc back to the outer side line"),
        }
        help
    }

    /// Which side line is being shown, e.g. `Side line instead of 19... Bf5`.
    fn side_line_context(&self) -> Line {
        let path: Vec<&str> = self.lines[1..]
            .iter()
            .filter_map(|l| l.replaces.as_deref())
            .collect();
        let style = Style {
            fg: Some(TermColor::Yellow),
            bold: true,
            ..Style::default()
        };
        vec![span(
            format!("Side line instead of {}", path.join(", then instead of ")),
            style,
        )]
    }

    fn board_lines(&self) -> Vec<Line> {
        let line = self.line();
        let pos = &line.replay.positions[line.ply];
        let last = line.ply.checked_sub(1).map(|i| line.replay.moves[i]);
        let order = |i: u8| if self.flipped { i } else { 7 - i };
        let mut lines = Vec::new();
        for row in 0..8 {
            let rank = order(row);
            let mut line = vec![span(format!("{} ", rank + 1), DIM)];
            for col in 0..8 {
                let file = 7 - order(col);
                let sq = rank * 8 + file;
                let light = (rank + file) % 2 == 1;
                let highlighted = last.is_some_and(|m| m.from == sq || m.to == sq);
                let bg = match (light, highlighted) {
                    (true, false) => LIGHT,
                    (false, false) => DARK,
                    (true, true) => LIGHT_LAST,
                    (false, true) => DARK_LAST,
                };
                let glyph = pos
                    .piece_at(sq)
                    .map_or(' ', |p| piece_char(p.color, p.role, self.ascii));
                let style = Style {
                    fg: Some(INK),
                    bg: Some(bg),
                    ..Style::default()
                };
                line.push(span(format!(" {glyph} "), style));
            }
            lines.push(line);
        }
        let files: String = (0..8)
            .map(|col| format!(" {} ", (b'a' + 7 - order(col)) as char))
            .collect();
        lines.push(vec![span(format!("  {files}"), DIM)]);
        lines
    }

    /// The moves in rows of `12. Nf3   Nc6`, scrolled to keep the current move
    /// in view and highlighted.
    fn move_list(&self, max_rows: usize) -> Vec<Line> {
        // (move number, white's ply, black's ply)
        let line = self.line();
        let mut rows: Vec<(u32, Option<usize>, Option<usize>)> = Vec::new();
        let played = &line.replay.positions[..line.replay.last_ply()];
        for (ply, before) in played.iter().enumerate() {
            match (before.turn, rows.last_mut()) {
                (Color::Black, Some(row)) if row.2.is_none() => row.2 = Some(ply),
                (Color::Black, _) => rows.push((before.fullmove_number, None, Some(ply))),
                (Color::White, _) => rows.push((before.fullmove_number, Some(ply), None)),
            }
        }
        let current = line.ply.checked_sub(1);
        let current_row = current
            .and_then(|c| rows.iter().position(|r| r.1 == Some(c) || r.2 == Some(c)))
            .unwrap_or(0);
        let shown = rows.len().min(max_rows);
        let first = current_row
            .saturating_sub(shown / 2)
            .min(rows.len() - shown);

        let cell = |ply: usize| {
            let is_current = Some(ply) == current;
            let style = Style {
                reverse: is_current,
                bold: is_current,
                ..Style::default()
            };
            let mut spans = vec![span(line.replay.sans[ply].clone(), style)];
            if line.comment(ply + 1).is_some() || !line.variations_at(ply + 1).is_empty() {
                spans.push(span(NOTE_MARK, DIM));
            }
            spans
        };
        rows[first..first + shown]
            .iter()
            .map(|&(number, white, black)| {
                let mut line = vec![span(format!("{number:>3}. "), DIM)];
                line.extend(white.map_or_else(|| vec![span("...", DIM)], cell));
                if let Some(black) = black {
                    pad_to(&mut line, 5 + MOVE_COLUMN);
                    line.extend(cell(black));
                }
                line
            })
            .collect()
    }

    fn status(&self) -> Line {
        let view = self.line();
        let pos = &view.replay.positions[view.ply];
        let total = view.replay.last_ply();
        let start = if self.in_side_line() {
            "Before the side line"
        } else {
            "Start position"
        };
        let label = view.current_label().unwrap_or_else(|| start.to_string());
        let mut line = vec![span(label, BOLD)];
        line.push(span(format!("   ply {}/{total}", view.ply), DIM));

        let to_move = match pos.turn {
            Color::White => "White",
            Color::Black => "Black",
        };
        let no_moves = pos.legal_moves().is_empty();
        let state = match (pos.in_check(), no_moves) {
            (true, true) => "checkmate".to_string(),
            (false, true) => "stalemate".to_string(),
            (true, false) => format!("{to_move} is in check"),
            (false, false) => format!("{to_move} to move"),
        };
        line.push(plain(format!("   {state}")));
        let at_end = !self.in_side_line() && view.ply == total && view.replay.error.is_none();
        if at_end && let Some(result) = self.game.result().filter(|r| *r != "*") {
            line.push(span(format!("   Result {result}"), BOLD));
        }
        line
    }
}

const NOTE: Style = Style {
    fg: Some(TermColor::Cyan),
    bg: None,
    bold: false,
    dim: false,
    reverse: false,
};

/// A word to lay out, with its style.
type Word = (String, Style);

fn note_words(text: &str) -> Vec<Word> {
    text.split_whitespace()
        .map(|w| (w.to_string(), NOTE))
        .collect()
}

/// Writes a side line out as words: moves numbered from `start` (the move
/// number and side to move for its first move), notes, and nested side lines
/// in brackets.
fn variation_words(variation: &Variation, start: (u32, Color), words: &mut Vec<Word>) {
    let mut next = start;
    // Where the last move was played from; a nested side line replaces it.
    let mut last = start;
    // Black's moves get a number at the start and after an interruption.
    let mut numbered = false;
    for node in variation {
        match node {
            Node::Move(san) => {
                let (number, turn) = next;
                // The number is part of the move's word so the two stay on one line.
                let word = match turn {
                    Color::White => format!("{number}. {san}"),
                    Color::Black if !numbered => format!("{number}... {san}"),
                    Color::Black => san.clone(),
                };
                words.push((word, Style::default()));
                last = next;
                next = match turn {
                    Color::White => (number, Color::Black),
                    Color::Black => (number + 1, Color::White),
                };
                numbered = true;
            }
            Node::Comment(text) => {
                words.extend(note_words(text));
                numbered = false;
            }
            Node::Variation(inner) => {
                let mut nested = Vec::new();
                variation_words(inner, last, &mut nested);
                if nested.is_empty() {
                    nested.push((String::new(), DIM));
                }
                nested[0].0.insert(0, '(');
                nested.last_mut().expect("not empty").0.push(')');
                words.extend(nested);
                numbered = false;
            }
        }
    }
}

/// Lays words out in lines of at most `width` characters, breaking between
/// words where possible.
fn wrap_words(words: &[Word], width: usize) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut line: Line = Vec::new();
    let mut len = 0;
    for (word, style) in words {
        let mut chars: Vec<char> = word.chars().collect();
        // Words longer than a whole line are split wherever they need to be.
        while chars.len() > width {
            if len > 0 {
                lines.push(std::mem::take(&mut line));
                len = 0;
            }
            lines.push(vec![span(chars.drain(..width).collect::<String>(), *style)]);
        }
        if len > 0 && len + 1 + chars.len() > width {
            lines.push(std::mem::take(&mut line));
            len = 0;
        }
        let text: String = chars.into_iter().collect();
        if len > 0 {
            len += 1;
            match line.last_mut() {
                Some(prev) if prev.style == *style => {
                    prev.text.push(' ');
                    prev.text.push_str(&text);
                    len += text.chars().count();
                    continue;
                }
                _ => line.push(plain(" ")),
            }
        }
        len += text.chars().count();
        line.push(span(text, *style));
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Pads a line to `width`, always leaving at least one space so long moves
/// such as `fxg1=N+??` don't run into the next column.
fn pad_to(line: &mut Line, width: usize) {
    let used: usize = line.iter().map(|s| s.text.chars().count()).sum();
    line.push(plain(" ".repeat(width.saturating_sub(used).max(1))));
}

fn piece_char(color: Color, role: Role, ascii: bool) -> char {
    let index = match role {
        Role::King => 0,
        Role::Queen => 1,
        Role::Rook => 2,
        Role::Bishop => 3,
        Role::Knight => 4,
        Role::Pawn => 5,
    };
    let set: [char; 6] = match (color, ascii) {
        (Color::White, false) => ['♔', '♕', '♖', '♗', '♘', '♙'],
        (Color::Black, false) => ['♚', '♛', '♜', '♝', '♞', '♟'],
        (Color::White, true) => ['K', 'Q', 'R', 'B', 'N', 'P'],
        (Color::Black, true) => ['k', 'q', 'r', 'b', 'n', 'p'],
    };
    set[index]
}

/// Restores the terminal when dropped, including on error and panic.
pub struct TerminalGuard;

impl TerminalGuard {
    pub fn enter() -> io::Result<TerminalGuard> {
        terminal::enable_raw_mode()?;
        let guard = TerminalGuard;
        execute!(io::stdout(), terminal::EnterAlternateScreen, cursor::Hide)?;
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            restore_terminal();
            default_hook(info);
        }));
        Ok(guard)
    }
}

fn restore_terminal() {
    let _ = execute!(io::stdout(), cursor::Show, terminal::LeaveAlternateScreen);
    let _ = terminal::disable_raw_mode();
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        restore_terminal();
    }
}

pub fn check_terminal() -> Result<(), String> {
    if io::stdout().is_terminal() && io::stdin().is_terminal() {
        Ok(())
    } else {
        Err("this needs an interactive terminal".into())
    }
}

pub fn io_err(e: io::Error) -> String {
    format!("terminal error: {e}")
}

/// Waits for the next key press, ignoring other terminal events. Returns
/// `None` after a resize, so the caller redraws.
pub fn next_key() -> io::Result<Option<KeyEvent>> {
    Ok(match event::read()? {
        Event::Key(key) if key.kind != KeyEventKind::Release => Some(key),
        _ => None,
    })
}

pub fn run(game: &Game, ascii: bool) -> Result<(), String> {
    check_terminal()?;
    let replay = Replay::new(game)?;
    let mut viewer = Viewer::new(game, replay, ascii);

    let _guard = TerminalGuard::enter().map_err(io_err)?;
    loop {
        let (width, height) = terminal_size().map_err(io_err)?;
        draw(&viewer.frame(width, height)).map_err(io_err)?;
        if let Some(action) = next_key().map_err(io_err)?.and_then(action_for)
            && !viewer.handle(action)
        {
            return Ok(());
        }
    }
}

pub fn terminal_size() -> io::Result<(usize, usize)> {
    let (width, height) = terminal::size()?;
    Ok((width as usize, height as usize))
}

pub fn draw(frame: &[Line]) -> io::Result<()> {
    let (width, height) = terminal_size()?;
    let mut out = io::stdout().lock();
    queue!(out, terminal::Clear(terminal::ClearType::All))?;
    for (row, line) in frame.iter().take(height).enumerate() {
        queue!(out, cursor::MoveTo(0, row as u16))?;
        let mut room = width;
        for s in line {
            if room == 0 {
                break;
            }
            let text: String = s.text.chars().take(room).collect();
            room -= text.chars().count();
            if let Some(fg) = s.style.fg {
                queue!(out, SetForegroundColor(fg))?;
            }
            if let Some(bg) = s.style.bg {
                queue!(out, SetBackgroundColor(bg))?;
            }
            for (on, attr) in [
                (s.style.bold, Attribute::Bold),
                (s.style.dim, Attribute::Dim),
                (s.style.reverse, Attribute::Reverse),
            ] {
                if on {
                    queue!(out, SetAttribute(attr))?;
                }
            }
            queue!(out, Print(text), SetAttribute(Attribute::Reset))?;
        }
    }
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pgn::parse_games;

    fn text(line: &Line) -> String {
        line.iter()
            .map(|s| s.text.as_str())
            .collect::<String>()
            .trim_end()
            .to_string()
    }

    fn viewer_for(pgn: &str) -> (Game, Replay) {
        let game = parse_games(pgn).remove(0);
        let replay = Replay::new(&game).unwrap();
        (game, replay)
    }

    #[test]
    fn replays_every_move() {
        let (_, replay) = viewer_for("1. f3 e5 2. g4 Qh4# 0-1");
        assert_eq!(replay.last_ply(), 4);
        assert!(replay.error.is_none());
        let end = &replay.positions[4];
        assert!(end.in_check() && end.legal_moves().is_empty());
    }

    #[test]
    fn replay_stops_at_a_bad_move() {
        let (_, replay) = viewer_for("1. e4 e5 2. Nf3 Nf3 3. Bc4 *");
        assert_eq!(replay.last_ply(), 3);
        let error = replay.error.unwrap();
        assert!(error.starts_with("Couldn't play 2... Nf3:"), "{error}");
    }

    #[test]
    fn replay_starts_from_fen() {
        let (_, replay) =
            viewer_for("[FEN \"4k3/8/8/8/8/8/4P3/4K3 b - - 0 30\"]\n30... Kd7 31. e4 *");
        assert_eq!(replay.last_ply(), 2);
        assert_eq!(move_label(&replay.positions[0], "Kd7"), "30... Kd7");
    }

    #[test]
    fn stepping_stays_in_range() {
        let (game, replay) = viewer_for("1. e4 e5 *");
        let mut v = Viewer::new(&game, replay, true);
        v.handle(Action::Prev);
        assert_eq!(v.line().ply, 0);
        v.handle(Action::Next);
        v.handle(Action::Next);
        v.handle(Action::Next);
        assert_eq!(v.line().ply, 2);
        v.handle(Action::Start);
        assert_eq!(v.line().ply, 0);
        v.handle(Action::End);
        assert_eq!(v.line().ply, 2);
        assert!(!v.handle(Action::Quit));
    }

    #[test]
    fn keys_map_to_actions() {
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        assert_eq!(action_for(key(KeyCode::Right)), Some(Action::Next));
        assert_eq!(action_for(key(KeyCode::Left)), Some(Action::Prev));
        assert_eq!(action_for(key(KeyCode::Home)), Some(Action::Start));
        assert_eq!(action_for(key(KeyCode::End)), Some(Action::End));
        assert_eq!(action_for(key(KeyCode::Char('q'))), Some(Action::Quit));
        assert_eq!(
            action_for(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Some(Action::Exit)
        );
        assert_eq!(action_for(key(KeyCode::Enter)), Some(Action::SideLine(0)));
        assert_eq!(
            action_for(key(KeyCode::Char('2'))),
            Some(Action::SideLine(1))
        );
        assert_eq!(action_for(key(KeyCode::Char('0'))), None);
        assert_eq!(action_for(key(KeyCode::Char('x'))), None);
    }

    #[test]
    fn frame_shows_board_moves_and_status() {
        let (game, replay) = viewer_for(
            "[White \"Dee\"][Black \"Li\"][Event \"League\"][Result \"1-0\"]\n1. e4 e5 2. Qh5 Nc6 3. Bc4 Nf6 4. Qxf7# 1-0",
        );
        let mut v = Viewer::new(&game, replay, true);
        v.handle(Action::Next);
        let lines: Vec<String> = v.frame(80, 20).iter().map(text).collect();
        assert_eq!(lines[0], "Dee vs Li   League · 1-0");
        assert_eq!(lines[2], "8  r  n  b  q  k  b  n  r       1. e4       e5");
        assert_eq!(lines[3], "7  p  p  p  p  p  p  p  p       2. Qh5      Nc6");
        assert_eq!(lines[6], "4              P");
        assert_eq!(lines[9], "1  R  N  B  Q  K  B  N  R");
        assert_eq!(lines[10], "   a  b  c  d  e  f  g  h");
        assert_eq!(lines[12], "1. e4   ply 1/7   Black to move");

        v.handle(Action::End);
        let lines: Vec<String> = v.frame(80, 20).iter().map(text).collect();
        assert_eq!(lines[12], "4. Qxf7#   ply 7/7   checkmate   Result 1-0");

        v.handle(Action::Flip);
        let lines: Vec<String> = v.frame(80, 20).iter().map(text).collect();
        assert!(
            lines[2].starts_with("1  R  N     K     B  N  R "),
            "{}",
            lines[2]
        );
        assert_eq!(lines[10], "   h  g  f  e  d  c  b  a");
    }

    #[test]
    fn note_for_the_current_move_is_shown_under_the_board() {
        let (game, replay) = viewer_for(
            "{Club night, round 5.} 1. e4 e5 2. Nf3 {he had not seen this one, and a long \
             note like this needs to wrap onto a second line under the board} Nc6 *",
        );
        let mut v = Viewer::new(&game, replay, true);
        let lines = |v: &Viewer| -> Vec<String> { v.frame(50, 30).iter().map(text).collect() };

        let start = lines(&v);
        assert_eq!(start[12], "Start position   ply 0/4   White to move");
        assert_eq!(start[13], "Club night, round 5.");

        v.handle(Action::Next);
        assert!(lines(&v)[13].starts_with("←/→"), "no note after 1. e4");

        v.handle(Action::Next);
        v.handle(Action::Next);
        let at_note = lines(&v);
        assert_eq!(at_note[12], "2. Nf3   ply 3/4   Black to move");
        assert_eq!(
            at_note[13],
            "he had not seen this one, and a long note like"
        );
        assert_eq!(
            at_note[14],
            "this needs to wrap onto a second line under the"
        );
        assert_eq!(at_note[15], "board");
        // Moves with a note are marked in the move list.
        assert!(at_note[3].ends_with("2. Nf3*     Nc6"), "{}", at_note[3]);
    }

    #[test]
    fn wrap_breaks_between_words_and_splits_long_ones() {
        let wrap = |s: &str, width| -> Vec<String> {
            wrap_words(&note_words(s), width).iter().map(text).collect()
        };
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("abcdefghij k", 4), ["abcd", "efgh", "ij k"]);
        assert!(wrap("   ", 10).is_empty());
    }

    #[test]
    fn side_line_is_written_out_under_the_board() {
        let (game, replay) = viewer_for(
            "1. d4 Nf6 2. c4 e6 3. Nc3 Bb4 4. e3 O-O 5. Bd3 d5 6. Nf3 Be7 \
             (6... Bxc3+ 7. Nxc3 {and I have the two bishops for nothing}) 7. cxd5 *",
        );
        let mut v = Viewer::new(&game, replay, true);
        let lines = |v: &Viewer| -> Vec<String> { v.frame(80, 30).iter().map(text).collect() };
        for _ in 0..11 {
            v.handle(Action::Next);
        }
        assert!(
            lines(&v)[13].starts_with("←/→"),
            "no side line before 6... Be7"
        );

        v.handle(Action::Next);
        let at = lines(&v);
        assert_eq!(at[12], "6... Be7   ply 12/13   White to move");
        assert_eq!(
            at[13],
            "Side line: 6... Bxc3+ 7. Nxc3 and I have the two bishops for nothing"
        );
        assert!(at[7].contains("6. Nf3      Be7*"), "{}", at[7]);

        // The note is styled as a note, the moves plainly.
        let frame = v.frame(80, 30);
        let spans = &frame[13];
        let note = spans.iter().find(|s| s.text.starts_with("and I")).unwrap();
        assert_eq!(note.style, NOTE);
        let moves = spans.iter().find(|s| s.text.contains("Bxc3+")).unwrap();
        assert_eq!(moves.style, Style::default());

        v.handle(Action::Next);
        assert!(
            lines(&v)[13].starts_with("←/→"),
            "side line only on its own move"
        );
    }

    #[test]
    fn move_numbers_stay_with_their_moves_when_wrapping() {
        let mut words = Vec::new();
        let game = parse_games("1. e4 e5 (1... c5 2. Nf3 d6 3. d4) *").remove(0);
        variation_words(&game.variations_at(2)[0], (1, Color::Black), &mut words);
        let lines: Vec<String> = wrap_words(&words, 16).iter().map(text).collect();
        assert_eq!(lines, ["1... c5 2. Nf3", "d6 3. d4"]);
    }

    const ATTACK: &str = "[FEN \"r1bq1rk1/ppp2ppp/3b1n2/8/8/2N2P2/PPP3PP/R1BQ1RK1 b - - 0 19\"]\n\
        19... Bf5 (19... Bxh2+ 20. Kxh2 Ng4+ 21. fxg4 Qh4+ 22. Kg1 {only a draw}) 20. Qe2 *";

    fn lines_of(v: &Viewer) -> Vec<String> {
        v.frame(80, 30).iter().map(text).collect()
    }

    fn piece(v: &Viewer, sq: &str) -> Option<(Color, Role)> {
        let file = sq.as_bytes()[0] - b'a';
        let rank = sq.as_bytes()[1] - b'1';
        let line = v.line();
        line.replay.positions[line.ply]
            .piece_at(rank * 8 + file)
            .map(|p| (p.color, p.role))
    }

    #[test]
    fn step_into_a_side_line_and_back() {
        let (game, replay) = viewer_for(ATTACK);
        let mut v = Viewer::new(&game, replay, true);
        v.handle(Action::Next);
        let main = lines_of(&v);
        assert_eq!(main[12], "19... Bf5   ply 1/2   White to move");
        assert!(main.last().unwrap().contains("Enter step into side line"));

        v.handle(Action::SideLine(0));
        let side = lines_of(&v);
        assert_eq!(side[12], "Side line instead of 19... Bf5");
        assert_eq!(side[13], "19... Bxh2+   ply 1/6   White is in check");
        assert!(side.last().unwrap().ends_with("Esc back to the game"));
        assert_eq!(piece(&v, "h2"), Some((Color::Black, Role::Bishop)));
        assert!(side[2].contains("19. ...      Bxh2+"), "{}", side[2]);

        for _ in 0..10 {
            v.handle(Action::Next);
        }
        let end = lines_of(&v);
        assert_eq!(end[13], "22. Kg1   ply 6/6   Black to move");
        assert_eq!(end[14], "only a draw");
        assert_eq!(piece(&v, "h4"), Some((Color::Black, Role::Queen)));
        assert_eq!(piece(&v, "g1"), Some((Color::White, Role::King)));

        v.handle(Action::Start);
        assert_eq!(
            lines_of(&v)[13],
            "Before the side line   ply 0/6   Black to move"
        );
        assert_eq!(piece(&v, "d6"), Some((Color::Black, Role::Bishop)));

        // Back in the game, at the move where we left it.
        assert!(v.handle(Action::Quit));
        assert_eq!(lines_of(&v)[12], "19... Bf5   ply 1/2   White to move");
        assert_eq!(piece(&v, "f5"), Some((Color::Black, Role::Bishop)));
        assert!(!v.handle(Action::Quit));
    }

    #[test]
    fn side_lines_inside_side_lines() {
        let (game, replay) =
            viewer_for("1. e4 e5 (1... c5 2. Nf3 (2. c3 d5 {Alapin}) 2... d6) 2. Nf3 *");
        let mut v = Viewer::new(&game, replay, true);
        v.handle(Action::Next);
        v.handle(Action::Next);
        v.handle(Action::SideLine(0));
        v.handle(Action::Next);
        assert_eq!(lines_of(&v)[13], "2. Nf3   ply 2/3   Black to move");
        v.handle(Action::SideLine(0));
        let inner = lines_of(&v);
        assert_eq!(
            inner[12],
            "Side line instead of 1... e5, then instead of 2. Nf3"
        );
        assert_eq!(inner[13], "2. c3   ply 1/2   Black to move");
        assert!(
            inner
                .last()
                .unwrap()
                .ends_with("Esc back to the outer side line")
        );
        v.handle(Action::Next);
        assert_eq!(lines_of(&v)[14], "Alapin");

        v.handle(Action::Quit);
        assert_eq!(lines_of(&v)[13], "2. Nf3   ply 2/3   Black to move");
        v.handle(Action::Quit);
        assert_eq!(lines_of(&v)[12], "1... e5   ply 2/3   White to move");
    }

    #[test]
    fn a_wrong_move_in_a_side_line_is_reported() {
        let (game, replay) = viewer_for("1. e4 e5 (1... c5 2. Nf3 Nf3) 2. Nf3 *");
        let mut v = Viewer::new(&game, replay, true);
        v.handle(Action::Next);
        v.handle(Action::Next);
        v.handle(Action::SideLine(0));
        v.handle(Action::End);
        let lines = lines_of(&v);
        assert_eq!(lines[13], "2. Nf3   ply 2/2   Black to move");
        assert!(
            lines[14].starts_with("Couldn't play 2... Nf3:")
                && lines[14].ends_with("Showing the side line up to there."),
            "{}",
            lines[14]
        );
    }

    #[test]
    fn side_line_keys_do_nothing_where_there_is_none() {
        let (game, replay) = viewer_for(ATTACK);
        let mut v = Viewer::new(&game, replay, true);
        v.handle(Action::SideLine(0));
        v.handle(Action::Next);
        v.handle(Action::SideLine(3));
        assert!(!v.in_side_line());
        v.handle(Action::Next);
        v.handle(Action::SideLine(0));
        assert!(!v.in_side_line());
        assert!(!lines_of(&v).last().unwrap().contains("side line"));
    }

    #[test]
    fn marks_show_in_the_move_list_status_and_side_lines() {
        let (game, replay) = viewer_for(
            "1. e4 e5 2. Nf3 $5 Nc6 3. Bb5 a6? (3... Nf6 $1 4. O-O?! (4. d3) Nxe4) \
             4. Bxc6?? dxc6 5. Nxe5 *",
        );
        let mut v = Viewer::new(&game, replay, true);
        for _ in 0..7 {
            v.handle(Action::Next);
        }
        let lines = lines_of(&v);
        assert!(lines[3].ends_with("2. Nf3!?    Nc6"), "{}", lines[3]);
        assert!(lines[4].ends_with("3. Bb5      a6?*"), "{}", lines[4]);
        assert!(lines[5].ends_with("4. Bxc6??   dxc6"), "{}", lines[5]);
        assert_eq!(lines[12], "4. Bxc6??   ply 7/9   Black to move");

        v.handle(Action::Prev);
        let lines = lines_of(&v);
        assert_eq!(lines[13], "Side line: 3... Nf6! 4. O-O?! (4. d3) 4... Nxe4");
        v.handle(Action::SideLine(0));
        let lines = lines_of(&v);
        assert_eq!(lines[13], "3... Nf6!   ply 1/3   White to move");
        assert!(lines[2].contains("3. ...      Nf6!"), "{}", lines[2]);
    }

    #[test]
    fn long_moves_with_marks_keep_the_columns_apart() {
        let pgn = "[FEN \"4k3/8/8/8/8/8/5p2/4K1N1 b - - 0 7\"]\n7... fxg1=N+?? {oops} 8. Ke2 *";
        let (game, replay) = viewer_for(pgn);
        let mut v = Viewer::new(&game, replay, true);
        v.handle(Action::Next);
        assert!(lines_of(&v)[2].ends_with("7. ...      fxg1=N+??*"));
        let (game, replay) = viewer_for("1. e4 e5 2. Bc4 Nc6 3. Qh5 Nf6 4. Qxf7#!! {mate} *");
        let mut v = Viewer::new(&game, replay, true);
        v.handle(Action::End);
        assert!(
            lines_of(&v)[5].ends_with("4. Qxf7#!!*"),
            "{}",
            lines_of(&v)[5]
        );
    }

    #[test]
    fn side_line_numbering_and_nesting() {
        let words = |pgn: &str, start| -> String {
            let game = parse_games(pgn).remove(0);
            let mut words = Vec::new();
            variation_words(&game.variations_at(2)[0], start, &mut words);
            words.into_iter().map(|w| w.0).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(
            words(
                "1. e4 e5 (1... c5 2. Nf3 (2. c3 {Alapin} d5) {main} 2... d6 3. d4) *",
                (1, Color::Black)
            ),
            "1... c5 2. Nf3 (2. c3 Alapin 2... d5) main 2... d6 3. d4"
        );
        assert_eq!(
            words("1. e4 e5 (1... c5 (1... e6)) *", (1, Color::Black)),
            "1... c5 (1... e6)"
        );
    }

    #[test]
    fn several_side_lines_on_one_move_each_get_a_line() {
        let (game, replay) = viewer_for("1. e4 e5 (1... c5) (1... e6 {French}) 2. Nf3 *");
        let mut v = Viewer::new(&game, replay, true);
        v.handle(Action::Next);
        v.handle(Action::Next);
        let lines: Vec<String> = v.frame(80, 30).iter().map(text).collect();
        assert_eq!(lines[13], "Side line 1: 1... c5");
        assert_eq!(lines[14], "Side line 2: 1... e6 French");
        assert!(
            lines[15].contains("1-2 step into a side line"),
            "{}",
            lines[15]
        );
        v.handle(Action::SideLine(1));
        let lines: Vec<String> = v.frame(80, 30).iter().map(text).collect();
        assert_eq!(lines[13], "1... e6   ply 1/1   White to move");
    }

    #[test]
    fn current_move_is_highlighted_and_kept_in_view() {
        let moves: String = (0..30).map(|_| "Nf3 Nf6 Ng1 Ng8 ").collect();
        let (game, replay) = viewer_for(&format!("{moves}*"));
        let mut v = Viewer::new(&game, replay, true);
        v.handle(Action::End);
        let frame = v.frame(80, 15);
        let highlighted: Vec<&Span> = frame.iter().flatten().filter(|s| s.style.reverse).collect();
        assert_eq!(highlighted.len(), 1);
        assert_eq!(highlighted[0].text, "Ng8");
        let texts: Vec<String> = frame.iter().map(text).collect();
        assert!(texts.iter().any(|l| l.contains("60. Ng1")), "{texts:#?}");
    }
}
