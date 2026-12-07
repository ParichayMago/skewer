//! A lenient PGN reader: it splits a file into games, collecting the tag
//! pairs, the main-line moves (in SAN, as written), comments and side lines of
//! each one. NAGs and move numbers are skipped. Moves are not checked for
//! legality.

use std::collections::BTreeMap;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Game {
    pub tags: Vec<(String, String)>,
    /// Main-line moves in SAN, followed by the move's mark (`!`, `?`, `!?`, ...)
    /// if it has one. Marks given as codes (`$1` to `$6`) are turned into
    /// their symbols.
    pub moves: Vec<String>,
    /// The game termination marker found after the moves, if any.
    pub termination: Option<String>,
    /// Main-line comments keyed by how many moves had been played when they
    /// appear: key 0 comes before the first move, key 1 follows the first move,
    /// and so on. Several comments in one place are joined with a space.
    pub comments: BTreeMap<usize, String>,
    /// Side lines keyed by the main-line move they are alternatives to: key 1
    /// holds alternatives to the first move, and so on.
    pub variations: BTreeMap<usize, Vec<Variation>>,
}

/// A side line, as written in the PGN between `(` and `)`.
pub type Variation = Vec<Node>;

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    /// A move in SAN with its mark, as for `Game::moves`.
    Move(String),
    Comment(String),
    /// A side line inside this one, an alternative to the move before it.
    Variation(Variation),
}

impl Game {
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

    /// Closes a side line; it belongs to the enclosing one, or to the game if
    /// it's at the top level.
    fn close_variation(&mut self, open: &mut Vec<Variation>) {
        let Some(done) = open.pop() else {
            return;
        };
        match open.last_mut() {
            Some(parent) => parent.push(Node::Variation(done)),
            None => self
                .variations
                .entry(self.moves.len())
                .or_default()
                .push(done),
        }
    }

    fn close_all_variations(&mut self, open: &mut Vec<Variation>) {
        while !open.is_empty() {
            self.close_variation(open);
        }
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

/// Turns the bytes of a PGN file into text. Most programs write UTF-8, but
/// the PGN standard asks for ISO 8859-1 and some programs (often on Windows)
/// still write that or Windows-1252, where `ü` is the single byte 0xFC. Bytes
/// that aren't valid UTF-8 are read as Windows-1252, a superset of ISO 8859-1
/// for printable characters, so both kinds of file, and files put together
/// from both, read properly.
pub fn decode(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        text.push_str(chunk.valid());
        text.extend(chunk.invalid().iter().map(|&b| windows_1252(b)));
    }
    text
}

fn windows_1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '\u{2018}', '\u{2019}', '“', '”', '•', '–', '—', '˜', '™', 'š', '›',
        'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9f => HIGH[usize::from(b - 0x80)],
        _ => char::from(b),
    }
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
    // Side lines that have been opened and not yet closed, innermost last.
    let mut open: Vec<Variation> = Vec::new();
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
                    game.close_all_variations(&mut open);
                    games.push(std::mem::take(&mut game));
                    in_movetext = false;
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
                add_comment(&mut game, &mut open, &input[i + 1..end]);
                i = (end + 1).min(b.len());
            }
            b';' => {
                let end = skip_line(b, i);
                add_comment(&mut game, &mut open, &input[i + 1..end]);
                i = end;
            }
            b'(' => {
                open.push(Vec::new());
                in_movetext = true;
                i += 1;
            }
            b')' => {
                game.close_variation(&mut open);
                i += 1;
            }
            b'$' => {
                let start = i + 1;
                i = start;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
                if let Some(mark) = input[start..i].parse().ok().and_then(nag_mark) {
                    add_mark(&mut game, &mut open, mark);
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
                    if open.is_empty() {
                        game.termination = Some(token.to_string());
                        games.push(std::mem::take(&mut game));
                        in_movetext = false;
                    }
                    continue;
                }
                in_movetext = true;
                // A mark written apart from its move, as in `16. Bd4 ?`.
                if token.chars().all(|c| c == '!' || c == '?') {
                    add_mark(&mut game, &mut open, token);
                    continue;
                }
                if let Some(san) = move_from_token(token) {
                    match open.last_mut() {
                        Some(variation) => variation.push(Node::Move(san.to_string())),
                        None => game.moves.push(san.to_string()),
                    }
                }
            }
        }
    }

    if in_movetext || !game.tags.is_empty() {
        game.close_all_variations(&mut open);
        games.push(game);
    }
    games
}

