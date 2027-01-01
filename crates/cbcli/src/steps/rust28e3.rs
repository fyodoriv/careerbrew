//! Native CLI handler owned by `rust-28e3` (see `steps/mod.rs`):
//! `metrics weekly`, with and without `--dry-run`.
//!
//! Python's `cmd_metrics_weekly` (`src/careerbrew/cli.py`),
//! `metrics_share.collect` and `review.run` (`src/careerbrew/review.py`) are
//! the reference. A run measures the outcome metrics in `config/goals.yaml`
//! from job, tutor, interview, evidence and day data, appends one row to
//! `review.jsonl` (sealed when encryption is on), creates the random
//! machine id in `metrics-share.json` on the first run, and prints the
//! numbers-only payload (or writes it to the metrics folder when sharing is
//! on and `--dry-run` is not given). On a corporate machine the payload also
//! counts the readiness rows.
//!
//! A damaged file or a setting the handler cannot follow stops the run with
//! `WEEKLY_REFUSED` before the first write.
use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_career::ranking::own_prep;
use careerbrew_reports::review::{
    get, goals, iso, need_number, number, or_empty_map, plain_map, py_sum, round, str_of, Clock,
    Iso, Num, Pairs, Reader,
};
use careerbrew_reports::run::{evaluate, preflight, record, review_evidence_error};
use careerbrew_reports::stories::{done_tasks, plan_files, watch_history};
use careerbrew_vault::atomic::StoreError;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use careerbrew_vault::transfer::Context;
use chrono::{Datelike, Duration, NaiveDate};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust28e3.rs`.
pub const COMMANDS: &[&str] = &["metrics.weekly"];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-28e3",
    commands: COMMANDS,
    run,
};

/// The sentence for a home the report cannot be built from.
pub const WEEKLY_REFUSED: &str = "The weekly metrics cannot be built, so check settings.yaml, metrics-share.json and the other data files with careerbrew data show, and keep CAREERBREW_METRICS_DIR a full folder path outside the protected folders of the data folder.";

/// Runs one of `COMMANDS`.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if name != "metrics.weekly" {
        return None;
    }
    ctx.root
        .is_absolute()
        .then(|| weekly(args, ctx))
        .flatten()
        .or_else(|| {
            Some(Outcome {
                stdout: format!("error: {WEEKLY_REFUSED}\n"),
                stderr: String::new(),
                code: 1,
                emit_event: true,
            })
        })
}

fn vault_context() -> Option<Context> {
    if std::env::var("HOME").map_or(true, |home| home.is_empty()) {
        return None;
    }
    if let Ok(key) = std::env::var("CAREERBREW_KEY_FILE") {
        if key.starts_with('~') && key != "~" && !key.starts_with("~/") {
            return None;
        }
    }
    Context::from_env().ok()
}

/// The repo whose `config/goals.yaml` and `.metrics/events.jsonl` Python
/// reads (`paths.REPO_ROOT`).
fn repo_root() -> Option<PathBuf> {
    match std::env::var("CAREERBREW_NATIVE_REPO") {
        Ok(repo) if repo.starts_with('/') => Some(PathBuf::from(repo)),
        Ok(_) => None,
        Err(_) => Some(careerbrew_vault::checkout::program()),
    }
}

/// The exception `review.measure` is sure to raise on the tutor stamps: a
/// stamp with no digit does not parse (ValueError), and a stamp with no zone
/// does not compare with the aware clock (TypeError). Evidence with no
/// times raises ValueError and a local time raises TypeError. None refuses: any other input the review
/// reads must be a served form, and only one kind may occur.
fn review_error(r: &Reader, vault: &Context, clock: &Clock, repo: &Path) -> Option<&'static str> {
    goals(r, repo)?;
    let attempts = r.rows(&r.path("tutor/attempts.jsonl"))?;
    for attempt in &attempts {
        str_of(attempt, "item")?;
        need_number(get(attempt, "score"))?;
    }
    let reviews = r.rows(&r.path("tutor/card-reviews.jsonl"))?;
    let (mut unparsed, mut naive) = (false, false);
    for row in attempts.iter().chain(&reviews) {
        let at = str_of(row, "at")?;
        if !at.bytes().any(|byte| byte.is_ascii_digit()) {
            unparsed = true;
            continue;
        }
        match iso(at).ok()?? {
            Iso::Aware(_) => {}
            Iso::Naive(_) => naive = true,
        }
    }
    match (unparsed, naive) {
        (true, false) => Some("ValueError"),
        (false, true) => Some("TypeError"),
        (false, false) => review_evidence_error(r, vault, clock, repo),
        _ => None,
    }
}

/// `review.run()`: the KEEP share of rows with a value, after appending the
/// review row and emitting `review.run`.
fn review(
    r: &Reader,
    vault: &Context,
    clock: &Clock,
    repo: &Path,
    effects: bool,
) -> Option<Option<Num>> {
    // A call with no effects only checks the inputs, so it starts no program.
    let read = if effects { evaluate } else { preflight };
    let Some(review) = read(r, vault, clock, repo) else {
        // Left out only where Python leaves it out; any other input stops.
        let error = review_error(r, vault, clock, repo)?;
        if effects {
            careerbrew_tutor::emit(
                &r.root,
                "metrics.weekly.skip",
                vec![
                    ("source_kind", Canon::Str("review".into())),
                    ("error", Canon::Str(error.into())),
                ],
            )
            .ok()?;
        }
        return Some(None);
    };
    if effects {
        record(r, clock, &review)?;
    }
    let with_value = review.rows.iter().filter(|row| row.value.is_some());
    let keep = with_value
        .clone()
        .filter(|row| row.status == "KEEP")
        .count();
    let all = with_value.count();
    Some((all > 0).then(|| Num::Float(round(keep as f64 / all as f64, 3))))
}

/// `metrics_share._machine_id()`: Python makes 16 random hex digits.
/// Without effects a missing id reads as a placeholder and nothing is
/// written.
fn machine_id(r: &Reader, effects: bool) -> Option<String> {
    let path = r.path("metrics-share.json");
    if !path.exists() {
        if !effects {
            return Some(String::new());
        }
        let id = careerbrew_day::token_hex16().ok()?[..16].to_owned();
        let data = Canon::Map(vec![(
            Canon::Str("machine_id".into()),
            Canon::Str(id.clone()),
        )]);
        r.store.write_json(&path, &data).ok()?;
        return Some(id);
    }
    let data = or_empty_map(r.json(&path, Canon::Map(Vec::new()))?)?;
    match get(&data, "machine_id") {
        Some(Canon::Str(id)) if !id.is_empty() && id.chars().all(|c| (' '..='~').contains(&c)) => {
            Some(id.clone())
        }
        _ => None,
    }
}

/// One weekly invocation. A real export must also count any review
/// event appended by the first collection. Only read the new tail.
#[derive(Default)]
struct Sessions {
    offset: u64,
    days: std::collections::BTreeSet<NaiveDate>,
}

/// `metrics_share.collect()` for this week; the metrics in key order.
/// Without effects it only checks that every input is served: no row, no
/// event, no machine id is written, so a refusal leaves nothing behind.
fn collect(
    r: &Reader,
    vault: &Context,
    clock: &Clock,
    repo: &Path,
    ctx: &Ctx,
    effects: bool,
    sessions: &mut Sessions,
) -> Option<(String, Vec<(&'static str, Num)>)> {
    let day = clock.date();
    let start = day - Duration::days(i64::from(day.weekday().num_days_from_monday()));
    let end = start + Duration::days(7);
    let in_week = |text: &str| -> Option<Option<NaiveDate>> {
        Some(
            clock
                .local_day(text)
                .ok()?
                .filter(|d| start <= *d && *d < end),
        )
    };
    let stamp = |row: &Pairs, key: &str| -> Option<String> {
        match get(row, key) {
            None => Some(String::new()),
            Some(Canon::Str(text)) => Some(text.clone()),
            Some(_) => None,
        }
    };
    let mut m: Vec<(&'static str, Num)> = Vec::new();
    sessions.offset = r.visit_events(sessions.offset, |row| {
        if let Some(d) = in_week(&stamp(row, "ts")?)? {
            sessions.days.insert(d);
        }
        Some(())
    })?;
    m.push(("sessions", Num::Int(sessions.days.len() as i64)));
    if let Some(share) = review(r, vault, clock, repo, effects)? {
        m.push(("keep_share", share));
    }
    let mut coverage = None;
    for row in r.rows(&r.path("metrics.jsonl"))? {
        if matches!(get(&row, "metric"), Some(Canon::Str(m)) if m == "promo_coverage") {
            if let Some(value) = get(&row, "value") {
                if let Some(n) = number(value).ok()? {
                    coverage = Some(n.f());
                }
            }
        }
    }
    if let Some(value) = coverage {
        m.push(("promo_coverage", Num::Float(value)));
    }
    let mut items = 0_i64;
    for row in r.rows(&r.path("work/evidence.jsonl"))? {
        items += i64::from(in_week(&stamp(&row, "at")?)?.is_some());
    }
    m.push(("evidence_items", Num::Int(items)));
    let (lo, hi) = (start.to_string(), end.to_string());
    let plans: Vec<_> = plan_files(r)?
        .into_iter()
        .filter(|(stem, _)| lo <= *stem && *stem < hi)
        .collect();
    m.push(("day_plans", Num::Int(plans.len() as i64)));
    let mut planned: Vec<String> = Vec::new();
    for (_, path) in &plans {
        let data = or_empty_map(r.json(path, Canon::Map(Vec::new()))?)?;
        let schedule = match get(&data, "schedule") {
            None => Vec::new(),
            Some(Canon::List(items)) => items.clone(),
            Some(_) => return None,
        };
        for item in &schedule {
            let task = str_of(plain_map(item)?, "task")?;
            if !own_prep(task) && !planned.iter().any(|p| p == task) {
                planned.push(task.to_owned());
            }
        }
    }
    if !planned.is_empty() {
        let done = done_tasks(r, clock)?;
        let hits = planned
            .iter()
            .filter(|p| done.iter().any(|(id, _)| id == *p))
            .count();
        m.push((
            "planned_done_share",
            Num::Float(round(hits as f64 / planned.len() as f64, 3)),
        ));
    }
    let mut cpu: Vec<f64> = watch_history(r)?.iter().map(|n| n.f()).collect();
    if !cpu.is_empty() {
        cpu.sort_by(f64::total_cmp);
        let index = ((0.95 * cpu.len() as f64).ceil() as usize).max(1) - 1;
        m.push(("watcher_cpu_p95_ms", Num::Float(cpu[index])));
    }
    let gate = repo.join(".metrics/events.jsonl");
    let mut seconds = Vec::new();
    let mut runs = 0_i64;
    for row in r.rows(&gate)? {
        if !matches!(get(&row, "event"), Some(Canon::Str(e)) if e == "check.step") {
            continue;
        }
        let Some(value) = get(&row, "seconds") else {
            continue;
        };
        let Some(n) = number(value).ok()? else {
            continue;
        };
        if in_week(&stamp(&row, "ts")?)?.is_some() {
            seconds.push(Num::Float(n.f()));
            runs += i64::from(matches!(get(&row, "name"), Some(Canon::Str(n)) if n == "docs"));
        }
    }
    if runs > 0 {
        m.push((
            "gate_seconds_avg",
            Num::Float(round(py_sum(&seconds).f() / runs as f64, 1)),
        ));
    }
    if careerbrew_setup::machine::role().ok()? == "corporate" {
        let facts = super::machine_facts::readiness(ctx)?;
        let mut rows = careerbrew_setup::machine::readiness_rows(&facts);
        rows.extend(super::machine_facts::native_problem());
        let passed = rows
            .iter()
            .filter(|row| row.get("ok").and_then(serde_json::Value::as_bool) == Some(true))
            .count();
        m.push(("readiness_passed", Num::Int(passed as i64)));
        m.push(("readiness_total", Num::Int(rows.len() as i64)));
    }
    if effects {
        // Python's `paths.sub` makes each folder it names.
        for folder in ["day", "prep", "tutor", "work"] {
            std::fs::create_dir_all(r.path(folder)).ok()?;
        }
    }
    let id = machine_id(r, effects)?;
    m.sort_by(|a, b| a.0.cmp(b.0));
    Some((id, m))
}

/// `json.dumps(payload, indent=1, sort_keys=True)`.
fn payload_text(id: &str, week: &str, metrics: &[(&str, Num)]) -> String {
    let id = serde_json::Value::String(id.to_owned());
    let mut out = format!("{{\n \"machine_id\": {id},\n \"metrics\": {{\n");
    let lines: Vec<String> = metrics
        .iter()
        .map(|(k, v)| format!("  \"{k}\": {}", v.text()))
        .collect();
    out.push_str(&lines.join(",\n"));
    out.push_str(&format!(
        "\n }},\n \"tool\": \"careerbrew\",\n \"version\": \"{}\",\n \"week\": \"{week}\"\n}}",
        crate::events::version()
    ));
    out
}

/// `metrics_share.out_dir()`, spelled as `pathlib` prints it. None for a
/// relative path or another user's home.
fn out_dir() -> Option<String> {
    let dir = match std::env::var("CAREERBREW_METRICS_DIR") {
        Ok(dir) if !dir.is_empty() => {
            if let Some(rest) = dir.strip_prefix("~/") {
                format!("{}/{rest}", std::env::var("HOME").ok()?)
            } else if dir.starts_with('~') {
                return None;
            } else {
                dir
            }
        }
        _ => format!(
            "{}/.local/share/careerbrew/metrics",
            std::env::var("HOME").ok()?
        ),
    };
    let full = dir.starts_with('/') && !dir.chars().any(char::is_control);
    // `components` drops doubled and trailing slashes and "." parts, as `pathlib` does.
    let spelled: PathBuf = Path::new(&dir).components().collect();
    let spelled = spelled.to_str()?;
    (full && !spelled.split('/').any(|part| part == "..")).then(|| spelled.to_owned())
}

/// Python refuses only a file it would encrypt (`vault.sealable`): `plugins/`,
/// `out/` and the other plaintext folders of the data folder take the file.
fn stays_plain(dir: &Path, name: &str, root: &Path) -> bool {
    let (Some(full), Ok(real)) = (super::rust28c_policy::resolved(dir), root.canonicalize()) else {
        return false;
    };
    let no_key = |_| Err(StoreError::NoKey);
    !Store::new(&real, true, &no_key).sealable(&full.join(name))
}

fn folder_or_none(dir: &Path) -> bool {
    dir.try_exists().is_ok_and(|exists| !exists || dir.is_dir())
}

/// A link at the output is followed here, and the writer replaces the link.
fn safe_destination(dir: &Path, name: &str, root: &Path) -> bool {
    stays_plain(dir, name, root) && folder_or_none(dir)
}

/// An output link that leads to a protected record.
fn protected_link(dir: &Path, name: &str, root: &Path) -> bool {
    dir.join(name).is_symlink() && folder_or_none(dir) && !stays_plain(dir, name, root)
}

/// The real export folder, made if it is missing. It refuses a sealed place
/// again, because a link can change while the numbers are collected.
pub fn export_parent(dir: &Path, name: &str, root: &Path) -> io::Result<PathBuf> {
    if !safe_destination(dir, name, root) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    std::fs::create_dir_all(dir)?;
    dir.canonicalize()
}

/// Checks the destination and the numbers-only payload before replacing the file.
pub fn write_private_export(parent: &Path, name: &str, root: &Path, text: &str) -> io::Result<()> {
    if !safe_destination(parent, name, root) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let payload: serde_json::Value = serde_json::from_str(text)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let keys = ["machine_id", "metrics", "tool", "version", "week"];
    if !payload.as_object().is_some_and(|fields| {
        fields.len() == keys.len() && keys.iter().all(|key| fields.contains_key(*key))
    }) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "weekly metrics keys must match the export schema",
        ));
    }
    if !payload["metrics"]
        .as_object()
        .is_some_and(|metrics| metrics.values().all(serde_json::Value::is_number))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "weekly metrics must contain only numbers",
        ));
    }
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    writeln!(temporary, "{text}")?;
    temporary
        .persist(parent.join(name))
        .map_err(|error| error.error)?;
    Ok(())
}

/// `metrics_share.allowed`: a plugin policy can forbid sharing.
fn forbidden() -> Option<bool> {
    let found = careerbrew_setup::plugins::installed()
        .ok()?
        .iter()
        .any(|plugin| {
            plugin
                .manifest
                .get("policy")
                .and_then(|policy| policy.get("metrics_share"))
                .and_then(|value| value.as_bool())
                == Some(false)
        });
    Some(found)
}

/// Only a saved boolean can authorize the export.
fn opted_in(vault: &Context, ctx: &Ctx) -> Option<bool> {
    let settings = or_empty_map(
        vault
            .store()
            .read_yaml(
                &ctx.root.join("settings.yaml"),
                Canon::Map(Vec::new()),
                true,
            )
            .ok()?,
    )?;
    Some(careerbrew_vault::settings::saved_opt_in(
        "metrics_share",
        get(&settings, "metrics_share"),
    ))
}

/// `metrics_share.week_of`.
fn week_of(day: NaiveDate) -> String {
    format!("{}-W{:02}", day.iso_week().year(), day.iso_week().week())
}

/// The week's file a watch turn owes: its folder, name and week.
struct Owed {
    dir: String,
    name: String,
    week: String,
}

/// `metrics_share.maybe_write` up to the write. `Some(None)`: off, forbidden
/// or already written. None: a setting, folder or record Python handles.
fn owed(ctx: &Ctx, vault: &Context) -> Option<Option<Owed>> {
    if !opted_in(vault, ctx)? || forbidden()? {
        return Some(None);
    }
    let week = week_of(Clock::now(&ctx.root)?.date());
    let name = format!("weekly-{week}.json");
    let dir =
        out_dir().or_else(|| crate::handover::watch_blame("Cannot use the metrics folder"))?;
    if Path::new(&dir).join(&name).exists() {
        return Some(None);
    }
    safe_destination(Path::new(&dir), &name, &ctx.root).then_some(Some(Owed { dir, name, week }))
}

/// Read before a watch turn writes: whether it can write the week's file.
pub(super) fn watch_weekly_readable(ctx: &Ctx) -> bool {
    let check = || {
        let vault = vault_context()?;
        if owed(ctx, &vault)?.is_some() {
            let reader = Reader {
                store: vault.store(),
                root: ctx.root.clone(),
            };
            let clock = Clock::now(&ctx.root)?;
            collect(
                &reader,
                &vault,
                &clock,
                &repo_root()?,
                ctx,
                false,
                &mut Sessions::default(),
            )?;
        }
        Some(())
    };
    check().is_some()
}

/// The watcher's `metrics` rebuild step. None: the step failed.
pub(super) fn watch_weekly(ctx: &Ctx) -> Option<()> {
    let vault = vault_context()?;
    let Some(owed) = owed(ctx, &vault)? else {
        return Some(());
    };
    let reader = Reader {
        store: vault.store(),
        root: ctx.root.clone(),
    };
    let clock = Clock::now(&ctx.root)?;
    let (id, metrics) = collect(
        &reader,
        &vault,
        &clock,
        &repo_root()?,
        ctx,
        true,
        &mut Sessions::default(),
    )?;
    let text = payload_text(&id, &owed.week, &metrics);
    let parent = export_parent(Path::new(&owed.dir), &owed.name, &ctx.root).ok()?;
    write_private_export(&parent, &owed.name, &ctx.root, &text).ok()?;
    wrote(ctx, metrics.len())
}

fn wrote(ctx: &Ctx, items: usize) -> Option<()> {
    careerbrew_tutor::emit(
        &ctx.root,
        "metrics.weekly",
        vec![
            ("status", Canon::Str("ok".into())),
            ("items", Canon::Int((items as i64).into())),
        ],
    )
    .ok()
}

fn weekly(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let vault = vault_context()?;
    let repo = repo_root()?;
    let forbidden = forbidden()?;
    let on = opted_in(&vault, ctx)? && !forbidden;
    let clock = Clock::now(&ctx.root)?;
    let week = week_of(clock.date());
    let dry = args.flag("dry_run");
    let name = format!("weekly-{week}.json");
    let target = if dry || !on {
        None
    } else {
        let dir = out_dir()?;
        let out = Path::new(&dir);
        if !safe_destination(out, &name, &ctx.root) && !protected_link(out, &name, &ctx.root) {
            return None;
        }
        Some(dir)
    };
    let note = match &target {
        Some(dir) => format!("wrote {dir}/{name}"),
        None if forbidden => "metrics sharing is a plugin policy forbids sharing metrics on this machine; nothing written".to_owned(),
        None if on => "dry run: nothing written".to_owned(),
        None => "metrics sharing is off (opt in: careerbrew config set metrics_share true); nothing written".to_owned(),
    };
    let terms = careerbrew_feed::sources::redaction_terms(&ctx.root).ok()?;
    // `say`: the one closing line is redacted.
    let note = super::say_text(&note, &terms);
    let reader = Reader {
        store: vault.store(),
        root: ctx.root.clone(),
    };
    let mut sessions = Sessions::default();
    // A check pass first: a refusal must come before any write.
    collect(&reader, &vault, &clock, &repo, ctx, false, &mut sessions)?;
    let (id, metrics) = collect(&reader, &vault, &clock, &repo, ctx, true, &mut sessions)?;
    let text = payload_text(&id, &week, &metrics);
    let stdout = match target {
        None => format!("{text}\n{note}"),
        Some(dir) if protected_link(Path::new(&dir), &name, &ctx.root) => {
            // Python refuses it before `write()` collects again.
            let refusal = "metrics output cannot be in a protected data root folder (fix: choose a folder outside the data root)";
            return Some(super::rust14::cli_error(
                ctx,
                "metrics.weekly",
                "shareerror",
                super::say_text(refusal, &terms).trim_end_matches('\n'),
            ));
        }
        Some(dir) => {
            // `write()` collects again: a second review row and event.
            let (id, metrics) = collect(&reader, &vault, &clock, &repo, ctx, true, &mut sessions)?;
            let text = payload_text(&id, &week, &metrics);
            let written = export_parent(Path::new(&dir), &name, &ctx.root)
                .and_then(|parent| write_private_export(&parent, &name, &ctx.root, &text));
            if written.is_err() {
                return Some(Outcome {
                    stdout: "error: could not write weekly metrics to a safe export folder\n"
                        .into(),
                    stderr: String::new(),
                    code: 2,
                    emit_event: true,
                });
            }
            wrote(ctx, metrics.len())?;
            note
        }
    };
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_final_export_writer_rejects_a_protected_parent() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("records");
        let protected = root.join("work");
        std::fs::create_dir_all(&protected).unwrap();
        let parent = protected.canonicalize().unwrap();
        let result = write_private_export(&parent, "weekly.json", &root, "{}");
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(std::fs::read_dir(&parent).unwrap().count(), 0);
    }

    #[test]
    fn the_export_rechecks_a_link_and_an_output_changed_after_collection() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("records");
        let protected = root.join("work");
        let external = scratch.path().join("external");
        std::fs::create_dir_all(&protected).unwrap();
        std::fs::create_dir(&external).unwrap();
        let link = scratch.path().join("link");
        std::os::unix::fs::symlink(&external, &link).unwrap();
        // The command checks before it collects, and the writer checks again.
        assert!(safe_destination(&link, "weekly.json", &root));
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&protected, &link).unwrap();
        let refused = export_parent(&link, "weekly.json", &root).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(std::fs::read_dir(&protected).unwrap().count(), 0);

        let kept = protected.join("existing.json");
        std::fs::write(&kept, "synthetic original").unwrap();
        assert!(safe_destination(&external, "weekly.json", &root));
        std::os::unix::fs::symlink(&kept, external.join("weekly.json")).unwrap();
        let refused = export_parent(&external, "weekly.json", &root).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
        assert!(write_private_export(&external, "weekly.json", &root, "{}").is_err());
        assert_eq!(
            std::fs::read_to_string(&kept).unwrap(),
            "synthetic original"
        );
    }
}
