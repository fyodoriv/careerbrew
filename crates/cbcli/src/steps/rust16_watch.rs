//! CLI dispatch for a watch pass, a catch-up claim, and the self-rearming loop.

use super::{
    add_team_hours, check_wrap_clock, fail, out, pin_local_clock, read_loop_store, restore_now,
    zone_settings, Value,
};
use crate::args::Parsed;
use crate::steps::rust15::end_first::{clock_end, clock_end_ready, records_readable, Wrap};
use crate::steps::{rust14, rust15, say_text, Ctx};
use crate::Outcome;
use careerbrew_day::meetings::Links;
use careerbrew_workexec::{end, error, now, watch, Result};
use serde_json::json;
use std::collections::BTreeSet;
use std::path::Path;
use std::time::{Duration, Instant};

struct Prepared {
    steps: Vec<Value>,
    skipped: Vec<careerbrew_workday::gate::Skipped>,
    prior: String,
    live: Feed,
    reviews: Option<rust15::ReviewAsks>,
    /// The calendar links this pass looked up: its readiness check and its
    /// end share them.
    links: Links,
    /// Whether the caller receives the pass details.
    deliver: bool,
}

pub(super) const DAMAGED_DAY: &str =
    "a saved day, handoff or session record cannot be read, so restore it from a good backup.";

pub(super) fn schedule(root: &Path, pin: Option<&str>) -> end::Schedule {
    let at = now();
    if pin.is_some_and(|pin| careerbrew_vault::clock::aware_at(pin).is_some()) {
        at.into()
    } else {
        end::Schedule::local(at, careerbrew_tutor::local_zone(root))
    }
}

fn refresh_clock(ctx: &Ctx, pin: Option<&str>) -> Option<()> {
    restore_now(pin);
    // A cycle in a marked debug test home can advance the pinned clock.
    #[cfg(debug_assertions)]
    if std::env::var_os("CAREERBREW_TEST_WATCH_CLOCK").is_some() && ctx.test_owner() {
        if let Ok(value) = std::fs::read_to_string(ctx.root.join("watch-clock")) {
            restore_now(Some(value.trim()));
        }
    }
    pin_local_clock(&ctx.root)
}

fn ended_today(state: &Value) -> bool {
    state["ended"]
        .as_str()
        .is_some_and(|stamp| stamp.starts_with(&now().date_naive().to_string()))
}

/// A damaged record or a special path, refused before the pass writes.
fn refusal(ctx: &Ctx, settings: &Value, pin: Option<&str>, state: &Value) -> Option<&'static str> {
    let odd_passes = state["passes"]
        .as_array()
        .is_some_and(|passes| passes.iter().any(|seconds| !seconds.is_number()));
    let odd_claim = state
        .get("catchup")
        .is_some_and(|claim| careerbrew_projects::truthy(Some(claim)) && !claim.is_object());
    if odd_passes || odd_claim {
        return Some(
            "the saved loop record is damaged, so restore day/loops.json from a good backup.",
        );
    }
    let schedule = schedule(&ctx.root, pin);
    let day = schedule.at.date_naive();
    if records_readable(&ctx.root, day, false) == Some(false) {
        return Some(DAMAGED_DAY);
    }
    // The other two records are read only when a wrap-up is due.
    let due = end::times(&ctx.root, schedule).is_ok_and(|(wrap, _)| schedule.reached(wrap))
        && matches!(end::phase(&ctx.root, schedule), Ok(phase) if !matches!(phase, "held" | "ended"))
        && careerbrew_workexec::day_data(&ctx.root, day)
            .is_ok_and(|data| !careerbrew_projects::truthy(data.get("wrapup")));
    if due && records_readable(&ctx.root, day, true) == Some(false) {
        return Some(DAMAGED_DAY);
    }
    let other_home = |input: &Value| {
        let input = input.as_str().unwrap_or_default();
        ["file:", "repo:"].iter().any(|kind| {
            input
                .strip_prefix(kind)
                .is_some_and(|path| path.starts_with('~') && path != "~" && !path.starts_with("~/"))
        })
    };
    let named = settings["work_steps"].as_array().is_some_and(|steps| {
        steps
            .iter()
            .filter_map(|step| step["watch"].as_array())
            .flatten()
            .any(other_home)
    });
    named.then_some(
        "a watch path uses another account's home folder, so use an absolute path in work_steps.",
    )
}