/// Adds a comment to the innermost open side line, or to the main line.
fn add_comment(game: &mut Game, open: &mut [Variation], raw: &str) {
    match open.last_mut() {
        Some(variation) => {
            let text = clean_comment(raw);
            if !text.is_empty() {
                variation.push(Node::Comment(text));
            }
        }
        None => game.add_comment(raw),
    }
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

/// The symbols for the move-assessment codes `$1` to `$6`. Other codes
/// (position assessments and so on) have no symbol here.
fn nag_mark(code: u32) -> Option<&'static str> {
    Some(match code {
        1 => "!",
        2 => "?",
        3 => "!!",
        4 => "??",
        5 => "!?",
        6 => "?!",
        _ => return None,
    })
}

/// Puts a mark on the last move played in the innermost open side line, or
/// in the main line. A move keeps the mark it was written with.
fn add_mark(game: &mut Game, open: &mut [Variation], mark: &str) {
    let san = match open.last_mut() {
        Some(variation) => variation.iter_mut().rev().find_map(|node| match node {
            Node::Move(san) => Some(san),
            _ => None,
        }),
        None => game.moves.last_mut(),
    };
    if let Some(san) = san
        && !san.ends_with(['!', '?'])
    {
        san.push_str(mark);
    }
}

/// Strips a leading move number (`12.`, `12...`), returning the move (with
/// any mark) if anything is left.
fn move_from_token(token: &str) -> Option<&str> {
    let digits = token.bytes().take_while(u8::is_ascii_digit).count();
    let mut rest = token;
    if digits > 0 && token[digits..].starts_with('.') {
        rest = token[digits..].trim_start_matches('.');
    } else if token.starts_with('.') {
        rest = token.trim_start_matches('.');
    }
    (!rest.is_empty()).then_some(rest)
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
    fn reads_utf8_and_latin1_files() {
        let utf8 = "[White \"Müller, Jürgen\"] {Grünfeld – Exchange} *";
        assert_eq!(decode(utf8.as_bytes()), utf8);
        assert_eq!(
            decode(b"[White \"M\xfcller, J\xfcrgen\"] {Gr\xfcnfeld \x96 Exchange} *"),
            utf8
        );
        // One file made by joining a UTF-8 export and a Latin-1 one.
        assert_eq!(
            decode(b"[Black \"Gonz\xc3\xa1lez\"]\n[Black \"Gonz\xe1lez\"]\n"),
            "[Black \"González\"]\n[Black \"González\"]\n"
        );
        assert_eq!(
            decode(b"\xef\xbb\xbf[Event \"\xa9 club\"]"),
            "\u{feff}[Event \"© club\"]"
        );
    }

    // Lookups for tests; the viewer reads `comments` and `variations` directly.
    impl Game {
        /// The comment shown after `ply` moves have been played (0 = before the first move).
        pub fn comment(&self, ply: usize) -> Option<&str> {
            self.comments.get(&ply).map(String::as_str)
        }

        /// The side lines offered instead of main-line move `ply` (1 = the first move).
        pub fn variations_at(&self, ply: usize) -> &[Variation] {
            self.variations.get(&ply).map_or(&[], Vec::as_slice)
        }
    }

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
        assert_eq!(
            g.moves,
            ["e4", "c5!", "Nf3", "d6!?", "cxd4", "Nxd4??", "Qa5+"]
        );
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

    fn mv(san: &str) -> Node {
        Node::Move(san.to_string())
    }

    #[test]
    fn side_lines_are_kept_with_the_move_they_replace() {
        let pgn = "1. d4 Nf6 2. c4 e6 3. Nc3 Bb4 4. e3 O-O 5. Bd3 d5 6. Nf3 Be7 \
            (6... Bxc3+ 7. Nxc3 {and I have the two bishops for nothing}) 7. cxd5 *";
        let g = &parse_games(pgn)[0];
        assert_eq!(g.moves.len(), 13);
        assert_eq!(g.moves[11], "Be7");
        assert_eq!(
            g.variations_at(12),
            [vec![
                mv("Bxc3+"),
                mv("Nxc3"),
                Node::Comment("and I have the two bishops for nothing".into()),
            ]]
        );
        assert_eq!(g.variations.len(), 1);
        assert_eq!(g.comments.len(), 0);
    }

    #[test]
    fn nested_and_repeated_side_lines() {
        let pgn = "1. e4 e5 (1... c5 2. Nf3 (2. c3 {Alapin}) 2... d6) (1... e6) 2. Nf3 *";
        let g = &parse_games(pgn)[0];
        assert_eq!(g.moves, ["e4", "e5", "Nf3"]);
        assert_eq!(
            g.variations_at(2),
            [
                vec![
                    mv("c5"),
                    mv("Nf3"),
                    Node::Variation(vec![mv("c3"), Node::Comment("Alapin".into())]),
                    mv("d6"),
                ],
                vec![mv("e6")],
            ]
        );
        assert!(g.variations_at(1).is_empty());
    }

    #[test]
    fn unclosed_side_line_is_kept_and_does_not_swallow_the_next_game() {
        let games = parse_games("[White \"A\"]\n1. e4 (1. d4 d5\n\n[White \"B\"]\n1. c4 *");
        assert_eq!(games.len(), 2);
        assert_eq!(games[0].variations_at(1), [vec![mv("d4"), mv("d5")]]);
        assert_eq!(games[1].tag("White"), Some("B"));
        assert_eq!(games[1].moves, ["c4"]);
    }

    #[test]
    fn marks_stay_on_their_moves() {
        let g = &parse_games("16.Bd4? Kh8 17. Nf3!? h6!! 18. e4?! Qa5+?? 20.Bxg6?? *")[0];
        assert_eq!(
            g.moves,
            ["Bd4?", "Kh8", "Nf3!?", "h6!!", "e4?!", "Qa5+??", "Bxg6??"]
        );
    }

    #[test]
    fn mark_codes_become_symbols() {
        let g = &parse_games(
            "11. f3 $5 Nc6 $6 12. a3 $1 b5 $2 13. h3 $3 h6 $4 14. g3 $14 g6 $10 15. c4 {x} $2 *",
        )[0];
        assert_eq!(
            g.moves,
            [
                "f3!?", "Nc6?!", "a3!", "b5?", "h3!!", "h6??", "g3", "g6", "c4?"
            ]
        );
    }

    #[test]
    fn a_written_mark_wins_over_a_code() {
        let g = &parse_games("1. e4! $2 e5 ? 2. Nf3 $1 $2 *")[0];
        assert_eq!(g.moves, ["e4!", "e5?", "Nf3!"]);
    }

    #[test]
    fn marks_in_side_lines() {
        let g = &parse_games(
            "15. a3 c6 (15... c5 $1 16. dxc5? (16. d5 $5) {forced} $6 16... Qa5) 16. b4 *",
        )[0];
        assert_eq!(g.moves, ["a3", "c6", "b4"]);
        assert_eq!(
            g.variations_at(2),
            [vec![
                mv("c5!"),
                mv("dxc5?"),
                Node::Variation(vec![mv("d5!?")]),
                Node::Comment("forced".into()),
                mv("Qa5"),
            ]]
        );
    }

    #[test]
    fn empty_input_has_no_games() {
        assert!(parse_games("").is_empty());
        assert!(parse_games("\n  \n").is_empty());
    }
}
