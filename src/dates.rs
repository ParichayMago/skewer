//! Dates for narrowing a search: reading the ones typed on the command line
//! and the ones in games' `Date` tags.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::pgn::Game;
use crate::table::known;

/// A calendar day. Day 31 of any month stands for its end in comparisons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day {
    pub year: u32,
    pub month: u32,
    pub day: u32,
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Today's date (UTC).
pub fn today() -> Day {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    from_days_since_epoch((secs / 86_400) as i64)
}

/// The civil date `days` after 1970-01-01 (Howard Hinnant's algorithm).
fn from_days_since_epoch(days: i64) -> Day {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = (yoe + era * 400 + i64::from(month <= 2)) as u32;
    Day { year, month, day }
}

fn days_in(year: u32, month: u32) -> u32 {
    match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// A year, a month or a single day, as typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    year: u32,
    month: Option<u32>,
    day: Option<u32>,
}

impl Span {
    fn first(&self) -> Day {
        Day {
            year: self.year,
            month: self.month.unwrap_or(1),
            day: self.day.unwrap_or(1),
        }
    }

    fn last(&self) -> Day {
        Day {
            year: self.year,
            month: self.month.unwrap_or(12),
            day: self.day.unwrap_or(31),
        }
    }

    fn describe(&self) -> String {
        match (self.month, self.day) {
            (Some(m), Some(d)) => format!("{d} {} {}", MONTHS[m as usize - 1], self.year),
            (Some(m), None) => format!("{} {}", MONTHS[m as usize - 1], self.year),
            _ => self.year.to_string(),
        }
    }

    /// Reads `2026-09-01`, `2026.09`, `2026`, `1 September`, `Sep 1 2026`,
    /// `November` and the like. Without a year, the most recent such date that
    /// isn't after `today` is meant.
    pub fn parse(text: &str, today: Day) -> Result<Span, String> {
        let wrong = || {
            format!(
                "'{text}' isn't a date skewer understands; try 2026-09-01, 2026-09, 2026, \
                 \"1 September\" or \"November 2026\""
            )
        };
        let text = text.trim();
        let (mut year, mut month, mut day) = (None, None, None);
        if text.starts_with(|c: char| c.is_ascii_digit())
            && text
                .chars()
                .all(|c| c.is_ascii_digit() || "-./".contains(c))
        {
            let parts: Vec<&str> = text.split(['-', '.', '/']).collect();
            if parts.len() > 3 || parts[0].len() != 4 || parts.iter().any(|p| p.is_empty()) {
                return Err(wrong());
            }
            let num = |p: &str| p.parse::<u32>().map_err(|_| wrong());
            year = Some(num(parts[0])?);
            month = parts.get(1).map(|p| num(p)).transpose()?;
            day = parts.get(2).map(|p| num(p)).transpose()?;
        } else {
            let put = |slot: &mut Option<u32>, value: u32| slot.replace(value).is_none();
            for word in text
                .split(|c: char| c.is_whitespace() || c == ',')
                .filter(|w| !w.is_empty())
            {
                let word = word.to_lowercase();
                let digits = ["st", "nd", "rd", "th"]
                    .iter()
                    .find_map(|suffix| word.strip_suffix(suffix))
                    .unwrap_or(&word);
                let number = |w: &str| {
                    w.chars()
                        .all(|c| c.is_ascii_digit())
                        .then(|| w.parse().ok())
                        .flatten()
                };
                let fresh = if word.len() == 4
                    && let Some(y) = number(&word)
                {
                    put(&mut year, y)
                } else if !digits.is_empty()
                    && digits.len() <= 2
                    && let Some(d) = number(digits)
                {
                    put(&mut day, d)
                } else if word.len() >= 3
                    && let Some(i) = MONTHS
                        .iter()
                        .position(|m| m.to_lowercase().starts_with(&word))
                {
                    put(&mut month, i as u32 + 1)
                } else {
                    false
                };
                if !fresh {
                    return Err(wrong());
                }
            }
            if month.is_none() && (day.is_some() || year.is_none()) {
                return Err(wrong());
            }
        }
        let year = match year {
            Some(y) => y,
            None => {
                let start = Day {
                    year: today.year,
                    month: month.unwrap_or(1),
                    day: day.unwrap_or(1),
                };
                if start > today {
                    today.year - 1
                } else {
                    today.year
                }
            }
        };
        if month.is_some_and(|m| !(1..=12).contains(&m))
            || day.is_some_and(|d| d == 0 || month.is_some_and(|m| d > days_in(year, m)))
        {
            return Err(format!("'{text}' isn't a real date"));
        }
        Ok(Span { year, month, day })
    }
}

/// The dates a search is narrowed to; both ends are included.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Range {
    pub since: Option<Span>,
    pub until: Option<Span>,
}

/// Whether a game was played in a `Range`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    In,
    Out,
    /// The game's date is missing or too incomplete to tell.
    Unsure,
}

impl Range {
    pub fn fits(&self, game: &Game) -> Fit {
        let from = self.since.map(|s| s.first());
        let to = self.until.map(|s| s.last());
        let Some((first, last)) = game_days(game) else {
            return Fit::Unsure;
        };
        let starts_after = |day: Day| from.is_some_and(|f| day < f);
        let ends_before = |day: Day| to.is_some_and(|t| day > t);
        if starts_after(last) || ends_before(first) {
            Fit::Out
        } else if starts_after(first) || ends_before(last) {
            Fit::Unsure
        } else {
            Fit::In
        }
    }

