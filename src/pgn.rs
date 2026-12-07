//! A lenient PGN reader: it splits a file into games, collecting the tag pairs
//! and the main-line moves (in SAN, as written) of each one. Comments,
//! variations, NAGs and move numbers are skipped. Moves are not checked for
//! legality.

use std::collections::BTreeMap;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Game {
    pub tags: Vec<(String, String)>,
    /// Main-line moves in SAN, with any `!`/`?` annotations removed.
    pub moves: Vec<String>,
    /// The game termination marker found after the moves, if any.
    pub termination: Option<String>,
    /// Main-line comments keyed by how many moves had been played when they
    /// appear: key 0 comes before the first move, key 1 follows the first move,
    /// and so on. Several comments in one place are joined with a space.
    pub comments: BTreeMap<usize, String>,
}

impl Game {
    /// The comment shown after `ply` moves have been played (0 = before the first move).
    pub fn comment(&self, ply: usize) -> Option<&str> {
        self.comments.get(&ply).map(String::as_str)
    }

    fn add_comment(&mut self, raw: &str) {
        let text = clean_comment(raw);
        if text.is_empty() {
            return;
        }
        self.comments
            .entry(self.moves.len())
            .and_modify(|existing| {
                existing.push(' ');
                existing.push_str(&text);
            })
            .or_insert(text);
    }

