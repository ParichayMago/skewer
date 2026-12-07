mod browser;
mod chess;
mod dates;
mod me;
mod openings;
mod pgn;
mod search;
mod table;
mod viewer;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pgn::Game;
use search::{Colour, Filter, Outcome, PgnFile, Results, Target};

const USAGE: &str = "\
Usage:
  skewer list <FILE.pgn>...
  skewer show <FILE.pgn> [NUMBER] [--ascii]
  skewer find <FOLDER|FILE.pgn>... [--opponent <NAME>] [--opening <NAME>]
              [--position <MOVES>] [--result <RESULT>] [--colour <COLOUR>]
              [--in <DATE>] [--since <DATE>] [--until <DATE>] [--print] [--ascii]
  skewer me <FOLDER> [NAME...] [--forget <NAME>...]

Commands:
  list    List the games in one or more PGN files
  show    Pick a game from the file and step through it on a board. With a
          NUMBER (the # in `skewer list`) it opens that game straight away.
          --ascii draws pieces as letters.
  find    Find games across a folder of PGN files (or the files given),
          oldest first, and list them to step through as `show` does.
          --print prints the list instead (as it does when the output
          isn't a terminal). Give one or more of:
            --opponent NAME   games against NAME. Each word of NAME must be a
                              whole word of the player's name; case and order
                              don't matter, so \"hargreaves\" finds
                              \"Hargreaves, Paul\".
            --opening NAME    games in openings whose name has every word of
                              NAME, e.g. \"dragon\" or \"caro-kann advance\".
                              Taken from the game's Opening tag, or worked
                              out from the moves when there isn't one.
            --position MOVES  games that reach the position after MOVES,
                              e.g. \"1. e4 c5 2. c3 Nf6\", by any move order
            --result RESULT   how the game went for you: win, loss or draw
            --colour COLOUR   the colour you played: white or black
            --in DATE         games played in that year, month or day
            --since DATE      games played on or after DATE
            --until DATE      games played on or before DATE
          DATE is like 2026-09-01, 2026-09, 2026, \"1 September\" or
          \"November 2026\"; without a year it's the latest one that has begun.
          --result and --colour need your names (see `skewer me`).
  me      Show or add the names you play under in FOLDER, so skewer knows
          which player is you. They're kept in skewer-me.txt in the folder.
          --forget removes the names given instead.";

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
        Some("me") if args.len() > 1 => me_command(&args[1..]),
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
    let games = pgn::parse_games(&pgn::decode(&bytes));
    let game = match (number, games.len()) {
        (_, 0) => return Err(format!("{path}: no games found")),
        (None, 1) => &games[0],
        (None, _) => return browser::run(browser::Browser::new(path, &games), ascii),
        (Some(n), count) => games.get(n - 1).ok_or(format!(
            "{path} has {count} game{}, so there's no game {n}",
            if count == 1 { "" } else { "s" }
        ))?,
    };
    viewer::run(game, ascii)
}

fn find(args: &[String]) -> ExitCode {
    let mut filter = Filter::default();
    let mut position = None;
    let today = dates::today();
    let (mut used_in, mut used_since_or_until) = (false, false);
    let (mut print, mut ascii) = (false, false);
    let mut paths = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if !arg.starts_with("--") {
            paths.push(arg.clone());
            continue;
        }
        if arg == "--print" || arg == "--ascii" {
            print |= arg == "--print";
            ascii |= arg == "--ascii";
            continue;
        }
        let (option, inline) = match arg.split_once('=') {
            Some((option, value)) => (option, Some(value)),
            None => (arg.as_str(), None),
        };
        if ![
            "--opponent",
            "--opening",
            "--position",
            "--result",
            "--colour",
            "--color",
            "--in",
            "--since",
            "--until",
        ]
        .contains(&option)
        {
            return find_error(&format!("unknown option {arg}"));
        }
        let Some(value) = inline.or_else(|| rest.next().map(String::as_str)) else {
            return find_error(&format!("{option} needs a value"));
        };
        match option {
            "--opponent" => filter.opponent = Some(value),
            "--opening" => filter.opening = Some(value),
            "--position" => position = Some(value),
            "--in" | "--since" | "--until" => {
                let span = match dates::Span::parse(value, today) {
                    Ok(span) => span,
                    Err(err) => return find_error(&format!("{option}: {err}")),
                };
                let range = filter.dates.get_or_insert_default();
                if option != "--until" {
                    range.since = Some(span);
                }
                if option != "--since" {
                    range.until = Some(span);
                }
                if option == "--in" {
                    used_in = true;
                } else {
                    used_since_or_until = true;
                }
            }
            "--result" => match parse_outcome(value) {
                Some(outcome) => filter.outcome = Some(outcome),
                None => {
                    return find_error(&format!("'{value}' isn't a result; use win, loss or draw"));
                }
            },
            _ => match parse_colour(value) {
                Some(colour) => filter.colour = Some(colour),
                None => {
                    return find_error(&format!("'{value}' isn't a colour; use white or black"));
                }
            },
        }
    }
    filter.opponent = filter.opponent.filter(|n| !n.trim().is_empty());
    filter.opening = filter.opening.filter(|n| !n.trim().is_empty());
    let target = match position.map(Target::after).transpose() {
        Ok(target) => target,
        Err(err) => return find_error(&format!("--position: {err}")),
    };
    filter.position = target.as_ref();
    if used_in && used_since_or_until {
        return find_error("use either --in, or --since and --until");
    }
    if filter.dates.is_some_and(|r| r.is_empty()) {
        return find_error("--since is later than --until");
    }
    if filter.opponent.is_none()
        && filter.opening.is_none()
        && filter.position.is_none()
        && filter.dates.is_none()
        && !filter.needs_me()
    {
        return find_error(
            "say what to look for with --opponent, --opening, --position, --result, --colour, \
             --in, --since or --until",
        );
    }
    if paths.is_empty() {
        return find_error("give a folder or PGN files to search");
    }

    let (files, failed) = read_pgn_files(&paths);
    if files.is_empty() {
        if !failed {
            eprintln!("skewer: no PGN files in {}", paths.join(", "));
        }
        return ExitCode::FAILURE;
    }
    if filter.needs_me() {
        let mut nameless: Vec<&Path> = Vec::new();
        for file in files.iter().filter(|f| f.me.is_empty()) {
            let folder = me::folder_of(&file.path);
            if !nameless.contains(&folder) {
                nameless.push(folder);
            }
        }
        if let Some(folder) = nameless.first() {
            let folders: Vec<String> = nameless.iter().map(|f| f.display().to_string()).collect();
            eprintln!(
                "skewer: --result and --colour need to know which player is you, and \
                 there are no names saved for {}. Tell skewer once with:\n  \
                 skewer me {} \"Your Name\" your_online_name",
                folders.join(", "),
                folder.display()
            );
            return ExitCode::FAILURE;
        }
    }

    let results = search::find(&files, &filter);
    let interactive = !print && !results.found.is_empty() && viewer::check_terminal().is_ok();
    if interactive {
        if let Err(err) = browse_found(&results, &filter, ascii) {
            eprintln!("skewer: {err}");
            return ExitCode::FAILURE;
        }
    } else {
        print!("{}", render_found(&results, &filter, files.len()));
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn parse_outcome(value: &str) -> Option<Outcome> {
    match value.to_lowercase().as_str() {
        "win" | "wins" | "won" => Some(Outcome::Win),
        "loss" | "losses" | "lost" | "lose" => Some(Outcome::Loss),
        "draw" | "draws" | "drawn" => Some(Outcome::Draw),
        _ => None,
    }
}

fn parse_colour(value: &str) -> Option<Colour> {
    match value.to_lowercase().as_str() {
        "white" | "w" => Some(Colour::White),
        "black" | "b" => Some(Colour::Black),
        _ => None,
    }
}

/// Reads the PGN files in `paths` (see `search::pgn_files`) with the names
/// saved for their folders. Problems are reported as they're met; the flag
/// says whether there were any.
fn read_pgn_files(paths: &[String]) -> (Vec<PgnFile>, bool) {
    let (found, errors) = search::pgn_files(paths);
    let mut failed = !errors.is_empty();
    for err in errors {
        eprintln!("skewer: {err}");
    }
    let mut names: Vec<(PathBuf, Vec<String>)> = Vec::new();
    let mut files = Vec::new();
    for path in found {
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(err) => {
                eprintln!("skewer: {}: {err}", path.display());
                failed = true;
                continue;
            }
        };
        let folder = me::folder_of(&path);
        let me = match names.iter().find(|(f, _)| f == folder) {
            Some((_, me)) => me.clone(),
            None => {
                let me = me::load(folder).unwrap_or_else(|err| {
                    eprintln!("skewer: {}: {err}", me::file_in(folder).display());
                    failed = true;
                    None
                });
                let me = me.unwrap_or_default();
                names.push((folder.to_path_buf(), me.clone()));
                me
            }
        };
        let games = pgn::parse_games(&pgn::decode(&bytes));
        files.push(PgnFile { path, games, me });
    }
    (files, failed)
}

fn find_error(message: &str) -> ExitCode {
    eprintln!("skewer: {message}\n\n{USAGE}");
    ExitCode::from(2)
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The words for what a search asked for, used to describe what it found.
struct Wording {
    /// "game" and "games", or "win" and "wins" and so on.
    one: &'static str,
    many: &'static str,
    /// " with White", or empty.
    colour: &'static str,
    /// The opponent, opening and position asked for: " against "x" in an
    /// opening matching "y" reaching the position after 6... d6".
    about: String,
    /// " in November 2026", or empty.
    when: String,
}

impl Wording {
    fn new(filter: &Filter) -> Wording {
        let (one, many) = match filter.outcome {
            None => ("game", "games"),
            Some(Outcome::Win) => ("win", "wins"),
            Some(Outcome::Draw) => ("draw", "draws"),
            Some(Outcome::Loss) => ("loss", "losses"),
        };
        let colour = match filter.colour {
            None => "",
            Some(Colour::White) => " with White",
            Some(Colour::Black) => " with Black",
        };
        let mut about = String::new();
        if let Some(name) = filter.opponent {
            about.push_str(&format!(" against \"{name}\""));
        }
        if let Some(name) = filter.opening {
            about.push_str(&format!(" in an opening matching \"{name}\""));
        }
        if let Some(target) = filter.position {
            about.push_str(&format!(" reaching the position after {}", target.label));
        }
        Wording {
            one,
            many,
            colour,
            about,
            when: filter.dates.map(|r| r.describe()).unwrap_or_default(),
        }
    }
}

/// Names with how many games each was in.
type Counts<'a> = Vec<(&'a str, usize)>;

/// A line saying what was found, such as "3 losses with Black against
/// caro_can in November 2026", and the lists of players and openings to show
/// under it when more than one matched.
fn summary<'a>(
    found: &[search::Found<'a>],
    filter: &Filter,
    w: &Wording,
) -> (String, Vec<(&'static str, Counts<'a>)>) {
    let mut line = format!("{}{}", count(found.len(), w.one, w.many), w.colour);
    let mut lists = Vec::new();
    if let Some(query) = filter.opponent {
        match search::opponents(found, query).as_slice() {
            [] => {}
            [(name, _)] => line.push_str(&format!(" against {name}")),
            names => {
                line.push_str(&format!(
                    " against {} players matching \"{query}\"",
                    names.len()
                ));
                lists.push(("Players", names.to_vec()));
            }
        }
    }
    if let Some(query) = filter.opening {
        match search::openings(found).as_slice() {
            [] => {}
            [(name, _)] => line.push_str(&format!(" in the {name}")),
            names => {
                line.push_str(&format!(
                    " in {} openings matching \"{query}\"",
                    names.len()
                ));
                lists.push(("Openings", names.to_vec()));
            }
        }
    }
    if let Some(target) = filter.position {
        line.push_str(&format!(" reaching the position after {}", target.label));
    }
    line.push_str(&w.when);
    (line, lists)
}

/// Why games were left out of what a search found.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LeftOut {
    /// skewer couldn't tell which player was you.
    NotSureWhichIsYou,
    /// The game's date is missing or incomplete.
    Undated,
}