/// Read all capabilities before the loop record or a catch-up claim can change.
/// None hands over. `Err` is a final refusal.
fn prepare(
    ctx: &Ctx,
    settings: &Value,
    pin: Option<&str>,
) -> Option<std::result::Result<Prepared, Outcome>> {
    let root = ctx.root.as_path();
    let state = read_loop_store(root)?;
    let state = careerbrew_setup::value::from_canon(&state);
    if state["passes"]
        .as_array()
        .is_some_and(|passes| passes.iter().any(|seconds| !seconds.is_number()))
        || state
            .get("catchup")
            .is_some_and(|claim| careerbrew_projects::truthy(Some(claim)) && !claim.is_object())
    {
        return None;
    }
    check_wrap_clock(root, settings, false)?;
    let schedule = schedule(root, pin);
    let at = schedule.at;
    let day = at.date_naive();
    let data = careerbrew_workexec::day_data(root, day).ok()?;
    let phase = end::phase(root, schedule).ok()?;
    let (wrap, close) = end::times(root, schedule).ok()?;
    let mut also_ends = false;
    if !matches!(phase, "held" | "ended") {
        let wrapped = careerbrew_projects::truthy(data.get("wrapup"));
        if schedule.reached(wrap) && !wrapped {
            Wrap::prepare(ctx, at)?;
            // Past the end time the same pass also ends the day.
            also_ends = schedule.reached(close);
        }
    }
    let live = feed(ctx)?;

    let configured = settings.get("work_steps").cloned().unwrap_or(Value::Null);
    let timeout = match settings.get("work_step_timeout") {
        None => 30,
        Some(value) => value.as_i64().filter(|n| (1..=1440).contains(n))?,
    };
    let plugins = rust15::plan_plugins(ctx)?;
    for plugin in &plugins {
        careerbrew_setup::redaction::exec_allowed(plugin)?;
    }
    let sets = rust15::plugin_steps(&plugins);
    let found = careerbrew_workday::steps::declared(root, &configured, &sets, timeout).ok()?;
    // Every refusal check that can run early is here, so the on-call command
    // of the gate starts only for a pass that can run (issue #35).
    let other_home = found.iter().any(|step| {
        step["watch"].as_array().is_some_and(|watches| {
            watches.iter().any(|item| {
                let input = item.as_str().unwrap_or_default();
                ["file:", "repo:"].iter().any(|kind| {
                    input.strip_prefix(kind).is_some_and(|path| {
                        path.starts_with('~') && path != "~" && !path.starts_with("~/")
                    })
                })
            })
        })
    });
    if other_home {
        return None;
    }
    let signin = rust15::signin_failed(root, day)?;
    let mut inputs = careerbrew_day::planner::Inputs::default();
    if let Some(days) = settings.get("work_days") {
        inputs.set_work_days(&careerbrew_setup::value::to_canon(days))?;
    }
    let today = (day - chrono::NaiveDate::default()).num_days();
    let prior = careerbrew_day::planner::iso_day(
        inputs.previous_workdays(today).next().unwrap_or(today - 1),
    );
    // A step of another team or on-call week runs no cycle (issue #35).
    let team = settings.get("selected_team").and_then(Value::as_str);
    let team = team.unwrap_or_default();
    let (found, skipped) = careerbrew_workday::gate::apply(
        root,
        found,
        team,
        &crate::handover::program_started,
        &|| super::super::oncall::pagerduty(root, &plugins),
    )
    .ok()?;
    let mut late = BTreeSet::new();
    if signin {
        for step in &found {
            if step["uses"].as_array()?.iter().any(|value| {
                value
                    .as_str()
                    .is_some_and(|usage| usage.starts_with("browser:"))
            }) {
                late.insert(step["step"].as_str()?.to_owned());
            }
        }
    }
    let (steps, _) = careerbrew_workday::stages::build(&found, &late).ok()?;
    let mut reviews = None;
    for step in &steps {
        if reviews.is_none()
            && step["review_ask_cycle"].is_string()
            && careerbrew_workexec::gate::may_run(root, step["from"].as_str()?).ok()?
        {
            reviews = Some(rust15::ReviewAsks::prepare(ctx)?);
        }
    }
    // Last: this check can refresh a sign-in, so nothing after it may hand over.
    let links = Links::default();
    if also_ends {
        let ready = clock_end_ready(ctx, pages(settings), schedule, links.clone())?;
        if ready.code != 0 {
            return Some(Err(ready));
        }
    }
    Some(Ok(Prepared {
        steps,
        skipped,
        prior,
        live,
        reviews,
        links,
        deliver: false,
    }))
}