    pub fn tag(&self, name: &str) -> Option<&str> {
        self.tags
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// The result from the `Result` tag, falling back to the marker after the moves.
    pub fn result(&self) -> Option<&str> {
        self.tag("Result")
            .filter(|r| !r.is_empty())
            .or(self.termination.as_deref())
    }

    /// Number of moves in the usual chess sense: a white move and the black
    /// reply count as one.
    pub fn full_moves(&self) -> usize {
        let plies = self.moves.len();
        if self.black_moves_first() {
            (plies + 2) / 2
        } else {
            plies.div_ceil(2)
        }
        .min(plies)
    }

    fn black_moves_first(&self) -> bool {
        self.tag("FEN")
            .and_then(|fen| fen.split_whitespace().nth(1))
            .is_some_and(|side| side == "b")
    }
}

const RESULTS: [&str; 4] = ["1-0", "0-1", "1/2-1/2", "*"];

fn is_delimiter(c: u8) -> bool {
    c.is_ascii_whitespace() || b"{}()[];$".contains(&c)
}

/// Parses every game in `input`. Malformed input never fails: the reader
/// recovers as best it can and keeps going.
pub fn parse_games(input: &str) -> Vec<Game> {
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    let b = input.as_bytes();
    let mut games = Vec::new();
    let mut game = Game::default();
    // Whether the current game has any movetext yet; a tag pair after
    // movetext means a new game started without the previous one being closed.
    let mut in_movetext = false;
    let mut depth = 0usize;
    let mut line_start = true;
    let mut i = 0;

    while i < b.len() {
        let c = b[i];
        if c == b'%' && line_start {
            i = skip_line(b, i);
            continue;
        }
        line_start = c == b'\n';
        match c {
            _ if c.is_ascii_whitespace() => i += 1,
            b'[' => {
                if in_movetext {
                    games.push(std::mem::take(&mut game));
                    in_movetext = false;
                    depth = 0;
                }
                let (tag, next) = read_tag(input, i + 1);
                game.tags.extend(tag);
                i = next;
            }
            b'{' => {
                let end = b[i..]
                    .iter()
                    .position(|&c| c == b'}')
                    .map_or(b.len(), |p| i + p);
                if depth == 0 {
                    game.add_comment(&input[i + 1..end]);
                }
                i = (end + 1).min(b.len());
            }
            b';' => {
                let end = skip_line(b, i);
                if depth == 0 {
                    game.add_comment(&input[i + 1..end]);
                }
                i = end;
            }
            b'(' => {
                depth += 1;
                in_movetext = true;
                i += 1;
            }
            b')' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b'$' => {
                i += 1;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
            }
            b']' | b'}' => i += 1,
            _ => {
                let start = i;
                while i < b.len() && !is_delimiter(b[i]) {
                    i += 1;
                }
                let token = &input[start..i];
                if RESULTS.contains(&token) {
                    if depth == 0 {
                        game.termination = Some(token.to_string());
                        games.push(std::mem::take(&mut game));
                        in_movetext = false;
                    }
                    continue;
                }
                in_movetext = true;
                if depth == 0
                    && let Some(san) = move_from_token(token)
                {
                    game.moves.push(san.to_string());
                }
            }
        }
    }

    if in_movetext || !game.tags.is_empty() {
        games.push(game);
    }
    games
}

/// Removes embedded commands such as `[%clk 0:09:57]` or `[%eval 0.3]`, which
/// sites add for clocks and engine scores, and collapses whitespace.
fn clean_comment(raw: &str) -> String {
    let mut text = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find("[%") {
        text.push_str(&rest[..start]);
        text.push(' ');
        rest = rest[start..]
            .find(']')
            .map_or("", |end| &rest[start + end + 1..]);
    }
    text.push_str(rest);
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn skip_line(b: &[u8], i: usize) -> usize {
    b[i..]
        .iter()
        .position(|&c| c == b'\n')
        .map_or(b.len(), |p| i + p)
}

/// Strips a leading move number (`12.`, `12...`) and trailing `!`/`?`
/// annotations, returning the move itself if anything is left.
fn move_from_token(token: &str) -> Option<&str> {
    let digits = token.bytes().take_while(u8::is_ascii_digit).count();
    let mut rest = token;
    if digits > 0 && token[digits..].starts_with('.') {
        rest = token[digits..].trim_start_matches('.');
    } else if token.starts_with('.') {
        rest = token.trim_start_matches('.');
    }
    let san = rest.trim_end_matches(['!', '?']);
    (!san.is_empty()).then_some(san)
}

/// Reads a tag pair body starting just after `[`. Returns the tag, if one
/// could be read, and the index to continue from. Stops at the end of the
/// line so a broken tag can't swallow the rest of the file.
fn read_tag(input: &str, mut i: usize) -> (Option<(String, String)>, usize) {
    let b = input.as_bytes();
    let skip_spaces = |mut i: usize| {
        while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
            i += 1;
        }
        i
    };
    i = skip_spaces(i);
    let name_start = i;
    while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'"' && b[i] != b']' {
        i += 1;
    }
    let name = input[name_start..i].to_string();
    i = skip_spaces(i);

    let mut value = None;
    if i < b.len() && b[i] == b'"' {
        i += 1;
        let mut v = String::new();
        let mut chunk_start = i;
        while i < b.len() && b[i] != b'"' && b[i] != b'\n' {
            if b[i] == b'\\' && i + 1 < b.len() && (b[i + 1] == b'"' || b[i + 1] == b'\\') {
                v.push_str(&input[chunk_start..i]);
                v.push(b[i + 1] as char);
                i += 2;
                chunk_start = i;
            } else {
                i += 1;
            }
        }
        v.push_str(&input[chunk_start..i]);
        value = Some(v.trim_end_matches('\r').to_string());
        if i < b.len() && b[i] == b'"' {
            i += 1;
        }
    }

    while i < b.len() && b[i] != b']' && b[i] != b'\n' {
        i += 1;
    }
    if i < b.len() && b[i] == b']' {
        i += 1;
    }
    let tag = (!name.is_empty()).then(|| (name, value.unwrap_or_default()));
    (tag, i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_tags_and_moves() {
        let pgn = r#"[Event "Club league"]
[White "Smith, Anna"]
[Black "Jones, Tom"]
[Date "2026.11.03"]
[Result "1-0"]

1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 4. Ba4 Nf6 1-0
"#;
        let games = parse_games(pgn);
        assert_eq!(games.len(), 1);
        let g = &games[0];
        assert_eq!(g.tag("White"), Some("Smith, Anna"));
        assert_eq!(g.tag("Date"), Some("2026.11.03"));
        assert_eq!(g.result(), Some("1-0"));
        assert_eq!(g.moves.len(), 8);
        assert_eq!(g.full_moves(), 4);
        assert_eq!(g.moves[7], "Nf6");
    }

    #[test]
    fn skips_comments_variations_and_annotations() {
        let pgn = "[Result \"0-1\"]\n\n\
            1. e4 { best by test } 1... c5 $1 2. Nf3 (2. c3 d5 (2... Nf6) 3. exd5) \
            2... d6!? ; a line comment 3. d4\n\
            3... cxd4 {[%clk 0:09:57]} 4. Nxd4?? Qa5+ 0-1";
        let g = &parse_games(pgn)[0];
        assert_eq!(g.moves, ["e4", "c5", "Nf3", "d6", "cxd4", "Nxd4", "Qa5+"]);
        assert_eq!(g.full_moves(), 4);
    }

    #[test]
    fn line_comment_hides_rest_of_line_only() {
        let g = &parse_games("1. e4 ; 1... e5 is hidden\n1... c5 *")[0];
        assert_eq!(g.moves, ["e4", "c5"]);
    }

    #[test]
    fn splits_multiple_games() {
        let pgn = "[White \"A\"]\n\n1. d4 d5 1/2-1/2\n\n[White \"B\"]\n\n1. c4 *\n\n[White \"C\"]\n\n0-1\n";
        let games = parse_games(pgn);
        assert_eq!(games.len(), 3);
        assert_eq!(games[0].tag("White"), Some("A"));
        assert_eq!(games[0].result(), Some("1/2-1/2"));
        assert_eq!(games[1].result(), Some("*"));
        assert_eq!(games[2].moves.len(), 0);
        assert_eq!(games[2].result(), Some("0-1"));
    }

    #[test]
    fn new_tags_start_a_new_game_even_without_a_result() {
        let games = parse_games("[White \"A\"]\n1. e4 e5\n[White \"B\"]\n1. d4 *");
        assert_eq!(games.len(), 2);
        assert_eq!(games[0].moves, ["e4", "e5"]);
        assert_eq!(games[0].result(), None);
        assert_eq!(games[1].tag("White"), Some("B"));
    }

    #[test]
    fn result_inside_variation_does_not_end_the_game() {
        let g = parse_games("1. e4 (1. d4 d5 *) 1... e5 1-0");
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].moves, ["e4", "e5"]);
    }

