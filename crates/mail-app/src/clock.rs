//! Epoch seconds as the user's own clock shows them, in French.
use chrono::{DateTime, Datelike, Local, TimeZone, Timelike, Utc};

const DAYS: [&str; 7] = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"];
const MONTHS: [&str; 12] = [
    "janvier",
    "février",
    "mars",
    "avril",
    "mai",
    "juin",
    "juillet",
    "août",
    "septembre",
    "octobre",
    "novembre",
    "décembre",
];
const SHORT_MONTHS: [&str; 12] =
    ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."];

pub fn now() -> i64 {
    Utc::now().timestamp()
}

fn local(seconds: i64) -> DateTime<Local> {
    DateTime::from_timestamp(seconds, 0).unwrap_or_default().with_timezone(&Local)
}

/// `14:32`
pub fn time(seconds: i64) -> String {
    let at = local(seconds);
    format!("{:02}:{:02}", at.hour(), at.minute())
}

/// In a list: `14:32`, `Hier`, `mardi`, `3 déc.` or `03/12/2025`.
pub fn short(seconds: i64) -> String {
    short_from(local(seconds), Local::now())
}

fn short_from<Z: TimeZone>(at: DateTime<Z>, now: DateTime<Z>) -> String {
    match (now.date_naive() - at.date_naive()).num_days() {
        0 => format!("{:02}:{:02}", at.hour(), at.minute()),
        1 => "Hier".into(),
        2..=6 => DAYS[at.weekday().num_days_from_monday() as usize].into(),
        _ if at.year() == now.year() => format!("{} {}", at.day(), SHORT_MONTHS[at.month0() as usize]),
        _ => format!("{:02}/{:02}/{}", at.day(), at.month(), at.year()),
    }
}

/// Above a mail: `mardi 3 décembre 2026 à 14:32`
pub fn long(seconds: i64) -> String {
    long_of(local(seconds))
}

fn long_of<Z: TimeZone>(at: DateTime<Z>) -> String {
    let day = DAYS[at.weekday().num_days_from_monday() as usize];
    let month = MONTHS[at.month0() as usize];
    format!("{day} {} {month} {} à {:02}:{:02}", at.day(), at.year(), at.hour(), at.minute())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_is_as_short_as_it_can_be() {
        let at = |day, month, year, hour| Utc.with_ymd_and_hms(year, month, day, hour, 5, 0).unwrap();
        let now = at(24, 12, 2026, 9);
        let short = |date| short_from(date, now);
        assert_eq!(short(at(24, 12, 2026, 8)), "08:05");
        assert_eq!(short(at(23, 12, 2026, 23)), "Hier");
        assert_eq!(short(at(18, 12, 2026, 23)), "vendredi");
        assert_eq!(short(at(17, 12, 2026, 23)), "17 déc.");
        assert_eq!(short(at(31, 12, 2025, 23)), "31/12/2025");
        assert_eq!(long_of(at(24, 12, 2026, 8)), "jeudi 24 décembre 2026 à 08:05");
    }
}