fn unavailable() -> careerbrew_workexec::ProjectError {
    error(
        "WatchError",
        "the watch pass needs an unsupported source or clock transition",
    )
}

/// The live feed of one pass: its health when stopped, or a cycle to run.
enum Feed {
    Stopped(Value),
    Running { terms: Vec<String>, show: bool },
}

fn pages(settings: &Value) -> bool {
    settings.get("run_pages").and_then(Value::as_bool) != Some(false)
}

fn health_status(root: &Path) -> Result<&'static str> {
    let health = careerbrew_live::health::snapshot(root).map_err(|_| unavailable())?;
    Ok(if health["status"] == "healthy" {
        "ok"
    } else {
        "failed"
    })
}

/// Read before any write.
fn feed(ctx: &Ctx) -> Option<Feed> {
    let root = ctx.root.as_path();
    let state = careerbrew_live::live::state(root).ok()?;
    if careerbrew_projects::truthy(state.get("running")) {
        let terms = ctx.say_terms()?;
        let show = rust14::live_ready(ctx, &terms, true)?.show;
        return Some(Feed::Running { terms, show });
    }
    Some(Feed::Stopped(json!({"status": health_status(root).ok()?})))
}

/// `watch._live_cycle`: a cycle that fails is a result of the pass.
fn live_result(ctx: &Ctx, feed: Feed) -> Result<Value> {
    let (terms, show) = match feed {
        Feed::Stopped(health) => return Ok(health),
        Feed::Running { terms, show } => (terms, show),
    };
    Ok(match rust14::run_live(ctx, &terms, show) {
        Ok(_) => json!({"status": health_status(&ctx.root)?}),
        Err(error) if error.message.contains("another live cycle") => json!({"status": "skipped"}),
        Err(_) => json!({"status": "failed"}),
    })
}

impl Prepared {
    fn pass(
        self,
        ctx: &Ctx,
        pin: Option<&str>,
        restart: bool,
        archived: &[String],
        min_seconds: i64,
    ) -> Result<Value> {
        let root = ctx.root.as_path();
        let start = Instant::now();
        let started_at = now();
        let mut closed = Vec::new();
        let deliver = self.deliver;
        let skipped: Vec<Value> = self
            .skipped
            .iter()
            .map(|row| json!({"step": row.step, "why": row.why}))
            .collect();
        let mut pass = watch::run_pass_with(
            root,
            || {
                // Under the pass lock, so two passes cannot close one session.
                closed = careerbrew_workday::work_session::close_archived(root, archived)
                    .unwrap_or_else(|_| vec![json!({"id": "", "action": "failed"})]);
                closed.extend(
                    careerbrew_workday::work_session::stuck_always_on(root).unwrap_or_default(),
                );
                rust15::lock_plan_inputs(root, &self.prior).ok_or_else(unavailable)?;
                Ok(watch::PassInputs {
                    steps: &self.steps,
                    live: live_result(ctx, self.live)?,
                })
            },
            &mut || start.elapsed().as_secs_f64(),
            &mut |command, timeout| {
                let pass_pin = careerbrew_vault::clock::read().ok();
                restore_now(pin);
                let got = watch::run_cycle(command, timeout);
                restore_now(pass_pin.as_deref());
                got
            },
            restart,
            watch::PassFinish {
                wall: &mut || {
                    if refresh_clock(ctx, pin).is_some() {
                        return schedule(root, pin);
                    }
                    // A cycle can change the clock settings. Keep its receipt
                    // using the last known clock plus the measured time.
                    let elapsed = chrono::Duration::from_std(start.elapsed()).unwrap_or_default();
                    let at = started_at + elapsed;
                    restore_now(Some(&careerbrew_workexec::iso_auto(&at)));
                    at.into()
                },
                tick: &mut || tick(ctx, pin, &self.links, deliver),
                review: Some(&mut |step, seconds| {
                    self.reviews
                        .as_ref()
                        .is_some_and(|reviews| reviews.run(ctx, step, seconds))
                }),
                min_seconds,
            },
        )?;
        if !closed.is_empty() {
            pass["sessions"] = json!(closed);
        }
        // The reason a step ran no cycle (issue #35).
        if !skipped.is_empty() {
            pass["skipped"] = Value::Array(skipped);
        }
        if !matches!(pass["status"].as_str(), Some("ended" | "skipped")) {
            documents(ctx, deliver && !ctx.owner_in_web_app(), &mut pass);
        }
        Ok(pass)
    }
}

