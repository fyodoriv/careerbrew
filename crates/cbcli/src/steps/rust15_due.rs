//! US-104. One encrypted schedule per work home. The day file stays portable.
use super::{out, say_text, Outcome, Path, Value};
use careerbrew_workday::{self as data, questions};
use chrono::{DateTime, FixedOffset, NaiveDateTime, Timelike};
use serde_json::json;

const FILE: &str = "work/question-times.json";
type Time = DateTime<FixedOffset>;

pub(super) fn lock(root: &Path) -> Option<Vec<careerbrew_vault::lock::Held>> {
    careerbrew_vault::lock::hold_rows(&data::status::path_for(root, data::today())).ok()
}

fn window(now: Time) -> NaiveDateTime {
    let date = now.date_naive();
    let (day, hour) = match now.hour() {
        0..=8 => (date.pred_opt().unwrap_or(date), 16),
        9..=15 => (date, 9),
        _ => (date, 16),
    };
    day.and_hms_opt(hour, 0, 0).expect("ask hour")
}
fn valid_window(v: &Value) -> bool {
    v.is_null()
        || v.as_str()
            .and_then(|s| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").ok())
            .is_some_and(|t| window(t.and_utc().fixed_offset()) == t)
}
fn stamp(v: &Value) -> Option<Time> {
    DateTime::parse_from_rfc3339(v.as_str()?).ok()
}
fn valid(v: &Value) -> bool {
    v.as_object().is_some_and(|obj| obj.len() == 3)
        && v.get("window").is_some_and(valid_window)
        && v.get("calledAt").is_some_and(|t| {
            if v["window"].is_null() {
                t.is_null()
            } else {
                stamp(t).is_some_and(|now| v["window"] == window(now).to_string())
            }
        })
        && v["urgent"].as_object().is_some_and(|marks| {
            marks.values().all(|m| {
                m.as_object().is_some_and(|obj| obj.len() == 3)
                    && matches!(m["kind"].as_str(), Some("leak" | "main-broken"))
                    && stamp(&m["createdAt"]).is_some()
                    && m.get("window").is_some_and(valid_window)
            })
        })
}

fn load(root: &Path) -> (Value, bool) {
    let empty = json!({"window":null,"calledAt":null,"urgent":{}});
    match data::read_json(root, FILE, empty.clone()) {
        Ok(v) if valid(&v) => (v, false),
        _ => (empty, true),
    }
}

fn save(root: &Path, times: &mut Value, open: &[Value]) -> bool {
    let Some(marks) = times["urgent"].as_object_mut() else {
        return false;
    };
    let oldest = data::now() - chrono::Duration::days(questions::CARRY_DAYS);
    marks.retain(|id, m| {
        stamp(&m["createdAt"]).is_some_and(|t| t >= oldest)
            && open
                .iter()
                .any(|q| q["id"] == id.as_str() && q["createdAt"] == m["createdAt"])
    });
    data::write_json(root, FILE, times).is_ok()
}

fn warning(damaged: bool, saved: bool, add: bool) -> String {
    if !saved {
        let action = if add {
            "show this question to the owner now"
        } else {
            "questions may repeat"
        };
        format!("Could not save {FILE}, {action}.\n")
    } else if damaged {
        format!("Could not read {FILE}, treating all windows as unused.\n")
    } else {
        String::new()
    }
}

/// The add caller still holds today's lock after saving the question.
pub(super) fn mark(root: &Path, q: &Value, kind: &str) -> String {
    let (mut times, damaged) = load(root);
    let id = q["id"].as_str().unwrap_or_default();
    let m = &mut times["urgent"][id];
    if m["createdAt"] != q["createdAt"] || m["kind"] != kind {
        *m = json!({"kind":kind,"createdAt":q["createdAt"],"window":null});
    }
    let saved = questions::open_records(root, data::today())
        .is_ok_and(|open| save(root, &mut times, &open));
    warning(damaged, saved, true)
}

fn urgent<'a>(times: &'a Value, q: &Value) -> Option<&'a Value> {
    let mark = times["urgent"].get(q["id"].as_str()?)?;
    (mark["createdAt"] == q["createdAt"]).then_some(mark)
}

fn legacy() -> bool {
    std::env::var("CAREERBREW_WORK_LEGACY").as_deref() == Ok("1")
}

