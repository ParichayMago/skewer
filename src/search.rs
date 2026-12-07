//! Finding games across many PGN files, such as a whole folder of them.

use std::path::{Path, PathBuf};

use crate::chess::Position;
use crate::dates::{Fit, Range};
use crate::openings;
use crate::pgn::{self, Game};
use crate::table::known;
use crate::viewer::{Replay, move_label};

/// A PGN file that has been read, with the names you play under in it (from
/// the `skewer-me.txt` next to it; empty if there isn't one).
pub struct PgnFile {
    pub path: PathBuf,
    pub games: Vec<Game>,
    pub me: Vec<String>,
}

/// A game found in one of the files searched.
pub struct Found<'a> {
    pub path: &'a Path,
    /// The game's number in its file, counting from 1, as `skewer list` and
    /// `skewer show` number them.
    pub number: usize,
    pub game: &'a Game,
    /// The side you played, when your names tell which one it is.
    pub me: Option<Colour>,
    /// The game's opening (see `openings::opening`). Only worked out when
    /// searching by opening.
    pub opening: Option<&'a str>,
    /// The move after which the game reached the position searched for, as
    /// in `6... d6`. Only worked out when searching by position.
    pub reached: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Colour {
    White,
    Black,
}

impl Colour {
    fn tag(self) -> &'static str {
        match self {
            Colour::White => "White",
            Colour::Black => "Black",
        }
    }

    fn other(self) -> Colour {
        match self {
            Colour::White => Colour::Black,
            Colour::Black => Colour::White,
        }
    }
}

/// How a game went for you.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Win,
    Draw,
    Loss,
}

/// What to look for. Each part that's given narrows the search.
#[derive(Default)]
pub struct Filter<'a> {
    /// Matched against your opponent's name (see `name_matches`), or against
    /// either player in games where skewer can't tell which one is you.
    pub opponent: Option<&'a str>,
    pub colour: Option<Colour>,
    pub outcome: Option<Outcome>,
    /// Matched against the game's opening (see `openings::matches`).
    pub opening: Option<&'a str>,
    /// A position the game has to reach, by any move order.
    pub position: Option<&'a Target>,
    /// When the game has to have been played.
    pub dates: Option<Range>,
}

/// A position to look for, given as moves that lead to it.
pub struct Target {
    key: String,
    /// The last of the moves, as in `6... d6`.
    pub label: String,
}

impl Target {
    /// The position after `moves`, written as in a PGN: `1. e4 c5 2. c3`.
    pub fn after(moves: &str) -> Result<Target, String> {
        let line = pgn::parse_games(moves)
            .into_iter()
            .next()
            .unwrap_or_default();
        if line.moves.is_empty() {
            return Err(format!("no moves found in \"{moves}\""));
        }
        let mut pos = Position::default();
        let mut label = String::new();
        for san in &line.moves {
            label = move_label(&pos, san);
            let mv = pos
                .parse_san(san)
                .map_err(|e| format!("can't play {label} in \"{moves}\": {e}"))?;
            pos.apply(mv);
        }
        Ok(Target {
            key: pos.key(),
            label,
        })
    }

    /// The move after which `game` first reaches the position, if it does.
    fn reached_in(&self, game: &Game) -> Option<String> {
        let replay = Replay::new(game).ok()?;
        let i = replay.positions[1..]
            .iter()
            .position(|p| p.key() == self.key)?;
        Some(move_label(&replay.positions[i], &replay.sans[i]))
    }
}

impl Filter<'_> {
    /// Whether the filter can only be applied knowing which player is you.
    pub fn needs_me(&self) -> bool {
        self.colour.is_some() || self.outcome.is_some()
    }
}