/// The crucial document check of one pass (#33). A pass with nothing to say
/// keeps its earlier shape.
fn documents(ctx: &Ctx, deliver: bool, pass: &mut Value) {
    let terms = ctx.say_terms().unwrap_or_default();
    let hide = |text: &str| say_text(text, &terms).trim_end().to_owned();
    let Some(notices) = super::super::rust24::crucial::check(ctx, deliver) else {
        pass["documents_error"] = json!(
            "crucial documents were not checked: the project records could not be read or saved"
        );
        return;
    };
    let rows: Vec<Value> = notices
        .into_iter()
        .map(|notice| {
            let mut row = json!({
                "project": hide(&notice.project),
                "ref": hide(&notice.reference),
                "state": if notice.why.is_empty() { "changed" } else { "unread" },
                "session": notice.session,
            });
            if !notice.why.is_empty() {
                row["why"] = json!(hide(&notice.why));
            }
            row
        })
        .collect();
    if !rows.is_empty() {
        pass["documents"] = Value::Array(rows);
    }
}

/// A cycle can move the wrap-up or change the clock. Re-read both under the
/// pass lock and finish only the due transition.
fn tick(ctx: &Ctx, pin: Option<&str>, links: &Links, deliver: bool) -> Result<Value> {
    let root = ctx.root.as_path();
    let settings = zone_settings(root).ok_or_else(unavailable)?;
    refresh_clock(ctx, pin).ok_or_else(unavailable)?;
    let schedule = schedule(root, pin);
    let mut hours = settings.clone();
    add_team_hours(ctx, &mut hours).ok_or_else(unavailable)?;
    // Before the wrap-up check: the first afternoon pass holds it.
    // Off by default: a pass without the setting reads no work days.
    let asked = if deliver
        && hours.get("pm_draft_at").is_some()
        && work_day(&hours, schedule.at.date_naive()).ok_or_else(unavailable)?
    {
        end::afternoon(root, schedule)?
    } else {
        None
    };
    let mut wrap = native_tick(
        root,
        schedule,
        |starts| {
            Wrap::prepare(ctx, schedule.at)
                .ok_or_else(unavailable)?
                .start(root, schedule, starts)
        },
        |first| clock_end(ctx, pages(&settings), schedule, links.clone(), first),
    )?;
    if let Some(asked) = asked {
        wrap["pm_draft"] = asked;
    }
    Ok(wrap)
}

/// Whether `day` is one of the owner's work days.
fn work_day(settings: &Value, day: chrono::NaiveDate) -> Option<bool> {
    let mut inputs = careerbrew_day::planner::Inputs::default();
    if let Some(days) = settings.get("work_days") {
        inputs.set_work_days(&careerbrew_setup::value::to_canon(days))?;
    }
    Some(inputs.workday((day - chrono::NaiveDate::default()).num_days()))
}

