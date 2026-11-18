//! The moments of a day the companion speaks up, each once: good morning,
//! a late night, winding down before bed, the day's summary, the week's
//! review. Pure: the caller gives the local time, so it can be tested.

use serde::Serialize;

/// Mirrors `CompanionMoment` in `src/ipc/companion.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Moment {
    Morning,
    Late,
    WindDown,
    Bedtime,
    Summary,
    Weekly,
    NightLight,
}

const MORNING: (u32, u32) = (5 * 60, 12 * 60);
const LATE: (u32, u32) = (0, 5 * 60);
const SUMMARY_FROM: u32 = 18 * 60;
/// Evening: the screen's blue light starts to matter for sleep.
const NIGHT_LIGHT_FROM: u32 = 20 * 60;
const WEEKLY_SUNDAY_FROM: u32 = 17 * 60;
const WIND_DOWN_MIN: u32 = 30;
const DAY_MIN: u32 = 24 * 60;

/// The local time, as the moments need it.
pub struct Clock<'a> {
    pub date: &'a str,
    /// The evening this night started on: before noon, the day before. Wind
    /// down and bedtime are keyed on it, so a window across midnight says once.
    pub night: &'a str,
    /// Minutes after midnight.
    pub minute: u32,
    /// 0 Monday … 6 Sunday.
    pub weekday: u32,
    /// The ISO week now ("2026-W47"), and the one before.
    pub week: &'a str,
    pub last_week: &'a str,
}

/// Whether `minute` is in [from, to), the window allowed to cross midnight.
fn within(minute: u32, from: u32, to: u32) -> bool {
    let (from, to) = (from % DAY_MIN, to % DAY_MIN);
    if from <= to {
        (from..to).contains(&minute)
    } else {
        minute >= from || minute < to
    }
}

#[derive(Debug, Default)]
pub struct Moments {
    morning: String,
    late: String,
    wind_down: String,
    bedtime: String,
    summary: String,
    weekly: String,
    night_light: String,
}

/// Which moments to say, given what is turned on.
pub struct Wanted {
    pub greetings: bool,
    pub summaries: bool,
    /// Minutes after midnight; None for no bedtime.
    pub bedtime: Option<u32>,
    pub night_light: bool,
}

