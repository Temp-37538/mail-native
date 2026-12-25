//! How far back the mails are brought to this computer.
//!
//! The person chooses it for all the accounts. Each account then goes there by
//! steps, the recent mails first: a mail to send waits for the end of a step,
//! never for years of mails, and a stop loses little. What is beyond the period
//! leaves this computer, and stays in the mailbox.
use crate::Home;
use jiff::Timestamp;
use mail_data::Error;
use serde::{Deserialize, Serialize};
use std::{fs, path::Path, time::Duration};

/// What the person chose, in the folder of the app.
const CHOSEN: &str = "periode.txt";
const ALWAYS: &str = "toujours";
/// Where an account is, in its own folder.
pub const REACHED: &str = "periode.json";

/// The servers say each minute what changed over these days, and the first
/// mails received are theirs. Older ones are looked at each hour: Gmail has no
/// way to ask only for changes, and allows 2,500 MB a day.
/// <https://support.google.com/a/answer/1071518>
const RECENT: u32 = 90;
const LOOK_BACK_EVERY: i64 = 3600;
/// Past this, a step goes to the very first mail.
const OLDEST: u32 = 30 * 365;
/// How many bytes of old mails a day takes: two days of it, one right after
/// the other, stay under what Gmail allows.
const A_DAY: u64 = 1_100_000_000;
/// A step is made longer under the first of these, and shorter over the second.
const SHORT: (Duration, u64) = (Duration::from_secs(20), 60_000_000);
const LONG: (Duration, u64) = (Duration::from_secs(60), 200_000_000);
const STEPS: (u32, u32) = (7, 730);

/// Days back from today; none for all the mails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Period(Option<u32>);

impl Default for Period {
    fn default() -> Self {
        Self(Some(RECENT))
    }
}

impl Period {
    pub const ALL: [Self; 6] =
        [Self(Some(30)), Self(Some(RECENT)), Self(Some(182)), Self(Some(365)), Self(Some(3 * 365)), Self(None)];

    pub fn name(self) -> &'static str {
        match self.0 {
            Some(30) => "1 mois",
            Some(RECENT) => "3 mois",
            Some(182) => "6 mois",
            Some(365) => "1 an",
            Some(_) => "3 ans",
            None => "Toujours",
        }
    }

    /// `data` is the folder of the app. What is not understood is as at first.
    pub fn of(data: &Path) -> Self {
        let text = fs::read_to_string(data.join(CHOSEN)).unwrap_or_default();
        let known = |one: &Self| one.word() == text.trim();
        Self::ALL.into_iter().find(known).unwrap_or_default()
    }

    pub fn keep(self, data: &Path) -> Result<(), Error> {
        Ok(fs::write(data.join(CHOSEN), self.word())?)
    }

    fn word(self) -> String {
        self.0.map_or_else(|| ALWAYS.to_owned(), |days| days.to_string())
    }

    pub fn is_everything(self) -> bool {
        self.0.is_none()
    }

    /// Its days, when it has an end.
    pub fn limit(self) -> Option<u32> {
        self.0
    }

    fn days(self) -> u32 {
        self.0.unwrap_or(u32::MAX)
    }

    /// What an exchange asks for when nothing older has to be looked at.
    pub fn recent(self) -> u32 {
        self.days().min(RECENT)
    }
}

/// The start of the day this many days ago, as Neverest counts them.
pub fn floor(days: u32, now: Timestamp) -> Timestamp {
    let start = day(now).saturating_sub(days.into()).max(0) * 86_400;
    Timestamp::from_second(start).unwrap_or(Timestamp::UNIX_EPOCH)
}

/// What the next exchange has to look at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Recent,
    /// All that is here, for what changed elsewhere.
    Back,
    /// Further than before.
    Further,
}

/// How far back the mails of an account are here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reached {
    /// Nothing was received yet at 0, and all is here at `u32::MAX`.
    pub days: u32,
    /// How far the next step goes.
    step: u32,
    /// When the old mails were last looked at, in epoch seconds.
    looked: i64,
    /// The day of the last steps, and the bytes they took.
    day: i64,
    bytes: u64,
    /// The day the mails beyond the period last left.
    dropped: i64,
    /// The last step failed: the recent mails go before another.
    failed: bool,
}

impl Default for Reached {
    fn default() -> Self {
        Self { days: 0, step: RECENT, looked: 0, day: 0, bytes: 0, dropped: 0, failed: false }
    }
}

fn day(now: Timestamp) -> i64 {
    now.as_second() / 86_400
}