/// Which games were left out, and why: a heading for each reason, with the
/// games it applies to.
fn left_out_notes<'r, 'a>(
    results: &'r Results<'a>,
    w: &Wording,
) -> Vec<(LeftOut, String, &'r [search::Found<'a>])> {
    let mut notes = Vec::new();
    if !results.unsure.is_empty() {
        notes.push((
            LeftOut::NotSureWhichIsYou,
            format!(
                "Left out {}{}{} where skewer can't tell which player is you",
                count(results.unsure.len(), "game", "games"),
                w.about,
                w.when
            ),
            results.unsure.as_slice(),
        ));
    }
    if !results.undated.is_empty() {
        notes.push((
            LeftOut::Undated,
            format!(
                "Left out {}{}{} with no date, or not enough of one to tell",
                count(results.undated.len(), w.one, w.many),
                w.colour,
                w.about
            ),
            results.undated.as_slice(),
        ));
    }
    notes
}

fn render_found(results: &Results, filter: &Filter, files: usize) -> String {
    let w = Wording::new(filter);
    let found = &results.found;
    let mut out = String::new();
    if found.is_empty() {
        out.push_str(&format!(
            "No {}{}{}{} ({} searched).\n",
            w.many,
            w.colour,
            w.about,
            w.when,
            count(files, "PGN file", "PGN files")
        ));
    } else {
        let table = found_table(found, filter);
        out.push_str(&format!("{}\n", table.header));
        for row in &table.rows {
            out.push_str(row);
            out.push('\n');
        }
        out.push('\n');
        let (line, lists) = summary(found, filter, &w);
        let list = |names: &[(&str, usize)]| {
            let width = names
                .iter()
                .map(|(n, _)| n.chars().count())
                .max()
                .unwrap_or(0);
            names
                .iter()
                .map(|(name, count)| {
                    let pad = width - name.chars().count();
                    format!("  {name}{}  {count}\n", " ".repeat(pad))
                })
                .collect::<String>()
        };
        match lists.as_slice() {
            [] => out.push_str(&format!("{line}\n")),
            [(_, names)] => out.push_str(&format!("{line}:\n{}", list(names))),
            lists => {
                out.push_str(&format!("{line}\n"));
                for (heading, names) in lists {
                    out.push_str(&format!("\n{heading}:\n{}", list(names)));
                }
            }
        }
    }

    for (why, heading, games) in left_out_notes(results, &w) {
        out.push_str(&format!("\n{heading}:\n"));
        out.push_str(&left_out(games, why == LeftOut::Undated));
        if why == LeftOut::NotSureWhichIsYou {
            let folder = me::folder_of(games[0].path).display().to_string();
            out.push_str(&format!(
                "If one of these names is you, add it with `skewer me {folder} \"NAME\"`.\n"
            ));
        }
    }
    out
}