fn native_tick(
    root: &Path,
    schedule: end::Schedule,
    wrap: impl Fn(chrono::DateTime<chrono::FixedOffset>) -> Result<Option<Value>>,
    finish: impl FnOnce(Option<&dyn Fn() -> bool>) -> Option<Outcome>,
) -> Result<Value> {
    let at = schedule.at;
    match end::tick(root, schedule, true) {
        Err(error) if error.class == "NotPorted" => {}
        result => return result,
    }

    let (starts, ends) = end::times(root, schedule)?;
    if !schedule.reached(ends) {
        return match wrap(starts)? {
            Some(result) => Ok(result),
            None => end::tick(root, schedule, true),
        };
    }

    let day = careerbrew_workexec::day_data(root, at.date_naive())?;
    let needs_wrap = !careerbrew_projects::truthy(day.get("wrapup"));
    let started = std::cell::RefCell::new(None);
    let first = || {
        let result = wrap(starts).ok().flatten();
        let ok = result.is_some();
        *started.borrow_mut() = result;
        ok
    };
    let first: Option<&dyn Fn() -> bool> = needs_wrap.then_some(&first);
    let result = finish(first).ok_or_else(unavailable)?;
    if result.code != 0 {
        if started.borrow().is_none() && end::phase(root, schedule)? == "work" {
            return end::tick(root, schedule, true);
        }
        return Err(unavailable());
    }
    let mut ended = started.into_inner().unwrap_or_else(|| {
        json!({
            "started": false, "reminded": "",
            "wrap_at": careerbrew_workexec::iso_minutes(&starts),
            "end_at": careerbrew_workexec::iso_minutes(&ends),
        })
    });
    ended["phase"] = json!("ended");
    ended["ended"] = json!(true);
    Ok(ended)
}

#[test]
fn a_move_during_the_clock_decision_wins_at_either_claim() {
    use std::process::Command;

    let Some(root) = std::env::var_os("SYNTHETIC_CLOCK_HOME") else {
        let home = tempfile::tempdir().unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .env_clear()
            .env("HOME", home.path())
            .env("CAREERBREW_HOME", home.path())
            .env("SYNTHETIC_CLOCK_HOME", home.path())
            .env("TZ", "UTC")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        return;
    };
    let root = Path::new(&root);
    std::fs::write(root.join(".plaintext"), "").unwrap();
    std::fs::write(
        root.join("settings.yaml"),
        "work_end: '17:30'\nwork_wrap_minutes: 30\n",
    )
    .unwrap();
    let clock = |time| {
        let stamp = format!("2026-11-02T{time}+00:00");
        std::env::set_var("CAREERBREW_NOW", &stamp);
        careerbrew_vault::clock::aware_at(&stamp).unwrap()
    };
    let moved = || {
        end::control(root, "18:15", false).unwrap();
    };
    let at = clock("17:00:00");
    let wrap = native_tick(
        root,
        at.into(),
        |starts| {
            moved();
            assert!(!end::save_wrap(root, at, starts, None).unwrap());
            Ok(None)
        },
        |_| panic!("the work day has not reached its end"),
    )
    .unwrap();
    assert_eq!(wrap["phase"], "work");
    assert_eq!(wrap["started"], false);
    assert!(careerbrew_workexec::day_data(root, at.date_naive())
        .unwrap()
        .get("wrapup")
        .is_none());

    end::control(root, "17:00", false).unwrap();
    assert!(end::save_wrap(root, at, at, None).unwrap());
    let at = clock("17:30:00");
    let ending = native_tick(
        root,
        at.into(),
        |_| panic!("the wrap was already saved"),
        |first| {
            assert!(first.is_none());
            moved();
            assert!(!end::claim_clock_end(root, at).unwrap());
            Some(fail("the old clock claim lost", "US-59"))
        },
    )
    .unwrap();
    assert_eq!(ending["phase"], "work");
    assert_eq!(ending["ended"], false);
    assert!(careerbrew_workexec::day_data(root, at.date_naive())
        .unwrap()
        .get("end")
        .is_none());
}