    #[test]
    fn handles_crlf_bom_escapes_and_unspaced_numbers() {
        let pgn = "\u{feff}[White \"O\\\"Neil \\\\ Co\"]\r\n[Result \"1-0\"]\r\n\r\n1.e4 e5 2.O-O 0-0 1-0\r\n";
        let g = &parse_games(pgn)[0];
        assert_eq!(g.tag("White"), Some("O\"Neil \\ Co"));
        assert_eq!(g.moves, ["e4", "e5", "O-O", "0-0"]);
    }

    #[test]
    fn escape_lines_are_ignored() {
        let g = &parse_games("% exported by something\n[White \"A\"]\n1. e4 *")[0];
        assert_eq!(g.tag("White"), Some("A"));
        assert_eq!(g.moves, ["e4"]);
    }

    #[test]
    fn counts_moves_when_black_starts() {
        let pgn = "[FEN \"8/8/8/8/8/8/8/K6k b - - 0 1\"]\n1... Kg2 2. Kb2 Kf3 *";
        let g = &parse_games(pgn)[0];
        assert_eq!(g.moves.len(), 3);
        assert_eq!(g.full_moves(), 2);
    }

    #[test]
    fn odd_ply_count_rounds_up() {
        let g = &parse_games("1. f3 e5 2. g4 Qh4# 0-1")[0];
        assert_eq!(g.full_moves(), 2);
        let g = &parse_games("1. e4 e5 2. Qh5 *")[0];
        assert_eq!(g.full_moves(), 2);
    }

    #[test]
    fn comments_are_kept_with_the_move_they_follow() {
        let pgn = "{A sharp game.} 1. e4 e5 2. Nf3 {develops}\n{and attacks e5} Nc6 \
            (2... d6 {Philidor}) {back to the game} 3. Bb5 ; Spanish\n\
            3... a6 *";
        let g = &parse_games(pgn)[0];
        assert_eq!(g.comment(0), Some("A sharp game."));
        assert_eq!(g.comment(1), None);
        assert_eq!(g.comment(3), Some("develops and attacks e5"));
        assert_eq!(g.comment(4), Some("back to the game"));
        assert_eq!(g.comment(5), Some("Spanish"));
        assert_eq!(g.comments.len(), 4);
    }

    #[test]
    fn comment_after_an_underpromotion() {
        let g = &parse_games("7... fxg1=N+ {he had not seen this one} 8. Kf1 *")[0];
        assert_eq!(g.moves, ["fxg1=N+", "Kf1"]);
        assert_eq!(g.comment(1), Some("he had not seen this one"));
    }

    #[test]
    fn clock_and_eval_commands_are_not_notes() {
        let g = &parse_games(
            "1. e4 { [%clk 0:10:00] } 1... e5 { [%eval 0.17] [%clk 0:09:58] } \
             2. Nf3 { [%clk 0:09:50] Book move. } *",
        )[0];
        assert_eq!(g.comment(1), None);
        assert_eq!(g.comment(2), None);
        assert_eq!(g.comment(3), Some("Book move."));
    }

    #[test]
    fn empty_input_has_no_games() {
        assert!(parse_games("").is_empty());
        assert!(parse_games("\n  \n").is_empty());
    }
}
