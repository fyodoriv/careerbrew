//! The end of the work day by clock (`workday/end.py`): the wrap-up window,
//! its owner move or hold, the phase, the plan's `wrap_up` view, the clock
//! check each pass makes, and the end-of-day step counts.
//!
//! Starting wrap-up writes tomorrow's handoff and the day log; those records
//! belong to rust-17, so this component refuses that transition with
//! `NotPorted` before it writes anything.

use crate::{
    day_data, day_relative, emit, error, field, iso_auto, iso_day, iso_minutes, now, setting_int,
    setting_text, text, value_error, with_day_lock, write_json, Result,
};
use chrono::{DateTime, Duration, FixedOffset, NaiveTime};
use regex::Regex;
use serde_json::{json, Value};
use std::path::Path;

pub const COMMAND: &str = "careerbrew day end";
pub const STATUSES: &[&str] = careerbrew_workday::status::STATUSES;

fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
    }
}

fn control_of(data: &Value) -> Value {
    field(data, "wrap_control")
        .filter(|v| truthy(Some(v)))
        .cloned()
        .unwrap_or_else(|| json!({}))
}

fn clock_time(value: &str) -> Result<NaiveTime> {
    if value.len() == 2 && value.bytes().all(|byte| byte.is_ascii_digit()) {
        let hour = value.parse().map_err(|_| value_error("invalid hour"))?;
        return NaiveTime::from_hms_opt(hour, 0, 0)
            .ok_or_else(|| value_error(format!("Invalid isoformat string: {value:?}")));
    }
    match crate::parse_iso(&format!("2000-01-01T{value}")) {
        Some(crate::Stamp::Naive(at)) => Ok(at.time()),
        _ => Err(value_error(format!("Invalid isoformat string: {value:?}"))),
    }
}

fn combine(at: DateTime<FixedOffset>, clock: NaiveTime) -> DateTime<FixedOffset> {
    at.date_naive()
        .and_time(clock)
        .and_local_timezone(*at.offset())
        .single()
        .expect("fixed offset")
}

/// A saved work clock overrides the selected team's validated defaults.
fn inherited_clock(root: &Path, key: &str) -> Result<Option<Value>> {
    if !careerbrew_setup::plugins::lock_path(root).is_file() {
        return Ok(None);
    }
    let context = careerbrew_vault::transfer::Context::from_env()?;
    if context.root != root {
        return Err(value_error(
            "cannot read team work hours for this data folder",
        ));
    }
    use careerbrew_vault::canon::Canon;
    let settings = context
        .store()
        .read_yaml(&root.join("settings.yaml"), Canon::Null, false)?;
    let fields = match &settings {
        Canon::Map(fields) => fields.as_slice(),
        Canon::Null => &[],
        _ => return Err(value_error("settings must be a map")),
    };
    let get = |name: &str| {
        fields.iter().find_map(|(key, value)| {
            matches!(key, Canon::Str(text) if text == name).then_some(value)
        })
    };
    if get(key).is_some() {
        return Ok(None);
    }
    let layers = careerbrew_setup::team_settings::layers(&context, get("selected_team"), false)
        .map_err(|_| value_error("cannot read the selected team's work hours"))?;
    Ok(layers
        .get(key)
        .map(|(value, _)| careerbrew_setup::value::from_canon(value)))
}

fn wrap_minutes(root: &Path) -> Result<i64> {
    match inherited_clock(root, "work_wrap_minutes")? {
        Some(value) => value
            .as_i64()
            .ok_or_else(|| value_error("invalid team wrap minutes")),
        None => setting_int(root, "work_wrap_minutes", 30),
    }
}

fn window(
    root: &Path,
    at: DateTime<FixedOffset>,
    control: &Value,
) -> Result<(DateTime<FixedOffset>, DateTime<FixedOffset>)> {
    let wrap = wrap_minutes(root)?;
    let chosen = text(field(control, "at"));
    if !chosen.is_empty() {
        let wrap_at = combine(at, clock_time(&chosen)?);
        return Ok((wrap_at, wrap_at + Duration::minutes(wrap)));
    }
    let end = match inherited_clock(root, "work_end")? {
        Some(value) => value
            .as_str()
            .ok_or_else(|| value_error("invalid team work end"))?
            .to_owned(),
        None => setting_text(root, "work_end", "17:30")?,
    };
    let end_at = combine(at, clock_time(&end)?);
    Ok((end_at - Duration::minutes(wrap), end_at))
}