pub(super) fn run(
    args: &Parsed,
    ctx: &Ctx,
    terms: &[String],
    settings: &Value,
    pin: Option<&str>,
) -> Option<Outcome> {
    let root = ctx.root.as_path();
    let action = args.text("action")?;
    let state = careerbrew_setup::value::from_canon(&read_loop_store(root)?);
    let resumed = (action == "run").then(resume_count).flatten();
    // A fresh run clears the old stop in run_from. A resume must honor it
    // before clock_end_ready can look up a calendar link.
    if action == "run" && ended_today(&state) {
        if let Some(count) = resumed {
            return Some(render(action, args.flag("json"), &json!(count), terms));
        }
    }
    if let Some(message) = refusal(ctx, settings, pin, &state) {
        let failed = fail(message, "US-103");
        return Some(out(say_text(failed.stdout.trim_end(), terms), 2));
    }
    let mut prepared = match prepare(ctx, settings, pin)? {
        Ok(prepared) => prepared,
        Err(stop) => return Some(stop),
    };
    let archived = args.list("archived");
    // A run prints only its count, and a catch-up without `--json` only its
    // status, so their notices wait for a pass that the agent reads.
    prepared.deliver = action == "pass" || (action == "catch-up" && args.flag("json"));
    // `pass` and `catch-up` wake an agent up; `run` waits by itself (#57).
    let agent_min = settings
        .get("work_loop_min_seconds")
        .and_then(Value::as_i64)
        .unwrap_or(watch::AGENT_MIN_SECONDS);
    let own_min = watch::MIN_SECONDS;
    let result = match action {
        "pass" => prepared.pass(ctx, pin, true, archived, agent_min),
        "catch-up" => watch::catch_up_at(root, schedule(root, pin), || {
            prepared.pass(ctx, pin, false, archived, agent_min)
        }),
        "run" => {
            let mut first = Some(prepared);
            watch::run_from(
                root,
                resumed,
                |_| {
                    // Keep the first pass's calendar links from the readiness check.
                    if let Some(next) = first.take() {
                        return next.pass(ctx, pin, false, archived, own_min);
                    }
                    restore_now(pin);
                    let mut settings = zone_settings(root)
                        .filter(|_| pin_local_clock(root).is_some())
                        .ok_or_else(unavailable)?;
                    if ended_today(&watch::load(root)?) {
                        return Ok(json!({"status": "ended"}));
                    }
                    add_team_hours(ctx, &mut settings).ok_or_else(unavailable)?;
                    match prepare(ctx, &settings, pin) {
                        Some(Ok(next)) => next.pass(ctx, pin, false, archived, own_min),
                        Some(Err(_)) | None => Err(unavailable()),
                    }
                },
                |seconds| {
                    // In a marked debug home let the observer advance the
                    // loop only after it has seen the completed pass.
                    #[cfg(debug_assertions)]
                    if std::env::var("CAREERBREW_TEST_WATCH_CLOCK").as_deref() == Ok("step")
                        && ctx.test_owner()
                    {
                        use std::io::Write;
                        let mut output = std::io::stdout().lock();
                        writeln!(output, "watch waiting")?;
                        output.flush()?;
                        let mut line = String::new();
                        std::io::stdin().read_line(&mut line)?;
                        return if line == "next\n" {
                            Ok(())
                        } else {
                            Err(unavailable())
                        };
                    }
                    std::thread::sleep(Duration::from_secs(seconds));
                    Ok(())
                },
                None,
            )
            .map(|count| json!(count))
        }
        _ => return None,
    };

    // An execution error is final once a pass has started.
    Some(match result {
        Ok(result) => render(action, args.flag("json"), &result, terms),
        Err(_) => out(
            say_text(
                fail("could not complete the native watch loop", "US-103")
                    .stdout
                    .trim_end(),
                terms,
            ),
            2,
        ),
    })
}

fn resume_count() -> Option<usize> {
    const KEY: &str = "CAREERBREW_WATCH_RESUME_COUNT";
    let count = std::env::var(KEY).ok()?;
    std::env::remove_var(KEY);
    count.parse().ok()
}

