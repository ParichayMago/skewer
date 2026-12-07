//! A list of the games in a file: pick one to step through, then come back.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use crossterm::style::Color as TermColor;

use crate::pgn::Game;
use crate::search::Found;
use crate::table;
use crate::viewer::{
    self, Action, BOLD, DIM, Line, Replay, Style, TerminalGuard, Viewer, io_err, plain, span,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListAction {
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
    Open,
    Quit,
}

fn list_action_for(key: KeyEvent) -> Option<ListAction> {
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return matches!(key.code, KeyCode::Char('c')).then_some(ListAction::Quit);
    }
    Some(match key.code {
        KeyCode::Up | KeyCode::Char('k') => ListAction::Up,
        KeyCode::Down | KeyCode::Char('j') => ListAction::Down,
        KeyCode::PageUp => ListAction::PageUp,
        KeyCode::PageDown => ListAction::PageDown,
        KeyCode::Home | KeyCode::Char('g') => ListAction::First,
        KeyCode::End | KeyCode::Char('G') => ListAction::Last,
        KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => ListAction::Open,
        KeyCode::Char('q') | KeyCode::Esc => ListAction::Quit,
        _ => return None,
    })
}

/// Lines of the list screen that aren't game rows: title, blank, header
/// above; blank, message, help below.
const CHROME_ROWS: usize = 6;

pub struct Browser<'a> {
    title: Line,
    games: Vec<&'a Game>,
    /// What to call each game in messages: "Game 3", or "league.pgn #3".
    names: Vec<String>,
    table: table::Table,
    /// Shown under the list, such as games a search left out.
    notes: Vec<String>,
    selected: usize,
    /// Shown under the list, e.g. when a game can't be opened.
    message: Option<String>,
}

impl<'a> Browser<'a> {
    /// The games in one file.
    pub fn new(path: &str, games: &'a [Game]) -> Browser<'a> {
        let count = games.len();
        Browser {
            title: vec![
                span(path, BOLD),
                span(
                    format!("   {count} game{}", if count == 1 { "" } else { "s" }),
                    DIM,
                ),
            ],
            games: games.iter().collect(),
            names: (1..=count).map(|n| format!("Game {n}")).collect(),
            table: table::game_table(games),
            notes: Vec::new(),
            selected: 0,
            message: None,
        }
    }

    /// Games found by a search, shown in `table`, under `title`.
    pub fn found(
        title: String,
        found: &[Found<'a>],
        table: table::Table,
        notes: Vec<String>,
    ) -> Browser<'a> {
        Browser {
            title: vec![span(title, BOLD)],
            games: found.iter().map(|f| f.game).collect(),
            names: found
                .iter()
                .map(|f| format!("{} #{}", f.path.display(), f.number))
                .collect(),
            table,
            notes,
            selected: 0,
            message: None,
        }
    }

    fn page(&self, height: usize) -> usize {
        let notes = if self.notes.is_empty() {
            0
        } else {
            self.notes.len() + 1
        };
        height.saturating_sub(CHROME_ROWS + notes).max(1)
    }

    pub fn handle(&mut self, action: ListAction, height: usize) {
        let last = self.games.len().saturating_sub(1);
        let page = self.page(height);
        self.message = None;
        self.selected = match action {
            ListAction::Up => self.selected.saturating_sub(1),
            ListAction::Down => (self.selected + 1).min(last),
            ListAction::PageUp => self.selected.saturating_sub(page),
            ListAction::PageDown => (self.selected + page).min(last),
            ListAction::First => 0,
            ListAction::Last => last,
            ListAction::Open | ListAction::Quit => self.selected,
        };
    }

    /// Opens the selected game, or explains why it can't be shown.
    pub fn open(&mut self, ascii: bool) -> Option<Viewer<'a>> {
        let game = self.games[self.selected];
        match Replay::new(game) {
            Ok(replay) => Some(Viewer::new(game, replay, ascii).opened_from_list()),
            Err(e) => {
                self.message = Some(format!(
                    "{} can't be shown: {e}.",
                    self.names[self.selected]
                ));
                None
            }
        }
    }

    pub fn frame(&self, width: usize, height: usize) -> Vec<Line> {
        let count = self.games.len();
        let mut lines = vec![
            self.title.clone(),
            Vec::new(),
            vec![span(format!("  {}", self.table.header), DIM)],
        ];

        // Scroll so the selected game stays in view, near the middle.
        let shown = count.min(self.page(height));
        let first = self.selected.saturating_sub(shown / 2).min(count - shown);
        for (i, row) in self.table.rows.iter().enumerate().skip(first).take(shown) {
            if i == self.selected {
                let text = format!("> {row}");
                let pad = width.saturating_sub(text.chars().count());
                let style = Style {
                    reverse: true,
                    bold: true,
                    ..Style::default()
                };
                lines.push(vec![span(text + &" ".repeat(pad), style)]);
            } else {
                lines.push(vec![plain(format!("  {row}"))]);
            }
        }

        lines.push(Vec::new());
        if !self.notes.is_empty() {
            for note in &self.notes {
                lines.push(vec![span(note.clone(), DIM)]);
            }
            lines.push(Vec::new());
        }
        if let Some(message) = &self.message {
            let style = Style {
                fg: Some(TermColor::Red),
                ..Style::default()
            };
            lines.push(vec![span(message.clone(), style)]);
        }
        lines.push(vec![span("↑/↓ choose   Enter open   q quit", DIM)]);
        lines
    }
}

