//! The monthly AI budget (#170): what the agent's own usage tool reported,
//! and where the month is heading.
//!
//! careerbrew signs in to no vendor and reads no token: a caller saves what
//! its usage tool shows. The points live in `work/ai-budget.json`, sealed like
//! the other work records. The amounts go to the screen only: never to the
//! event log, the day record or a page.

use crate::{error, read_json, write_json, Result};
use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, TimeDelta, TimeZone};
use serde_json::{json, Value};
use std::fmt::Display;
use std::path::Path;

pub const FILE: &str = "work/ai-budget.json";
/// From this day of the month a projection over the limit warns once more.
pub const MID_MONTH: u32 = 15;
/// A newest point older than this says nothing about today. A weekend fits.
const OLD_AFTER_DAYS: i64 = 3;
/// Points closer together than this give no daily rate.
const MIN_SPAN_HOURS: i64 = 24;
const KEEP_DAYS: i64 = 62;

pub const SAVE_HINT: &str = "careerbrew day budget --spent <n> --limit <n> --currency <code>";
const CHEAPER: &str = "Cheaper choices: run fewer worker sessions at once (careerbrew config set work_session_cap <n>), and start read-only, watch and small doc workers on a cheaper model at low effort";

/// One reading of the usage tool.
#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    pub at: DateTime<FixedOffset>,
    pub spent: f64,
    pub limit: f64,
    pub currency: String,
}

impl Point {
    /// A current reading stops applying at the next local month or just
    /// after its age reaches the same cutoff used by outlook().
    pub fn remaining<Z: TimeZone>(&self, now: &DateTime<Z>) -> std::time::Duration {
        let expiry = self.at + TimeDelta::days(OLD_AFTER_DAYS) + TimeDelta::nanoseconds(1);
        let end = month_end(now).map_or(expiry, |month| month.min(expiry));
        (end - now.fixed_offset()).to_std().unwrap_or_default()
    }
}

/// Where the month stands.
#[derive(Debug, Clone, PartialEq)]
pub enum Outlook {
    /// No fresh point of this month: no amount is shown.
    Unknown(String),
    /// The newest point, and the month-end spend or why there is none.
    Known {
        point: Point,
        projected: std::result::Result<f64, &'static str>,
    },
}

impl Outlook {
    /// The limit is reached, or the projection passes it.
    pub fn over(&self) -> bool {
        matches!(self, Outlook::Known { point, projected }
            if point.spent >= point.limit
                || projected.is_ok_and(|total| total > point.limit))
    }

    /// The one line a screen shows.
    pub fn line<Z: TimeZone>(&self, now: DateTime<Z>) -> String
    where
        Z::Offset: Display,
    {
        match self {
            Outlook::Unknown(why) => format!("AI budget: not enough data ({why})"),
            Outlook::Known { point, projected } => {
                let end = match projected {
                    Ok(total) => format!(
                        "projected {total:.2} {} by the end of {}",
                        point.currency,
                        now.format("%B")
                    ),
                    Err(why) => format!("month-end projection: not enough data ({why})"),
                };
                format!(
                    "AI budget: {:.2} of {:.2} {} spent; {end}",
                    point.spent, point.limit, point.currency
                )
            }
        }
    }

    /// The warning with the two cheaper choices, when over.
    pub fn warning(&self) -> Option<String> {
        let Outlook::Known { point, .. } = self else {
            return None;
        };
        if !self.over() {
            return None;
        }
        let what = if point.spent >= point.limit {
            "the limit is reached"
        } else {
            "this month is on course to pass the limit"
        };
        Some(format!("AI budget warning: {what}. {CHEAPER}"))
    }
}

/// The first instant of the next month, by the offset of that day. Some zones
/// move their clocks forward at midnight, so that day starts later.
fn month_end<Z: TimeZone>(now: &DateTime<Z>) -> Option<DateTime<FixedOffset>> {
    let (year, month) = match now.month() {
        12 => (now.year() + 1, 1),
        month => (now.year(), month + 1),
    };
    let first = NaiveDate::from_ymd_opt(year, month, 1)?.and_hms_opt(0, 0, 0)?;
    let zone = now.timezone();
    // 00:00, then each half hour up to 03:00.
    let end = (0..=6).find_map(|half| {
        let start = first + TimeDelta::minutes(30 * half);
        zone.from_local_datetime(&start).earliest()
    })?;
    Some(end.fixed_offset())
}