pub struct Results<'a> {
    /// The games found, oldest first.
    pub found: Vec<Found<'a>>,
    /// Games the filter needed to know your side in, but neither player (or
    /// both) had one of your names. They're left out of `found`; only those
    /// that matched the rest of the filter are counted.
    pub unsure: Vec<Found<'a>>,
    /// Games that fit the rest of the filter but whose date is missing or too
    /// incomplete to tell whether they're in the range asked for.
    pub undated: Vec<Found<'a>>,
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

pub fn find<'a>(files: &'a [PgnFile], filter: &Filter) -> Results<'a> {
    let mut results = Results {
        found: Vec::new(),
        unsure: Vec::new(),
        undated: Vec::new(),
    };
    for file in files {
        for (i, game) in file.games.iter().enumerate() {
            let me = my_colour(&file.me, game);
            let found = Found {
                path: &file.path,
                number: i + 1,
                game,
                me,
                opening: filter.opening.and_then(|_| openings::opening(game)),
                reached: filter.position.and_then(|t| t.reached_in(game)),
            };
            let opponent_fits = filter
                .opponent
                .is_none_or(|name| opponent_names(&found).any(|player| name_matches(name, player)));
            let opening_fits = filter
                .opening
                .is_none_or(|q| found.opening.is_some_and(|o| openings::matches(q, o)));
            let position_fits = filter.position.is_none() || found.reached.is_some();
            let date_fit = filter.dates.map_or(Fit::In, |range| range.fits(game));
            if !opponent_fits || !opening_fits || !position_fits || date_fit == Fit::Out {
                continue;
            }
            let me_fits = match me {
                None if filter.needs_me() => {
                    results.unsure.push(found);
                    continue;
                }
                None => true,
                Some(me) => {
                    filter.colour.is_none_or(|c| c == me)
                        && filter.outcome.is_none_or(|o| outcome(game, me) == Some(o))
                }
            };
            if !me_fits {
                continue;
            }
            if date_fit == Fit::Unsure {
                results.undated.push(found);
            } else {
                results.found.push(found);
            }
        }
    }
    // Stable, so games with the same date and time stay in file order.
    results.found.sort_by_cached_key(|f| when(f.game));
    results
}

/// The side you played: the one whose player has one of `me`'s names, when
/// exactly one does.
pub fn my_colour(me: &[String], game: &Game) -> Option<Colour> {
    let is_me = |colour: Colour| {
        known(game.tag(colour.tag())).is_some_and(|p| me.iter().any(|n| name_matches(n, p)))
    };
    match (is_me(Colour::White), is_me(Colour::Black)) {
        (true, false) => Some(Colour::White),
        (false, true) => Some(Colour::Black),
        _ => None,
    }
}

/// How the game went for whoever played `colour`, if it has a result.
pub fn outcome(game: &Game, colour: Colour) -> Option<Outcome> {
    let white = match game.result()?.trim() {
        "1-0" => Outcome::Win,
        "0-1" => Outcome::Loss,
        "1/2-1/2" => Outcome::Draw,
        _ => return None,
    };
    Some(match (colour, white) {
        (Colour::Black, Outcome::Win) => Outcome::Loss,
        (Colour::Black, Outcome::Loss) => Outcome::Win,
        _ => white,
    })
}

/// The players in `found` that `name` matched as opponents, each with how
/// many of the games they played, in the order they first appear.
pub fn opponents<'a>(found: &[Found<'a>], name: &str) -> Vec<(&'a str, usize)> {
    tally(
        found
            .iter()
            .flat_map(|f| opponent_names(f).filter(|p| name_matches(name, p))),
    )
}

/// The openings of the games in `found`, each with how many of the games were
/// played in it, in the order they first appear.
pub fn openings<'a>(found: &[Found<'a>]) -> Vec<(&'a str, usize)> {
    tally(found.iter().filter_map(|f| f.opening))
}

fn tally<'a>(items: impl Iterator<Item = &'a str>) -> Vec<(&'a str, usize)> {
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for item in items {
        match counts.iter_mut().find(|(n, _)| *n == item) {
            Some((_, count)) => *count += 1,
            None => counts.push((item, 1)),
        }
    }
    counts
}

