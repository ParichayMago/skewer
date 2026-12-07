//! The tables of games shown by `skewer list`, `skewer find` and the game
//! browser.

use crate::pgn::Game;
use crate::search::Found;

pub struct Table {
    /// Column headings, aligned with the rows.
    pub header: String,
    /// One line per game, in the order given.
    pub rows: Vec<String>,
}

pub fn game_table(games: &[Game]) -> Table {
    let rows: Vec<Vec<String>> = games
        .iter()
        .enumerate()
        .map(|(i, g)| {
            let mut row = vec![(i + 1).to_string()];
            row.extend(game_cells(g));
            row
        })
        .collect();
    align(
        &["#", "Date", "White", "Black", "Result", "Moves", "Event"],
        &[true, false, false, false, false, true, false],
        &rows,
    )
}

/// Games gathered from several files. Each row has the file and the game's
/// number in it, as `skewer show` takes them, then if asked for the move at
/// which the game reached the position searched for and the opening.
pub fn found_table(found: &[Found], with_reached: bool, with_opening: bool) -> Table {
    let rows: Vec<Vec<String>> = found
        .iter()
        .map(|f| {
            let mut row = game_cells(f.game).to_vec();
            row.push(f.path.display().to_string());
            row.push(f.number.to_string());
            if with_reached {
                row.push(f.reached.as_deref().unwrap_or("?").to_string());
            }
            if with_opening {
                row.push(f.opening.unwrap_or("?").to_string());
            }
            row
        })
        .collect();
    let mut header = vec![
        "Date", "White", "Black", "Result", "Moves", "Event", "File", "#",
    ];
    let mut right = vec![false, false, false, false, true, false, false, true];
    if with_reached {
        header.push("Reached at");
        right.push(false);
    }
    if with_opening {
        header.push("Opening");
        right.push(false);
    }
    align(&header, &right, &rows)
}

fn game_cells(g: &Game) -> [String; 6] {
    let field = |name| known(g.tag(name)).unwrap_or("?").to_string();
    [
        field("Date"),
        field("White"),
        field("Black"),
        known(g.result()).unwrap_or("*").to_string(),
        g.full_moves().to_string(),
        field("Event"),
    ]
}

/// Pads the cells into columns; `right` marks the columns to right-align
/// (numbers read best that way).
fn align(header: &[&str], right: &[bool], rows: &[Vec<String>]) -> Table {
    let mut widths: Vec<usize> = header.iter().map(|h| h.chars().count()).collect();
    for row in rows {
        for (w, cell) in widths.iter_mut().zip(row) {
            *w = (*w).max(cell.chars().count());
        }
    }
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
        out
    };

    Table {
        header: line(header),
        rows: rows
            .iter()
            .map(|row| line(&row.iter().map(String::as_str).collect::<Vec<_>>()))
            .collect(),
    }
}

/// Treats empty values and PGN's all-question-mark placeholders (`?`,
/// `????.??.??`) as unknown.
pub fn known(value: Option<&str>) -> Option<&str> {
    value
        .map(str::trim)
        .filter(|v| v.chars().any(|c| c != '?' && c != '.'))
}