fn found_table(found: &[search::Found], filter: &Filter) -> table::Table {
    table::found_table(found, filter.position.is_some(), filter.opening.is_some())
}

/// The found games in the list `skewer show` uses, to step through them.
fn browse_found(results: &Results, filter: &Filter, ascii: bool) -> Result<(), String> {
    browser::run(found_browser(results, filter), ascii)
}

fn found_browser<'a>(results: &Results<'a>, filter: &Filter) -> browser::Browser<'a> {
    let w = Wording::new(filter);
    let (title, _) = summary(&results.found, filter, &w);
    let notes = left_out_notes(results, &w)
        .into_iter()
        .map(|(_, heading, _)| format!("{heading}; --print lists them."))
        .collect();
    browser::Browser::found(
        title,
        &results.found,
        found_table(&results.found, filter),
        notes,
    )
}

/// A few lines naming games that were left out, and how many more there are.
fn left_out(games: &[search::Found], with_date: bool) -> String {
    const SHOWN: usize = 5;
    let mut out = String::new();
    for f in games.iter().take(SHOWN) {
        let tag = |name| table::known(f.game.tag(name)).unwrap_or("?");
        out.push_str(&format!(
            "  {} #{}  {} - {}",
            f.path.display(),
            f.number,
            tag("White"),
            tag("Black")
        ));
        if with_date {
            out.push_str(&format!(
                "  (Date \"{}\")",
                f.game.tag("Date").unwrap_or("")
            ));
        }
        out.push('\n');
    }
    if games.len() > SHOWN {
        out.push_str(&format!("  and {} more\n", games.len() - SHOWN));
    }
    out
}

