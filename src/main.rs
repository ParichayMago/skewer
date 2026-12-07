mod browser;
mod chess;
mod pgn;
mod search;
mod table;
mod viewer;

use std::path::PathBuf;
use std::process::ExitCode;

use pgn::Game;
use search::Found;

const USAGE: &str = "\
Usage:
  skewer list <FILE.pgn>...
  skewer show <FILE.pgn> [NUMBER] [--ascii]
  skewer find <FOLDER|FILE.pgn>... --opponent <NAME>

Commands:
  list    List the games in one or more PGN files
  show    Pick a game from the file and step through it on a board. With a
          NUMBER (the # in `skewer list`) it opens that game straight away.
          --ascii draws pieces as letters.
  find    Find games across a folder of PGN files (or the files given).
          --opponent lists every game against NAME, oldest first. Each word
          of NAME must be a whole word of the player's name; case and order
          don't matter, so \"hargreaves\" finds \"Hargreaves, Paul\".";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("list") if args.len() > 1 => list(&args[1..]),
        Some("show") if args.len() > 1 => match show(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("skewer: {err}");
                ExitCode::FAILURE
            }
        },
        Some("find") if args.len() > 1 => find(&args[1..]),
        Some("-h" | "--help" | "help") => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        _ => usage_error(),
    }
}

fn usage_error() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

fn show(args: &[String]) -> Result<(), String> {
    let ascii = args.iter().any(|a| a == "--ascii");
    let positional: Vec<&String> = args.iter().filter(|a| *a != "--ascii").collect();
    let (path, number) = match positional.as_slice() {
        [path] => (path, None),
        [path, n] => {
            let n: usize = n.parse().ok().filter(|&n| n > 0).ok_or(format!(
                "'{n}' isn't a game number; use the # from `skewer list`"
            ))?;
            (path, Some(n))
        }
        _ => return Err(format!("expected a file and a game number\n\n{USAGE}")),
    };
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let games = pgn::parse_games(&String::from_utf8_lossy(&bytes));
    let game = match (number, games.len()) {
        (_, 0) => return Err(format!("{path}: no games found")),
        (None, 1) => &games[0],
        (None, _) => return browser::run(path, &games, ascii),
        (Some(n), count) => games.get(n - 1).ok_or(format!(
            "{path} has {count} game{}, so there's no game {n}",
            if count == 1 { "" } else { "s" }
        ))?,
    };
    viewer::run(game, ascii)
}

fn find(args: &[String]) -> ExitCode {
    let mut opponent = None;
    let mut paths = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if arg == "--opponent" {
            match rest.next() {
                Some(name) => opponent = Some(name.as_str()),
                None => return find_error("--opponent needs a name"),
            }
        } else if let Some(name) = arg.strip_prefix("--opponent=") {
            opponent = Some(name);
        } else if arg.starts_with("--") {
            return find_error(&format!("unknown option {arg}"));
        } else {
            paths.push(arg.clone());
        }
    }
    let Some(opponent) = opponent.filter(|n| !n.trim().is_empty()) else {
        return find_error("say who to look for with --opponent <NAME>");
    };
    if paths.is_empty() {
        return find_error("give a folder or PGN files to search");
    }

    let (files, errors) = search::pgn_files(&paths);
    let mut failed = !errors.is_empty();
    for err in errors {
        eprintln!("skewer: {err}");
    }
    let mut read: Vec<(PathBuf, Vec<Game>)> = Vec::new();
    for path in files {
        match std::fs::read(&path) {
            Ok(bytes) => {
                let games = pgn::parse_games(&String::from_utf8_lossy(&bytes));
                read.push((path, games));
            }
            Err(err) => {
                eprintln!("skewer: {}: {err}", path.display());
                failed = true;
            }
        }
    }
    if read.is_empty() {
        if !failed {
            eprintln!("skewer: no PGN files in {}", paths.join(", "));
        }
        return ExitCode::FAILURE;
    }

    let found = search::against(&read, opponent);
    print!("{}", render_found(&found, opponent, read.len()));
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn find_error(message: &str) -> ExitCode {
    eprintln!("skewer: {message}\n\n{USAGE}");
    ExitCode::from(2)
}