impl Moments {
    /// Called while you are at the computer: the moments due now, each said once.
    pub fn due(&mut self, clock: &Clock, wanted: &Wanted) -> Vec<Moment> {
        let mut out = Vec::new();
        let mut once = |seen: &mut String, key: &str, moment: Moment| {
            if seen != key {
                key.clone_into(seen);
                out.push(moment);
            }
        };
        let m = clock.minute;
        if wanted.greetings && within(m, MORNING.0, MORNING.1) {
            once(&mut self.morning, clock.date, Moment::Morning);
        }
        if let Some(bed) = wanted.bedtime {
            let bed = bed % DAY_MIN;
            if within(m, bed + DAY_MIN - WIND_DOWN_MIN, bed) {
                once(&mut self.wind_down, clock.night, Moment::WindDown);
            } else if within(m, bed, bed + 60) {
                once(&mut self.bedtime, clock.night, Moment::Bedtime);
            }
        } else if wanted.greetings && within(m, LATE.0, LATE.1) {
            once(&mut self.late, clock.date, Moment::Late);
        }
        if wanted.night_light && m >= NIGHT_LIGHT_FROM {
            once(&mut self.night_light, clock.date, Moment::NightLight);
        }
        if wanted.summaries {
            if m >= SUMMARY_FROM {
                once(&mut self.summary, clock.date, Moment::Summary);
            }
            if clock.weekday == 6 && m >= WEEKLY_SUNDAY_FROM {
                once(&mut self.weekly, clock.week, Moment::Weekly);
            } else if clock.weekday == 0 && m < MORNING.1 {
                // Missed on Sunday: Monday morning, for the week just ended.
                once(&mut self.weekly, clock.last_week, Moment::Weekly);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Days are named "d1", "d2"…: the night before noon of "d2" is "d1".
    fn at(date: &'static str, minute: u32, weekday: u32) -> Clock<'static> {
        let night = match (minute < 12 * 60, date) {
            (true, "d2") => "d1",
            (true, "d8") => "d7",
            _ => date,
        };
        Clock {
            date,
            night,
            minute,
            weekday,
            week: "W47",
            last_week: "W46",
        }
    }

    const ALL: Wanted = Wanted {
        greetings: true,
        summaries: true,
        bedtime: None,
        night_light: false,
    };

    #[test]
    fn greets_each_morning_once() {
        let mut m = Moments::default();
        assert_eq!(m.due(&at("d1", 8 * 60, 2), &ALL), [Moment::Morning]);
        assert!(m.due(&at("d1", 9 * 60, 2), &ALL).is_empty());
        assert_eq!(m.due(&at("d2", 7 * 60, 3), &ALL), [Moment::Morning]);
    }

    #[test]
    fn says_late_nights_without_a_bedtime_and_winds_down_with_one() {
        let mut m = Moments::default();
        assert_eq!(m.due(&at("d1", 60, 2), &ALL), [Moment::Late]);
        let bed = Wanted {
            bedtime: Some(23 * 60),
            ..ALL
        };
        let mut m = Moments::default();
        assert_eq!(
            m.due(&at("d1", 22 * 60 + 40, 2), &bed),
            [Moment::WindDown, Moment::Summary]
        );
        assert_eq!(m.due(&at("d1", 23 * 60 + 5, 2), &bed), [Moment::Bedtime]);
        assert!(m.due(&at("d1", 23 * 60 + 30, 2), &bed).is_empty());
    }

    #[test]
    fn a_bedtime_after_midnight_winds_down_across_it() {
        let bed = Wanted {
            greetings: false,
            summaries: false,
            bedtime: Some(15),
            night_light: false,
        };
        let mut m = Moments::default();
        assert_eq!(m.due(&at("d1", 23 * 60 + 50, 2), &bed), [Moment::WindDown]);
        assert_eq!(m.due(&at("d2", 20, 3), &bed), [Moment::Bedtime]);
    }

    #[test]
    fn a_window_across_midnight_says_once() {
        // Wind down 23:45 to 00:15, then bed until 01:15: each once, across the date change.
        let bed = Wanted {
            greetings: false,
            summaries: false,
            bedtime: Some(15),
            night_light: false,
        };
        let mut m = Moments::default();
        assert_eq!(m.due(&at("d1", 23 * 60 + 50, 2), &bed), [Moment::WindDown]);
        assert!(m.due(&at("d2", 5, 3), &bed).is_empty());
        assert_eq!(m.due(&at("d2", 20, 3), &bed), [Moment::Bedtime]);
        assert!(m.due(&at("d2", 60, 3), &bed).is_empty());
        let late_bed = Wanted {
            bedtime: Some(23 * 60 + 30),
            ..bed
        };
        let mut m = Moments::default();
        assert_eq!(
            m.due(&at("d1", 23 * 60 + 40, 2), &late_bed),
            [Moment::Bedtime]
        );
        assert!(m.due(&at("d2", 10, 3), &late_bed).is_empty());
    }

    #[test]
    fn suggests_night_light_once_each_evening() {
        let wanted = Wanted {
            greetings: false,
            summaries: false,
            bedtime: None,
            night_light: true,
        };
        let mut m = Moments::default();
        assert!(m.due(&at("d1", 19 * 60, 2), &wanted).is_empty());
        assert_eq!(
            m.due(&at("d1", 20 * 60 + 5, 2), &wanted),
            [Moment::NightLight]
        );
        assert!(m.due(&at("d1", 21 * 60, 2), &wanted).is_empty());
    }

    #[test]
    fn sums_up_the_day_and_the_week() {
        let mut m = Moments::default();
        let quiet = Wanted {
            greetings: false,
            ..ALL
        };
        // Sunday evening: the day's summary and the week's review, once.
        assert_eq!(
            m.due(&at("d7", 18 * 60 + 2, 6), &quiet),
            [Moment::Summary, Moment::Weekly]
        );
        assert!(m.due(&at("d7", 19 * 60, 6), &quiet).is_empty());
        // Missed on Sunday: Monday morning, for the week just ended.
        let mut fresh = Moments::default();
        assert_eq!(fresh.due(&at("d8", 9 * 60, 0), &quiet), [Moment::Weekly]);
        assert!(fresh.due(&at("d8", 10 * 60, 0), &quiet).is_empty());
    }
}
