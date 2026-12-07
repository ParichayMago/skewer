//! Naming the opening a game was played in, from its `Opening` tag or, for
//! files without one, from its moves.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::chess::Position;
use crate::pgn::{self, Game};
use crate::table::known;

/// Opening names and a move order for each, one per line.
const BOOK: &str = include_str!("openings.tsv");

struct Book {
    /// Opening names by `Position::key`.
    names: HashMap<String, &'static str>,
    /// The longest line in the book, in plies; games aren't looked at further.
    depth: usize,
}

fn book() -> &'static Book {
    static BOOK_POSITIONS: OnceLock<Book> = OnceLock::new();
    BOOK_POSITIONS.get_or_init(|| {
        let mut book = Book {
            names: HashMap::new(),
            depth: 0,
        };
        for (name, moves) in lines() {
            // The book is checked by the tests, so a line can't fail to play.
            if let Ok(positions) = play(moves)
                && let Some(last) = positions.last()
            {
                book.depth = book.depth.max(positions.len());
                book.names.insert(last.key(), name);
            }
        }
        book
    })
}

fn lines() -> impl Iterator<Item = (&'static str, &'static str)> {
    BOOK.lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .filter_map(|line| line.split_once('\t'))
}

/// The positions after each of `moves` (written as in a PGN).
fn play(moves: &str) -> Result<Vec<Position>, String> {
    let game = pgn::parse_games(moves)
        .into_iter()
        .next()
        .unwrap_or_default();
    let mut pos = Position::default();
    let mut positions = Vec::new();
    for san in &game.moves {
        let mv = pos.parse_san(san).map_err(|e| format!("{san}: {e}"))?;
        pos.apply(mv);
        positions.push(pos.clone());
    }
    Ok(positions)
}

/// The game's opening: what its `Opening` tag says, or else the name skewer
/// works out from the moves.
pub fn opening(game: &Game) -> Option<&str> {
    known(game.tag("Opening")).or_else(|| from_moves(game))
}

/// Names the opening after the last position from the book that the game
/// reaches. Positions are compared, not move orders, so a game that gets
/// into the Dragon by another route is still a Dragon.
pub fn from_moves(game: &Game) -> Option<&'static str> {
    if known(game.tag("FEN")).is_some() {
        return None;
    }
    let book = book();
    let mut pos = Position::default();
    let mut name = None;
    for san in game.moves.iter().take(book.depth) {
        let Ok(mv) = pos.parse_san(san) else {
            break;
        };
        pos.apply(mv);
        if let Some(found) = book.names.get(&pos.key()) {
            name = Some(*found);
        }
    }
    name
}

/// Whether every word of `query` is a word of the opening `name`. Case,
/// accents and apostrophes don't matter, "defence" is taken as "defense" and
/// a plural finds the singular, so "dragons" finds "Sicilian Defense: Dragon
/// Variation" and "kings indian" finds "King's Indian Defense".
pub fn matches(query: &str, name: &str) -> bool {
    let wanted = words(query);
    let have = words(name);
    !wanted.is_empty()
        && wanted.iter().all(|w| {
            have.iter()
                .any(|h| w == h || w.strip_suffix('s') == Some(h.as_str()))
        })
}

fn words(s: &str) -> Vec<String> {
    let folded: String = s
        .to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '\'' | '\u{2019}'))
        .flat_map(|c| fold(c).chars().collect::<Vec<_>>())
        .collect();
    folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| if w == "defence" { "defense" } else { w }.to_string())
        .collect()
}

/// The letters with accents that appear in opening names, without them.
fn fold(c: char) -> String {
    let plain = match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'è' | 'é' | 'ê' | 'ë' | 'ě' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ñ' | 'ň' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => 'o',
        'ř' => 'r',
        'š' | 'ś' => 's',
        'ù' | 'ú' | 'û' | 'ü' | 'ů' => 'u',
        'ý' | 'ÿ' => 'y',
        'ž' | 'ź' | 'ż' => 'z',
        'ß' => return "ss".to_string(),
        _ => c,
    };
    plain.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pgn::parse_games;

    #[test]
    fn every_book_line_can_be_played() {
        let mut count = 0;
        for (name, moves) in lines() {
            assert!(!name.trim().is_empty() && name.trim() == name, "{name:?}");
            let positions = play(moves).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(!positions.is_empty(), "{name} has no moves");
            count += 1;
        }
        assert!(count > 500, "{count}");
    }

    #[test]
    fn no_position_has_two_names() {
        let mut names: HashMap<String, (&str, &str)> = HashMap::new();
        for (name, moves) in lines() {
            let key = play(moves).unwrap().last().unwrap().key();
            if let Some((other, other_moves)) = names.insert(key, (name, moves)) {
                assert_eq!(other, name, "{other_moves} and {moves}");
            }
        }
    }

    fn named(pgn: &str) -> Option<&'static str> {
        from_moves(&parse_games(pgn).remove(0))
    }

    #[test]
    fn names_games_from_their_moves() {
        assert_eq!(
            named(
                "1. e4 c5 2. Nf3 d6 3. d4 cxd4 4. Nxd4 Nf6 5. Nc3 g6 6. Be2 Bg7 7. O-O O-O 8. Be3 Nc6 *"
            ),
            Some("Sicilian Defense: Dragon Variation, Classical Variation")
        );
        // The Dragon reached by another move order.
        assert_eq!(
            named("1. e4 c5 2. Nc3 d6 3. Nf3 g6 4. d4 cxd4 5. Nxd4 Nf6 6. Be3 Bg7 7. f3 O-O *"),
            Some("Sicilian Defense: Dragon Variation, Yugoslav Attack")
        );
        assert_eq!(
            named("1. d4 d5 2. Nf3 Nf6 3. Bf4 c5 4. e3 Nc6 *"),
            Some("Queen's Pawn Game: London System")
        );
        assert_eq!(named("1. a3 a6 2. b3 *"), Some("Anderssen's Opening"));
        assert_eq!(named("*"), None);
        assert_eq!(
            named("[FEN \"8/8/8/4k3/8/8/4K3/8 w - - 0 1\"] 1. Kd3 *"),
            None
        );
    }

    #[test]
    fn the_opening_tag_comes_first() {
        let game =
            parse_games("[Opening \"Sicilian Defense: Dragon Variation\"] 1. d4 *").remove(0);
        assert_eq!(opening(&game), Some("Sicilian Defense: Dragon Variation"));
        let game = parse_games("[Opening \"?\"] 1. d4 *").remove(0);
        assert_eq!(opening(&game), Some("Queen's Pawn Game"));
    }

    #[test]
    fn queries_match_words_loosely() {
        let dragon = "Sicilian Defense: Dragon Variation, Yugoslav Attack";
        assert!(matches("dragon", dragon));
        assert!(matches("Dragons", dragon));
        assert!(matches("sicilian defence yugoslav", dragon));
        assert!(!matches("drag", dragon));
        assert!(matches("kings indian", "King's Indian Defense"));
        assert!(matches("grunfeld", "Grünfeld Defense"));
        assert!(matches("caro-kann", "Caro-Kann Defense: Advance Variation"));
        assert!(!matches("", dragon));
    }
}
