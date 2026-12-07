//! The table of games shown by `skewer list` and the game browser.

use crate::pgn::Game;

pub struct Table {
    /// Column headings, aligned with the rows.
    pub header: String,
    /// One line per game, in file order.
    pub rows: Vec<String>,
}

pub fn game_table(games: &[Game]) -> Table {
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
        out
    };

    Table {
        header: line(&header),
        rows: rows
            .iter()
            .map(|row| line(&row.each_ref().map(String::as_str)))
            .collect(),
    }
}

/// Treats empty values and PGN's all-question-mark placeholders (`?`,
/// `????.??.??`) as unknown.
fn known(value: Option<&str>) -> Option<&str> {
    value
        .map(str::trim)
        .filter(|v| v.chars().any(|c| c != '?' && c != '.'))
}