    /// As it reads after a count of games: " in November 2026".
    pub fn describe(&self) -> String {
        match (self.since, self.until) {
            (Some(s), Some(u)) if s == u => match (s.month, s.day) {
                (Some(_), Some(_)) => format!(" on {}", s.describe()),
                _ => format!(" in {}", s.describe()),
            },
            (Some(s), Some(u)) => format!(" from {} to {}", s.describe(), u.describe()),
            (Some(s), None) => format!(" since {}", s.describe()),
            (None, Some(u)) => format!(" until {}", u.describe()),
            (None, None) => String::new(),
        }
    }

    /// Whether the range starts after it ends.
    pub fn is_empty(&self) -> bool {
        match (self.since, self.until) {
            (Some(s), Some(u)) => s.first() > u.last(),
            _ => false,
        }
    }
}

/// The first and last day the game can have been played on, going by its
/// `Date` tag (or `UTCDate`): `2026.11.??` spans November. `None` if the year
/// isn't known.
fn game_days(game: &Game) -> Option<(Day, Day)> {
    let date = known(game.tag("Date")).or(known(game.tag("UTCDate")))?;
    let mut parts = date
        .split(['.', '-', '/'])
        .map(|p| p.trim().parse::<u32>().ok());
    let year = parts.next().flatten()?;
    let month = parts.next().flatten().filter(|m| (1..=12).contains(m));
    let day = month.and(parts.next().flatten());
    Some((
        Day {
            year,
            month: month.unwrap_or(1),
            day: day.unwrap_or(1),
        },
        Day {
            year,
            month: month.unwrap_or(12),
            day: day.unwrap_or(31),
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pgn::parse_games;

    const TODAY: Day = Day {
        year: 2026,
        month: 12,
        day: 7,
    };

    fn read(text: &str) -> String {
        match Span::parse(text, TODAY) {
            Ok(span) => span.describe(),
            Err(err) => err,
        }
    }

    #[test]
    fn reads_dates_as_people_type_them() {
        assert_eq!(read("2026-09-01"), "1 September 2026");
        assert_eq!(read("2026.09.01"), "1 September 2026");
        assert_eq!(read("2026/9"), "September 2026");
        assert_eq!(read("2025"), "2025");
        assert_eq!(read("1 September"), "1 September 2026");
        assert_eq!(read("September 1st"), "1 September 2026");
        assert_eq!(read("sept 1, 2025"), "1 September 2025");
        assert_eq!(read("November"), "November 2026");
        assert_eq!(read("Nov 2025"), "November 2025");
        // Not yet this year, so last year's.
        assert_eq!(read("25 December"), "25 December 2025");
        assert_eq!(read("December"), "December 2026");
        assert_eq!(read("29 feb 2024"), "29 February 2024");
    }

    #[test]
    fn says_when_a_date_cant_be_read() {
        assert!(read("2026-02-30").contains("isn't a real date"));
        assert!(read("29 feb 2025").contains("isn't a real date"));
        assert!(read("2026-13").contains("isn't a real date"));
        for text in [
            "",
            "03/11/2026",
            "12",
            "smarch",
            "1 2",
            "Nov Dec",
            "2026-11-03-1",
        ] {
            assert!(
                read(text).contains("isn't a date skewer understands"),
                "{text}"
            );
        }
    }

    #[test]
    fn knows_today() {
        assert_eq!(
            from_days_since_epoch(0),
            Day {
                year: 1970,
                month: 1,
                day: 1
            }
        );
        assert_eq!(from_days_since_epoch(20_794), TODAY);
        assert_eq!(
            from_days_since_epoch(19_782),
            Day {
                year: 2024,
                month: 2,
                day: 29
            }
        );
    }

    fn range(since: Option<&str>, until: Option<&str>) -> Range {
        let span = |t: &str| Span::parse(t, TODAY).unwrap();
        Range {
            since: since.map(span),
            until: until.map(span),
        }
    }

    fn fit(range: &Range, date: &str) -> Fit {
        range.fits(&parse_games(&format!("[Date \"{date}\"] *")).remove(0))
    }

    #[test]
    fn games_fit_ranges_including_both_ends() {
        let november = range(Some("November"), Some("November"));
        assert_eq!(november.describe(), " in November 2026");
        assert_eq!(fit(&november, "2026.11.01"), Fit::In);
        assert_eq!(fit(&november, "2026.11.30"), Fit::In);
        assert_eq!(fit(&november, "2026.12.01"), Fit::Out);
        assert_eq!(fit(&november, "2025.11.12"), Fit::Out);
        assert_eq!(fit(&november, "2026.11.??"), Fit::In);
        assert_eq!(fit(&november, "2026.??.??"), Fit::Unsure);
        assert_eq!(fit(&november, "2025.??.??"), Fit::Out);
        assert_eq!(fit(&november, "????.??.??"), Fit::Unsure);

        let since = range(Some("1 September"), None);
        assert_eq!(since.describe(), " since 1 September 2026");
        assert_eq!(fit(&since, "2026.09.01"), Fit::In);
        assert_eq!(fit(&since, "2026.08.31"), Fit::Out);
        assert_eq!(fit(&since, "2026.08.??"), Fit::Out);
        assert_eq!(fit(&since, "2027.01.04"), Fit::In);

        let between = range(Some("2026-09"), Some("2026-10-15"));
        assert_eq!(
            between.describe(),
            " from September 2026 to 15 October 2026"
        );
        assert_eq!(fit(&between, "2026.10.15"), Fit::In);
        assert_eq!(fit(&between, "2026.10.16"), Fit::Out);
        assert_eq!(fit(&between, "2026.10.??"), Fit::Unsure);

        assert_eq!(range(None, Some("2026")).describe(), " until 2026");
        assert_eq!(
            range(Some("2026-11-03"), Some("2026-11-03")).describe(),
            " on 3 November 2026"
        );
        assert!(range(Some("December"), Some("November")).is_empty());
        assert!(!range(Some("November"), Some("November")).is_empty());
    }
}
