//! Epoch seconds as the user's own clock shows them, in French.
use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveTime, TimeDelta, TimeZone, Timelike, Utc};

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

/// In a list, under its day: `14:32`, `mardi`, `3 déc.` or `03/12/2025`.
pub fn short(seconds: i64) -> String {
    short_from(local(seconds), Local::now())
}

fn short_from<Z: TimeZone>(at: DateTime<Z>, now: DateTime<Z>) -> String {
    match (now.date_naive() - at.date_naive()).num_days() {
        0 | 1 => format!("{:02}:{:02}", at.hour(), at.minute()),
        2..=6 => DAYS[at.weekday().num_days_from_monday() as usize].into(),
        _ if at.year() == now.year() => format!("{} {}", at.day(), SHORT_MONTHS[at.month0() as usize]),
        _ => format!("{:02}/{:02}/{}", at.day(), at.month(), at.year()),
    }
}

/// The days a list is parted in: each has the mails from its instant on, until
/// the one before it. The last has all the rest.
pub fn days() -> Vec<(i64, &'static str)> {
    days_from(Local::now())
}

fn days_from<Z: TimeZone>(now: DateTime<Z>) -> Vec<(i64, &'static str)> {
    let today = now.date_naive();
    let start = |date: NaiveDate| {
        let midnight = date.and_time(NaiveTime::MIN);
        // Where the clocks change at midnight, there may be none.
        now.timezone()
            .from_local_datetime(&midnight)
            .earliest()
            .map_or(midnight.and_utc().timestamp(), |at| at.timestamp())
    };
    let back = |days: i64| start(today - TimeDelta::days(days));
    let mut days = vec![(back(0), "Aujourd'hui"), (back(1), "Hier"), (back(6), "Ces derniers jours")];
    if today.day() > 7 {
        days.push((start(today - TimeDelta::days(i64::from(today.day0()))), "Plus tôt ce mois-ci"));
    }
    days.push((i64::MIN, "Plus ancien"));
    days
}

/// Above a mail: `3 déc. à 14:32`, with its year when it is another.
pub fn medium(seconds: i64) -> String {
    medium_from(local(seconds), Local::now())
}

fn medium_from<Z: TimeZone>(at: DateTime<Z>, now: DateTime<Z>) -> String {
    let year = if at.year() == now.year() { String::new() } else { format!(" {}", at.year()) };
    let month = SHORT_MONTHS[at.month0() as usize];
    format!("{} {month}{year} à {:02}:{:02}", at.day(), at.hour(), at.minute())
}

/// `mars 2024`
pub fn month(seconds: i64) -> String {
    let at = local(seconds);
    format!("{} {}", MONTHS[at.month0() as usize], at.year())
}

/// In full: `mardi 3 décembre 2026 à 14:32`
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
    fn a_list_is_parted_by_day() {
        let at = |day, month| Utc.with_ymd_and_hms(2026, month, day, 9, 5, 0).unwrap();
        let part = |now, date: DateTime<Utc>| {
            days_from(now).into_iter().find(|(from, _)| date.timestamp() >= *from).unwrap().1
        };
        let now = at(24, 12);
        assert_eq!(part(now, at(24, 12)), "Aujourd'hui");
        assert_eq!(part(now, at(23, 12)), "Hier");
        assert_eq!(part(now, at(18, 12)), "Ces derniers jours");
        assert_eq!(part(now, at(17, 12)), "Plus tôt ce mois-ci");
        assert_eq!(part(now, at(30, 11)), "Plus ancien");
        // Early in the month, the last days reach the month before.
        assert_eq!(part(at(3, 12), at(29, 11)), "Ces derniers jours");
        assert_eq!(part(at(3, 12), at(20, 11)), "Plus ancien");
    }

    #[test]
    fn a_date_is_as_short_as_it_can_be() {
        let at = |day, month, year, hour| Utc.with_ymd_and_hms(year, month, day, hour, 5, 0).unwrap();
        let now = at(24, 12, 2026, 9);
        let short = |date| short_from(date, now);
        assert_eq!(short(at(24, 12, 2026, 8)), "08:05");
        assert_eq!(short(at(23, 12, 2026, 23)), "23:05");
        assert_eq!(short(at(18, 12, 2026, 23)), "vendredi");
        assert_eq!(short(at(17, 12, 2026, 23)), "17 déc.");
        assert_eq!(short(at(31, 12, 2025, 23)), "31/12/2025");
        assert_eq!(medium_from(at(3, 12, 2026, 8), now), "3 déc. à 08:05");
        assert_eq!(medium_from(at(3, 12, 2025, 8), now), "3 déc. 2025 à 08:05");
        assert_eq!(long_of(at(24, 12, 2026, 8)), "jeudi 24 décembre 2026 à 08:05");
    }
}