pub fn run(mut browser: Browser, ascii: bool) -> Result<(), String> {
    viewer::check_terminal()?;
    let mut open: Option<Viewer> = None;

    let _guard = TerminalGuard::enter().map_err(io_err)?;
    loop {
        let (width, height) = viewer::terminal_size().map_err(io_err)?;
        let frame = match &open {
            Some(game) => game.frame(width, height),
            None => browser.frame(width, height),
        };
        viewer::draw(&frame).map_err(io_err)?;
        let Some(key) = viewer::next_key().map_err(io_err)? else {
            continue;
        };
        match &mut open {
            Some(game) => match viewer::action_for(key) {
                Some(Action::Exit) => return Ok(()),
                Some(action) if !game.handle(action) => open = None,
                _ => {}
            },
            None => match list_action_for(key) {
                Some(ListAction::Quit) => return Ok(()),
                Some(ListAction::Open) => open = browser.open(ascii),
                Some(action) => browser.handle(action, height),
                None => {}
            },
        }
    }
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

    fn games(n: usize) -> Vec<Game> {
        let pgn: String = (1..=n)
            .map(|i| format!("[White \"Player {i}\"][Black \"Dee\"]\n1. e4 e5 *\n\n"))
            .collect();
        parse_games(&pgn)
    }

    fn selected_row(b: &Browser, height: usize) -> String {
        let frame = b.frame(60, height);
        let rows: Vec<&Line> = frame
            .iter()
            .filter(|l| l.iter().any(|s| s.style.reverse))
            .collect();
        assert_eq!(rows.len(), 1);
        text(rows[0])
    }

    #[test]
    fn lists_games_with_the_first_selected() {
        let games = games(3);
        let b = Browser::new("nov.pgn", &games);
        let lines: Vec<String> = b.frame(60, 20).iter().map(text).collect();
        assert_eq!(lines[0], "nov.pgn   3 games");
        assert!(
            lines[2].starts_with("  #  Date  White     Black"),
            "{}",
            lines[2]
        );
        assert!(
            lines[3].starts_with("> 1  ?     Player 1  Dee"),
            "{}",
            lines[3]
        );
        assert!(
            lines[4].starts_with("  2  ?     Player 2  Dee"),
            "{}",
            lines[4]
        );
        assert_eq!(lines.last().unwrap(), "↑/↓ choose   Enter open   q quit");
    }

    #[test]
    fn moving_stays_in_range_and_scrolls() {
        let games = games(40);
        let mut b = Browser::new("nov.pgn", &games);
        b.handle(ListAction::Up, 20);
        assert_eq!(b.selected, 0);
        b.handle(ListAction::Down, 20);
        b.handle(ListAction::Down, 20);
        assert_eq!(b.selected, 2);
        b.handle(ListAction::PageDown, 20);
        assert_eq!(b.selected, 16);
        b.handle(ListAction::Last, 20);
        assert_eq!(b.selected, 39);
        assert!(selected_row(&b, 20).starts_with("> 40"));
        b.handle(ListAction::PageUp, 20);
        assert_eq!(b.selected, 25);
        assert!(selected_row(&b, 20).starts_with("> 26"));
        b.handle(ListAction::First, 20);
        assert_eq!(b.selected, 0);
    }

    #[test]
    fn opens_the_selected_game_and_returns_to_the_same_place() {
        let games = games(3);
        let mut b = Browser::new("nov.pgn", &games);
        b.handle(ListAction::Down, 20);
        let mut game = b.open(false).expect("opens");
        let lines: Vec<String> = game.frame(80, 20).iter().map(text).collect();
        assert!(lines[0].starts_with("Player 2 vs Dee"), "{}", lines[0]);
        assert!(lines.last().unwrap().ends_with("q back to list"));
        assert!(!game.handle(Action::Quit));
        assert!(selected_row(&b, 20).starts_with("> 2"));
    }

    #[test]
    fn a_game_that_cant_be_replayed_shows_a_message() {
        let games = parse_games("[FEN \"not a fen\"]\n1. e4 *");
        let mut b = Browser::new("bad.pgn", &games);
        assert!(b.open(false).is_none());
        let lines: Vec<String> = b.frame(80, 20).iter().map(text).collect();
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("Game 1 can't be shown: the game's FEN tag is invalid")),
            "{lines:#?}"
        );
        b.handle(ListAction::Down, 20);
        assert!(b.message.is_none());
    }

    #[test]
    fn found_games_are_named_by_file_and_number() {
        let games = parse_games("[White \"a\"] 1. e4 *\n[FEN \"not a fen\"] 1. e4 *\n");
        let path = std::path::Path::new("games/league.pgn");
        let found: Vec<Found> = games
            .iter()
            .enumerate()
            .map(|(i, game)| Found {
                path,
                number: i + 1,
                game,
                me: None,
                opening: None,
                reached: None,
            })
            .collect();
        let table = table::found_table(&found, false, false);
        let mut b = Browser::found("2 games".to_string(), &found, table, Vec::new());
        b.handle(ListAction::Last, 20);
        assert!(b.open(false).is_none());
        let lines: Vec<String> = b.frame(80, 20).iter().map(text).collect();
        assert_eq!(lines[0], "2 games");
        assert!(
            lines.iter().any(|l| l
                .starts_with("games/league.pgn #2 can't be shown: the game's FEN tag is invalid")),
            "{lines:#?}"
        );
    }

    #[test]
    fn keys_map_to_list_actions() {
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        assert_eq!(list_action_for(key(KeyCode::Enter)), Some(ListAction::Open));
        assert_eq!(list_action_for(key(KeyCode::Down)), Some(ListAction::Down));
        assert_eq!(
            list_action_for(key(KeyCode::Char('q'))),
            Some(ListAction::Quit)
        );
        assert_eq!(
            list_action_for(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Some(ListAction::Quit)
        );
    }
}