fn me_command(args: &[String]) -> ExitCode {
    let folder = Path::new(&args[0]);
    let forget = args[1..].iter().any(|a| a == "--forget");
    let given: Vec<String> = args[1..]
        .iter()
        .filter(|a| *a != "--forget")
        .map(|a| a.trim().to_string())
        .filter(|a| !a.is_empty())
        .collect();
    if let Some(option) = given.iter().find(|a| a.starts_with("--")) {
        return find_error(&format!("unknown option {option}"));
    }
    if !folder.is_dir() {
        eprintln!("skewer: {}: not a folder", folder.display());
        return ExitCode::FAILURE;
    }
    let saved = match me::load(folder) {
        Ok(saved) => saved,
        Err(err) => {
            eprintln!("skewer: {}: {err}", me::file_in(folder).display());
            return ExitCode::FAILURE;
        }
    };
    let mut names = saved.clone().unwrap_or_default();
    let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    for name in &given {
        let known = names.iter().position(|n| same(n, name));
        match (forget, known) {
            (false, None) => names.push(name.clone()),
            (false, Some(_)) => {}
            (true, Some(i)) => {
                names.remove(i);
            }
            (true, None) => eprintln!("skewer: \"{name}\" wasn't one of your names"),
        }
    }
    let changed = saved.as_ref() != Some(&names) && !(saved.is_none() && names.is_empty());
    if changed && let Err(err) = me::save(folder, &names) {
        eprintln!("skewer: {}: {err}", me::file_in(folder).display());
        return ExitCode::FAILURE;
    }

    let (files, failed) = read_pgn_files(&[args[0].clone()]);
    print!("{}", render_me(folder, &names, &files));
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn render_me(path: &Path, names: &[String], files: &[PgnFile]) -> String {
    let folder = path.display();
    if names.is_empty() {
        return format!(
            "skewer doesn't know your names in {folder} yet. Tell it with:\n  \
             skewer me {folder} \"Your Name\" your_online_name\n"
        );
    }
    let games: Vec<&Game> = files.iter().flat_map(|f| &f.games).collect();
    let mut out = format!(
        "Your names in {folder} (kept in {}):\n",
        me::file_in(path).display()
    );
    let width = names.iter().map(|n| n.chars().count()).max().unwrap_or(0);
    for name in names {
        let played = games
            .iter()
            .filter(|g| search::players(g).any(|p| search::name_matches(name, p)))
            .count();
        let pad = width - name.chars().count();
        out.push_str(&format!(
            "  {name}{}  {}\n",
            " ".repeat(pad),
            count(played, "game", "games")
        ));
    }
    let unsure = games
        .iter()
        .filter(|g| search::my_colour(names, g).is_none())
        .count();
    out.push('\n');
    out.push_str(&match (unsure, games.len()) {
        (_, 0) => "There are no games in the folder yet.\n".to_string(),
        (0, total) => format!(
            "skewer can tell which player is you in all {}.\n",
            count(total, "game", "games")
        ),
        (unsure, total) => format!(
            "In {unsure} of the {}, skewer can't tell which player is you; \
             `skewer find` leaves those out when it needs to know.\n",
            count(total, "game", "games")
        ),
    });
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
        let games = pgn::parse_games(&pgn::decode(&bytes));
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

    fn pgn_file(path: &str, me: &[&str], pgn: &str) -> PgnFile {
        PgnFile {
            path: PathBuf::from(path),
            games: pgn::parse_games(pgn),
            me: me.iter().map(|n| n.to_string()).collect(),
        }
    }

    fn found_in(files: &[PgnFile], name: &str) -> String {
        let filter = Filter {
            opponent: Some(name),
            ..Filter::default()
        };
        render_found(&search::find(files, &filter), &filter, files.len())
    }

    #[test]
    fn found_games_show_where_they_are() {
        let files = [
            pgn_file(
                "games/league.pgn",
                &[],
                "[Event \"League\"][Date \"2026.11.04\"][White \"Dee\"][Black \"Hargreaves, Paul\"]\
                 [Result \"1/2-1/2\"] 1. d4 d5 1/2-1/2\n\
                 [Event \"League\"][Date \"2026.11.25\"][White \"Okafor, James\"][Black \"Dee\"]\
                 [Result \"0-1\"] 1. d4 d5 0-1\n",
            ),
            pgn_file(
                "games/online-2026-10.pgn",
                &[],
                "[Event \"Rated Blitz\"][Date \"2026.10.30\"][White \"Hargreaves, Paul\"]\
                 [Black \"dee_plays\"][Result \"1-0\"] 1. e4 e5 2. Nf3 1-0\n",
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
            "No games against \"nobody\" (2 PGN files searched).\n"
        );
    }

    #[test]
    fn several_players_matching_are_named() {
        let files = [pgn_file(
            "league.pgn",
            &[],
            "[White \"Dee\"][Black \"Smith, Anna\"] *\n\
             [White \"Smith, Tom\"][Black \"Dee\"] *\n\
             [White \"Smith, Anna\"][Black \"Dee\"] *\n",
        )];
        let out = found_in(&files, "smith");
        assert!(
            out.ends_with(
                "\n3 games against 2 players matching \"smith\":\n  Smith, Anna  2\n  Smith, Tom   1\n"
            ),
            "{out}"
        );
    }

    fn milo_files() -> [PgnFile; 2] {
        let me = ["Reed, Milo", "miloreed77"];
        [
            pgn_file(
                "games/league.pgn",
                &me,
                "[Event \"League\"][Date \"2026.09.16\"][White \"caro_can\"][Black \"Reed, Milo\"]\
                 [Result \"1-0\"] 1. e4 c6 1-0\n",
            ),
            pgn_file(
                "games/online.pgn",
                &me,
                "[Event \"Blitz\"][Date \"2026.10.02\"][White \"caro_can\"][Black \"miloreed77\"]\
                 [Result \"1-0\"] 1. e4 c6 2. d4 1-0\n\
                 [Event \"Blitz\"][Date \"2026.10.03\"][White \"caro_can\"][Black \"miloreed77\"]\
                 [Result \"0-1\"] 1. e4 c6 0-1\n\
                 [Event \"Blitz\"][Date \"2026.10.04\"][White \"caro_can\"][Black \"milo_alt\"]\
                 [Result \"1-0\"] 1. e4 c6 1-0\n",
            ),
        ]
    }

    #[test]
    fn my_losses_with_black_against_someone() {
        let files = milo_files();
        let filter = Filter {
            opponent: Some("caro_can"),
            colour: Some(Colour::Black),
            outcome: Some(Outcome::Loss),
            opening: None,
            position: None,
            dates: None,
        };
        assert_eq!(
            render_found(&search::find(&files, &filter), &filter, files.len()),
            "\
Date        White     Black       Result  Moves  Event   File              #
2026.09.16  caro_can  Reed, Milo  1-0         1  League  games/league.pgn  1
2026.10.02  caro_can  miloreed77  1-0         2  Blitz   games/online.pgn  1

2 losses with Black against caro_can

Left out 1 game against \"caro_can\" where skewer can't tell which player is you:
  games/online.pgn #3  caro_can - milo_alt
If one of these names is you, add it with `skewer me games \"NAME\"`.
"
        );

        let filter = Filter {
            colour: Some(Colour::White),
            outcome: Some(Outcome::Draw),
            ..Filter::default()
        };
        let out = render_found(&search::find(&files, &filter), &filter, files.len());
        assert!(
            out.starts_with("No draws with White (2 PGN files searched).\n\nLeft out 1 game where"),
            "{out}"
        );
    }

    #[test]
    fn openings_are_shown_when_searching_by_opening() {
        let me = ["Reed, Milo", "miloreed77"];
        let files = [
            pgn_file(
                "games/league.pgn",
                &me,
                "[Event \"League\"][Date \"2026.09.16\"][White \"Okafor, James\"][Black \"Reed, Milo\"]\
                 [Result \"1-0\"] 1. e4 c5 2. Nf3 d6 3. d4 cxd4 4. Nxd4 Nf6 5. Nc3 g6 6. Be3 Bg7 7. f3 1-0\n\
                 [Event \"League\"][Date \"2026.09.23\"][White \"Patel, Ravi\"][Black \"Reed, Milo\"]\
                 [Result \"0-1\"] 1. e4 c5 2. Nf3 d6 3. d4 cxd4 4. Nxd4 Nf6 5. Nc3 a6 0-1\n",
            ),
            pgn_file(
                "games/online.pgn",
                &me,
                "[Event \"Blitz\"][Date \"2026.10.02\"][White \"caro_can\"][Black \"miloreed77\"]\
                 [Result \"0-1\"][Opening \"Sicilian Defense: Dragon Variation\"] 1. e4 c5 0-1\n",
            ),
        ];
        let filter = Filter {
            opening: Some("dragon"),
            colour: Some(Colour::Black),
            ..Filter::default()
        };
        assert_eq!(
            render_found(&search::find(&files, &filter), &filter, files.len()),
            "\
Date        White          Black       Result  Moves  Event   File              #  Opening
2026.09.16  Okafor, James  Reed, Milo  1-0         7  League  games/league.pgn  1  Sicilian Defense: Dragon Variation, Yugoslav Attack
2026.10.02  caro_can       miloreed77  0-1         1  Blitz   games/online.pgn  1  Sicilian Defense: Dragon Variation

2 games with Black in 2 openings matching \"dragon\":
  Sicilian Defense: Dragon Variation, Yugoslav Attack  1
  Sicilian Defense: Dragon Variation                   1
"
        );
        let filter = Filter {
            opening: Some("najdorf"),
            ..Filter::default()
        };
        let out = render_found(&search::find(&files, &filter), &filter, files.len());
        assert!(
            out.ends_with("\n1 game in the Sicilian Defense: Najdorf Variation\n"),
            "{out}"
        );
    }

    #[test]
    fn position_search_says_when_each_game_got_there() {
        let me = ["Reed, Milo", "miloreed77"];
        let files = [pgn_file(
            "games/online.pgn",
            &me,
            "[Event \"Blitz\"][Date \"2026.10.01\"][White \"miloreed77\"][Black \"caro_can\"][Result \"1-0\"]\
             1. e4 c5 2. c3 Nf6 3. e5 Nd5 4. d4 cxd4 5. Nf3 Nc6 6. cxd4 d6 7. Bc4 1-0\n\
             [Event \"Blitz\"][Date \"2026.10.02\"][White \"miloreed77\"][Black \"knightfall\"][Result \"0-1\"]\
             1. e4 c5 2. Nf3 Nc6 3. c3 Nf6 4. e5 Nd5 5. d4 cxd4 6. cxd4 d6 0-1\n\
             [Event \"Blitz\"][Date \"2026.10.03\"][White \"miloreed77\"][Black \"knightfall\"][Result \"1-0\"]\
             1. e4 c5 2. c3 Nf6 3. e5 Nd5 4. d4 cxd4 5. Nf3 e6 1-0\n",
        )];
        let target =
            Target::after("1. e4 c5 2. c3 Nf6 3. e5 Nd5 4. d4 cxd4 5. Nf3 Nc6 6. cxd4 d6").unwrap();
        let filter = Filter {
            position: Some(&target),
            colour: Some(Colour::White),
            ..Filter::default()
        };
        assert_eq!(
            render_found(&search::find(&files, &filter), &filter, files.len()),
            "\
Date        White       Black       Result  Moves  Event  File              #  Reached at
2026.10.01  miloreed77  caro_can    1-0         7  Blitz  games/online.pgn  1  6... d6
2026.10.02  miloreed77  knightfall  0-1         6  Blitz  games/online.pgn  2  6... d6

2 games with White reaching the position after 6... d6
"
        );
    }

    #[test]
    fn my_losses_in_a_month() {
        let today = dates::Day {
            year: 2026,
            month: 12,
            day: 7,
        };
        let november = dates::Span::parse("November", today).unwrap();
        let files = [pgn_file(
            "games/online.pgn",
            &["miloreed77"],
            "[Event \"Blitz\"][Date \"2026.10.30\"][White \"caro_can\"][Black \"miloreed77\"][Result \"1-0\"] 1. e4 1-0\n\
             [Event \"Blitz\"][Date \"2026.11.02\"][White \"caro_can\"][Black \"miloreed77\"][Result \"1-0\"] 1. e4 1-0\n\
             [Event \"Blitz\"][Date \"2026.11.03\"][White \"caro_can\"][Black \"miloreed77\"][Result \"0-1\"] 1. e4 0-1\n\
             [Event \"Blitz\"][White \"knightfall\"][Black \"miloreed77\"][Result \"1-0\"] 1. e4 1-0\n",
        )];
        let filter = Filter {
            outcome: Some(Outcome::Loss),
            dates: Some(dates::Range {
                since: Some(november),
                until: Some(november),
            }),
            ..Filter::default()
        };
        assert_eq!(
            render_found(&search::find(&files, &filter), &filter, files.len()),
            "\
Date        White     Black       Result  Moves  Event  File              #
2026.11.02  caro_can  miloreed77  1-0         1  Blitz  games/online.pgn  2

1 loss in November 2026

Left out 1 loss with no date, or not enough of one to tell:
  games/online.pgn #4  knightfall - miloreed77  (Date \"\")
"
        );
    }

    #[test]
    fn found_games_can_be_stepped_through_from_a_list() {
        let today = dates::Day {
            year: 2026,
            month: 12,
            day: 7,
        };
        let november = dates::Span::parse("November", today).unwrap();
        let files = [
            pgn_file(
                "games/league.pgn",
                &["Reed, Milo"],
                "[Event \"League\"][Date \"2026.11.11\"][White \"caro_can\"][Black \"Reed, Milo\"]\
                 [Result \"1-0\"] 1. e4 c5 1-0\n\
                 [Event \"League\"][White \"Patel, Ravi\"][Black \"Reed, Milo\"][Result \"1-0\"] 1. d4 1-0\n",
            ),
            pgn_file(
                "games/online.pgn",
                &["miloreed77"],
                "[Event \"Blitz\"][Date \"2026.11.02\"][White \"caro_can\"][Black \"miloreed77\"]\
                 [Result \"1-0\"] 1. e4 c6 2. d4 d5 1-0\n",
            ),
        ];
        let filter = Filter {
            outcome: Some(Outcome::Loss),
            dates: Some(dates::Range {
                since: Some(november),
                until: Some(november),
            }),
            ..Filter::default()
        };
        let results = search::find(&files, &filter);
        let mut list = found_browser(&results, &filter);
        let screen = |list: &browser::Browser| -> Vec<String> {
            list.frame(110, 20)
                .iter()
                .map(|l| {
                    l.iter()
                        .map(|s| s.text.as_str())
                        .collect::<String>()
                        .trim_end()
                        .to_string()
                })
                .collect()
        };
        assert_eq!(
            screen(&list),
            [
                "2 losses in November 2026",
                "",
                "  Date        White     Black       Result  Moves  Event   File              #",
                "> 2026.11.02  caro_can  miloreed77  1-0         2  Blitz   games/online.pgn  1",
                "  2026.11.11  caro_can  Reed, Milo  1-0         1  League  games/league.pgn  1",
                "",
                "Left out 1 loss with no date, or not enough of one to tell; --print lists them.",
                "",
                "↑/↓ choose   Enter open   q quit",
            ]
        );
        list.handle(browser::ListAction::Down, 20);
        let game = list.open(false).expect("opens");
        let board = game.frame(80, 20);
        let title: String = board[0].iter().map(|s| s.text.as_str()).collect();
        assert!(title.starts_with("caro_can vs Reed, Milo"), "{title}");
    }

    #[test]
    fn me_shows_each_name_and_the_games_it_cant_place() {
        let files = milo_files();
        let names = ["Reed, Milo".to_string(), "miloreed77".to_string()];
        assert_eq!(
            render_me(Path::new("games"), &names, &files),
            "\
Your names in games (kept in games/skewer-me.txt):
  Reed, Milo  1 game
  miloreed77  2 games

In 1 of the 4 games, skewer can't tell which player is you; `skewer find` leaves those out when it needs to know.
"
        );
        assert!(render_me(Path::new("games"), &[], &files).starts_with(
            "skewer doesn't know your names in games yet. Tell it with:\n  skewer me games \"Your Name\""
        ));
    }

    #[test]
    fn results_and_colours_are_read_loosely() {
        assert_eq!(parse_outcome("Lost"), Some(Outcome::Loss));
        assert_eq!(parse_outcome("wins"), Some(Outcome::Win));
        assert_eq!(parse_outcome("draw"), Some(Outcome::Draw));
        assert_eq!(parse_outcome("1-0"), None);
        assert_eq!(parse_colour("Black"), Some(Colour::Black));
        assert_eq!(parse_colour("w"), Some(Colour::White));
        assert_eq!(parse_colour("red"), None);
    }

    #[test]
    fn empty_file_says_so() {
        assert_eq!(render_table(&[]), "No games found.\n");
    }
}