/// (wrap-up start, work end) for the day of `at`, in `at`'s time zone.
pub fn times(
    root: &Path,
    at: DateTime<FixedOffset>,
) -> Result<(DateTime<FixedOffset>, DateTime<FixedOffset>)> {
    let data = day_data(root, at.date_naive())?;
    window(root, at, &control_of(&data))
}

/// `work`, `wrap-up`, `held` or `ended` for the day of `at`.
pub fn phase(root: &Path, at: DateTime<FixedOffset>) -> Result<&'static str> {
    let data = day_data(root, at.date_naive())?;
    if truthy(field(&data, "end")) {
        return Ok("ended");
    }
    if truthy(field(&control_of(&data), "hold")) {
        return Ok("held");
    }
    Ok(
        if truthy(field(&data, "wrapup")) || at >= times(root, at)?.0 {
            "wrap-up"
        } else {
            "work"
        },
    )
}

/// The plan's `wrap_up`: when wrap-up starts, the phase now and the end-of-day command.
pub fn view(root: &Path, at: DateTime<FixedOffset>) -> Result<Value> {
    let (wrap_at, end_at) = times(root, at)?;
    let data = day_data(root, at.date_naive())?;
    Ok(json!({
        "at": iso_minutes(&wrap_at), "phase": phase(root, at)?, "command": COMMAND,
        "hold": truthy(field(&control_of(&data), "hold")), "end_at": iso_minutes(&end_at),
    }))
}

/// Move or hold only today's wrap-up. An explicit owner `day end` overrides it.
pub fn control(root: &Path, at_text: &str, hold: bool) -> Result<Value> {
    control_inner(root, at_text, hold, false)
}

pub(crate) fn control_inner(
    root: &Path,
    at_text: &str,
    hold: bool,
    lose_hold: bool,
) -> Result<Value> {
    if !at_text.is_empty() {
        let pattern = Regex::new(r"^(?:[01][0-9]|2[0-3]):[0-5][0-9]$").expect("hh:mm");
        if !pattern.is_match(at_text) {
            return Err(value_error(
                "--at must be a local time HH:MM, from 00:00 to 23:59",
            ));
        }
        let chosen = clock_time(at_text)?;
        use chrono::Timelike;
        let wrap = wrap_minutes(root)?;
        if i64::from(chosen.hour() * 60 + chosen.minute()) + wrap >= 24 * 60 {
            return Err(value_error("wrap-up and clock ending belong to today's record: choose a same-day wrap time or hold, then use explicit careerbrew day end"));
        }
    }
    if !at_text.is_empty() || hold {
        let day = now().date_naive();
        with_day_lock(root, day, || {
            let mut data = day_data(root, day)?;
            if truthy(field(&data, "end")) {
                return Err(value_error(
                    "the day already ended; start the next work day instead",
                ));
            }
            let prior = control_of(&data);
            let chosen = if at_text.is_empty() {
                text(field(&prior, "at"))
            } else {
                at_text.to_owned()
            };
            let mut document = json!({"rows": [], "handled": {}});
            let object = data.as_object_mut().expect("day data");
            object.insert(
                "wrap_control".into(),
                json!({"at": chosen, "hold": hold, "changed_at": iso_minutes(&now())}),
            );
            object.remove("wrapup");
            for (key, value) in object.iter() {
                document[key] = value.clone();
            }
            document["day"] = json!(iso_day(day));
            if hold && lose_hold {
                return Ok(());
            }
            write_json(root, &day_relative(day), &document)
        })?;
        emit(
            root,
            "workday.end",
            json!({"status": if hold { "held" } else { "moved" }, "action": "control", "by_clock": false}),
        )?;
    }
    view(root, now())
}

