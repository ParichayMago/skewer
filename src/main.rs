mod browser;
mod chess;
mod pgn;
mod table;
mod viewer;

use std::process::ExitCode;

use pgn::Game;

const USAGE: &str = "\
Usage:
  skewer list <FILE.pgn>...
  skewer show <FILE.pgn> [NUMBER] [--ascii]

Commands:
  list    List the games in one or more PGN files
  show    Pick a game from the file and step through it on a board. With a
          NUMBER (the # in `skewer list`) it opens that game straight away.
          --ascii draws pieces as letters.";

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

    #[test]
    fn empty_file_says_so() {
        assert_eq!(render_table(&[]), "No games found.\n");
    }
}