/// The month-end spend from this month's points. A spend that fell, or a new
/// currency, is a reset: only the points from there on count. A changed limit
/// keeps the points: the newest limit is the one that holds.
///
/// The zone of `now` gives each reading its day, so a clock change moves none.
pub fn outlook<Z: TimeZone>(points: &[Point], now: DateTime<Z>) -> Outlook {
    let zone = now.timezone();
    let instant = now.fixed_offset();
    let soon = instant + TimeDelta::minutes(5);
    let mut month: Vec<&Point> = points
        .iter()
        .filter(|p| {
            let at = p.at.with_timezone(&zone);
            at <= soon && at.year() == now.year() && at.month() == now.month()
        })
        .collect();
    month.sort_by_key(|p| p.at);
    let start = (1..month.len())
        .rev()
        .find(|&i| {
            month[i].spent < month[i - 1].spent || month[i].currency != month[i - 1].currency
        })
        .unwrap_or(0);
    let run = &month[start..];
    let (Some(first), Some(last)) = (run.first(), run.last()) else {
        return Outlook::Unknown("no usage saved this month".to_owned());
    };
    let age = (instant - last.at).num_days();
    if instant - last.at > TimeDelta::days(OLD_AFTER_DAYS) {
        return Outlook::Unknown(format!("the last usage was saved {age} days ago"));
    }
    let span = last.at - first.at;
    let projected = if run.len() < 2 {
        Err(if start > 0 {
            "one usage point since the reset"
        } else {
            "one usage point this month"
        })
    } else if span < TimeDelta::hours(MIN_SPAN_HOURS) {
        Err("the usage points are less than a day apart")
    } else {
        match month_end(&now) {
            Some(end) => {
                let rate = (last.spent - first.spent) / span.num_seconds() as f64;
                Ok(last.spent + rate * (end - last.at).num_seconds().max(0) as f64)
            }
            None => Err("the month has no end date"),
        }
    };
    Outlook::Known {
        point: (*last).clone(),
        projected,
    }
}

/// An amount as a usage tool writes it: a finite number, zero or more.
pub fn amount(text: &str) -> Option<f64> {
    let value: f64 = text.trim().parse().ok()?;
    (value.is_finite() && (0.0..1e12).contains(&value)).then_some(value)
}

/// A currency code of three letters.
pub fn currency(text: &str) -> Option<String> {
    let text = text.trim();
    (text.len() == 3 && text.bytes().all(|b| b.is_ascii_alphabetic()))
        .then(|| text.to_ascii_uppercase())
}

fn damaged() -> careerbrew_projects::ProjectError {
    error(
        "BudgetError",
        format!("{FILE} is not a list of usage points: careerbrew data edit {FILE}"),
    )
}

fn parsed(row: &Value) -> Option<Point> {
    Some(Point {
        at: careerbrew_vault::clock::aware_at(row.get("at")?.as_str()?)?,
        spent: row.get("spent")?.as_f64()?,
        limit: row.get("limit")?.as_f64()?,
        currency: row.get("currency")?.as_str()?.to_owned(),
    })
}

fn row(point: &Point) -> Value {
    json!({
        "at": point.at.to_rfc3339(),
        "spent": point.spent,
        "limit": point.limit,
        "currency": point.currency,
    })
}

fn usage(data: &Value) -> Option<Vec<Point>> {
    data.get("usage")?.as_array()?.iter().map(parsed).collect()
}

/// Project a read-only snapshot. Viewing it never consumes a day-start warning.
pub fn saved_outlook<Z: TimeZone>(data: &Value, now: DateTime<Z>) -> Option<Outlook> {
    let points = usage(data)?;
    if points
        .iter()
        .any(|p| p.limit <= 0.0 || p.spent < 0.0 || currency(&p.currency).is_none())
    {
        return None;
    }
    Some(outlook(&points, now))
}

/// The stored points and the warnings already shown. A file of another shape
/// is an error, so that no write replaces what this cannot read.
fn stored(root: &Path) -> Result<(Vec<Point>, Value)> {
    let data = read_json(root, FILE, json!({"usage": []})).map_err(|_| damaged())?;
    let points = usage(&data).ok_or_else(damaged)?;
    let warned = data.get("warned").cloned().unwrap_or_else(|| json!({}));
    Ok((points, warned))
}

fn store(root: &Path, points: &[Point], warned: &Value) -> Result<()> {
    let rows: Vec<Value> = points.iter().map(row).collect();
    write_json(root, FILE, &json!({"usage": rows, "warned": warned}))
}

/// One writer at a time, so no read-then-write drops another's reading.
fn locked<T>(root: &Path, f: impl FnOnce() -> Result<T>) -> Result<T> {
    careerbrew_vault::lock::with_lock(&root.join(FILE), f)?
}

