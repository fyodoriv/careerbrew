//! When the day watcher builds the standup page (#39, #100). The clock, the
//! meetings and the saved answer come in, so no test needs the real ones.

use crate::standup::StandupCfg;
use careerbrew_career::when::{self, At};
use chrono::{DateTime, Datelike, Duration};

const TITLE: &str = r"(?i)\b(stand[- ]?ups?|daily (sync|scrum|huddle))\b";

/// One busy meeting: title, start and end as `%Y-%m-%dT%H:%M%:z`.
pub type Meeting = (String, String, String);

/// The standup of one day. `day` is its date in the standup zone.
pub struct Standup {
    pub day: String,
    pub start: At,
    pub end: At,
}

/// What a watcher pass does.
#[derive(Debug, PartialEq)]
pub enum Step {
    Idle,
    /// The window opens this many seconds from now.
    Wait(u64),
    Build,
    /// The standup is over with no page; the text says why.
    Missed(String),
}

/// The standup of the day: a calendar meeting with a standup title, else the
/// `standup_time` the owner or the team set. None: no standup is known.
pub fn of_day(cfg: &StandupCfg, now: &At, meetings: &[Meeting]) -> Option<Standup> {
    let tz = when::zone(&cfg.tz).ok()?;
    let title = regex::Regex::new(TITLE).ok()?;
    let instant = |text: &str| DateTime::parse_from_str(text, "%Y-%m-%dT%H:%M%:z").ok();
    let mut found: Vec<(At, At)> = meetings
        .iter()
        .filter(|(name, _, _)| title.is_match(name))
        .filter_map(|(_, start, end)| Some((instant(start)?, instant(end)?)))
        // An all-day entry names no standup time.
        .filter(|(start, end)| *end - *start < Duration::days(1))
        .collect();
    found.sort();
    let chosen = found
        .iter()
        .find(|(_, end)| end > now)
        .or(found.last())
        .copied();
    let (start, end) = match chosen {
        Some(times) => times,
        None if cfg.time_set => {
            let date = when::into(now, tz).date_naive();
            if !cfg
                .days
                .contains(&i64::from(date.weekday().num_days_from_monday()))
            {
                return None;
            }
            let start = when::attach(date.and_hms_opt(cfg.hh, cfg.mm, 0)?, tz);
            (start, start + Duration::minutes(cfg.minutes))
        }
        None => return None,
    };
    Some(Standup {
        day: when::into(&start, tz).date_naive().to_string(),
        start: when::into(&start, tz),
        end: when::into(&end, tz),
    })
}

/// One build for each standup day: `saved_day` and `saved` ("built",
/// "failed" or "missed") are what an earlier pass wrote down. A missed or
/// failed day still builds when the meeting moves later.
pub fn step(now: &At, standup: &Standup, lead: i64, saved_day: &str, saved: &str) -> Step {
    let saved = if saved_day == standup.day { saved } else { "" };
    if saved == "built" {
        return Step::Idle;
    }
    if *now >= standup.end {
        if saved == "missed" {
            return Step::Idle;
        }
        let ended = standup.end.format("%H:%M");
        return Step::Missed(if saved == "failed" {
            format!("the page build failed until the standup ended at {ended}")
        } else {
            let looked = now.with_timezone(standup.end.offset()).format("%H:%M");
            format!("the standup ended at {ended}, and the day watcher looked at {looked}")
        });
    }
    let open = standup.start - Duration::minutes(lead);
    if *now >= open {
        Step::Build
    } else {
        Step::Wait((open - *now).num_seconds().max(1).unsigned_abs())
    }
}

#[cfg(test)]
mod tests {
    use super::{step, Standup, Step};

    #[test]
    fn a_pass_before_the_window_says_when_it_opens() {
        let at =
            |text: &str| chrono::DateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%:z").unwrap();
        let standup = Standup {
            day: "2026-12-03".into(),
            start: at("2026-12-03T10:00:00+00:00"),
            end: at("2026-12-03T10:15:00+00:00"),
        };
        let now = at("2026-12-03T09:00:00+00:00");
        assert_eq!(step(&now, &standup, 30, "", ""), Step::Wait(1800));
        // Yesterday's build does not count for today.
        let now = at("2026-12-03T09:30:00+00:00");
        assert_eq!(step(&now, &standup, 30, "2026-12-02", "built"), Step::Build);
    }
}