fn render_found(found: &[Found], opponent: &str, files: usize) -> String {
    let plural = |n: usize, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
    if found.is_empty() {
        return format!(
            "No games against \"{opponent}\" in {}.\n",
            plural(files, "PGN file")
        );
    }
    let table = table::found_table(found);
    let mut out = format!("{}\n", table.header);
    for row in &table.rows {
        out.push_str(row);
        out.push('\n');
    }
    out.push('\n');
    let games = plural(found.len(), "game");
    match search::opponents(found, opponent).as_slice() {
        [(name, _)] => out.push_str(&format!("{games} against {name}\n")),
        names => {
            out.push_str(&format!(
                "{games} against {} players matching \"{opponent}\":\n",
                names.len()
            ));
            let width = names
                .iter()
                .map(|(n, _)| n.chars().count())
                .max()
                .unwrap_or(0);
            for (name, count) in names {
                let pad = width - name.chars().count();
                out.push_str(&format!("  {name}{}  {count}\n", " ".repeat(pad)));
            }
        }
    }
    out
}

fn list(paths: &[String]) -> ExitCode {
    let mut failed = false;
    for (n, path) in paths.iter().enumerate() {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(err) => {
                eprintln!("skewer: {path}: {err}");
                failed = true;
                continue;
            }
        };
        let games = pgn::parse_games(&String::from_utf8_lossy(&bytes));
        if paths.len() > 1 {
            if n > 0 {
                println!();
            }
            println!("{path}");
        }
        print!("{}", render_table(&games));
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn render_table(games: &[Game]) -> String {
    if games.is_empty() {
        return "No games found.\n".to_string();
    }
    let table = table::game_table(games);
    let mut out = format!("{}\n", table.header);
    for row in &table.rows {
        out.push_str(row);
        out.push('\n');
    }
    let total = games.len();
    out.push_str(&format!(
        "\n{total} game{}\n",
        if total == 1 { "" } else { "s" }
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_lists_each_game() {
        let games = pgn::parse_games(
            "[Event \"League\"][White \"Smith, Anna\"][Black \"Li\"][Date \"2026.11.03\"][Result \"1-0\"]\n\
             1. e4 e5 2. Qh5 Nc6 3. Bc4 Nf6 4. Qxf7# 1-0\n\n\
             [White \"me\"][Date \"????.??.??\"]\n1. d4 *\n",
        );
        let table = render_table(&games);
        assert_eq!(
            table,
            "\
#  Date        White        Black  Result  Moves  Event
1  2026.11.03  Smith, Anna  Li     1-0         4  League
2  ?           me           ?      *           1  ?

2 games
"
        );
    }

    fn found_in(files: &[(PathBuf, Vec<Game>)], name: &str) -> String {
        render_found(&search::against(files, name), name, files.len())
    }

    #[test]
    fn found_games_show_where_they_are() {
        let files = [
            (
                PathBuf::from("games/league.pgn"),
                pgn::parse_games(
                    "[Event \"League\"][Date \"2026.11.04\"][White \"Dee\"][Black \"Hargreaves, Paul\"]\
                     [Result \"1/2-1/2\"] 1. d4 d5 1/2-1/2\n\
                     [Event \"League\"][Date \"2026.11.25\"][White \"Okafor, James\"][Black \"Dee\"]\
                     [Result \"0-1\"] 1. d4 d5 0-1\n",
                ),
            ),
            (
                PathBuf::from("games/online-2026-10.pgn"),
                pgn::parse_games(
                    "[Event \"Rated Blitz\"][Date \"2026.10.30\"][White \"Hargreaves, Paul\"]\
                     [Black \"dee_plays\"][Result \"1-0\"] 1. e4 e5 2. Nf3 1-0\n",
                ),
            ),
        ];
        assert_eq!(
            found_in(&files, "paul hargreaves"),
            "\
Date        White             Black             Result   Moves  Event        File                      #
2026.10.30  Hargreaves, Paul  dee_plays         1-0          2  Rated Blitz  games/online-2026-10.pgn  1
2026.11.04  Dee               Hargreaves, Paul  1/2-1/2      1  League       games/league.pgn          1

2 games against Hargreaves, Paul
"
        );
        assert_eq!(
            found_in(&files, "nobody"),
            "No games against \"nobody\" in 2 PGN files.\n"
        );
    }

    #[test]
    fn several_players_matching_are_named() {
        let files = [(
            PathBuf::from("league.pgn"),
            pgn::parse_games(
                "[White \"Dee\"][Black \"Smith, Anna\"] *\n\
                 [White \"Smith, Tom\"][Black \"Dee\"] *\n\
                 [White \"Smith, Anna\"][Black \"Dee\"] *\n",
            ),
        )];
        let out = found_in(&files, "smith");
        assert!(
            out.ends_with(
                "\n3 games against 2 players matching \"smith\":\n  Smith, Anna  2\n  Smith, Tom   1\n"
            ),
            "{out}"
        );
    }

    #[test]
    fn empty_file_says_so() {
        assert_eq!(render_table(&[]), "No games found.\n");
    }
}