impl Reached {
    pub fn of(home: &Home) -> Self {
        let saved = fs::read(home.data.join(REACHED)).ok();
        saved.and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    pub fn keep(&self, home: &Home) -> Result<(), Error> {
        let bytes = serde_json::to_vec(self).map_err(|error| Error::Storage(error.to_string()))?;
        // Whole or not at all: a cut leaves the previous file.
        let partial = home.data.join("periode.partiel");
        fs::write(&partial, bytes)?;
        Ok(fs::rename(&partial, home.data.join(REACHED))?)
    }

    /// Whether older mails are still to come.
    pub fn is_behind(&self, period: Period) -> bool {
        self.days < period.days()
    }

    /// Whether they can come now, rather than tomorrow.
    pub fn may_go_on(&self, period: Period, now: Timestamp) -> bool {
        self.is_behind(period) && (self.day != day(now) || self.bytes < A_DAY)
    }

    /// What to look at now, and how many days back.
    pub fn next(&self, period: Period, now: Timestamp) -> (Look, u32) {
        let recent = period.recent();
        if !self.failed && self.days >= recent && self.may_go_on(period, now) {
            let further = self.days.saturating_add(self.step);
            let further = if further > OLDEST { u32::MAX } else { further };
            return (Look::Further, further.min(period.days()));
        }
        let here = self.days.min(period.days());
        if !self.failed && here > recent && (now.as_second() - self.looked).abs() >= LOOK_BACK_EVERY {
            return (Look::Back, here);
        }
        (Look::Recent, recent)
    }

    /// Counts what came, even from an exchange that was cut.
    pub fn count(&mut self, look: Look, bytes: u64, now: Timestamp) {
        if self.day != day(now) {
            (self.day, self.bytes) = (day(now), 0);
        }
        if look == Look::Further {
            self.bytes += bytes;
        }
    }

    /// An exchange looked as far as `days`, and went well.
    pub fn done(&mut self, look: Look, days: u32, took: Duration, bytes: u64, now: Timestamp) {
        self.days = self.days.max(days);
        self.failed = false;
        if look != Look::Recent {
            self.looked = now.as_second();
        }
        if look == Look::Further {
            if took < SHORT.0 && bytes < SHORT.1 {
                self.step *= 2;
            } else if took > LONG.0 || bytes > LONG.1 {
                self.step /= 2;
            }
            self.step = self.step.clamp(STEPS.0, STEPS.1);
        }
    }

    /// Old mails that a server is too slow to give, or a cut, never hold the
    /// new ones: those are asked for alone, then a shorter step is tried.
    pub fn failed(&mut self, look: Look) {
        if look == Look::Further {
            self.step = (self.step / 2).max(STEPS.0);
        }
        self.failed = look != Look::Recent;
    }

    /// Whether mails here are beyond the period: it was made shorter, or a day
    /// went by.
    pub fn has_too_many(&self, period: Period, now: Timestamp) -> bool {
        !period.is_everything() && (self.days > period.days() || self.dropped != day(now))
    }

    pub fn dropped(&mut self, period: Period, now: Timestamp) {
        self.days = self.days.min(period.days());
        self.dropped = day(now);
    }

    /// The date from which all the mails are here; none when they all are.
    pub fn since(&self, now: Timestamp) -> Option<Timestamp> {
        (self.days < u32::MAX).then(|| floor(self.days, now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    #[test]
    fn what_is_chosen_is_found_again_and_the_rest_is_three_months() {
        let data = std::env::temp_dir().join(format!("mail-periode-{}", std::process::id()));
        fs::create_dir_all(&data).unwrap();
        assert_eq!(Period::of(&data).name(), "3 mois");
        for period in Period::ALL {
            period.keep(&data).unwrap();
            assert_eq!(Period::of(&data), period);
        }
        fs::write(data.join(CHOSEN), "12").unwrap();
        assert_eq!(Period::of(&data), Period::default());
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn the_recent_mails_come_first_then_the_others_by_steps_to_the_very_first() {
        let now = at("2026-12-25T10:00:00Z");
        let (always, mut reached) = (Period(None), Reached::default());
        assert_eq!(reached.next(always, now), (Look::Recent, 90));
        reached.done(Look::Recent, 90, SECOND, 0, now);
        reached.failed(Look::Further);
        assert_eq!(reached.next(always, now), (Look::Recent, 90));
        reached.done(Look::Recent, 90, SECOND, 0, now);
        assert_eq!(reached.next(always, now), (Look::Further, 90 + 45));
        let mut before = 90;
        for _ in 0..100 {
            let (look, days) = reached.next(always, now);
            if look != Look::Further {
                break;
            }
            assert!(days > before);
            before = days;
            reached.done(look, days, SECOND, 0, now);
        }
        assert_eq!((reached.days, reached.is_behind(always), reached.since(now)), (u32::MAX, false, None));
        assert_eq!(reached.next(always, now), (Look::Recent, 90));
        assert_eq!(reached.next(always, at("2026-12-25T11:00:00Z")), (Look::Back, u32::MAX));
    }

    #[test]
    fn a_step_never_goes_beyond_the_period_and_shrinks_when_it_is_long() {
        let now = at("2026-12-25T10:00:00Z");
        let year = Period(Some(365));
        let mut reached = Reached { days: 90, ..Default::default() };
        reached.done(Look::Further, 180, Duration::from_secs(90), 0, now);
        assert_eq!(reached.next(year, now), (Look::Further, 225));
        reached.step = 700;
        assert_eq!(reached.next(year, now), (Look::Further, 365));
        reached.done(Look::Further, 365, SECOND, 0, now);
        assert!(!reached.is_behind(year));
    }

    #[test]
    fn old_mails_wait_for_tomorrow_past_what_a_day_takes() {
        let (now, tomorrow) = (at("2026-12-25T23:00:00Z"), at("2026-12-26T00:10:00Z"));
        let always = Period(None);
        let mut reached = Reached { days: 90, looked: now.as_second(), ..Default::default() };
        reached.count(Look::Further, A_DAY, now);
        assert!(reached.is_behind(always) && !reached.may_go_on(always, now));
        assert_eq!(reached.next(always, now), (Look::Recent, 90));
        assert_eq!(reached.next(always, tomorrow).0, Look::Further);
    }

    #[test]
    fn a_shorter_period_drops_the_oldest_once_a_day() {
        let (now, tomorrow) = (at("2026-12-25T10:00:00Z"), at("2026-12-26T10:00:00Z"));
        let month = Period(Some(30));
        let mut reached = Reached { days: 365, ..Default::default() };
        assert_eq!(reached.next(month, now), (Look::Recent, 30));
        assert!(reached.has_too_many(month, now) && !reached.has_too_many(Period(None), now));
        reached.dropped(month, now);
        assert_eq!((reached.days, reached.has_too_many(month, now)), (30, false));
        assert!(reached.has_too_many(month, tomorrow));
        assert_eq!(floor(30, now), at("2026-11-25T00:00:00Z"));
    }
}
