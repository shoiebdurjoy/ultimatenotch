//! How the pet feels, from what you are doing and for how long: crying when
//! you have been lost in a distraction for an hour or skipped breaks for
//! hours, angry after a long distraction, sad when the day slips away, tired
//! late or after a long stretch, proud and happy during real focus, bored
//! when you sit there doing nothing. Pure, so it is tested.

use serde::Serialize;

const MIN: u64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Feeling {
    Crying,
    Angry,
    Sad,
    Tired,
    Proud,
    Happy,
    Bored,
    Calm,
}

/// What the pet knows right now.
#[derive(Debug, Default, Clone, Copy)]
pub struct Signals {
    /// Continuous time on a distracting app or site.
    pub distracted_ms: u64,
    /// Work without a real break.
    pub streak_ms: u64,
    /// Continuous focus in work apps.
    pub deep_ms: u64,
    /// Since the last real break ended (None: no break yet today).
    pub since_break_ms: Option<u64>,
    /// No input for this long.
    pub idle_ms: u64,
    pub active_today_ms: u64,
    pub work_today_ms: u64,
    pub hour: u32,
}

pub fn feel(s: Signals) -> Feeling {
    let share = if s.active_today_ms > 0 {
        s.work_today_ms as f64 / s.active_today_ms as f64
    } else {
        1.0
    };
    if s.distracted_ms >= 60 * MIN || s.streak_ms >= 3 * 60 * MIN {
        Feeling::Crying
    } else if s.distracted_ms >= 25 * MIN {
        Feeling::Angry
    } else if (s.hour >= 1 && s.hour < 5 && s.idle_ms < 2 * MIN)
        || (s.hour >= 12 && s.active_today_ms >= 2 * 60 * MIN && share < 0.3)
    {
        Feeling::Sad
    } else if s.streak_ms >= 2 * 60 * MIN || ((s.hour >= 23 || s.hour < 1) && s.idle_ms < 2 * MIN) {
        Feeling::Tired
    } else if s.deep_ms >= 50 * MIN {
        Feeling::Proud
    } else if s.deep_ms >= 20 * MIN || s.since_break_ms.is_some_and(|ms| ms < 10 * MIN) {
        Feeling::Happy
    } else if (MIN..5 * MIN).contains(&s.idle_ms) {
        Feeling::Bored
    } else {
        Feeling::Calm
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(hour: u32) -> Signals {
        Signals {
            hour,
            ..Signals::default()
        }
    }

    #[test]
    fn feelings_follow_what_you_do() {
        assert_eq!(feel(at(10)), Feeling::Calm);
        assert_eq!(
            feel(Signals {
                distracted_ms: 30 * MIN,
                ..at(10)
            }),
            Feeling::Angry
        );
        assert_eq!(
            feel(Signals {
                distracted_ms: 65 * MIN,
                ..at(10)
            }),
            Feeling::Crying
        );
        assert_eq!(
            feel(Signals {
                streak_ms: 190 * MIN,
                ..at(10)
            }),
            Feeling::Crying
        );
        assert_eq!(
            feel(Signals {
                streak_ms: 130 * MIN,
                ..at(10)
            }),
            Feeling::Tired
        );
        assert_eq!(
            feel(Signals {
                deep_ms: 55 * MIN,
                ..at(10)
            }),
            Feeling::Proud
        );
        assert_eq!(
            feel(Signals {
                deep_ms: 22 * MIN,
                ..at(10)
            }),
            Feeling::Happy
        );
        assert_eq!(
            feel(Signals {
                since_break_ms: Some(3 * MIN),
                ..at(10)
            }),
            Feeling::Happy
        );
        assert_eq!(
            feel(Signals {
                idle_ms: 2 * MIN,
                ..at(10)
            }),
            Feeling::Bored
        );
        assert_eq!(
            feel(Signals {
                active_today_ms: 150 * MIN,
                work_today_ms: 20 * MIN,
                ..at(15)
            }),
            Feeling::Sad
        );
        assert_eq!(
            feel(Signals {
                idle_ms: 10_000,
                ..at(2)
            }),
            Feeling::Sad
        );
        assert_eq!(
            feel(Signals {
                idle_ms: 10_000,
                ..at(23)
            }),
            Feeling::Tired
        );
    }
}
