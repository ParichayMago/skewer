//! The names you play under, kept in a small file in the games folder so they
//! go wherever the folder goes.

use std::io;
use std::path::{Path, PathBuf};

use crate::pgn;

pub const FILE_NAME: &str = "skewer-me.txt";

const HEADER: &str = "\
# The names you play under in the games in this folder, one per line.
# skewer find uses them to tell which player is you. Written by `skewer me`;
# you can also edit it by hand.
";

/// Where the names for the PGN files in `folder` are kept.
pub fn file_in(folder: &Path) -> PathBuf {
    folder.join(FILE_NAME)
}

/// The folder whose names apply to the PGN file at `path`.
pub fn folder_of(path: &Path) -> &Path {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}

/// The names saved in `folder`, or `None` if none have been saved there.
pub fn load(folder: &Path) -> io::Result<Option<Vec<String>>> {
    match std::fs::read(file_in(folder)) {
        Ok(bytes) => Ok(Some(parse(&pgn::decode(&bytes)))),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

pub fn save(folder: &Path, names: &[String]) -> io::Result<()> {
    std::fs::write(file_in(folder), render(names))
}

fn parse(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_string)
        .collect()
}

fn render(names: &[String]) -> String {
    let mut out = HEADER.to_string();
    for name in names {
        out.push_str(name);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_survive_saving_and_hand_edits() {
        let names = ["Reed, Milo".to_string(), "miloreed77".to_string()];
        assert_eq!(parse(&render(&names)), names);
        assert_eq!(
            parse("# mine\r\n  Reed, Milo \r\n\r\nmiloreed77\r\n"),
            names
        );
    }

    #[test]
    fn saves_and_loads_in_the_folder() {
        let dir = std::env::temp_dir().join(format!("skewer-me-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let before = load(&dir).unwrap();
        save(&dir, &["Müller, Jürgen".to_string()]).unwrap();
        let after = load(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(before, None);
        assert_eq!(after, Some(vec!["Müller, Jürgen".to_string()]));
        assert_eq!(folder_of(Path::new("league.pgn")), Path::new("."));
        assert_eq!(folder_of(Path::new("games/league.pgn")), Path::new("games"));
    }
}