fn eligible(times: &Value, q: &Value, now: Time) -> bool {
    if legacy() {
        return true;
    }
    let start = window(now);
    if let Some(m) = urgent(times, q) {
        return m["window"] != start.to_string()
            && (m["kind"] == "leak"
                || stamp(&q["createdAt"]).is_some_and(|t| now - t > chrono::Duration::hours(1)));
    }
    // Before 09:00, today's new questions belong to the morning batch.
    times["window"] != start.to_string()
        && q["day"]
            .as_str()
            .is_some_and(|d| d <= start.date().to_string().as_str())
}

pub(super) fn candidates(root: &Path) -> Option<Vec<Value>> {
    let _day = lock(root)?;
    let (times, _) = load(root);
    let mut open = questions::open_records(root, data::today()).ok()?;
    let now = data::now();
    open.retain(|q| eligible(&times, q, now));
    Some(open)
}

/// Re-read after slow probes. Another chat may have claimed this window,
/// closed a question, or replaced its recheck in the meantime.
pub(super) fn claim(
    root: &Path,
    checked: &[Value],
    limit: usize,
    json: bool,
    show: bool,
    terms: &[String],
) -> Option<Outcome> {
    let _day = lock(root)?;
    let now = data::now();
    let (mut times, damaged) = load(root);
    let open = questions::open_records(root, data::today()).ok()?;
    let mut ask = Vec::new();
    let mut agent = Vec::new();
    let mut text = String::new();
    let mut immediate = Vec::new();
    let mut normal = json!({"ask":[]});
    for q in checked {
        if !eligible(&times, q, now)
            || !open.iter().any(|row| {
                row.as_object().is_some_and(|fields| {
                    fields
                        .iter()
                        .all(|(k, v)| k == "age" || q.get(k) == Some(v))
                })
            })
        {
            continue;
        }
        if urgent(&times, q).is_some() {
            times["urgent"][q["id"].as_str()?]["window"] = json!(window(now).to_string());
            immediate.push(q);
        } else {
            normal["ask"].as_array_mut()?.push(q.clone());
        }
    }
    if !legacy() {
        questions::cap(&mut normal, limit);
    }
    let normal = normal["ask"].as_array()?;
    for q in immediate.into_iter().chain(normal) {
        let id = q["id"].as_str()?;
        let needs = q["pick"].as_str().unwrap_or("").is_empty();
        if q["state"] == "agent" {
            agent.push(id);
        }
        if json {
            let mut row = if show {
                q.clone()
            } else {
                questions::public(q)
            };
            if needs {
                row["needs_pick"] = json!(true);
            }
            ask.push(row);
        } else {
            let detail = if show {
                super::super::rust16::question_text(q)?
            } else {
                "  (text hidden)".to_owned()
            };
            let hint = if needs {
                " Write a suggested answer first."
            } else {
                ""
            };
            text.push_str(&say_text(
                &format!(
                    "{id}  {}  {} old [{}]{detail}{hint}",
                    q["step"].as_str()?,
                    q["age"].as_str()?,
                    q["state"].as_str()?
                ),
                terms,
            ));
            ask.push(Value::Null);
        }
    }
    if !normal.is_empty() {
        times["window"] = json!(window(now).to_string());
        times["calledAt"] = json!(now.to_rfc3339());
    }
    let waiting = open.len().saturating_sub(ask.len());
    let mut next = if window(now).hour() == 9 {
        "16:00"
    } else {
        "09:00"
    }
    .to_owned();
    for q in &open {
        if urgent(&times, q).is_some_and(|m| m["kind"] == "main-broken") {
            if let Some(created) = stamp(&q["createdAt"]) {
                let after = created.with_timezone(now.offset()) + chrono::Duration::hours(1);
                if now <= after && window(after) == window(now) {
                    next = format!("{} (main after {})", next, after.format("%H:%M"));
                    break;
                }
            }
        }
    }
    if json {
        text = format!(
            "{}\n",
            json!({"ask":ask,"agent":agent,"waiting":waiting,"next":next})
        );
    } else if ask.is_empty() || waiting > 0 {
        let noun = if waiting == 1 {
            "question"
        } else {
            "questions"
        };
        text.push_str(&format!("{waiting} {noun} waiting until {next}.\n"));
    }
    let mut result = out(text, 0);
    let saved = ask.is_empty() || save(root, &mut times, &open);
    result.stderr = warning(damaged, saved, false);
    Some(result)
}