/// The stored points.
pub fn points(root: &Path) -> Result<Vec<Point>> {
    Ok(stored(root)?.0)
}

/// Keeps one reading, and drops those too old to matter.
pub fn save(root: &Path, point: Point, now: DateTime<FixedOffset>) -> Result<()> {
    locked(root, || {
        let (mut points, warned) = stored(root)?;
        points.retain(|p| p.at != point.at && now - p.at <= TimeDelta::days(KEEP_DAYS));
        points.push(point);
        points.sort_by_key(|p| p.at);
        store(root, &points, &warned)
    })
}

/// What the start of a work day says: nothing before the first saved point,
/// then the budget line, and the warning once a month and once more from the
/// middle of the month.
pub fn day_start<Z: TimeZone>(root: &Path, now: DateTime<Z>) -> Vec<String>
where
    Z::Offset: Display,
{
    // With nothing saved, the start writes nothing, not even a lock file.
    if !root.join(FILE).exists() {
        return Vec::new();
    }
    locked(root, || Ok(start_lines(root, &now)))
        .unwrap_or_else(|problem| vec![format!("AI budget: {}", problem.message)])
}

/// `day_start` under the lock: it reads the points and notes the warning.
fn start_lines<Z: TimeZone>(root: &Path, now: &DateTime<Z>) -> Vec<String>
where
    Z::Offset: Display,
{
    let (points, warned) = match stored(root) {
        Ok(found) => found,
        Err(problem) => return vec![format!("AI budget: {}", problem.message)],
    };
    if points.is_empty() {
        return Vec::new();
    }
    let outlook = outlook(&points, now.clone());
    let mut lines = vec![outlook.line(now.clone())];
    let Some(warning) = outlook.warning() else {
        return lines;
    };
    let month = now.format("%Y-%m").to_string();
    let half = if now.day() >= MID_MONTH {
        "mid"
    } else {
        "first"
    };
    let same = warned.get("month").and_then(Value::as_str) == Some(month.as_str());
    if same && warned.get(half).is_some() {
        return lines;
    }
    let mut next = if same {
        warned
    } else {
        json!({"month": month})
    };
    next[half] = json!(now.date_naive().to_string());
    // A warning that cannot be noted shows again: better twice than never.
    let _ = store(root, &points, &next);
    lines.push(warning);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<FixedOffset> {
        careerbrew_vault::clock::aware_at(text).unwrap()
    }

    fn point(when: &str, spent: f64, limit: f64) -> Point {
        Point {
            at: at(when),
            spent,
            limit,
            currency: "USD".to_owned(),
        }
    }

    fn projected(points: &[Point], now: &str) -> std::result::Result<f64, String> {
        match outlook(points, at(now)) {
            Outlook::Unknown(why) => Err(why),
            Outlook::Known { projected, .. } => projected.map_err(str::to_owned),
        }
    }

    #[test]
    fn two_points_project_the_daily_rate_to_the_month_end() {
        let points = [
            point("2026-11-01T00:00:00+00:00", 0.0, 500.0),
            point("2026-11-11T00:00:00+00:00", 200.0, 500.0),
        ];
        let found = outlook(&points, at("2026-11-11T09:00:00+00:00"));
        assert_eq!(projected(&points, "2026-11-11T09:00:00+00:00"), Ok(600.0));
        assert!(found.over());
        assert_eq!(
            found.line(at("2026-11-11T09:00:00+00:00")),
            "AI budget: 200.00 of 500.00 USD spent; projected 600.00 USD by the end of November"
        );
        let warning = found.warning().unwrap();
        assert!(warning.contains("fewer worker sessions"), "{warning}");
        assert!(warning.contains("cheaper model at low effort"), "{warning}");
    }

    #[test]
    fn the_first_day_of_a_month_ignores_the_month_before() {
        let points = [
            point("2026-11-29T00:00:00+00:00", 400.0, 500.0),
            point("2026-11-30T12:00:00+00:00", 450.0, 500.0),
        ];
        let now = "2026-12-01T09:00:00+00:00";
        assert_eq!(
            projected(&points, now),
            Err("no usage saved this month".to_owned())
        );
        assert!(!outlook(&points, at(now)).over());
    }

    #[test]
    fn one_point_gives_no_projection_but_a_reached_limit_still_warns() {
        let low = [point("2026-11-20T08:00:00+00:00", 10.0, 500.0)];
        let now = "2026-11-20T09:00:00+00:00";
        assert_eq!(
            projected(&low, now),
            Err("one usage point this month".to_owned())
        );
        assert!(!outlook(&low, at(now)).over());
        let full = [point("2026-11-20T08:00:00+00:00", 500.0, 500.0)];
        assert!(outlook(&full, at(now)).over());
    }

    #[test]
    fn close_or_old_points_give_no_number() {
        let close = [
            point("2026-11-20T06:00:00+00:00", 10.0, 500.0),
            point("2026-11-20T08:00:00+00:00", 30.0, 500.0),
        ];
        assert_eq!(
            projected(&close, "2026-11-20T09:00:00+00:00"),
            Err("the usage points are less than a day apart".to_owned())
        );
        let old = [
            point("2026-11-02T00:00:00+00:00", 10.0, 500.0),
            point("2026-11-12T00:00:00+00:00", 480.0, 500.0),
        ];
        assert_eq!(
            projected(&old, "2026-11-20T09:00:00+00:00"),
            Err("the last usage was saved 8 days ago".to_owned())
        );
    }

    #[test]
    fn a_changed_limit_uses_the_newest_one() {
        let points = [
            point("2026-11-01T00:00:00+00:00", 0.0, 500.0),
            point("2026-11-11T00:00:00+00:00", 200.0, 1000.0),
        ];
        let now = "2026-11-11T09:00:00+00:00";
        assert_eq!(projected(&points, now), Ok(600.0));
        assert!(!outlook(&points, at(now)).over());
    }

    #[test]
    fn a_reset_starts_again_from_the_lower_spend() {
        let mut points = vec![
            point("2026-11-01T00:00:00+00:00", 0.0, 500.0),
            point("2026-11-09T00:00:00+00:00", 400.0, 500.0),
            point("2026-11-10T00:00:00+00:00", 5.0, 500.0),
        ];
        let now = "2026-11-12T09:00:00+00:00";
        assert_eq!(
            projected(&points, now),
            Err("one usage point since the reset".to_owned())
        );
        points.push(point("2026-11-11T00:00:00+00:00", 15.0, 500.0));
        // 10 a day from 15 on the 11th: 20 more days.
        assert_eq!(projected(&points, now), Ok(215.0));
    }

    /// An EDT reading of November 1 stays in November after the clocks go
    /// back, and the month ends at the midnight of the zone.
    #[test]
    fn a_reading_keeps_its_month_when_the_clocks_go_back() {
        let points = [
            point("2026-11-01T00:30:00-04:00", 0.0, 500.0),
            point("2026-11-11T00:30:00-05:00", 241.0, 500.0),
        ];
        // 241 hours at 1 an hour, then 479.5 hours to December.
        let total = in_toronto(&points, "2026-11-11T09:00:00-05:00");
        assert!((total - 720.5).abs() < 0.001, "{total}");
    }

    #[test]
    fn a_reading_keeps_its_month_when_the_clocks_go_forward() {
        let points = [
            point("2026-02-28T23:30:00-05:00", 0.0, 500.0),
            point("2026-03-01T00:00:00-05:00", 0.0, 500.0),
            point("2026-03-11T00:00:00-04:00", 239.0, 500.0),
        ];
        // 239 hours at 1 an hour, then 504 hours to April.
        let total = in_toronto(&points, "2026-03-11T09:00:00-04:00");
        assert!((total - 743.0).abs() < 0.001, "{total}");
        // Asuncion moved forward at the midnight that ends September 2023.
        let points = [
            point("2023-09-01T00:00:00-04:00", 0.0, 900.0),
            point("2023-09-11T00:00:00-04:00", 240.0, 900.0),
        ];
        // 240 hours at 1 an hour, then 480 hours to 01:00 on October 1.
        let zone = chrono_tz::America::Asuncion;
        let total = in_zone(&points, "2023-09-11T09:00:00-04:00", zone);
        assert!((total - 720.0).abs() < 0.001, "{total}");
    }

    fn in_toronto(points: &[Point], now: &str) -> f64 {
        in_zone(points, now, chrono_tz::America::Toronto)
    }

    fn in_zone(points: &[Point], now: &str, zone: chrono_tz::Tz) -> f64 {
        let now = at(now).with_timezone(&zone);
        match outlook(points, now) {
            Outlook::Known {
                projected: Ok(total),
                ..
            } => total,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn only_finite_amounts_and_three_letter_codes_are_read() {
        assert_eq!(amount(" 12.5 "), Some(12.5));
        for bad in ["-1", "nan", "inf", "", "12,5", "1e400"] {
            assert_eq!(amount(bad), None, "{bad}");
        }
        assert_eq!(currency("usd").as_deref(), Some("USD"));
        assert_eq!(currency("dollars"), None);
    }
}
