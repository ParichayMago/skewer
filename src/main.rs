mod pgn;

use std::process::ExitCode;

use pgn::Game;

const USAGE: &str = "\
Usage: skewer list <FILE.pgn>...

Commands:
  list    List the games in one or more PGN files";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("list") if args.len() > 1 => list(&args[1..]),
        Some("-h" | "--help" | "help") => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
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
    let header = ["#", "Date", "White", "Black", "Result", "Moves", "Event"];
    let rows: Vec<[String; 7]> = games
        .iter()
        .enumerate()
        .map(|(i, g)| {
            let field = |name| known(g.tag(name)).unwrap_or("?").to_string();
            [
                (i + 1).to_string(),
                field("Date"),
                field("White"),
                field("Black"),
                known(g.result()).unwrap_or("*").to_string(),
                g.full_moves().to_string(),
                field("Event"),
            ]
        })
        .collect();

    let mut widths = header.map(|h| h.chars().count());
    for row in &rows {
        for (w, cell) in widths.iter_mut().zip(row) {
            *w = (*w).max(cell.chars().count());
        }
    }
    // Numbers read best right-aligned; everything else left-aligned.
    let right = [true, false, false, false, false, true, false];
    let line = |cells: &[&str]| {
        let mut out = String::new();
        for (col, cell) in cells.iter().enumerate() {
            if col > 0 {
                out.push_str("  ");
            }
            let pad = widths[col] - cell.chars().count();
            if right[col] {
                out.push_str(&" ".repeat(pad));
                out.push_str(cell);
            } else if col + 1 < cells.len() {
                out.push_str(cell);
                out.push_str(&" ".repeat(pad));
            } else {
                out.push_str(cell);
            }
        }
        out.push('\n');
        out
    };

    let mut out = line(&header);
    for row in &rows {
        out.push_str(&line(&row.each_ref().map(String::as_str)));
    }
    let total = games.len();
    out.push_str(&format!(
        "\n{total} game{}\n",
        if total == 1 { "" } else { "s" }
    ));
    out
}

/// Treats empty values and PGN's all-question-mark placeholders (`?`,
/// `????.??.??`) as unknown.
fn known(value: Option<&str>) -> Option<&str> {
    value
        .map(str::trim)
        .filter(|v| v.chars().any(|c| c != '?' && c != '.'))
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