/// Your opponent's name, or both players' when it isn't known which is you.
fn opponent_names<'a>(found: &Found<'a>) -> impl Iterator<Item = &'a str> + use<'a> {
    let game = found.game;
    let sides = match found.me {
        Some(me) => vec![me.other()],
        None => vec![Colour::White, Colour::Black],
    };
    sides
        .into_iter()
        .filter_map(move |side| known(game.tag(side.tag())))
}

pub fn players(game: &Game) -> impl Iterator<Item = &str> {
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

    fn file(name: &str, pgn: &str) -> PgnFile {
        PgnFile {
            path: PathBuf::from(name),
            games: parse_games(pgn),
            me: Vec::new(),
        }
    }

    fn against<'a>(files: &'a [PgnFile], name: &str) -> Vec<Found<'a>> {
        let filter = Filter {
            opponent: Some(name),
            ..Filter::default()
        };
        find(files, &filter).found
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

    fn my_files() -> [PgnFile; 2] {
        let me = vec!["Reed, Milo".to_string(), "miloreed77".to_string()];
        [
            PgnFile {
                me: me.clone(),
                ..file(
                    "league.pgn",
                    "[Date \"2026.09.16\"][White \"caro_can\"][Black \"Milo Reed\"][Result \"1-0\"] *\n\
                     [Date \"2026.09.30\"][White \"Reed, Milo\"][Black \"caro_can\"][Result \"0-1\"] *\n",
                )
            },
            PgnFile {
                me,
                ..file(
                    "online.pgn",
                    "[Date \"2026.10.01\"][White \"caro_can\"][Black \"miloreed77\"][Result \"0-1\"] *\n\
                     [Date \"2026.10.02\"][White \"caro_can\"][Black \"miloreed77\"][Result \"1-0\"] *\n\
                     [Date \"2026.10.03\"][White \"caro_can\"][Black \"milo_alt\"][Result \"1-0\"] *\n\
                     [Date \"2026.10.04\"][White \"knightfall\"][Black \"miloreed77\"][Result \"1-0\"] *\n\
                     [Date \"2026.10.05\"][White \"caro_can\"][Black \"miloreed77\"] *\n",
                )
            },
        ]
    }

    #[test]
    fn narrows_by_how_the_game_went_for_me_and_my_colour() {
        let files = my_files();
        let losses_with_black = Filter {
            opponent: Some("caro_can"),
            colour: Some(Colour::Black),
            outcome: Some(Outcome::Loss),
            opening: None,
            position: None,
            dates: None,
        };
        let results = find(&files, &losses_with_black);
        assert_eq!(listed(&results.found), ["league.pgn 1", "online.pgn 2"]);
        // Played as milo_alt, so skewer can't tell this was a loss with Black.
        assert_eq!(listed(&results.unsure), ["online.pgn 3"]);

        let all_losses = Filter {
            outcome: Some(Outcome::Loss),
            ..Filter::default()
        };
        assert_eq!(
            listed(&find(&files, &all_losses).found),
            [
                "league.pgn 1",
                "league.pgn 2",
                "online.pgn 2",
                "online.pgn 4"
            ]
        );

        let wins_with_white = Filter {
            colour: Some(Colour::White),
            outcome: Some(Outcome::Win),
            ..Filter::default()
        };
        assert!(find(&files, &wins_with_white).found.is_empty());
    }

    #[test]
    fn the_opponent_is_the_player_who_isnt_me() {
        let files = my_files();
        // milo_alt isn't one of my names, so either side can be the opponent.
        assert_eq!(listed(&against(&files, "milo_alt")), ["online.pgn 3"]);
        assert!(against(&files, "reed milo").is_empty());
        assert!(against(&files, "miloreed77").is_empty());
        let found = against(&files, "caro_can");
        assert_eq!(found.len(), 6);
        assert_eq!(opponents(&found, "caro_can"), [("caro_can", 6)]);
    }

    #[test]
    fn narrows_by_opening_named_in_the_file_or_worked_out() {
        let me = vec!["Reed, Milo".to_string(), "miloreed77".to_string()];
        let files = [
            PgnFile {
                me: me.clone(),
                ..file(
                    "league.pgn",
                    // No Opening tags: a Dragon by a roundabout move order, then a Najdorf.
                    "[Date \"2026.09.16\"][White \"Okafor, James\"][Black \"Reed, Milo\"]\
                     1. Nf3 c5 2. e4 d6 3. d4 cxd4 4. Nxd4 Nf6 5. Nc3 g6 6. Be3 Bg7 7. f3 *\n\
                     [Date \"2026.09.23\"][White \"Patel, Ravi\"][Black \"Reed, Milo\"]\
                     1. e4 c5 2. Nf3 d6 3. d4 cxd4 4. Nxd4 Nf6 5. Nc3 a6 *\n\
                     [Date \"2026.09.30\"][White \"Reed, Milo\"][Black \"Patel, Ravi\"]\
                     1. e4 c5 2. Nf3 d6 3. d4 cxd4 4. Nxd4 Nf6 5. Nc3 g6 *\n",
                )
            },
            PgnFile {
                me,
                ..file(
                    "online.pgn",
                    "[Date \"2026.10.01\"][White \"caro_can\"][Black \"miloreed77\"]\
                     [Opening \"Sicilian Defense: Dragon Variation, Levenfish Variation\"] 1. e4 c5 *\n",
                )
            },
        ];
        let dragons_with_black = Filter {
            opening: Some("dragons"),
            colour: Some(Colour::Black),
            ..Filter::default()
        };
        let found = find(&files, &dragons_with_black).found;
        assert_eq!(listed(&found), ["league.pgn 1", "online.pgn 1"]);
        assert_eq!(
            openings(&found),
            [
                ("Sicilian Defense: Dragon Variation, Yugoslav Attack", 1),
                ("Sicilian Defense: Dragon Variation, Levenfish Variation", 1)
            ]
        );
    }

    const ALAPIN: &str = "1. e4 c5 2. c3 Nf6 3. e5 Nd5 4. d4 cxd4 5. Nf3 Nc6 6. cxd4 d6";

    #[test]
    fn finds_games_that_reach_a_position_by_any_move_order() {
        let files = [file(
            "online.pgn",
            // The position itself, then by another move order, then a game
            // that comes close but has ...e6 instead of ...d6, then one that
            // goes through it and plays on.
            "[Date \"2026.10.01\"] 1. e4 c5 2. c3 Nf6 3. e5 Nd5 4. d4 cxd4 5. Nf3 Nc6 6. cxd4 d6 *\n\
             [Date \"2026.10.02\"] 1. e4 c5 2. c3 Nf6 3. e5 Nd5 4. Nf3 Nc6 5. d4 cxd4 6. cxd4 d6 *\n\
             [Date \"2026.10.03\"] 1. e4 c5 2. c3 Nf6 3. e5 Nd5 4. d4 cxd4 5. Nf3 Nc6 6. cxd4 e6 *\n\
             [Date \"2026.10.04\"] 1. e4 c5 2. Nf3 Nc6 3. c3 Nf6 4. e5 Nd5 5. d4 cxd4 6. cxd4 d6 7. Bc4 dxe5 *\n",
        )];
        let target = Target::after(ALAPIN).unwrap();
        assert_eq!(target.label, "6... d6");
        let filter = Filter {
            position: Some(&target),
            ..Filter::default()
        };
        let found = find(&files, &filter).found;
        assert_eq!(
            listed(&found),
            ["online.pgn 1", "online.pgn 2", "online.pgn 4"]
        );
        assert!(
            found
                .iter()
                .all(|f| f.reached.as_deref() == Some("6... d6"))
        );
    }

    #[test]
    fn the_position_has_to_be_reachable() {
        assert_eq!(
            Target::after("1. e4 c5 2. c3 Nf6 3. e5 Nd5 4. d4 cxd4 5. Nf4").err(),
            Some(
                "can't play 5. Nf4 in \"1. e4 c5 2. c3 Nf6 3. e5 Nd5 4. d4 cxd4 5. Nf4\": \
                 no knight can legally move to f4"
                    .to_string()
            )
        );
        assert!(Target::after("  ").is_err());
        // Moves without numbers are fine too.
        assert_eq!(Target::after("e4 c5 c3").unwrap().label, "2. c3");
    }

    #[test]
    fn narrows_by_date_and_keeps_undated_games_apart() {
        use crate::dates::{Day, Span};
        let today = Day {
            year: 2026,
            month: 12,
            day: 7,
        };
        let november = Span::parse("November", today).unwrap();
        let losses_in_november = Filter {
            outcome: Some(Outcome::Loss),
            dates: Some(Range {
                since: Some(november),
                until: Some(november),
            }),
            ..Filter::default()
        };
        let files = [PgnFile {
            me: vec!["miloreed77".to_string()],
            ..file(
                "online.pgn",
                "[Date \"2026.11.02\"][White \"caro_can\"][Black \"miloreed77\"][Result \"1-0\"] *\n\
                     [Date \"2026.10.31\"][White \"caro_can\"][Black \"miloreed77\"][Result \"1-0\"] *\n\
                     [Date \"2026.11.20\"][White \"miloreed77\"][Black \"caro_can\"][Result \"1-0\"] *\n\
                     [Date \"2026.??.??\"][White \"caro_can\"][Black \"miloreed77\"][Result \"1-0\"] *\n\
                     [Date \"2026.??.??\"][White \"miloreed77\"][Black \"caro_can\"][Result \"1-0\"] *\n\
                     [Date \"2026.11.30\"][White \"caro_can\"][Black \"stranger\"][Result \"1-0\"] *\n",
            )
        }];
        let results = find(&files, &losses_in_november);
        assert_eq!(listed(&results.found), ["online.pgn 1"]);
        // A loss without a full date; the undated win doesn't count.
        assert_eq!(listed(&results.undated), ["online.pgn 4"]);
        assert_eq!(listed(&results.unsure), ["online.pgn 6"]);
    }

    #[test]
    fn my_colour_needs_exactly_one_side_to_be_me() {
        let me = ["Reed, Milo".to_string()];
        let game = |pgn: &str| parse_games(pgn).remove(0);
        let colour = |pgn| my_colour(&me, &game(pgn));
        assert_eq!(
            colour("[White \"Reed, Milo\"][Black \"x\"] *"),
            Some(Colour::White)
        );
        assert_eq!(
            colour("[White \"x\"][Black \"MILO REED\"] *"),
            Some(Colour::Black)
        );
        assert_eq!(colour("[White \"x\"][Black \"y\"] *"), None);
        assert_eq!(
            colour("[White \"Reed, Milo\"][Black \"Milo Reed\"] *"),
            None
        );
        assert_eq!(my_colour(&[], &game("[White \"Reed, Milo\"] *")), None);
    }

    #[test]
    fn outcome_is_from_the_given_side() {
        let game = |result: &str| parse_games(&format!("[Result \"{result}\"] *")).remove(0);
        assert_eq!(outcome(&game("1-0"), Colour::White), Some(Outcome::Win));
        assert_eq!(outcome(&game("1-0"), Colour::Black), Some(Outcome::Loss));
        assert_eq!(outcome(&game("0-1"), Colour::Black), Some(Outcome::Win));
        assert_eq!(
            outcome(&game("1/2-1/2"), Colour::Black),
            Some(Outcome::Draw)
        );
        assert_eq!(outcome(&game("*"), Colour::White), None);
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
