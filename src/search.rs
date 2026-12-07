//! Finding games across many PGN files, such as a whole folder of them.

use std::path::{Path, PathBuf};

use crate::pgn::Game;
use crate::table::known;

/// A game found in one of the files searched.
pub struct Found<'a> {
    pub path: &'a Path,
    /// The game's number in its file, counting from 1, as `skewer list` and
    /// `skewer show` number them.
    pub number: usize,
    pub game: &'a Game,
}

/// The PGN files to search: folders are replaced by the `.pgn` files directly
/// inside them, in name order; other paths are taken as files. Folders that
/// can't be read are reported in the errors and skipped.
pub fn pgn_files(paths: &[String]) -> (Vec<PathBuf>, Vec<String>) {
    let mut files = Vec::new();
    let mut errors = Vec::new();
    for path in paths {
        let path = Path::new(path);
        if !path.is_dir() {
            files.push(path.to_path_buf());
            continue;
        }
        let entries = match std::fs::read_dir(path) {
            Ok(entries) => entries,
            Err(err) => {
                errors.push(format!("{}: {err}", path.display()));
                continue;
            }
        };
        let mut found: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_file() && is_pgn(p))
            .collect();
        found.sort();
        files.extend(found);
    }
    (files, errors)
}

fn is_pgn(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pgn"))
}

/// Every game where White or Black is `name` (see `name_matches`), oldest
/// first.
pub fn against<'a>(files: &'a [(PathBuf, Vec<Game>)], name: &str) -> Vec<Found<'a>> {
    let mut found: Vec<Found> = files
        .iter()
        .flat_map(|(path, games)| {
            games.iter().enumerate().map(move |(i, game)| Found {
                path,
                number: i + 1,
                game,
            })
        })
        .filter(|f| players(f.game).any(|p| name_matches(name, p)))
        .collect();
    // Stable, so games with the same date and time stay in file order.
    found.sort_by_cached_key(|f| when(f.game));
    found
}

/// The players in `found` that `name` matched, each with how many of the games
/// they played, in the order they first appear.
pub fn opponents<'a>(found: &[Found<'a>], name: &str) -> Vec<(&'a str, usize)> {
    let mut names: Vec<(&str, usize)> = Vec::new();
    for f in found {
        for player in players(f.game).filter(|p| name_matches(name, p)) {
            match names.iter_mut().find(|(n, _)| *n == player) {
                Some((_, count)) => *count += 1,
                None => names.push((player, 1)),
            }
        }
    }
    names
}

fn players(game: &Game) -> impl Iterator<Item = &str> {
    ["White", "Black"]
        .into_iter()
        .filter_map(|side| known(game.tag(side)))
}

/// Whether every word of `query` is a whole word of `player`, ignoring case
/// and order: "hargreaves" and "Paul Hargreaves" both match "Hargreaves,
/// Paul", but "knight" doesn't match "knightowl99".
pub fn name_matches(query: &str, player: &str) -> bool {
    let wanted = words(query);
    let have = words(player);
    !wanted.is_empty() && wanted.iter().all(|w| have.contains(w))
}

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// When a game was played, for putting games in order. Unknown parts of the
/// date sort after known ones, so a game from `2026.11.??` comes after the
/// dated games of November and an undated game comes last. On the same day,
/// the start time breaks ties when the file gives one.
fn when(game: &Game) -> ([u32; 3], bool, Option<String>) {
    let date = known(game.tag("Date")).or(known(game.tag("UTCDate")));
    let mut parts = [u32::MAX; 3];
    if let Some(date) = date {
        for (part, text) in parts.iter_mut().zip(date.split(['.', '-', '/'])) {
            *part = text.trim().parse().unwrap_or(u32::MAX);
        }
    }
    let time = known(game.tag("UTCTime"))
        .or(known(game.tag("StartTime")))
        .map(str::to_string);
    (parts, time.is_none(), time)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pgn::parse_games;

    #[test]
    fn names_match_on_whole_words_in_any_order() {
        assert!(name_matches("Hargreaves", "Hargreaves, Paul"));
        assert!(name_matches("paul hargreaves", "Hargreaves, Paul"));
        assert!(name_matches("KnightOwl99", "knightowl99"));
        assert!(!name_matches("knight", "knightowl99"));
        assert!(!name_matches("Paul Smith", "Hargreaves, Paul"));
        assert!(!name_matches("  ", "Hargreaves, Paul"));
    }

    fn file(name: &str, pgn: &str) -> (PathBuf, Vec<Game>) {
        (PathBuf::from(name), parse_games(pgn))
    }

    fn listed(found: &[Found]) -> Vec<String> {
        found
            .iter()
            .map(|f| format!("{} {}", f.path.display(), f.number))
            .collect()
    }

    #[test]
    fn finds_games_on_either_side_across_files_oldest_first() {
        let files = [
            file(
                "league.pgn",
                "[Date \"2026.11.04\"][White \"Dee\"][Black \"Hargreaves, Paul\"] 1. d4 *\n\
                 [Date \"2026.11.25\"][White \"Okafor, James\"][Black \"Dee\"] 1. d4 *\n\
                 [Date \"2025.03.10\"][White \"Hargreaves, Paul\"][Black \"Dee\"] 1. e4 *\n",
            ),
            file(
                "online-2026-10.pgn",
                "[Date \"2026.10.02\"][White \"dee_plays\"][Black \"PaulHargreaves\"] 1. e4 *\n\
                 [Date \"2026.10.02\"][White \"Hargreaves\"][Black \"dee_plays\"] 1. c4 *\n",
            ),
        ];
        let found = against(&files, "hargreaves");
        assert_eq!(
            listed(&found),
            ["league.pgn 3", "online-2026-10.pgn 2", "league.pgn 1"]
        );
        assert_eq!(
            opponents(&found, "hargreaves"),
            [("Hargreaves, Paul", 2), ("Hargreaves", 1)]
        );
    }

    #[test]
    fn same_day_games_go_by_start_time_and_undated_games_go_last() {
        let files = [file(
            "online.pgn",
            // Exported newest first, as lichess does.
            "[Date \"????.??.??\"][White \"rook\"][Black \"me\"] *\n\
             [Date \"2026.11.??\"][White \"rook\"][Black \"me\"] *\n\
             [Date \"2026.11.12\"][White \"rook\"][Black \"me\"] *\n\
             [Date \"2026.11.03\"][UTCTime \"21:15:00\"][White \"rook\"][Black \"me\"] *\n\
             [Date \"2026.11.03\"][UTCTime \"20:40:00\"][White \"me\"][Black \"rook\"] *\n",
        )];
        assert_eq!(
            listed(&against(&files, "rook")),
            [
                "online.pgn 5",
                "online.pgn 4",
                "online.pgn 3",
                "online.pgn 2",
                "online.pgn 1"
            ]
        );
    }

    #[test]
    fn a_folder_stands_for_the_pgn_files_in_it() {
        let dir = std::env::temp_dir().join(format!("skewer-search-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("old")).unwrap();
        for name in ["b.pgn", "a.PGN", "notes.txt", "old/c.pgn"] {
            std::fs::write(dir.join(name), "").unwrap();
        }
        let (files, errors) = pgn_files(&[dir.display().to_string()]);
        let names: Vec<_> = files
            .iter()
            .map(|p| p.strip_prefix(&dir).unwrap().display().to_string())
            .collect();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(names, ["a.PGN", "b.pgn"]);
        assert!(errors.is_empty());
    }
}