/// The clock check each watch pass makes. Before wrap-up, held or ended, it changes nothing.
pub fn tick(root: &Path, at: DateTime<FixedOffset>, auto_end: bool) -> Result<Value> {
    let day = at.date_naive();
    let (wrap_at, end_at) = times(root, at)?;
    let mut out = json!({
        "phase": "work", "wrap_at": iso_minutes(&wrap_at), "end_at": iso_minutes(&end_at),
        "started": false, "reminded": "", "ended": false,
    });
    let data = day_data(root, day)?;
    if truthy(field(&data, "end")) {
        out["phase"] = json!("ended");
        return Ok(out);
    }
    if truthy(field(&control_of(&data), "hold")) {
        out["phase"] = json!("held");
        return Ok(out);
    }
    if at < wrap_at {
        return Ok(out);
    }
    // Python's `_put(only_if_missing=True, respect_hold=True, clock_at=at)`, decided under the day lock.
    let would_start = with_day_lock(root, day, || {
        let data = day_data(root, day)?;
        if truthy(field(&control_of(&data), "hold")) {
            return Ok(false);
        }
        let (wrap_at, _) = window(root, at, &control_of(&data))?;
        Ok(at >= wrap_at && !truthy(field(&data, "wrapup")))
    })?;
    let (_, end_at) = times(root, at)?;
    if would_start || (auto_end && at >= end_at) {
        return Err(error(
            "NotPorted",
            "starting wrap-up or ending the day writes rust-17 handoff and day-log records",
        ));
    }
    let (wrap_at, end_at) = times(root, at)?;
    out["phase"] = json!(phase(root, at)?);
    out["wrap_at"] = json!(iso_minutes(&wrap_at));
    out["end_at"] = json!(iso_minutes(&end_at));
    Ok(out)
}

/// Claim or complete a wrap. As Python does, a first pass after the end time
/// still wraps. Recheck the user's hold and schedule under the same lock used
/// by `day wrap` to change them.
pub fn save_wrap(
    root: &Path,
    at: DateTime<FixedOffset>,
    expected_start: DateTime<FixedOffset>,
    completed: Option<(&str, &Value)>,
) -> Result<bool> {
    let day = at.date_naive();
    with_day_lock(root, day, || {
        let data = day_data(root, day)?;
        let control = control_of(&data);
        let (starts, _) = window(root, at, &control)?;
        if truthy(field(&data, "end"))
            || truthy(field(&control, "hold"))
            || starts != expected_start
            || at < starts
        {
            return Ok(false);
        }
        let stamp = iso_minutes(&at);
        let prior = field(&data, "wrapup");
        let record = match completed {
            Some((reminded, handoff))
                if prior.and_then(|r| r["at"].as_str()) == Some(stamp.as_str()) =>
            {
                let mut record = prior.expect("claimed wrap").clone();
                record["reminded"] = json!(reminded);
                record["handoff"] = handoff.clone();
                record
            }
            None if !truthy(prior) => json!({"at": stamp, "reminded": ""}),
            _ => return Ok(false),
        };
        let mut document = json!({"rows": [], "handled": {}});
        for (key, value) in data.as_object().expect("day data") {
            document[key] = value.clone();
        }
        document["day"] = json!(iso_day(day));
        document["wrapup"] = record;
        write_json(root, &day_relative(day), &document)?;
        Ok(true)
    })
}

/// End by clock only after the wrap has been written. The day lock keeps a
/// simultaneous owner end or hold authoritative.
pub fn claim_clock_end(root: &Path, at: DateTime<FixedOffset>) -> Result<bool> {
    let day = at.date_naive();
    with_day_lock(root, day, || {
        let data = day_data(root, day)?;
        let control = control_of(&data);
        if truthy(field(&data, "end"))
            || !truthy(field(&data, "wrapup"))
            || truthy(field(&control, "hold"))
            || at < window(root, at, &control)?.1
        {
            return Ok(false);
        }
        let mut document = json!({"rows": [], "handled": {}});
        for (key, value) in data.as_object().expect("day data") {
            document[key] = value.clone();
        }
        document["day"] = json!(iso_day(day));
        document["end"] = json!({"at": iso_minutes(&at), "by": "clock"});
        write_json(root, &day_relative(day), &document)?;
        Ok(true)
    })
}

/// How the day's steps ended, as counts for `workday.end`.
pub fn step_outcomes(rows: &[Value]) -> Value {
    let mut out = serde_json::Map::new();
    for state in STATUSES {
        out.insert(
            format!("steps_{state}"),
            json!(rows
                .iter()
                .filter(|r| text(field(r, "status")) == *state)
                .count()),
        );
    }
    out.insert(
        "needs_you".into(),
        json!(rows
            .iter()
            .filter(|r| truthy(field(r, "needs_you")))
            .count()),
    );
    Value::Object(out)
}

/// The window as Python's default `isoformat` text.
pub fn times_text(root: &Path, at: DateTime<FixedOffset>) -> Result<Vec<String>> {
    let (wrap_at, end_at) = times(root, at)?;
    Ok(vec![iso_auto(&wrap_at), iso_auto(&end_at)])
}