fn render(action: &str, json: bool, result: &Value, terms: &[String]) -> Outcome {
    let pass = if action == "catch-up" {
        &result["pass"]
    } else {
        result
    };
    let code = i32::from(pass["status"] == "failed");
    let status = result["status"].as_str().unwrap_or_default();
    let single = |text: &str| out(say_text(text, terms), code);
    match action {
        "run" => single(&format!("watch loop ended after {result} pass(es)")),
        "catch-up" if !json => single(&format!(
            "turn-start catch-up: {status} (late by more than 5 min)"
        )),
        "catch-up" => {
            let mut output = ordered(result, &["status", "due"]);
            if !pass.is_null() {
                output.pop();
                output.push_str(&format!(", \"pass\": {}}}", pass_json(pass)));
            }
            out(format!("{output}\n"), code)
        }
        _ if json => out(format!("{}\n", pass_json(pass)), code),
        _ if status == "skipped" => {
            single("skipped: previous cycle running (it re-arms itself; nothing to do)")
        }
        _ => out(pass_text(pass, terms), code),
    }
}

fn pass_text(pass: &Value, terms: &[String]) -> String {
    let live = pass["live"]["status"].as_str().unwrap_or_default();
    let mut output = say_text(&format!("  live feed: {live}"), terms);
    let mut push = |line: &str| output.push_str(&say_text(line, terms));
    let steps = pass["steps"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut failed = usize::from(live == "failed");
    for step in steps {
        let state = step["result"].as_str().unwrap_or_default();
        let why = step["why"].as_str().unwrap_or_default();
        let why = if why.is_empty() {
            String::new()
        } else {
            format!(": {why}")
        };
        let name = step["step"].as_str().unwrap_or_default();
        push(&format!("  {name} {state}{why}"));
        failed += usize::from(state == "failed");
    }
    for row in pass["skipped"].as_array().into_iter().flatten() {
        let step = row["step"].as_str().unwrap_or_default();
        let why = row["why"].as_str().unwrap_or_default();
        push(&format!("  skipped {step}: {why}"));
    }
    for row in pass["documents"].as_array().into_iter().flatten() {
        let text = |key: &str| row[key].as_str().unwrap_or_default().to_owned();
        let (project, reference) = (text("project"), text("ref"));
        push(&match (text("state").as_str(), row["session"].as_str()) {
            ("unread", _) => format!(
                "  crucial doc unread: {project} {reference}: {}",
                text("why")
            ),
            (_, Some(id)) => format!(
                "  crucial doc changed: {project} {reference}; tell session {id} once to read the new version"
            ),
            (_, None) => format!(
                "  crucial doc changed: {project} {reference}; added to the project's updates"
            ),
        });
    }
    if let Some(why) = pass["documents_error"].as_str() {
        push(&format!("  {why}"));
    }
    if let Some(stale) = pass["stale"].as_array() {
        for step in stale {
            let id = step["id"].as_str().unwrap_or_default();
            let kind = step["kind"].as_str().unwrap_or_default();
            push(&format!("  survived an earlier day: {id} ({kind}); stop it, then careerbrew day loop stop --id {id}"));
        }
    }
    let time = |value: &Value| {
        value
            .as_str()
            .and_then(|s| s.get(11..16))
            .unwrap_or_default()
            .to_owned()
    };
    let wrap = &pass["wrap_up"];
    if wrap["ended"] == true {
        push(&format!(
            "  end of day by clock ({}): PM draft ready on the Dashboard (careerbrew open --view dashboard); handoff written; careerbrew's loops stopped (careerbrew day loop end lists the rest)",
            time(&wrap["end_at"])
        ));
    } else if wrap["phase"] == "wrap-up" {
        let reminder = if wrap["started"] == true {
            format!(
                " (reminder: {})",
                wrap["reminded"].as_str().unwrap_or_default()
            )
        } else {
            String::new()
        };
        push(&format!(
            "  wrap-up since {}{reminder}: the loops keep running; tomorrow's handoff: careerbrew day handoff show --today; end the day: careerbrew day end (it ends by itself at {})",
            time(&wrap["wrap_at"]), time(&wrap["end_at"])
        ));
    }
    let afternoon = &wrap["pm_draft"];
    if afternoon["ask"] == true {
        // A wrap time the user chose still ends the day by the clock.
        let hold = if afternoon["held"] == true {
            " wrap-up held until careerbrew day end;"
        } else {
            ""
        };
        push(&format!(
            "  afternoon update since {}: ask the user once, then run careerbrew day send --sources and refresh the draft;{hold} nothing is sent",
            time(&afternoon["since"])
        ));
    } else if afternoon.is_object() {
        push("  afternoon update: keep the draft current from careerbrew day send --sources; do not ask again");
        if afternoon["held"] == true {
            // An ask with no answer must stay in view.
            push("  wrap-up held: no handoff for tomorrow until careerbrew day end");
        }
    }
    let seconds = pass["seconds"].as_f64().unwrap_or_default();
    for session in pass["sessions"].as_array().into_iter().flatten() {
        let id = session["id"].as_str().unwrap_or_default();
        push(&match session["action"].as_str().unwrap_or_default() {
            "ended" => format!("  session {id} was archived: handoff saved, then ended"),
            "asked" => format!(
                "  session {id} was archived with no report: its question is in the batched ask"
            ),
            "stuck" => format!("  session {id} is always on and stuck (no sign of life for over {} minutes): send it one message to run a full pass and re-arm its watch; if it cannot respond, write its handoff, end it and open it again", 2 * careerbrew_sessions::sessions::HEARTBEAT_MINUTES),
            _ => format!(
                "  session {id} is archived and still open: check careerbrew work session list"
            ),
        });
    }
    let pace = if pass["floored"] == true {
        "the lower limit for an agent: work_loop_min_seconds".to_owned()
    } else {
        format!("{} x the median pass", watch::FACTOR)
    };
    push(&format!(
        "watch pass: {} step cycle(s), {failed} failed, {seconds} s; next pass at {} (every {} s, {pace})",
        steps.len(), time(&pass["next_at"]), pass["interval"]
    ));
    output
}

/// Python prints these objects in insertion order, with the public live
/// status last. Only the health status may leave the live-feed record.
fn pass_json(pass: &Value) -> String {
    let mut fields = vec![format!("\"status\": {}", value_json(&pass["status"]))];
    for key in [
        "reason",
        "seconds",
        "interval",
        "next_at",
        "steps",
        "skipped",
        "stale",
        "phase",
        "wrap_up",
        "sessions",
        "documents",
        "documents_error",
    ] {
        let Some(value) = pass.get(key) else { continue };
        let text = match key {
            "steps" => format!(
                "[{}]",
                value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|row| ordered(row, &["step", "result", "why"]))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            "skipped" => format!(
                "[{}]",
                value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|row| ordered(row, &["step", "why"]))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            "sessions" => format!(
                "[{}]",
                value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|row| ordered(row, &["id", "action"]))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            "documents" => format!(
                "[{}]",
                value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|row| ordered(row, &["project", "ref", "state", "session", "why"]))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            "wrap_up" => ordered(
                value,
                &[
                    "phase", "wrap_at", "end_at", "started", "reminded", "ended", "sessions",
                    "handoff", "pm_draft",
                ],
            ),
            _ => value_json(value),
        };
        fields.push(format!("\"{key}\": {text}"));
    }
    fields.push(format!(
        "\"live\": {{\"status\": {}}}",
        value_json(&json!(pass["live"]["status"].as_str().unwrap_or_default()))
    ));
    format!("{{{}}}", fields.join(", "))
}

fn ordered(value: &Value, keys: &[&str]) -> String {
    let fields = keys
        .iter()
        .filter_map(|key| {
            let field = value.get(key)?;
            let rendered = if *key == "handoff" {
                ordered(field, &["prs", "questions", "other"])
            } else {
                value_json(field)
            };
            Some(format!("\"{key}\": {rendered}"))
        })
        .collect::<Vec<_>>();
    format!("{{{}}}", fields.join(", "))
}

fn value_json(value: &Value) -> String {
    let mut output = String::new();
    super::canon_json(&careerbrew_setup::value::to_canon(value), &mut output)
        .expect("JSON values serialize");
    output
}
