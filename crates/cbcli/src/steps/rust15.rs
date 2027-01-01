//! Native CLI handlers owned by `rust-15` (see `steps/mod.rs`): the work
//! day's `work session handoff`, over `careerbrew_sessions`, and (wave 4)
//! early project and ID errors from `work session open`.
//!
//! The handler checks every input Python's `sessions.write_handoff` and
//! `day/handoff.add` read before it writes anything: the text and link, the
//! session store (Python's validation is wider than the crate's), the day's
//! handoff file and the clock. The handoff uses the pinned local offset
//! for both the timestamp and the day.
//! The `Canon` and clock helpers are shared with `rust14`.
//!
//! Wave 6 adds `work session ask` for a new question: the session errors
//! (no open session, a session from an earlier day), the record's
//! `ValueError`s, and a first save of a question id in a plaintext or
//! encrypted home. Issue #289 adds an id already saved in a carried day: an open
//! record updates in place and keeps its first `createdAt`, a closed one of
//! today with the same text stays closed, and a closed one of an earlier day
//! opens again today. A saved quiet date refuses until its day. A command
//! recheck and a day with two records of one id stay with Python.
//!
//! Wave 8 adds `day check`, `day update` and `day question add` over the
//! `careerbrew_workday` and `careerbrew_workexec` components. Each one needs
//! the steps of `workday/plan.build`; the handler builds them (careerbrew's
//! step and the `work_steps` setting) only in a checked data
//! folder that holds nothing else the plan could read (`plan_home_ok`), and
//! makes the two lock files `plan.build` leaves behind. A verify command, a
//! plugin step, a sign-in record, a command recheck and any form Python could read
//! differently stay with Python.
//!
//! Wave 9 adds `day question recheck` (links and empty rechecks only: no
//! command runs, nothing closes), `day render` (the local page and summary
//! or just a line with pages off) and `day end` on an already ended day (one
//! line, no loop). Each reuses the plan home checks above.
//!
//! rust-28 adds the text of `day run` (`day_run`, routed from `rust28b2`)
//! over the same plan, with each step's source checkout commit.
//!
//! #302 adds `day question check-text` and `day question stamp` for link
//! rechecks in a plain-text plan home on a UTC clock. An ask with a link,
//! a ticket key, a `#N` ref, a quote or non-ASCII text, a matched command,
//! sign-in or review recheck, and a stamp link `urlsplit` could read
//! differently stay with Python.
//!
//! Every line goes through Python's `say`, which redacts it. The handler
//! reads the terms first (`Ctx::say_terms`) and redacts each `say` text as
//! Python does; a `--json` text is printed with `print` and stays as it is.
//! The `day render` page keeps the owner's details. Its JSON summary
//! and terminal output use the same terms, including plugin terms.
#[path = "rust15_day_end.rs"]
pub(super) mod end_first;
use super::rust14::{
    cli_error, context_ok, event_version_ok, get, int, iso, list, printable, read_json, read_yaml,
    string, written,
};
use super::rust16::{business_hidden, day_form, out, pin_clock, py_json, Value};
use super::{say_text, Ctx, Said};
use super::{DayRead, DayStage as Stage};
use crate::args::Parsed;
use crate::handover::blame;
use crate::Outcome;
use careerbrew_setup::plugins::Installed;
use careerbrew_vault::canon::Canon;
use std::path::Path;
use std::time::Instant;

#[path = "rust15_due.rs"]
mod due;
#[path = "rust15_review.rs"]
mod reviews;

/// The review-ask step of a watch pass, prepared before the pass writes.
pub(super) struct ReviewAsks(reviews::Reviews);

impl ReviewAsks {
    pub(super) fn prepare(ctx: &Ctx) -> Option<Self> {
        reviews::Reviews::prepare(ctx).map(Self)
    }

    pub(super) fn run(&self, ctx: &Ctx, step: &Value, seconds: f64) -> bool {
        reviews::cycle(ctx, &self.0, step, seconds)
    }
}

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust15.rs`.
pub const COMMANDS: &[&str] = &[
    "day.active",
    "work.session.pr-state",
    "work.session.handoff",
    "work.session.open",
    "work.session.ask",
    "day.check",
    "day.update",
    "day.question.add",
    "day.question.recheck",
    "day.question.due",
    "day.question.check-text",
    "day.question.stamp",
    "day.render",
    "day.end",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-15",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // Every other command here reads each installed plugin, so a refused
    // manifest, a bad `verify` or `timeout` included, stops it first (#2276).
    if !name.starts_with("work.session.") && name != "day.active" {
        if let Some(stop) = ctx.refused_plugin(name) {
            return Some(stop);
        }
    }
    let recheck = matches!(name, "day.question.recheck" | "day.question.due");
    let show_questions = recheck
        && if ctx.terminal() {
            ctx.terminal_write()?
        } else {
            ctx.business_visibility()?
        };
    if show_questions && !args.flag("json") && !super::unowned::utf8_stdout() {
        return None;
    }
    let started = Instant::now();
    if !context_ok(ctx) || !event_version_ok() {
        return None;
    }
    // A readable grant is served; a policy Rust cannot read hands over.
    if name != "work.session.open" && !recheck {
        ctx.business_visibility()?;
    }
    // Sessions, link evidence and the active-day check do not build the plan.
    if !name.starts_with("work.session.")
        && !matches!(
            name,
            "day.active" | "day.question.stamp" | "day.question.check-text"
        )
        && ctx.plugins_present()
    {
        let plugins = careerbrew_setup::redaction::installed()?;
        if matches!(
            name,
            "day.check"
                | "day.end"
                | "day.update"
                | "day.render"
                | "day.question.add"
                | "day.question.recheck"
                | "day.question.due"
        ) {
            // A plugin ladder changes the PM draft grading.
            let ladders = plugins
                .iter()
                .any(|p| p.manifest["provides"].get("ladders").is_some());
            if (name == "day.end"
                && (!end_first::team_settings_ok(ctx)?
                    || (ladders && !end_first::plugin_ladders_ok())))
                || (name.starts_with("day.question.") && !ctx.team_layers()?.is_empty())
            {
                return None;
            }
        } else if plugins.iter().any(|p| {
            // plan.build also inspects local checkouts through start.view.
            !local_path(p).is_empty()
                || p.manifest.get("work_steps").is_some()
                || ["skills", "commands"]
                    .iter()
                    .any(|key| p.manifest["provides"].get(*key).is_some())
        }) || ctx.team_layers()?.contains_key("work_days")
        {
            return None;
        }
    }
    // Read before any write: this refusal must come first.
    let terms = ctx.say_terms()?;
    // One `say` text: a note after a write, or an `error:` line.
    let one = |outcome: Outcome| super::said(outcome, &terms, Said::One);
    match name {
        "day.active" => one(day_active(args, ctx)?),
        "work.session.pr-state" => one(session_pr_state(args, ctx)?),
        "work.session.handoff" if args.text("text") == Some("template") => {
            super::said(session_template(args, ctx, &terms)?, &terms, Said::Lines)
        }
        "work.session.handoff" => one(handoff(args, ctx, started)?),
        "work.session.open" => {
            let outcome = session_open(args, ctx)?;
            if args.flag("json") && outcome.code == 0 {
                Some(outcome)
            } else {
                super::said(outcome, &terms, Said::Lines)
            }
        }
        "work.session.ask" => one(session_ask(args, ctx, started)?),
        // These three print more than one text after a write or an event
        // row, so each one redacts its texts inside.
        "day.check" => day_check(args, ctx, &terms),
        "day.update" => match day_update(args, ctx, &terms)? {
            failed if failed.code == 2 => one(failed),
            done => Some(done),
        },
        "day.question.add" => one(question_add(args, ctx)?),
        "day.question.recheck" | "day.question.due" => question_recheck(
            args,
            ctx,
            &terms,
            show_questions,
            name == "day.question.due",
        ),
        "day.question.check-text" => one(question_check_text(args, ctx)?),
        "day.question.stamp" => one(question_stamp(args, ctx)?),
        "day.render" => one(day_render(ctx)?),
        "day.end" => day_end(args, ctx, &terms),
        _ => None,
    }
}

/// A plugin's source folder; "" for a plugin installed from a URL.
pub(super) fn local_path(plugin: &Installed) -> &str {
    plugin
        .entry
        .get("local_path")
        .and_then(Value::as_str)
        .unwrap_or("")
}

/// The installed plugins, in lock order. None for a lock this reader refuses,
/// a source folder that is not an absolute path, a plugin folder reached
/// through a symlink (Python calls its steps unresolved) or an `origin` other
/// than `plugin:<name>` (Python matches steps by origin).
pub(super) fn plan_plugins(ctx: &Ctx) -> Option<Vec<Installed>> {
    if !ctx.plugins_present() {
        return Some(Vec::new());
    }
    let plugins = careerbrew_setup::redaction::installed()?;
    // A link above the data folder is normal (a Mac's `/var`). The data folder
    // itself, or anything in it, being a link is not.
    let folder = match (ctx.root.parent(), ctx.root.file_name()) {
        (Some(parent), Some(name)) => careerbrew_setup::resolved(parent).join(name),
        _ => ctx.root.clone(),
    }
    .join("plugins");
    let odd = plugins.iter().any(|p| {
        let relative = match p.entry.get("local_path") {
            None | Some(Value::Null) => false,
            Some(Value::String(path)) => !path.is_empty() && !path.starts_with('/'),
            Some(_) => true,
        };
        let linked = careerbrew_setup::resolved(&p.root) != folder.join(&p.name);
        let origin = p.entry.get("origin").and_then(Value::as_str);
        let renamed = origin.and_then(|o| o.strip_prefix("plugin:")) != Some(p.name.as_str());
        relative || linked || renamed
    });
    (!odd).then_some(plugins)
}

/// `MAX_TEXT` in `day/handoff.py`.
const MISSING_RECHECK: &str =
    "supply --recheck so the ask can be checked before it reaches the owner";
const MAX_TEXT: usize = 200;

/// Characters Python's `str.split()` treats as whitespace and Rust's
/// `split_whitespace` does not.
fn odd_space(text: &str) -> bool {
    text.chars().any(|c| ('\u{1c}'..='\u{1f}').contains(&c))
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A stored `YYYY-MM-DD` day, as `date.fromisoformat(day).isoformat() == day`.
fn plain_day(day: &str) -> bool {
    day.len() == 10 && iso(&format!("{day}T00:00:00")).is_some()
}

/// One saved session as Python's `_load` accepts it and the crate reads it
/// the same way.
pub(super) fn session_ok(session: &Canon) -> bool {
    if !matches!(session, Canon::Map(_))
        || ["id", "project", "day", "started", "ended"]
            .iter()
            .any(|key| string(session, key).is_none())
    {
        return false;
    }
    let started = string(session, "started").unwrap_or("");
    let ended = string(session, "ended").unwrap_or("");
    careerbrew_workexec::parse_iso(started).is_some()
        && plain_day(string(session, "day").unwrap_or(""))
        && (ended.is_empty() || careerbrew_workexec::parse_iso(ended).is_some())
}

/// One saved claim as Python's `_load` accepts it.
pub(super) fn claim_ok(claim: &Canon) -> bool {
    matches!(claim, Canon::Map(_))
        && ["resource", "session", "until"]
            .iter()
            .all(|key| string(claim, key).is_some_and(|text| !text.is_empty()))
        && string(claim, "until")
            .and_then(careerbrew_workexec::parse_iso)
            .is_some()
}

/// The session store as Python's `_load` accepts it: the same row checks
/// each command that reads it uses.
pub(super) fn sessions_ok(root: &Path) -> bool {
    careerbrew_sessions::sessions::load(root).is_ok()
        && read_json(root, "work/sessions.json").is_some_and(|store| {
            let rows = |key: &str| match get(&store, key) {
                None => Some(&[][..]),
                value => list(value),
            };
            rows("sessions").is_some_and(|rows| rows.iter().all(session_ok))
                && rows("claims").is_some_and(|rows| rows.iter().all(claim_ok))
        })
}

/// Python's `find`: the newest open session with this id, else the newest
/// open session of this project.
fn find<'a>(sessions: &'a [Canon], target: &str) -> Option<&'a Canon> {
    let open = || {
        sessions
            .iter()
            .rev()
            .filter(|s| string(s, "ended").is_some_and(str::is_empty))
    };
    open()
        .find(|s| string(s, "id") == Some(target))
        .or_else(|| open().find(|s| string(s, "project") == Some(target)))
}

/// The day's handoff file in the shape `handoff._save` writes, so the
/// crate's in-place edit leaves the same file.
fn day_file_ok(root: &Path, day: &str) -> bool {
    let rel = format!("day/handoff-{day}.json");
    if !root.join(&rel).exists() {
        return true;
    }
    let Some(file) = read_json(root, &rel) else {
        return false;
    };
    let Canon::Map(pairs) = &file else {
        return false;
    };
    pairs
        .iter()
        .all(|(k, _)| matches!(k, Canon::Str(key) if key == "day" || key == "items"))
        && string(&file, "day") == Some(day)
        && list(get(&file, "items")).is_some_and(|items| {
            items
                .iter()
                .all(|item| string(item, "id").is_some_and(|id| !id.is_empty()))
        })
}

/// A template request that cannot be served. It never hands over: Python
/// would save the word `template` as the handoff.
pub(super) fn template_refused(why: &str) -> Option<Outcome> {
    refused_session(format!("no handoff template, and nothing was saved: {why}"))
}

/// `work session handoff <id> template` (#48): the sections filled from what
/// the session saved. It saves nothing.
fn session_template(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let target = args.text("id")?;
    if business_hidden(ctx) {
        return refused_session(
            "the handoff sections hold business text, hidden from agents here: run this command in your terminal".into(),
        );
    }
    // The local day: unpinned, `today` reads the UTC date.
    super::rust16::pin_local_clock(&ctx.root)?;
    let today = careerbrew_workday::today();
    let filled = match careerbrew_workday::morning::template(&ctx.root, target, today) {
        Ok(filled) => filled,
        Err(error) => return template_refused(&error.message),
    };
    let Some(stdout) = filled else {
        return refused_session(no_session(&hidden_target(target, terms))?);
    };
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

fn handoff(args: &Parsed, ctx: &Ctx, started: Instant) -> Option<Outcome> {
    if args
        .text("text")
        .is_some_and(|text| one_line(text).is_empty())
    {
        return blame("handoff is empty or too long");
    }
    let actual = match (args.text("actual_model"), args.text("actual_effort")) {
        (None, None) => None,
        (Some(model), Some(effort))
            if !model.trim().is_empty()
                && careerbrew_sessions::sessions::EFFORTS.contains(&effort) =>
        {
            Some((model.trim(), effort))
        }
        _ => {
            return refused_session(
                "provide both --actual-model and --actual-effort from the started session".into(),
            )
        }
    };
    let root = &ctx.root;
    let target = args.text("id")?;
    let raw = args.text("text")?;
    let link = args.text("link").unwrap_or("");
    super::rust16::pin_local_clock(root)?;
    if [target, raw, link].iter().any(|text| odd_space(text)) {
        return None;
    }
    // Python's own refusals (an empty text, a link that is not http(s))
    // print an error: they stay with Python.
    let text = one_line(raw);
    if text.is_empty()
        || !(link.is_empty() || link.starts_with("https://") || link.starts_with("http://"))
    {
        return blame("handoff is empty or too long");
    }
    if find(&ask_sessions(root)?, target).is_none() {
        let terms = ctx.say_terms()?;
        let mut message = no_session(&hidden_target(target, &terms))?;
        message.push_str(&live_names(target, ctx, &terms)?);
        return store_error(root, message);
    }
    if !root.join("work/sessions.json").exists()
        || careerbrew_sessions::sessions::load(root).is_err()
    {
        return None;
    }
    let store = read_json(root, "work/sessions.json")?;
    let sessions = list(get(&store, "sessions"))?;
    let claims = match get(&store, "claims") {
        None => &[][..],
        value => list(value)?,
    };
    if !sessions.iter().all(session_ok) || !claims.iter().all(claim_ok) {
        return None;
    }
    let session = find(sessions, target)?;
    let project = string(session, "project")?;
    if odd_space(project) || one_line(project) != project {
        return None;
    }
    if !matches!(
        get(session, "handoff_id"),
        None | Some(Canon::Null) | Some(Canon::Str(_))
    ) {
        return None;
    }
    match get(session, "wrap_requested_at") {
        None | Some(Canon::Null) => {}
        Some(Canon::Str(at)) if at.is_empty() => {}
        // `max(now, requested + 1us)` keeps the winner's offset in Python.
        Some(Canon::Str(at))
            if careerbrew_sessions::sessions::claim_time(
                at,
                *careerbrew_sessions::now().offset(),
            )
            .is_some() => {}
        Some(_) => return None,
    }
    let status = careerbrew_sessions::sessions::status_part(raw);
    let item = format!("{project}: {status}").chars().count();
    let whole = text.chars().count();
    if item > MAX_TEXT || whole > careerbrew_sessions::sessions::HANDOFF_MAX {
        // A contract handoff is new (#50): name the limit it broke.
        careerbrew_sessions::sessions::contract_start(raw)?;
        let message = if whole > careerbrew_sessions::sessions::HANDOFF_MAX {
            format!("keep the handoff short: {whole} characters, at most 1000")
        } else {
            format!("keep the status before the contract lines short: {item} characters with the project name, at most 200")
        };
        return store_error(root, message);
    }
    let settings = read_yaml(root, "settings.yaml")?;
    if get(&settings, "agent_keep_days").is_some()
        && int(get(&settings, "agent_keep_days")).is_none()
    {
        return None;
    }
    let day = careerbrew_sessions::today().format("%Y-%m-%d").to_string();
    if !day_file_ok(root, &day) {
        return None;
    }
    // Checked before the handoff is saved, so that it is never recorded as done.
    let stale = (project == super::coach_page::SESSION)
        .then(|| super::coach_page::stale(root))
        .flatten();
    let saved = match careerbrew_sessions::sessions::write_handoff_with_start(
        root,
        target,
        raw,
        link,
        actual,
        stale.is_some(),
    ) {
        Ok(saved) => saved,
        Err(_) => return Some(workday_fail("could not save the session handoff", "US-106")),
    };
    let Some(id) = saved["id"].as_str() else {
        return Some(workday_fail(
            "could not read the saved session id",
            "US-106",
        ));
    };
    let _ = careerbrew_feed::emit(
        root,
        "work.session",
        vec![
            ("action", Canon::Str("handoff".into())),
            (
                "status",
                Canon::Str(if stale.is_some() { "stale_page" } else { "ok" }.into()),
            ),
        ],
    );
    let line = format!(
        "handoff written for session {id} (Project sessions in careerbrew day handoff show); end it: careerbrew work session end {id}\n"
    );
    let mut answer = written(ctx, "work.session", started, line);
    answer.stderr = handoff_note(&text);
    if let Some(reason) = stale {
        answer.stderr.push_str(&format!(
            "careerbrew: handoff saved, but the session is not done: {reason}; then write the handoff again\n"
        ));
        answer.code = 1;
    }
    Some(answer)
}

/// A handoff with a contract line left out is saved; this note names it (#50).
fn handoff_note(text: &str) -> String {
    let missing = careerbrew_sessions::sessions::contract_missing(text);
    if missing.is_empty() {
        return String::new();
    }
    let lines: Vec<String> = missing
        .iter()
        .map(|name| format!("no `{name}:` line"))
        .collect();
    format!("warning: the handoff is saved, but it has {}. After the status add: Theory: ... Metric: start ..., goal ..., command ... Pivot: ... Ambition: ... Now: ... Pivot reached: yes|no\n", lines.join(", "))
}

// ---------- work session open ----------

/// Python checks project existence before the ID. Both errors happen
/// before the locks for session admission and the watch loop.
fn session_open(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let root = &ctx.root;
    let project = args.text("project")?.trim_matches(py_space);
    if project.is_empty() || !super::rust24::name_line(project) {
        return None;
    }
    // `(read_yaml(path) or {}).get("projects", {}) or {}`; any other shape
    // (a list or a string answers `in` differently) stays with Python.
    let file = read_yaml(root, "work/projects.yaml")?;
    let known = match get(&file, "projects") {
        None | Some(Canon::Null) => false,
        Some(Canon::Map(pairs)) => pairs
            .iter()
            .any(|(key, _)| matches!(key, Canon::Str(name) if name == project)),
        Some(_) => return None,
    };
    if !known {
        std::fs::create_dir_all(root.join("work")).ok()?;
        return refused_session("unknown project: add it first with `careerbrew work project add <name>` (careerbrew work project list shows them)".to_owned());
    }
    if let Some(why) = super::project_levels::outside_window(
        root,
        project,
        ctx.business_visibility() == Some(true),
    ) {
        return refused_session(why);
    }
    let raw = args.text("id").unwrap_or("");
    if !printable(raw) && !raw.is_empty() {
        return None;
    }
    if raw.is_empty() {
        return open_known_project(args, ctx, project, raw);
    }
    match careerbrew_sessions::sessions::check_id(raw) {
        Ok(_) => return open_known_project(args, ctx, project, raw),
        // #49: the bare prefix has its own line; Python accepted it.
        Err(error) if raw.trim() == careerbrew_sessions::sessions::EMPTY_ID => {
            return refused_session(error.message)
        }
        Err(_) => {}
    }
    // Python prints repr() of at most 40 characters. Printable ASCII
    // needs only the chosen quote and backslash escaped.
    let id = careerbrew_policy::outputs::cut(raw.trim(), 40, &ctx.say_terms().unwrap_or_default());
    let quote = if id.contains('\'') && !id.contains('"') {
        '"'
    } else {
        '\''
    };
    let shown = id
        .replace('\\', "\\\\")
        .replace(quote, &format!("\\{quote}"));
    refused_session(format!("session id {quote}{shown}{quote}: use the agent tool's own session id, 1 to 64 letters, digits, . _ : - (no spaces)"))
}

// ---------- wave 6: work session ask ----------

/// `MAX_TEXT`, `MAX_OPTION` and `MAX_OPTIONS` in `workday/questions.py`.
const MAX_QUESTION: usize = 200;
const MAX_OPTION: usize = 80;
const MAX_OPTIONS: usize = 6;
/// `CARRY_DAYS` in `workday/questions.py`: `_find` looks this far back.
const CARRY_DAYS: i64 = 14;

/// `calendar.now()` as `isoformat(timespec="seconds")` and its date. A
/// pinned clock serves only an aware stamp with whole seconds (Python
/// prints it back as typed); `-00:00` prints as `+00:00`, so it refuses.
fn open_known_project(args: &Parsed, ctx: &Ctx, project: &str, id: &str) -> Option<Outcome> {
    use careerbrew_sessions::sessions::{has_goal_line, GOAL_CONTRACT};
    let show = ctx.business_visibility()?;
    if show && !args.flag("json") && !super::unowned::utf8_stdout() {
        return None;
    }
    let root = &ctx.root;
    ask_sessions(root)?;
    let loops = read_json(root, "day/loops.json")?;
    if !matches!(&loops, Canon::Map(_))
        || get(&loops, "loops").is_some_and(|rows| !matches!(rows, Canon::List(_)))
    {
        return refused_session(
            "saved loop records are invalid; repair the loop store before opening a session".into(),
        );
    }
    let days = read_yaml(root, "settings.yaml")?;
    for key in ["work_session_cap", "agent_keep_days"] {
        if get(&days, key).is_some() {
            int(get(&days, key))?;
        }
    }
    super::rust16::pin_local_clock(root)?;
    let session = match careerbrew_workday::work_session::open(root, project, id) {
        Ok(session) => session,
        Err(error) => return refused_session(error.message),
    };
    let id = session["id"].as_str()?;
    let reused = session["reused"].as_bool()?;
    let always = match careerbrew_sessions::sessions::always_on(root, id, args.flag("always_on")) {
        Ok(always) => always,
        Err(error) => return refused_session(error.message),
    };
    let rule = always.then(|| careerbrew_workday::work_session::watch_rule(id));
    let status = session["brief_status"].as_str().unwrap_or("");
    let brief = session["brief"].as_str().unwrap_or("");
    let mut stdout = String::new();
    if args.flag("json") {
        stdout.push('{');
        for (key, value) in ["id", "day", "started", "reused"].into_iter().enumerate() {
            if key > 0 {
                stdout.push_str(", ");
            }
            stdout.push_str(&format!("\"{value}\": "));
            py_json(&session[value], &mut stdout)?;
        }
        if !status.is_empty() {
            stdout.push_str(", \"brief_status\": ");
            crate::render::py_string(status, &mut stdout);
        }
        if show && !brief.is_empty() {
            stdout.push_str(", \"brief\": ");
            crate::render::py_string(brief, &mut stdout);
        }
        if let Some(rule) = &rule {
            stdout.push_str(", \"always_on\": true, \"watch_rule\": ");
            crate::render::py_string(rule, &mut stdout);
        }
        stdout.push_str(", \"goal_contract\": ");
        crate::render::py_string(GOAL_CONTRACT, &mut stdout);
        stdout.push_str("}\n");
    } else {
        let how = if reused {
            "reused: the project's live session today"
        } else {
            "opened and recorded as a session loop"
        };
        stdout.push_str(&format!("session {id} {how}; it writes through careerbrew (careerbrew day run --json, `sessions`)\n"));
        if status == "legacy-unverified" {
            stdout.push_str("prior session history is unverified; check the session archive, subject to agent_keep_days\n");
        }
        if show && !brief.is_empty() {
            stdout.push_str(&format!("project handoff: {brief}\n"));
        }
        stdout.push_str(GOAL_CONTRACT);
        if let Some(rule) = &rule {
            stdout.push_str(&format!("{rule}\n"));
        }
    }
    let mut answer = out(stdout, 0);
    answer.stderr = open_notes(ctx, project, args.text("id").unwrap_or("").trim())?;
    if show
        && !brief.is_empty()
        && !session["opening_goal"]
            .as_bool()
            .unwrap_or_else(|| has_goal_line(brief))
    {
        answer.stderr.push_str("warning: this brief has no `/goal` line. Put line 1 of the goal contract above it before you send it.\n");
    }
    if show
        && !brief.is_empty()
        && careerbrew_sessions::sessions::contract_missing(brief).contains(&"Pivot")
    {
        answer.stderr.push_str("warning: this brief has no `Pivot:` line. Before the work starts, agree the number that changes the approach.\n");
    }
    Some(answer)
}

/// Notes beside an open that worked: an old row with the empty id (#49), and
/// an id that is not the calling session's (#99). Neither refuses.
fn open_notes(ctx: &Ctx, project: &str, typed: &str) -> Option<String> {
    use careerbrew_sessions::sessions::{load, EMPTY_ID};
    let mut notes = String::new();
    let empty = load(&ctx.root).is_ok_and(|state| {
        state["sessions"].as_array().is_some_and(|rows| {
            rows.iter()
                .any(|row| row["id"] == EMPTY_ID && row["project"] == project && row["ended"] == "")
        })
    });
    if empty {
        notes.push_str("note: an old session with the empty id local_ is still saved for this project; it blocks nothing. Close it: careerbrew work session handoff local_ \"<status and next step>\", then careerbrew work session end local_\n");
    }
    if typed.is_empty() {
        return Some(notes);
    }
    let own = careerbrew_sessions::app::calling();
    if let Some(right) = own.first().filter(|_| !own.iter().any(|id| id == typed)) {
        notes.push_str(&format!("note: {typed} is not the id of this session, which is {right}. If you are not registering another session, close this one (careerbrew work session handoff {typed} \"<status>\", then careerbrew work session end {typed}) and open with {right}\n"));
    }
    // The session is already saved: a missing term list must not refuse now.
    let terms = ctx.say_terms().unwrap_or_default();
    Some(careerbrew_policy::outputs::redact(&notes, &terms))
}

fn ask_clock() -> Option<(String, String)> {
    match careerbrew_vault::clock::read() {
        Ok(value) => {
            if value.len() != 25
                || !matches!(iso(&value), Some(Some(_)))
                || value.ends_with("-00:00")
            {
                return None;
            }
            let day = value.get(0..10)?.to_owned();
            Some((value, day))
        }
        Err(std::env::VarError::NotPresent) => {
            let now = careerbrew_feed::now();
            let stamp = now.format("%Y-%m-%dT%H:%M:%S%:z").to_string();
            let day = stamp.get(0..10)?.to_owned();
            Some((stamp, day))
        }
        Err(_) => None,
    }
}

/// Days since 1970-01-01 for a `YYYY-MM-DD` day (Howard Hinnant), as
/// `rust14` counts them.
fn day_number(day: &str) -> Option<i64> {
    let y: i64 = day.get(0..4)?.parse().ok()?;
    let m: i64 = day.get(5..7)?.parse().ok()?;
    let d: i64 = day.get(8..10)?.parse().ok()?;
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// The `YYYY-MM-DD` day `n` days after 1970-01-01.
fn day_text(n: i64) -> Option<String> {
    let secs = u64::try_from(n.checked_mul(86_400)?).ok()?;
    crate::events::stamp(secs).get(0..10).map(str::to_owned)
}

/// A question document with no float, repeated key or nontext key.
fn sortable(value: &Canon) -> bool {
    match value {
        Canon::Null | Canon::Bool(_) | Canon::Int(_) | Canon::Str(_) => true,
        Canon::List(items) => items.iter().all(sortable),
        Canon::Map(pairs) => {
            let mut keys: Vec<&str> = Vec::new();
            for (key, item) in pairs {
                let Canon::Str(key) = key else {
                    return false;
                };
                if keys.contains(&key.as_str()) || !sortable(item) {
                    return false;
                }
                keys.push(key);
            }
            true
        }
        _ => false,
    }
}

/// Opens `<dir>/.<name>.lock` in append mode and locks it, as
/// `projects.locked()` and `questions._change` do.
fn lock_beside(root: &Path, dir: &str, name: &str) -> Option<std::fs::File> {
    let dir = root.join(dir);
    std::fs::create_dir_all(&dir).ok()?;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(format!(".{name}.lock")))
        .ok()?;
    file.lock().ok()?;
    Some(file)
}

/// `cmd_work_session` on a `SessionError`: `error: <msg> (breaks US-107)`,
/// exit 2, after `projects.locked()` made its lock file.
fn session_error(root: &Path, message: String) -> Option<Outcome> {
    let _lock = lock_beside(root, "work", "projects.yaml")?;
    refused_session(message)
}

/// The same from a writer that locks only the session store (`_changing`).
fn store_error(root: &Path, message: String) -> Option<Outcome> {
    let _lock = lock_beside(root, "work", "sessions.json")?;
    refused_session(message)
}

pub(super) fn refused_session(message: String) -> Option<Outcome> {
    Some(Outcome {
        stdout: format!("error: {message} (breaks US-107)\n"),
        stderr: String::new(),
        code: 2,
        emit_event: true,
    })
}

/// `sessions._must` on an unknown target. None for a target whose `repr`
/// needs escapes.
pub(super) fn no_session(target: &str) -> Option<String> {
    let shown: String = target.chars().take(64).collect();
    Some(no_session_text(&plain_repr(&shown)?))
}

/// The live sessions that a refusal of a wrong id names, with the saved terms
/// hidden. The caller pins the local clock first.
pub(super) fn live_names(target: &str, ctx: &Ctx, terms: &[String]) -> Option<String> {
    let Ok(state) = careerbrew_sessions::sessions::load(&ctx.root) else {
        return Some(String::new());
    };
    let hint = careerbrew_sessions::sessions::live_hint(
        &state,
        target,
        &careerbrew_sessions::app::calling(),
        ctx.business_visibility()?,
    );
    Some(careerbrew_policy::outputs::redact(&hint, terms))
}

/// The target with its saved terms hidden, before `no_session` cuts it.
fn hidden_target(target: &str, terms: &[String]) -> String {
    careerbrew_policy::outputs::redact(target, terms)
}

/// The text of `sessions._must` around the target's `repr`.
pub(super) fn no_session_text(shown: &str) -> String {
    format!("no open session {shown}: open one with `careerbrew work session open <project> --id <session id>` (careerbrew work session list shows them)")
}

/// The saved sessions as `sessions._load` accepts them (none when the file
/// is missing); None for anything Python could read differently.
pub(super) fn ask_sessions(root: &Path) -> Option<Vec<Canon>> {
    if !root.join("work/sessions.json").exists() {
        return Some(Vec::new());
    }
    // Check the saved session without creating a replacement key.
    let store = read_json(root, "work/sessions.json")?;
    careerbrew_sessions::sessions::load(root).ok()?;
    if !matches!(store, Canon::Map(_)) {
        return None;
    }
    let sessions = match get(&store, "sessions") {
        None => &[][..],
        value => list(value)?,
    };
    let claims = match get(&store, "claims") {
        None => &[][..],
        value => list(value)?,
    };
    let named = |s: &Canon| {
        string(s, "id").is_some_and(|t| !t.is_empty())
            && string(s, "project").is_some_and(|t| !t.is_empty())
    };
    if !sessions.iter().all(|s| session_ok(s) && named(s)) || !claims.iter().all(claim_ok) {
        return None;
    }
    Some(sessions.to_vec())
}

/// `projects.quiet(project)` on the local day `today`: a saved quiet date
/// holds until that day. None, and Python runs it: no readable record, or a
/// saved value that `date.fromisoformat` refuses.
fn quiet(root: &Path, project: &str, today: &str) -> Option<bool> {
    let file = read_yaml(root, "work/projects.yaml")?;
    let Some(Canon::Map(pairs)) = get(&file, "projects") else {
        return None;
    };
    let record = pairs
        .iter()
        .find(|(key, _)| matches!(key, Canon::Str(name) if name == project))
        .map(|(_, value)| value)?;
    if !matches!(record, Canon::Map(_)) {
        return None;
    }
    match get(record, "quiet_until") {
        None | Some(Canon::Null) | Some(Canon::Bool(false)) => Some(false),
        Some(Canon::Str(text)) if text.is_empty() => Some(false),
        Some(Canon::Str(text)) => Some(today < super::rust16::iso_date(text)?.as_str()),
        Some(_) => None,
    }
}

type Asked = (String, Vec<String>, String);

/// `questions.record`'s checks up to the recheck, in its order: the
/// question, the options, the pick. Err is the `ValueError` message.
fn ask_record(raw: &str, options: &[String], pick: &str) -> Result<Asked, String> {
    let line = |field: &str, value: &str, limit: usize| {
        let value = one_line(value);
        let n = value.chars().count();
        if n > limit {
            return Err(format!(
                "keep {field} short: {n} characters, at most {limit}"
            ));
        }
        Ok(value)
    };
    let text = line("the question", raw, MAX_QUESTION)?;
    if text.is_empty() {
        return Err("the question text is empty".into());
    }
    let mut lines = Vec::new();
    for option in options {
        lines.push(line("an --option", option, MAX_OPTION)?);
    }
    let mut opts: Vec<String> = Vec::new();
    for option in lines {
        if !option.is_empty() && !opts.contains(&option) {
            opts.push(option);
        }
    }
    if opts.len() > MAX_OPTIONS {
        return Err(format!("at most {MAX_OPTIONS} --option values"));
    }
    let pick = line("--pick", pick, MAX_OPTION)?;
    if !pick.is_empty() && !opts.is_empty() && !opts.contains(&pick) {
        return Err("--pick must be one of the --option values".into());
    }
    Ok((text, opts, pick))
}

/// `repr(text)` for text Python quotes with single quotes and no escapes.
fn plain_repr(text: &str) -> Option<String> {
    (printable(text) && !text.contains('\'') && !text.contains('\\')).then(|| format!("'{text}'"))
}

/// Identity used by Python's question matching. Keep full URL spelling
/// separate from the repository, ticket and issue references it can carry.
fn ask_refs(text: &str, recheck: &str) -> std::collections::BTreeSet<String> {
    use careerbrew_career::py::Re;
    use std::{collections::BTreeSet, sync::LazyLock};
    static URL: LazyLock<Re> = LazyLock::new(|| Re::new(r#"https?://[^\s<>"'`]+"#, false));
    static PULL_PATH: LazyLock<Re> =
        LazyLock::new(|| Re::new(r"^/([\w.-]+/[\w.-]+)/pulls?/(\d+)", false));
    static TICKET_PATH: LazyLock<Re> =
        LazyLock::new(|| Re::new(r"/browse/([A-Z][A-Z0-9]+-\d+)\b", false));
    static PULL: LazyLock<Re> =
        LazyLock::new(|| Re::new(r"(?<![\w/.-])([\w.-]+/[\w.-]+)#(\d+)\b", false));
    static TICKET: LazyLock<Re> = LazyLock::new(|| Re::new(r"\b([A-Z][A-Z0-9]+)-\d+\b", false));
    static NUMBER: LazyLock<Re> = LazyLock::new(|| Re::new(r"(?<![\w/])#\d+\b", false));
    const STANDARDS: &[&str] = &[
        "AES", "ANSI", "CVE", "CWE", "ECMA", "IEC", "IEEE", "ISO", "PEP", "RFC", "RSA", "SHA",
        "TLS", "UCS", "UTF",
    ];
    let expanded;
    let text = match careerbrew_workday::questions::kind(recheck).as_str() {
        "url" | "review-pr" => {
            expanded = format!("{text} {recheck}");
            expanded.as_str()
        }
        _ => text,
    };
    let mut refs = BTreeSet::new();
    for (url, _) in URL.find_iter(text) {
        let url = url.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}']);
        refs.insert(url.to_owned());
        let Some((_, remainder)) = url.split_once("://") else {
            continue;
        };
        let before_query = remainder.split(['?', '#']).next().unwrap_or("");
        let Some((netloc, path)) = before_query.split_once('/') else {
            continue;
        };
        if url_has_host(netloc) != Some(true) {
            continue;
        }
        let path = format!("/{path}");
        if let Some([Some(repo), Some(number)]) = PULL_PATH.captures(&path).as_deref() {
            refs.insert(format!("pr:{}#{number}", repo.to_lowercase()));
        }
        for (_, groups) in TICKET_PATH.find_iter(&path) {
            if let [Some(key)] = groups.as_slice() {
                refs.insert(format!("key:{key}"));
            }
        }
    }
    for (_, groups) in PULL.find_iter(text) {
        if let [Some(repo), Some(number)] = groups.as_slice() {
            refs.insert(format!("pr:{}#{number}", repo.to_lowercase()));
        }
    }
    for (key, groups) in TICKET.find_iter(text) {
        if let [Some(prefix)] = groups.as_slice() {
            if !STANDARDS.contains(&prefix.as_str()) {
                refs.insert(format!("key:{key}"));
            }
        }
    }
    refs.extend(NUMBER.find_iter(text).into_iter().map(|(number, _)| number));
    refs
}

fn matching_asks(
    root: &Path,
    day: chrono::NaiveDate,
    text: &str,
    recheck: &str,
    any_shared_ref: bool,
) -> Option<Vec<Value>> {
    use careerbrew_career::py::Re;
    use std::{collections::BTreeSet, sync::LazyLock};
    static QUOTED: LazyLock<Re> =
        LazyLock::new(|| Re::new(r#"["“]([^"”]+)["”]|(?<!\w)['‘]([^'’]+)['’](?!\w)"#, false));
    static WORD: LazyLock<Re> = LazyLock::new(|| Re::new(r"\w+", false));
    let refs = ask_refs(text, recheck);
    let text = careerbrew_learn::casefold(text);
    let names = |value: &str| -> BTreeSet<String> {
        QUOTED
            .find_iter(value)
            .into_iter()
            .filter_map(|(_, groups)| groups.into_iter().flatten().next())
            .collect()
    };
    let words = |value: &str| -> BTreeSet<String> {
        WORD.find_iter(value)
            .into_iter()
            .map(|(word, _)| word)
            .collect()
    };
    let left_names = names(&text);
    let left_words = words(&text);
    let word_order = |value: &str| -> Vec<String> {
        WORD.find_iter(value)
            .into_iter()
            .map(|(word, _)| word)
            .collect()
    };
    let left_order = word_order(&text);
    let today = day.to_string();
    let matches = careerbrew_workday::questions::listed(root, day, true)
        .ok()?
        .into_iter()
        .filter(|question| {
            let field = |key: &str| question[key].as_str().unwrap_or("");
            let saved = field("text");
            let closed_at = field("closedAt");
            let closed_day = if closed_at.is_empty() {
                field("day")
            } else {
                closed_at
            };
            if saved.is_empty() || (!field("closed").is_empty() && !closed_day.starts_with(&today))
            {
                return false;
            }
            let right_refs = ask_refs(saved, field("recheck"));
            let right = careerbrew_learn::casefold(saved);
            if !refs.is_empty() && !right_refs.is_empty() {
                // One pull request or one model name can carry many questions:
                // a save joins two only when they say the same words (#3072).
                return !refs.is_disjoint(&right_refs)
                    && (any_shared_ref || word_order(&right) == left_order);
            }
            if text == right {
                return true;
            }
            let right_names = names(&right);
            if !left_names.is_empty() && !right_names.is_empty() {
                return !left_names.is_disjoint(&right_names);
            }
            let right_words = words(&right);
            let shared = left_words.intersection(&right_words).count();
            shared >= 3 && shared as f64 >= 0.8 * left_words.union(&right_words).count() as f64
        })
        .collect();
    Some(matches)
}

/// `work session ask`: `sessions.ask` under `projects.locked()`, then
/// `questions.add` for a question id no carried day holds yet.
fn session_ask(args: &Parsed, ctx: &Ctx, started: Instant) -> Option<Outcome> {
    let root = &ctx.root;
    let target = args.text("id")?;
    let raw = args.text("text")?;
    let options = args.list("option");
    let pick = args.text("pick").unwrap_or("");
    let recheck = args.text("recheck").unwrap_or("");
    if [target, raw, pick, recheck]
        .iter()
        .any(|text| odd_space(text))
        || options.iter().any(|text| odd_space(text))
    {
        return None;
    }
    super::rust16::pin_naive_clock(root)?;
    let (stamp, today) = ask_clock()?;
    let sessions = ask_sessions(root)?;
    // `live`: `_must`, then `state`, then `projects.quiet`. A running day
    // loop that records a session asks the same way (#41).
    let session = find(&sessions, target);
    let step = match session {
        Some(session) => {
            let sid = string(session, "id")?;
            let day = string(session, "day")?;
            if !printable(sid) {
                return None;
            }
            if day != today {
                return session_error(
                    root,
                    format!("session {sid} was opened on {day}: end it (careerbrew work session end {sid}) and open today's"),
                );
            }
            if quiet(root, string(session, "project")?, &today)? {
                return session_error(
                    root,
                    "this project is quiet until its saved date; clear --quiet-until to resume it"
                        .into(),
                );
            }
            format!("session:{sid}")
        }
        None => match open_loop(root, target) {
            Some(id) => format!("loop:{id}"),
            None => {
                let target = hidden_target(target, &ctx.say_terms()?);
                return session_error(root, no_session(&target)?);
            }
        },
    };
    // The asker must still be there when the question is saved.
    let unchanged = |latest: &[Canon]| {
        find(latest, target) == session && (session.is_some() || open_loop(root, target).is_some())
    };
    if let Err(error) = careerbrew_workday::work_session::check_send_question(root, raw) {
        return session_error(root, error.message);
    }
    // `questions.record`: its `ValueError` reaches `cli.main`, which prints
    // it plainly (no story suffix) with one `cli.error` row.
    let (text, opts, pick) = match ask_record(raw, options, pick) {
        Ok(parts) => parts,
        Err(message) => {
            let _lock = lock_beside(root, "work", "projects.yaml")?;
            return Some(cli_error(ctx, "work.session", "valueerror", &message));
        }
    };
    if recheck.is_empty() && !person_at_terminal(ctx) {
        let _lock = lock_beside(root, "work", "projects.yaml")?;
        return Some(cli_error(
            ctx,
            "work.session",
            "valueerror",
            MISSING_RECHECK,
        ));
    }
    let recheck = recheck.trim_matches(py_space);
    let kind = careerbrew_workday::questions::kind(recheck);
    let provider = match kind.as_str() {
        "none" => None,
        "url" if !recheck.chars().any(char::is_whitespace) => None,
        "command" => {
            super::rust28b::day::rest::probe_ok(recheck)?;
            None
        }
        "signin" | "review-pr" => {
            if let Err(error) = careerbrew_workday::questions::check_recheck(recheck) {
                lock_beside(root, "work", "projects.yaml")?;
                return Some(cli_error(ctx, "work.session", "valueerror", &error.message));
            }
            Some(ask_provider(ctx, &kind)?)
        }
        _ => return None,
    };
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    if context.missing_key_with_sealed_data() {
        return None;
    }
    let store = context.store();
    let base = day_number(&today)?;
    let day = careerbrew_workday::day(&today).ok()?;
    let qid = careerbrew_workday::questions::qid(&step, &text);
    // Refuse malformed carried records before opening the project lock.
    for n in 0..=CARRY_DAYS {
        let d = day_text(base - n)?;
        let file = read_json(root, &format!("day/work-{d}.json"))?;
        if !matches!(file, Canon::Map(_))
            || !sortable(&file)
            || get(&file, "questions").is_some_and(|questions| {
                !list(Some(questions)).is_some_and(|items| {
                    let mut ids = std::collections::BTreeSet::new();
                    items
                        .iter()
                        .all(|q| string(q, "id").is_some_and(|id| !id.is_empty() && ids.insert(id)))
                })
            })
        {
            return None;
        }
    }
    if kind == "command" {
        let (ok, why) = careerbrew_workexec::gate::run_verify(recheck);
        if !ok && why.starts_with("exit ") {
            let _lock = lock_beside(root, "work", "projects.yaml")?;
            return Some(cli_error(
                ctx,
                "work.session",
                "valueerror",
                &format!("question {qid} already closed: recheck: closed ({why})"),
            ));
        }
    }
    if let Some(provider) = provider.as_deref() {
        {
            let Some(_projects) = lock_beside(root, "work", "projects.yaml") else {
                return Some(day_write_recovery());
            };
            let Some(latest) = ask_sessions(root) else {
                return Some(day_write_recovery());
            };
            if !unchanged(&latest) {
                return refused_session(
                    "session changed while the question was being saved; list sessions and retry"
                        .into(),
                );
            }
        }
        let record = serde_json::json!({"recheck": recheck, "source": "agent"});
        let Ok((state, why)) =
            careerbrew_workday::questions::check_one(root, &record, provider, None)
        else {
            return Some(day_write_recovery());
        };
        if state == "closed" {
            return Some(cli_error(
                ctx,
                "work.session",
                "valueerror",
                &format!("question {qid} already closed: {why}"),
            ));
        }
    }
    let Some(_projects) = lock_beside(root, "work", "projects.yaml") else {
        return Some(day_write_recovery());
    };
    let Some(latest) = ask_sessions(root) else {
        return Some(day_write_recovery());
    };
    if !unchanged(&latest) {
        return refused_session(
            "session changed while the question was being saved; list sessions and retry".into(),
        );
    }
    let Some(matches) = matching_asks(root, day, &text, recheck, false) else {
        return Some(day_write_recovery());
    };
    if let Some(closed) = matches
        .iter()
        .find(|q| q["closed"].as_str().is_some_and(|v| !v.is_empty()))
    {
        let id = closed["id"].as_str().unwrap_or("");
        return Some(cli_error(
            ctx,
            "work.session",
            "valueerror",
            &format!("question {id} already closed"),
        ));
    }
    let saved = if let Some(previous) = matches.into_iter().next() {
        previous
    } else {
        if store.prepare_write_key().is_err() {
            return Some(day_write_recovery());
        }
        let record = serde_json::json!({
            "id": qid, "step": step, "text": text, "options": opts, "pick": pick,
            "createdAt": stamp, "recheck": recheck, "source": "agent", "closed": "", "closedAt": "",
        });
        let Ok(saved) = careerbrew_workday::questions::save(root, &record, day, false) else {
            return Some(day_write_recovery());
        };
        saved
    };
    // The person approved this command here, also when the question was
    // already saved.
    careerbrew_workday::questions::trust(root, recheck);
    let field = |key: &str| saved[key].as_str().unwrap_or("");
    let s = |text: &str| Canon::Str(text.to_owned());
    let _ = careerbrew_feed::emit(
        root,
        "work.session",
        vec![("action", s("ask")), ("status", s("ok"))],
    );
    let kind = careerbrew_workday::questions::kind(field("recheck"));
    let line = format!(
        "question {} saved for {} ({kind} recheck); the main session asks it at 09:00 or 16:00 (careerbrew day question due)\n",
        field("id"),
        field("step"),
    );
    Some(written(ctx, "work.session", started, line))
}

/// A person who types at a terminal, not an agent that runs one.
fn person_at_terminal(ctx: &Ctx) -> bool {
    use std::io::IsTerminal;
    ctx.env.stdout_is_terminal
        && std::io::stdin().is_terminal()
        && !["CLAUDECODE", "CODEX_SANDBOX"]
            .iter()
            .any(|key| std::env::var_os(key).is_some_and(|value| !value.is_empty()))
}

/// The id of a running day loop that records a session.
fn open_loop(root: &Path, target: &str) -> Option<String> {
    let store =
        careerbrew_workday::read_json(root, "day/loops.json", serde_json::json!({})).ok()?;
    store
        .get("loops")?
        .as_array()?
        .iter()
        .find(|lp| {
            lp["id"].as_str() == Some(target)
                && lp["kind"] == "session"
                && lp["stopped"].as_str().is_none_or(str::is_empty)
        })
        .map(|_| target.to_owned())
        .filter(|id| printable(id))
}

// ---------- wave 8: the work-day plan (`day check`, `day update`, `day question add`) ----------

/// Python's `str.isspace()` for one character.
fn py_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

fn digit_run(bytes: &[u8]) -> bool {
    !bytes.is_empty() && bytes.iter().all(u8::is_ascii_digit)
}

/// `HH:MM` from 00:00 to 23:59.
fn clock_shape(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 5
        && digit_run(&b[0..2])
        && b[2] == b':'
        && digit_run(&b[3..5])
        && (b[0] < b'2' || (b[0] == b'2' && b[1] <= b'3'))
        && b[3] <= b'5'
}

/// An aware stamp `YYYY-MM-DDTHH:MM:SS` plus `Z` or `+HH:MM`, the form
/// careerbrew writes (a private copy of part of `rust16`'s `stamp_form`).
fn aware_stamp(text: &str) -> bool {
    let b = text.as_bytes();
    if b.len() < 20 || !day_form(text.get(..10).unwrap_or("")) || b[10] != b'T' {
        return false;
    }
    let clock = digit_run(&b[11..13])
        && b[13] == b':'
        && digit_run(&b[14..16])
        && b[16] == b':'
        && digit_run(&b[17..19]);
    clock
        && match &b[19..] {
            b"Z" => true,
            [sign, h1, h2, b':', m1, m2] => {
                (*sign == b'+' || *sign == b'-') && digit_run(&[*h1, *h2, *m1, *m2])
            }
            _ => false,
        }
}

/// A data-root file `plan.build` and these commands may meet: anything else
/// (the machine record, a PM draft, a session, a project) is read
/// by `plan.build` in ways not checked here, so the command goes to Python.
fn plan_file_ok(rel: &str) -> bool {
    // Run pages are output: no command here reads them.
    if rel.starts_with("logs/")
        || rel.starts_with("out/reports/")
        || careerbrew_vault::lock::is_root_lock(rel)
        || planner_ignores(rel)
    {
        return true;
    }
    if matches!(
        rel,
        ".plaintext"
            | "settings.yaml"
            | ".settings.yaml.lock"
            // Python reads these two only to redact what it prints (`say`).
            | "profile.yaml"
            | "sensitive-terms.txt"
            | "work/feed/.lock"
            | "work/feed/.events.jsonl.lock"
            // `questions.save_ask` serializes asks under `projects.locked()`;
            // the plan never reads this lock file.
            | "work/.projects.yaml.lock"
            | "day/work-history.json"
            | "day/.work-history.json.lock"
    ) || rel.starts_with("day/work-history.json.unreadable-")
    {
        return true;
    }
    let Some(name) = rel.strip_prefix("day/") else {
        return false;
    };
    let dated = |prefix: &str, suffix: &str| {
        name.strip_prefix(prefix)
            .and_then(|rest| rest.strip_suffix(suffix))
            .is_some_and(day_form)
    };
    dated("work-", ".json") || dated(".work-", ".json.lock") || dated(".pm-sent-", ".lock")
}

/// A list file that still says what `careerbrew init` wrote: no entry.
/// Python reads it the same way as a missing file.
pub(super) fn initial_list_ok(root: &Path, rel: &str) -> bool {
    let key = match rel {
        "day/calendars.yaml" => "calendars",
        "mail.yaml" => "accounts",
        "work/sources.yaml" => "sources",
        _ => return false,
    };
    careerbrew_projects::read_yaml(root, rel, Default::default())
        .is_ok_and(|data| data == serde_json::json!({ key: [] }))
}

/// A settings value `careerbrew init` writes; no day command reads it.
pub(super) fn initial_setting_ok(key: &str, value: &Value) -> bool {
    match key {
        "ladder" => value.as_str() == Some("generic-swe"),
        "target_level" => value.as_str() == Some("senior"),
        "backup_targets" => value.is_array() && strings_ok(value),
        _ => false,
    }
}

/// Settings with a key `careerbrew init` writes are served only with its
/// values.
pub(super) fn init_settings_ok(settings: &Value) -> bool {
    INIT_KEYS.iter().all(|key| {
        settings
            .get(key)
            .is_none_or(|value| initial_setting_ok(key, value))
    })
}

const INIT_KEYS: [&str; 3] = ["ladder", "target_level", "backup_targets"];

/// `plan_home_ok`: every file under the data root is one `plan_file_ok`
/// names, with no symbolic link.
fn plan_home_ok(root: &Path, dir: &Path) -> Option<()> {
    plan_home_with(root, dir, None, None, &|rel| shared_home_file(root, rel))
}

/// The files a home in daily use may hold beside the inputs of `plan.build`:
/// none of them sends a planning command to Python.
pub(super) fn shared_home_file(root: &Path, rel: &str) -> bool {
    plan_file_ok(rel)
        || initial_list_ok(root, rel)
        || plugin_file(rel)
        || used_day_file(rel)
        || other_record(root, rel)
}

/// True for a folder that can hold a file a day command reads. The walkers
/// open no other folder, so nothing in one can stop the day.
pub(super) fn day_folder(rel: &str, path: &Path) -> bool {
    matches!(
        rel,
        "day" | "growth" | "jobs" | "out" | "out/reports" | "tutor" | "work"
    ) || matches!(rel, "work/agents" | "work/feed" | "work/live")
        || matches!(rel, "ladders" | "plugins")
        || rel.starts_with("plugins/") && path.is_dir()
}

pub(super) const BOARD_FILES: &[&str] = &["work/board.jsonl", "work/.board.jsonl.lock"];

pub(super) const DAY_INPUTS: &[&[&str]] = &[
    BOARD_FILES,
    &[
        ".plaintext",
        "goals.yaml",
        "machine.yaml",
        "metrics.jsonl",
        "plugins.lock.json",
        "profile.yaml",
        "sensitive-terms.txt",
        "settings.yaml",
        "work/checks.yaml",
        "work/connectors.yaml",
        "work/evidence.jsonl",
        "work/live-sources.yaml",
        "work/outlook-auth.json",
        "work/projects.yaml",
        "work/sessions.json",
        "work/sources.yaml",
        "work/standup.json",
        "work/tasks.yaml",
        "work/team.yaml",
        "work/update-chat.json",
        "work/feed/direct-cycle.json",
        "work/feed/events.jsonl",
        "work/feed/feed-cycle.json",
        "work/feed/originals.jsonl",
        "day/calendars.yaml",
        "day/inbox.json",
        "day/loops.json",
        "day/signal-resets.json",
        "day/suggestions.jsonl",
        "day/work-history.json",
        "growth/days.jsonl",
        "jobs/search.json",
        "jobs/search-plan.json",
        "jobs/target.yaml",
        "tutor/exercise-attempts.jsonl",
        "tutor/synced-solved.json",
    ],
];

/// True when a day command may read `rel`, a path in the data folder, as
/// input. The one rule of every walker (#2168): a file that no day command
/// reads is ignored. Each command names the inputs that it can handle, and
/// hands over only for another input. A link in the place of an input hands over, but a linked
/// `settings.yaml` is followed.
pub(super) fn day_input(rel: &str) -> bool {
    if DAY_INPUTS.iter().any(|names| names.contains(&rel)) {
        return true;
    }
    let Some((folder, name)) = rel.split_once('/') else {
        return false;
    };
    let records = |rest: &str| rest.ends_with(".json") || rest.ends_with(".jsonl");
    match folder {
        "plugins" => name.contains('/'),
        "ladders" => {
            !name.contains('/')
                && name
                    .strip_suffix(".yaml")
                    .is_some_and(|stem| !stem.is_empty())
        }
        "work" => ["agents/", "live/"]
            .iter()
            .any(|sub| name.strip_prefix(sub).is_some_and(records)),
        "day" => matches!(name, "pm-edits.jsonl" | "pm-resets.json") || dated_input(name),
        "out" => name.starts_with("reports/job-switch-"),
        _ => false,
    }
}

/// Which records participate in each full reader (#3494). Shortcuts keep
/// their stricter preconditions so a record can still select the full reader.
/// A due feed turn owns live inputs, even when it runs beside a day step.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DayReader {
    Plan,
    Next,
    Focus,
    Start,
    Log,
    Grade,
    Send,
    End,
    Workday,
    Render,
    Run,
}

impl DayReader {
    pub(super) fn reads(self, rel: &str) -> bool {
        use DayReader::*;
        if self == Start {
            return true;
        }
        let workday = matches!(self, Workday | Render | Run);
        let pm = matches!(self, Grade | Send | End);
        let report = pm || self == Log;
        let watch = self == Log && crate::handover::checking_watch_inputs();
        match rel {
            "work/live-sources.yaml"
            | "work/standup.json"
            | "work/feed/direct-cycle.json"
            | "work/feed/feed-cycle.json" => false,
            // A turn regenerates the inbox. A standalone log only ranks saved questions.
            "day/suggestions.jsonl" => watch,
            "day/signal-resets.json" => report,
            // Workday plans can recover a shown update from the feed. A free
            // window in next or focus can use events to suggest an open ask.
            "work/feed/originals.jsonl" => report || workday,
            "work/feed/events.jsonl" => report || workday || matches!(self, Next | Focus),
            "day/inbox.json" => report || self == Run,
            "work/sessions.json" | "work/agents/events.jsonl" => pm || workday,
            // Manual turns check both paths before learning from sent updates.
            "day/pm-edits.jsonl" | "day/pm-resets.json" => pm || watch,
            "day/loops.json" | "day/work-history.json" => workday || self == End,
            "work/update-chat.json" => self == Render,
            "growth/days.jsonl" => matches!(self, Run | End),
            "work/team.yaml" => self == Run,
            "goals.yaml" | "work/projects.yaml" => true,
            "jobs/search.json" => !unread_search(rel),
            // Manual turns list the board and refuse a folder in its place.
            _ if BOARD_FILES.contains(&rel) => watch,
            _ if rel.starts_with("work/live/") || rel.starts_with("work/agents/") => false,
            _ if rel.starts_with("ladders/") => !workday && rel.ends_with(".yaml"),
            _ if rel.starts_with("out/reports/job-switch-") => !workday,
            _ if rel.starts_with("day/pm-sending-") => self == Send,
            _ if pm_plan_file(rel) => pm || workday,
            _ if dated_day_file(rel, "work-", ".json") => pm || workday || watch,
            _ if dated_day_file(rel, "pm-shown-", ".json") => pm || workday,
            _ if rel.starts_with("day/pm-") => pm,
            _ if rel.starts_with("day/log-") => report,
            _ if rel.starts_with("day/handoff-") => self == End,
            _ if dated_day_file(rel, "", ".jsonl") => self != Plan && !workday,
            _ if matches!(rel, ".plaintext" | "settings.yaml" | "machine.yaml")
                || super::rust28c::output_terms_file(rel)
                || plugin_file(rel) =>
            {
                true
            }
            _ => {
                !workday
                    || self == Run
                        && matches!(
                            rel,
                            "metrics.jsonl" | "work/evidence.jsonl" | "work/tasks.yaml"
                        )
            }
        }
    }

    // Links need a narrower check than folders. Conditional reads (the
    // free-window hint, meeting notes and handoffs) check at the lookup.
    pub(super) fn opens_link(self, root: &Path, rel: &str, day: chrono::NaiveDate) -> bool {
        use DayReader::*;
        let watch = self == Log && crate::handover::checking_watch_inputs();
        let growth = || careerbrew_projects::growth::grow_goal(root).is_ok_and(|g| g.is_some());
        if self == Start && !Log.reads(rel) {
            return false;
        }
        match rel {
            "work/outlook-auth.json" => {
                careerbrew_feed::sources::inventory(root).is_ok_and(|rows| {
                    rows.iter()
                        .any(|v| v["kind"] == "outlook" && v["auth"] == "device")
                })
            }
            "jobs/search-plan.json" | "jobs/target.yaml" => false,
            "jobs/search.json" if self.handled(rel) => switch_plan(root, day).is_some_and(|path| {
                !root.join(&path).is_symlink()
                    && careerbrew_workday::read_json(root, &path, Value::Null)
                        .is_ok_and(|v| v["version"] == 1)
            }),
            "tutor/exercise-attempts.jsonl" | "tutor/synced-solved.json" => {
                study_input(root, day, true).unwrap_or(false)
            }
            "growth/days.jsonl" => growth(),
            "day/inbox.json" | "metrics.jsonl" | "work/evidence.jsonl" | "work/tasks.yaml"
                if self == Run =>
            {
                growth()
            }
            "work/team.yaml" => watch || self == Run && growth(),
            "work/feed/originals.jsonl" => watch,
            _ if rel.starts_with("plugins/") => careerbrew_setup::redaction::installed()
                .is_some_and(|plugins| plugins.iter().any(|p| root.join(rel).starts_with(&p.root))),
            _ if rel.starts_with("out/reports/job-switch-") => {
                switch_plan(root, day).as_deref() == Some(rel)
            }
            _ if dated_day_file(rel, "", ".jsonl") => {
                !matches!(self, Next | Focus) && rel == format!("day/{day}.jsonl")
            }
            _ if kept_plan_file(rel) => {
                rel == format!("day/plan-{day}.json")
                    || day
                        .pred_opt()
                        .is_some_and(|d| rel == format!("day/plan-{d}.json"))
            }
            _ if watch && dated_day_file(rel, "work-", ".json") => {
                rel == format!("day/work-{day}.json")
            }
            _ if dated_day_file(rel, "work-", ".json") => (0..=CARRY_DAYS)
                .any(|n| rel == format!("day/work-{}.json", day - chrono::Duration::days(n))),
            _ if rel.starts_with("day/handoff-") => {
                self == End && rel == format!("day/handoff-{day}.json")
            }
            _ if rel.starts_with("day/log-") => rel == format!("day/log-{day}.md"),
            _ if rel.starts_with("day/pm-sending-") => false,
            _ if pm_plan_file(rel) => false, // checked in sent_walk before opening the candidate
            _ if dated_day_file(rel, "pm-shown-", ".json") => {
                rel == format!("day/pm-shown-{day}.json")
            }
            _ if dated_day_file(rel, "pm-", ".md") => rel == format!("day/pm-{day}.md"),
            _ => true,
        }
    }

    // Defer even the file type until the hint or PM lookup needs this record.
    pub(super) fn deferred(self, rel: &str) -> bool {
        match self {
            Self::Next | Self::Focus => rel == "work/feed/events.jsonl",
            Self::Render if rel == "work/update-chat.json" => true,
            Self::Run | Self::Render | Self::Workday => {
                matches!(rel, "work/feed/events.jsonl" | "work/feed/originals.jsonl")
                    || dated_day_file(rel, "pm-shown-", ".json")
            }
            _ => false,
        }
    }

    /// The planner, PM snapshot, draft and send readers validate their own data.
    /// Their inputs need no second shape check in the directory walker.
    pub(super) fn handled(self, rel: &str) -> bool {
        (self == Self::End && rel.starts_with("ladders/") && super::rust28c::output_terms_file(rel))
            || (rel == "jobs/search.json"
                && !matches!(self, Self::Run | Self::End | Self::Workday | Self::Render))
            || pm_plan_file(rel)
            || dated_day_file(rel, "pm-", ".md")
            || dated_day_file(rel, "pm-shown-", ".json")
            || (self == Self::Send && dated_day_file(rel, "pm-sending-", ".json"))
            || matches!(
                rel,
                "day/pm-edits.jsonl"
                    | "day/pm-resets.json"
                    | "day/signal-resets.json"
                    | "work/feed/originals.jsonl"
                    | "work/agents/events.jsonl"
            )
            || matches!(
                rel,
                "jobs/target.yaml"
                    | "jobs/search-plan.json"
                    | "tutor/exercise-attempts.jsonl"
                    | "tutor/synced-solved.json"
                    | "work/outlook-auth.json"
            )
            || rel.starts_with("out/reports/job-switch-")
    }
}

fn study_input(root: &Path, day: chrono::NaiveDate, exercise: bool) -> Option<bool> {
    use careerbrew_teacher::goals;
    root.join("goals.yaml").is_file().then_some(())?;
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let repo = super::rust21::repo()?;
    let ctx = careerbrew_web::teach_view::daily_context(
        &vault,
        repo.clone(),
        repo.join("knowledge/cards"),
    );
    let goal = goals::study_goal(&ctx, Some(day)).ok()??;
    if goals::days_left(&ctx, Some(&goal), Some(day)).ok()? == Some(0) {
        return Some(false);
    }
    if !exercise {
        return Some(goal["kind"] == "job-search");
    }
    let focus = goals::focus(&ctx, Some(&goal)).ok()?;
    Some(
        careerbrew_tutor::strings(focus.get("activities"))
            .iter()
            .any(|a| a == "exercise"),
    )
}

fn switch_plan(root: &Path, day: chrono::NaiveDate) -> Option<String> {
    study_input(root, day, false)?.then_some(())?;
    std::fs::read_dir(root.join("out/reports"))
        .ok()?
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| {
            name.strip_prefix("job-switch-")
                .and_then(|s| s.strip_suffix(".json"))
                .is_some_and(input_date)
        })
        .max()
        .map(|name| format!("out/reports/{name}"))
}

fn dated_input(name: &str) -> bool {
    let Some((stem, extension)) = name.rsplit_once('.') else {
        return false;
    };
    let Some((prefix, day)) = stem.split_at_checked(stem.len().saturating_sub(10)) else {
        return false;
    };
    matches!(
        (extension, prefix),
        (
            "json",
            "handoff-"
                | "plan-"
                | "work-"
                | "pm-sending-"
                | "pm-sent-outcome-"
                | "pm-sent-receipt-"
                | "pm-shown-"
        ) | ("md", "log-" | "pm-" | "pm-sent-")
            | ("jsonl", "")
    ) && input_date(day)
}

fn input_date(day: &str) -> bool {
    day_form(day) && !day.starts_with("0000") && day.parse::<chrono::NaiveDate>().is_ok()
}

/// A copy a sync tool leaves beside a handoff, such as
/// `handoff-2026-12-20.sync-conflict-1.json`. Python's commands never open it;
/// only the morning check reads every handoff name, and it refuses there.
pub(super) fn handoff_copy(rel: &str) -> bool {
    rel.strip_prefix("day/handoff-")
        .and_then(|rest| rest.strip_suffix(".json"))
        .and_then(|stem| stem.split_at_checked(10))
        .is_some_and(|(day, suffix)| !suffix.is_empty() && input_date(day))
}

/// Name the link at the failed read, before the command writes anything.
pub(super) fn linked_input<T>() -> Option<T> {
    if crate::handover::checking_watch_inputs() {
        return crate::handover::watch_blame("data file or folder is a link");
    }
    crate::handover::blame("A day input is a symbolic link")
}

/// These files don't select a work step or a task. The live collector owns
/// its configuration and receipts. The job search owns its target and week
/// plan. Due checks are loaded separately, after the plan is built.
/// Keep these names in day_input so a directory in place of a record still
/// fails the walkers' shape checks.
pub(super) fn planner_ignores(rel: &str) -> bool {
    matches!(
        rel,
        "jobs/search-plan.json"
            | "jobs/target.yaml"
            | "work/checks.yaml"
            | "work/standup.json"
            | "work/feed/direct-cycle.json"
            | "work/live-sources.yaml"
            | "work/live/cycles.jsonl"
            | "work/live/review-sessions.json"
    ) || ladder_file(rel)
}

/// Imported ladders are loaded by the promotion code, independently of the
/// work step list.
pub(super) fn ladder_file(rel: &str) -> bool {
    rel.strip_prefix("ladders/")
        .is_some_and(|name| !name.contains('/') && name.ends_with(".yaml"))
}

/// A sent update may supply promises to the PM reader. The plan, focus
/// and startup page do not use its text to select work.
pub(super) fn pm_history_file(rel: &str) -> bool {
    matches!(
        rel,
        careerbrew_day::pm_learn::HISTORY | careerbrew_day::pm_learn::RESETS
    ) || pm_plan_file(rel)
}

/// The inputs that `plan.build` and the commands on it never open, except the
/// goals and the job search settings (`mode.job_search_active`), which must
/// still parse (#1995).
pub(super) fn other_record(root: &Path, rel: &str) -> bool {
    match rel {
        "goals.yaml" => goals_ok(root),
        "jobs/search.json" => super::rust14::read_json(root, rel).is_some(),
        "metrics.jsonl" | "work/live/state.json" | "work/evidence.jsonl"
        // One list with the sources: the calendar loader refuses an
        // Outlook entry in either file.
        | "work/connectors.yaml"
        | "work/sources.yaml"
        // The calendar handles reconnection. The inbox handles resets.
        | "work/outlook-auth.json"
        | "day/signal-resets.json"
        | "work/tasks.yaml"
        | "work/team.yaml"
        | "day/calendars.yaml"
        | "day/inbox.json"
        | "day/suggestions.jsonl"
        | "growth/days.jsonl"
        | "tutor/exercise-attempts.jsonl"
        | "tutor/synced-solved.json"
        | "work/feed/events.jsonl"
        | "work/feed/feed-cycle.json"
        | "work/feed/originals.jsonl" => true,
        _ => {
            pm_history_file(rel)
                || dated_day_file(rel, "plan-", ".json")
                || dated_day_file(rel, "log-", ".md")
                || dated_day_file(rel, "pm-shown-", ".json")
        }
    }
}

/// A goal file `goals.load` and its readers accept: a map, or nothing, whose
/// queue (or the older `upcoming` goal) holds maps with a text date or none.
/// The check reads the YAML itself: in JSON a date looks like text.
fn goals_ok(root: &Path) -> bool {
    let Ok(vault) = careerbrew_vault::transfer::Context::from_env() else {
        return false;
    };
    let Ok(goals) = vault
        .store()
        .read_yaml(&root.join("goals.yaml"), Canon::Null, false)
    else {
        return false;
    };
    let empty =
        |value: &Canon| !careerbrew_day::truthy(Some(&careerbrew_setup::value::from_canon(value)));
    let goal_ok = |goal: &Canon| {
        matches!(goal, Canon::Map(_))
            && get(goal, "date").is_none_or(|date| matches!(date, Canon::Str(_)) || empty(date))
    };
    match &goals {
        Canon::Null => true,
        Canon::Map(_) => match get(&goals, "queue") {
            Some(Canon::List(queue)) => queue.iter().all(goal_ok),
            None | Some(Canon::Null) => {
                get(&goals, "upcoming").is_none_or(|goal| empty(goal) || goal_ok(goal))
            }
            Some(Canon::Str(text)) => text.is_empty(),
            Some(Canon::Map(rows)) => rows.is_empty(),
            Some(_) => false,
        },
        Canon::List(items) => items.is_empty(),
        _ => false,
    }
}

/// The session and loop stores as Python's `_load` accepts them. Python stops
/// on one it cannot read, so the command is its own then.
fn stores_ok(root: &Path) -> bool {
    let sessions = !root.join("work/sessions.json").exists()
        || (careerbrew_sessions::sessions::load(root).is_ok()
            && read_json(root, "work/sessions.json").is_some_and(|store| {
                let rows = |key: &str| match get(&store, key) {
                    None => Some(&[][..]),
                    value => list(value),
                };
                rows("sessions").is_some_and(|rows| rows.iter().all(session_ok))
                    && rows("claims").is_some_and(|rows| rows.iter().all(claim_ok))
            }));
    sessions
        && (!root.join("day/loops.json").exists() || careerbrew_workexec::watch::load(root).is_ok())
        && agent_events_ok(root)
        && promises_ok(root)
}

/// `agents.load` reads each row as a mapping.
pub(super) fn agent_events_ok(root: &Path) -> bool {
    let rel = root.join("work/agents/events.jsonl");
    if !rel.exists() {
        return true;
    }
    careerbrew_vault::transfer::Context::from_env().is_ok_and(|vault| {
        vault
            .store()
            .read_jsonl(&rel, false)
            .is_ok_and(|rows| rows.iter().all(|row| matches!(row, Canon::Map(_))))
    })
}

/// Python stops on a promise with no title, and on a PM update promise with a
/// missing or odd field.
pub(super) fn promises_ok(root: &Path) -> bool {
    if !root.join("work/projects.yaml").exists() {
        return true;
    }
    let Some(file) = read_yaml(root, "work/projects.yaml") else {
        return false;
    };
    let Some(Canon::Map(projects)) = get(&file, "projects") else {
        return true;
    };
    projects.iter().all(|(_, project)| {
        get(project, "promise").is_none_or(|promise| {
            !matches!(promise, Canon::Map(_))
                || (string(project, "title").is_some()
                    && (string(promise, "source") != Some("pm-update") || pm_promise_ok(promise)))
        })
    })
}

/// The fields `pm_promises` reads on its own records without a check.
fn pm_promise_ok(promise: &Canon) -> bool {
    let text_or_absent =
        |key: &str| get(promise, key).is_none_or(|value| matches!(value, Canon::Str(_)));
    let map_or_empty = |key: &str| {
        get(promise, key).is_none_or(|value| {
            matches!(value, Canon::Map(_))
                || !careerbrew_day::truthy(Some(&careerbrew_setup::value::from_canon(value)))
        })
    };
    string(promise, "due").is_some()
        && matches!(
            get(promise, "weight"),
            Some(Canon::Int(_) | Canon::Float(_))
        )
        && text_or_absent("pm_day")
        && text_or_absent("identity_digest")
        && map_or_empty("pm_observation")
        && map_or_empty("pm_decision")
        // Python hashes it and stops on a list or a map.
        && !matches!(
            get(promise, "parent"),
            Some(Canon::List(_) | Canon::Map(_))
        )
}

/// The day command reads today's file and carries from yesterday's. A damaged
/// one gets another answer, or other words, from Python. With `any_shape`, one
/// that parses and is no map passes: Python reads it as empty (#2413).
pub(super) fn recent_day_files_ok(root: &Path, any_shape: bool) -> bool {
    let today = careerbrew_workday::today();
    [Some(today), today.pred_opt()]
        .into_iter()
        .flatten()
        .all(|day| {
            let rel = format!("day/work-{day}.json");
            !root.join(&rel).exists()
                || read_json(root, &rel)
                    .is_some_and(|got| any_shape || matches!(got, Canon::Map(_)))
        })
}

/// Python never reads job-search state on a corporate machine, so a damaged
/// file there stops nothing (#2411).
fn unread_search(rel: &str) -> bool {
    rel == "jobs/search.json" && careerbrew_setup::machine::role().is_ok_and(|r| r == "corporate")
}

pub(super) fn dated_day_file(rel: &str, prefix: &str, suffix: &str) -> bool {
    rel.strip_prefix("day/")
        .and_then(|name| name.strip_prefix(prefix))
        .and_then(|name| name.strip_suffix(suffix))
        .is_some_and(day_form)
}

// The dispatcher checks plugin steps and resources. Keep the separate
// day start and day run callers on their own original input set.
pub(super) fn used_day_file(rel: &str) -> bool {
    matches!(rel, "work/update-chat.json" | "day/work-history.json")
        || session_file_ok(rel)
        || start_file_ok(rel)
        || end_first::end_file_ok(rel)
}

fn kept_plan_file(rel: &str) -> bool {
    rel.strip_prefix("day/plan-")
        .and_then(|name| name.strip_suffix(".json"))
        .is_some_and(day_form)
}

pub(super) fn pm_plan_file(rel: &str) -> bool {
    let Some(name) = rel.strip_prefix("day/") else {
        return false;
    };
    name.strip_prefix("pm-sent-").is_some_and(|name| {
        name.strip_prefix("receipt-")
            .or_else(|| name.strip_prefix("outcome-"))
            .and_then(|name| name.strip_suffix(".json"))
            .or_else(|| name.strip_suffix(".md"))
            .is_some_and(day_form)
    })
}

fn plugin_file(rel: &str) -> bool {
    rel == super::PLUGIN_LOCK || rel.starts_with("plugins/")
}

/// The files only `day start` reads beyond the plan home: projects, the
/// machine record and the dated handoffs (`rust28b_day.rs` checks them).
fn session_file_ok(rel: &str) -> bool {
    matches!(
        rel,
        "work/sessions.json"
            | "work/board.jsonl"
            | "work/.board.jsonl.lock"
            | "work/.sessions.json.lock"
            | "work/agents/events.jsonl"
            | "work/agents/.lock"
            | "work/agents/.events.jsonl.lock"
            | "day/loops.json"
            | "day/.loops.json.lock"
    )
}

fn start_file_ok(rel: &str) -> bool {
    if matches!(
        rel,
        "work/projects.yaml" | "work/.projects.yaml.lock" | "machine.yaml"
    ) {
        return true;
    }
    let Some(name) = rel.strip_prefix("day/") else {
        return false;
    };
    let dated = |prefix: &str, suffix: &str| {
        name.strip_prefix(prefix)
            .and_then(|rest| rest.strip_suffix(suffix))
            .is_some_and(day_form)
    };
    dated("handoff-", ".json") || dated(".handoff-", ".json.lock")
}

/// `plan_home_ok`, where `extra` names more files a command reads itself.
fn plan_home_with(
    root: &Path,
    dir: &Path,
    linked_day: Option<&Path>,
    reader: Option<DayReader>,
    extra: &dyn Fn(&str) -> bool,
) -> Option<()> {
    for entry in std::fs::read_dir(dir).ok().at(Stage::FOLDER)? {
        let path = entry.ok()?.path();
        let rel = path.strip_prefix(root).ok()?.to_str()?;
        if day_input(rel) && reader.is_some_and(|r| !r.reads(rel) || r.deferred(rel)) {
            continue;
        }
        let Some(mut meta) = super::day_entry(&path).ok().at(Stage::FILE_METADATA)? else {
            continue;
        };
        if meta.file_type().is_symlink() {
            // The workday clock is pinned only after this walk.
            if let Some(r) = reader.filter(|_| day_input(rel)) {
                let (_, today, _) = super::rust16::local_now(root)?;
                if !r.opens_link(root, rel, today.parse().ok()?) {
                    continue;
                }
            }
            if !day_input(rel) && !day_folder(rel, &path) {
                continue;
            }
            if rel == "settings.yaml" && path.is_file() {
                meta = std::fs::metadata(&path).ok().at(Stage::SETTINGS_LINK)?;
            } else if rel != "day"
                || std::fs::canonicalize(&path).ok().as_deref() != linked_day
                || linked_day.is_none()
            {
                return linked_input();
            } else {
                plan_home_with(root, &path, linked_day, reader, extra)?;
                continue;
            }
        }
        // A linked day folder inside the root is already checked under day/.
        if meta.is_dir() {
            // A folder where a command expects a file stops Python.
            if day_input(rel)
                && [".json", ".jsonl", ".yaml"]
                    .iter()
                    .any(|end| rel.ends_with(end))
            {
                return None;
            }
            if day_folder(rel, &path) && Some(path.as_path()) != linked_day {
                plan_home_with(root, &path, linked_day, reader, extra)?;
            }
            continue;
        }
        if day_input(rel)
            && !handoff_copy(rel)
            && !reader.is_some_and(|r| r.handled(rel))
            && !plan_file_ok(rel)
            && !initial_list_ok(root, rel)
            && !extra(rel)
        {
            return None;
        }
    }
    Some(())
}

/// True when `value` is a string, or a list of strings.
fn strings_ok(value: &Value) -> bool {
    value.is_string()
        || value
            .as_array()
            .is_some_and(|items| items.iter().all(Value::is_string))
}

fn small_int(value: &Value) -> bool {
    value.as_i64().is_some_and(|n| (0..=1_000_000).contains(&n))
}

/// A work step with fields the native plan reads. Verify is checked before execution.
const ALIASES: &[(&str, &str)] = &[
    ("operator_turn", "operatorTurn"),
    ("long_running", "longRunning"),
];

/// Where a settings step spells a field both ways, keeps the spelling written
/// later, whose value Python takes (#2346).
fn keep_later_aliases(root: &Path, settings: &mut Value) -> Option<()> {
    let Some(steps) = settings.get_mut("work_steps").and_then(Value::as_array_mut) else {
        return Some(());
    };
    let both = |step: &Value| {
        ALIASES
            .iter()
            .any(|(a, b)| step.get(a).is_some() && step.get(b).is_some())
    };
    if !steps.iter().any(both) {
        return Some(());
    }
    let written = super::rust14::read_yaml(root, "settings.yaml")?;
    let written = list(get(&written, "work_steps"))?;
    if written.len() != steps.len() {
        return None;
    }
    for (step, written) in steps.iter_mut().zip(written) {
        let (Some(step), Canon::Map(pairs)) = (step.as_object_mut(), written) else {
            continue;
        };
        let at = |name: &str| {
            pairs
                .iter()
                .position(|(key, _)| matches!(key, Canon::Str(key) if key == name))
        };
        for &(a, b) in ALIASES {
            if step.contains_key(a) && step.contains_key(b) {
                step.remove(if at(a)? < at(b)? { a } else { b });
            }
        }
    }
    Some(())
}

fn work_step_ok(item: &Value, opts: Opts) -> bool {
    if item.is_string() {
        return true;
    }
    let Some(map) = item.as_object() else {
        return false;
    };
    map.get("step").is_some_and(Value::is_string)
        && map.iter().all(|(key, value)| match key.as_str() {
            "step" | "about" => value.is_string(),
            "verify" | "timeout" if opts.step_errors || value.is_null() => true,
            "verify" => value.as_str().is_some_and(|verify| {
                verify.is_empty() || careerbrew_vault::cli::editor_argv(verify).is_ok()
            }),
            "timeout" => small_int(value),
            "long_running" | "longRunning" => value.is_boolean(),
            "operator_turn" | "operatorTurn" => value.is_boolean(),
            // `steps::declared` checks them, and words what is wrong.
            "cycle" | "review_ask_cycle" | "watch" => true,
            "teams" | "oncall" => true,
            "scope" | "after" | "uses" => strings_ok(value),
            _ => false,
        })
}

fn plan_settings_ok(settings: &Value, opts: Opts) -> bool {
    let Some(map) = settings.as_object() else {
        return settings.is_null();
    };
    map.iter().all(|(key, value)| match key.as_str() {
        "timezone" => true,
        "selected_team" if opts.team => value.is_null() || value.is_string(),
        "pm_report_title" | "pm_send_via" | "pm_email" | "pm_slack" | "target_level" | "ladder"
            if opts.ending =>
        {
            value.is_string()
        }
        // `day render` writes no page only with `run_pages` off.
        "run_pages" => {
            value.as_bool() == Some(true) || (opts.pages_off && value.as_bool() == Some(false))
        }
        "work_step_timeout" if opts.report_timeout => true,
        "work_step_timeout" => value.as_i64().is_some_and(|n| (1..=1440).contains(&n)),
        // `workexec::timing` flags a slow step with it.
        "work_slow_percent" => value.as_i64().is_some_and(|n| (0..=1000).contains(&n)),
        "pm_report_title" | "pm_send_via" | "pm_email" | "pm_slack" if opts.records => {
            value.is_string()
        }
        "feed_tool_sources" if opts.clock_end => strings_ok(value),
        "project_priority" | "feed_tool_sources" if opts.records => strings_ok(value),
        "work_end" if opts.clock_end || opts.report_timeout => {
            value.as_str().is_some_and(super::rust16::wrap_clock_form)
        }
        "work_start" if opts.used && !opts.ending => true,
        "work_start" | "work_end" if opts.used => value.as_str().is_some_and(clock_shape),
        "live_source_max_age_minutes" if opts.used => small_int(value),
        "work_wrap_minutes" if opts.used => value.as_i64().is_some_and(|n| (0..1440).contains(&n)),
        "work_days" if opts.used => value.as_array().is_some_and(|days| {
            days.iter()
                .all(|day| day.as_u64().is_some_and(|day| day < 7))
        }),
        "agent_keep_days" | "agent_quiet_minutes" | "work_session_cap" if opts.used => {
            small_int(value)
        }
        // `steps.validate` reads null and an empty text as no step.
        "work_steps" if value.is_null() || value.as_str() == Some("") => true,
        "work_steps" => value
            .as_array()
            .is_some_and(|items| items.iter().all(|item| work_step_ok(item, opts))),
        // Only the watcher, `notify` and voice practice read these, and
        // Python reads a setting when it is used (#2165).
        _ if key.starts_with("notify_") || key.starts_with("stt_") => true,
        // `day start` reads its probe and checkouts itself (rust-29h).
        "work_signin_probe" => opts.after_start() && value.is_string(),
        "work_checkouts" => opts.after_start() && value.is_array() && strings_ok(value),
        // Work-day steps read their own settings. The initial ladder and
        // backup destination do not determine the step list.
        "selected_team"
        | "work_start"
        | "work_end"
        | "work_days"
        | "work_wrap_minutes"
        | "project_priority"
        | "feed_tool_sources"
        | "live_source_max_age_minutes"
        | "agent_keep_days"
        | "agent_quiet_minutes"
        | "work_session_cap"
        | "pm_report_title"
        | "pm_send_via"
        | "pm_email"
        | "pm_slack" => false,
        _ => true,
    })
}

const ROW_TEXT: &[&str] = &[
    "step",
    "status",
    "summary",
    "needs_you",
    "link",
    "at",
    "started",
    "verify",
    "error_class",
    "next",
    "ended",
];

fn row_ok(row: &Value, extra_rows: bool) -> bool {
    let Some(map) = row.as_object() else {
        return false;
    };
    let step = map.get("step").and_then(Value::as_str).unwrap_or("");
    let status = map
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("waiting");
    let started = map.get("started").and_then(Value::as_str).unwrap_or("");
    step.starts_with('/')
        && (careerbrew_workday::status::STATUSES.contains(&status)
            || status == careerbrew_workday::status::SKIPPED)
        && (started.is_empty() || aware_stamp(started))
        && map.iter().all(|(key, value)| match key.as_str() {
            k if ROW_TEXT.contains(&k) => value.is_string(),
            "attempt" => small_int(value),
            "retry" | "timed_out" => value.is_boolean(),
            "seconds" => value.is_null() || small_int(value),
            _ => extra_rows,
        })
}

fn question_ok(question: &Value, opts: Opts) -> bool {
    let Some(map) = question.as_object() else {
        return false;
    };
    let recheck = map.get("recheck").and_then(Value::as_str).unwrap_or("");
    map.get("id")
        .and_then(Value::as_str)
        .is_some_and(|id| !id.is_empty())
        && (opts.started
            || match careerbrew_workday::questions::kind(recheck).as_str() {
                "none" | "url" => true,
                // A failed start asks one. No check or end runs it.
                "signin" => opts.daily,
                "command" => opts.used && super::rust28b::day::rest::probe_ok(recheck).is_some(),
                "review-pr" => opts.used,
                _ => false,
            })
        && map.iter().all(|(key, value)| match key.as_str() {
            "id" | "step" | "text" | "pick" | "createdAt" | "recheck" | "source" | "closed"
            | "closedAt" => value.is_string(),
            "options" | "steps" => value
                .as_array()
                .is_some_and(|items| items.iter().all(Value::is_string)),
            // `questions.stamp`'s live check.
            "checkedAt" | "evidence" => opts.stamped && value.is_string(),
            _ => false,
        })
}

/// One `day/work-<day>.json` in the shape careerbrew writes. A start record
/// needs `Opts::after_start`: a failed sign-in probe changes the stages.
fn day_file_shape_ok(data: &Value, opts: Opts) -> bool {
    let Some(map) = data.as_object() else {
        // `status._data` reads it as an empty record, and the end writes over it.
        return opts.ended;
    };
    map.iter().all(|(key, value)| match key.as_str() {
        "day" => value.as_str().is_some_and(day_form),
        "version" => value
            .as_i64()
            .is_some_and(|v| v <= careerbrew_workday::status::SCHEMA_VERSION),
        "updated_at" => value.is_string(),
        "last_finished" => value
            .as_object()
            .is_some_and(|steps| steps.values().all(history_entry_ok)),
        "rows" => value.as_array().is_some_and(|rows| {
            let mut steps: Vec<&str> = Vec::new();
            rows.iter().all(|row| {
                let step = row.get("step").and_then(Value::as_str).unwrap_or("");
                let fresh = !steps.contains(&step);
                steps.push(step);
                fresh && row_ok(row, opts.extra_rows)
            })
        }),
        "handled" => value
            .as_object()
            .is_some_and(|items| items.values().all(Value::is_string)),
        "questions" => value
            .as_array()
            .is_some_and(|items| items.iter().all(|q| question_ok(q, opts))),
        "start" => value
            .as_object()
            .is_some_and(|start| start.is_empty() || (opts.after_start() && start_ok(start))),
        // `day end`'s records: only the commands that read them allow them.
        "end" | "wrapup" => opts.ended && value.is_object(),
        "pm_asked" => value.is_string(),
        "goals" => value
            .as_object()
            .is_some_and(|lines| lines.values().all(Value::is_string)),
        "wrap_control" => value.as_object().is_some_and(|control| {
            control.iter().all(|(key, value)| match key.as_str() {
                "at" => value
                    .as_str()
                    .is_some_and(|at| at.is_empty() || clock_shape(at)),
                "changed_at" => value.is_string(),
                "hold" => value.is_boolean(),
                _ => false,
            })
        }),
        _ => false,
    })
}

/// A saved `day start` record `start.late` reads: no `signin`, or a
/// mapping (a failed one moves the sign-in steps last, `signin_failed`).
fn start_ok(start: &serde_json::Map<String, Value>) -> bool {
    match start.get("signin") {
        None => true,
        Some(sign) => sign
            .as_object()
            .is_some_and(|sign| sign.get("status").is_none_or(Value::is_string)),
    }
}

/// `start.late`'s test: today's start record says the sign-in probe failed.
pub(super) fn signin_failed(root: &Path, day: chrono::NaiveDate) -> Option<bool> {
    let rel = format!("day/work-{day}.json");
    if !root.join(&rel).exists() {
        return Some(false);
    }
    let data = careerbrew_workday::read_json(root, &rel, Value::Object(Default::default())).ok()?;
    Some(
        data.get("start")
            .and_then(|start| start.get("signin"))
            .and_then(|sign| sign.get("status"))
            .and_then(Value::as_str)
            == Some("failed"),
    )
}

fn history_entry_ok(entry: &Value) -> bool {
    entry.as_object().is_some_and(|entry| {
        entry.iter().all(|(key, value)| match key.as_str() {
            "seconds" => value.is_null() || small_int(value),
            "status" => value.is_string(),
            _ => false,
        })
    })
}

fn history_ok(data: &Value) -> bool {
    let Some(map) = data.as_object() else {
        return false;
    };
    map.iter().all(|(key, value)| {
        key == "days"
            && value.as_object().is_some_and(|days| {
                days.iter().all(|(day, steps)| {
                    day_form(day)
                        && steps
                            .as_object()
                            .is_some_and(|steps| steps.values().all(history_entry_ok))
                })
            })
    })
}

/// The steps of `plan.build()["steps"]` (after `stages.build`), their
/// names, and the previous workday whose sent-day lock `pm_promises.view`
/// opens.
pub(super) struct Plan {
    pub(super) steps: Vec<Value>,
    /// How many stages `stages.build` made (`len(plan["stages"])`).
    stages: usize,
    names: Vec<String>,
    pub(super) prior: String,
    work_days: Vec<u64>,
    /// The installed plugins, whose steps the plan holds.
    pub(super) installed: Vec<Installed>,
    /// Declared steps that the team or on-call gate left out (issue #35).
    pub(super) skipped: Vec<careerbrew_workday::gate::Skipped>,
}

impl Plan {
    pub(super) fn is_workday(&self, date: chrono::NaiveDate) -> bool {
        self.work_days.contains(&weekday(date))
    }
}

fn weekday(date: chrono::NaiveDate) -> u64 {
    use chrono::Datelike;
    u64::from(date.weekday().num_days_from_monday())
}

/// Builds the plan's steps as Python does, or None when Python could read
/// the home differently. Writes nothing (it pins the clock variables).
fn plan(ctx: &Ctx) -> Option<Plan> {
    plan_with(
        ctx,
        Opts {
            reader: Some(DayReader::Run),
            read_unmarked: true,
            empty_days: true,
            team: true,
            ..day_opts()
        },
    )
}

/// The plan that supplies both the step labels and the PM lock date for history.
pub(super) fn history_plan(ctx: &Ctx) -> Option<Plan> {
    plan_with(
        ctx,
        Opts {
            read_unmarked: true,
            team: true,
            names_only: true,
            ..day_opts()
        },
    )
}

fn writable_plan(ctx: &Ctx, team: bool, question_sources: bool) -> Option<Plan> {
    plan_with(
        ctx,
        Opts {
            linked_day: true,
            team,
            question_sources,
            ..day_opts()
        },
    )
}

fn day_opts() -> Opts {
    Opts {
        reader: Some(DayReader::Workday),
        used: true,
        records: true,
        daily: true,
        stamped: true,
        ended: true,
        extra_rows: true,
        pages_off: true,
        ..Opts::default()
    }
}

/// What a command lets `plan_with` accept beyond `plan`'s home.
#[derive(Clone, Copy, Default)]
pub(super) struct Opts {
    pub(super) reader: Option<DayReader>,
    /// A plan reader can open sealed records even when the process sets
    /// encryption off and the folder has no plaintext marker.
    pub(super) read_unmarked: bool,
    /// Day files may hold `day end`'s `end` and `wrapup` records.
    pub(super) ended: bool,
    /// The settings may hold `run_pages: false`.
    pub(super) pages_off: bool,
    /// The `day start` home: day files may hold a start record whose
    /// sign-in did not fail (`start.late` then moves no step), the folder
    /// may hold the files `start_file_ok` names.
    pub(super) started: bool,
    /// Questions may hold `questions.stamp`'s `checkedAt` and `evidence`.
    pub(super) stamped: bool,
    /// The folder may hold the files `end_first::end_file_ok` names.
    pub(super) ending: bool,
    /// The watch pass already saved and locked its loop record.
    pub(super) clock_end: bool,
    /// The home of a command that runs after `day start` in the same day:
    /// what the start wrote (its record, settings, sign-in question and
    /// handoffs).
    pub(super) daily: bool,
    /// The folder may hold the files `session_file_ok` names.
    pub(super) sessions: bool,
    /// The work-day runner can read normal saved session and day outputs.
    pub(super) used: bool,
    /// Source discovery for updates never opens the evidence log.
    pub(super) discover_sources: bool,
    /// The command only builds the plan: the home may hold `other_record`.
    pub(super) records: bool,
    /// The command reads the step names only, and checks the history itself.
    pub(super) names_only: bool,
    /// The day writers accept a healthy directory link at day/.
    pub(super) linked_day: bool,
    pub(super) extra_rows: bool,
    pub(super) team: bool,
    pub(super) question_sources: bool,
    pub(super) growth: bool,
    /// The dated plan files the day's first end saved: a repeated end reads none.
    pub(super) kept_plans: bool,
    /// Check and update report invalid step declarations to the caller.
    pub(super) step_errors: bool,
    /// A status file that is no map reads as empty on every day, as Python
    /// reads it: `day run` and `day update` (#2413).
    pub(super) empty_days: bool,
    // The plan reports the raw default. Only running steps need arithmetic.
    pub(super) report_timeout: bool,
}

impl Opts {
    fn after_start(self) -> bool {
        self.started || self.daily
    }
}

/// Writers still require a file marker when encryption is disabled.
fn plan_store_ok(root: &Path, read_unmarked: bool) -> Option<bool> {
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let marker = root.join(".plaintext");
    Some(
        context.store().encryption_enabled()
            || marker.is_file()
            || (read_unmarked && !marker.try_exists().ok()?),
    )
}

/// `plan`, with the extra records `opts` names.
pub(super) fn plan_with(ctx: &Ctx, opts: Opts) -> Option<Plan> {
    plan_result(ctx, opts)?.ok()
}

pub(super) fn plan_result(ctx: &Ctx, opts: Opts) -> Option<careerbrew_projects::Result<Plan>> {
    let root = ctx.root.as_path();
    if !opts.started && !plan_store_ok(root, opts.read_unmarked).at(Stage::STORE)? {
        return None;
    }
    let day_path = root.join("day");
    let linked_day = if opts.linked_day
        && std::fs::symlink_metadata(&day_path).is_ok_and(|meta| meta.is_symlink())
    {
        let target = std::fs::canonicalize(&day_path).ok().at(Stage::DAY_LINK)?;
        let resolved_root = std::fs::canonicalize(root).ok().at(Stage::DATA_FOLDER)?;
        if !target.is_dir() || resolved_root.starts_with(&target) {
            return None;
        }
        Some(target)
    } else {
        None
    };
    let reader = opts.reader;
    plan_home_with(root, root, linked_day.as_deref(), reader, &|rel| {
        (opts.started && start_file_ok(rel))
            || (opts.daily && rel.starts_with("day/") && start_file_ok(rel))
            || (opts.ending && (end_first::end_file_ok(rel) || end_first::configured_file(rel)))
            // The owner's end checks this history before building the log.
            || (opts.ending && !opts.clock_end && rel == careerbrew_projects::checks::FILE)
            || (opts.clock_end && end_first::clock_loop_file(rel))
            || (opts.sessions && session_file_ok(rel))
            || (opts.used && used_day_file(rel))
            || (opts.discover_sources && rel == "work/evidence.jsonl")
            || (opts.records && (unread_search(rel) || other_record(root, rel)))
            || (opts.started && pm_plan_file(rel))
            || (opts.question_sources && review_file(rel))
            || (opts.growth
                && matches!(
                    rel,
                    "goals.yaml"
                        | "work/tasks.yaml"
                        | "work/.tasks.yaml.lock"
                        | "day/inbox.json"
                        | "day/inbox.lock"
                        | "growth/days.jsonl"
                ))
            || (opts.kept_plans && kept_plan_file(rel))
            || plugin_file(rel)
    })
    .at(Stage::PLAN_INPUTS)?;
    // A home in daily use holds these; a broken one stops Python.
    if (opts.used || opts.records) && !recent_day_files_ok(root, opts.empty_days || opts.ended) {
        return None.at(Stage::RECENT_DAYS);
    }
    if opts.records {
        super::rust28b::day::machine_ok(root).at(Stage::MACHINE)?;
        if !stores_ok(root) {
            return None.at(Stage::RECORDS);
        }
    }
    let installed = plan_plugins(ctx).at(Stage::PLUGINS)?;
    if opts.used && !opts.started {
        super::rust28b::day::projects_ok(root).at(Stage::PROJECTS)?;
    }
    let mut settings = pin_clock(root).at(Stage::CLOCK)?;
    keep_later_aliases(root, &mut settings).at(Stage::SETTINGS)?;
    if !plan_settings_ok(&settings, opts) {
        return None;
    }
    let layers = if opts.team && !installed.is_empty() {
        let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
        let selected = settings
            .get("selected_team")
            .map(careerbrew_setup::value::to_canon);
        careerbrew_setup::team_settings::layers(&vault, selected.as_ref(), false)
            .ok()
            .at(Stage::TEAM_SETTINGS)?
    } else {
        Default::default()
    };
    let days = settings.get("work_days").cloned().or_else(|| {
        layers
            .get("work_days")
            .map(|(days, _)| careerbrew_setup::value::from_canon(days))
    });
    let work_days = match days {
        Some(days) => days
            .as_array()?
            .iter()
            .map(Value::as_u64)
            .collect::<Option<Vec<_>>>()?,
        None => vec![0, 1, 2, 3, 4],
    };
    let day = careerbrew_workday::today();
    let mut at = day;
    for n in 0..=CARRY_DAYS {
        let rel = format!("day/work-{at}.json");
        if root.join(&rel).exists() {
            let empty = Value::Object(Default::default());
            let data = careerbrew_workday::read_json(root, &rel, empty)
                .ok()
                .at(Stage::DAY_RECORD)?;
            // Python reads an older file that is not a map as empty (#2110).
            // `day question add` takes that only before yesterday.
            let empty_day = (opts.empty_days || opts.linked_day && n > 1) && !data.is_object();
            if !empty_day && !day_file_shape_ok(&data, opts) {
                return None;
            }
        }
        if n < CARRY_DAYS {
            at = at.pred_opt()?;
        }
    }
    let history = "day/work-history.json";
    if !opts.names_only && root.join(history).exists() {
        let empty = Value::Object(Default::default());
        // As Python: a history nobody can read counts as empty, and the next
        // finished step moves it aside. It stops on one it cannot open, so
        // hand that over before any write.
        std::fs::read(root.join(history)).ok().at(Stage::HISTORY)?;
        if careerbrew_workday::read_json(root, history, empty).is_ok_and(|data| !history_ok(&data))
        {
            return None;
        }
    }
    let configured = settings
        .get("work_steps")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let timeout = settings
        .get("work_step_timeout")
        .cloned()
        .unwrap_or_else(|| Value::from(30));
    let sets = plugin_steps(&installed);
    let found = match careerbrew_workday::steps::declared(root, &configured, &sets, timeout) {
        Ok(found) => found,
        // Python validates an installed plugin's manifest before reading its
        // steps, and words a manifest error differently from a settings error.
        Err(error)
            if opts.step_errors
                && careerbrew_workday::steps::validate(&configured, "settings")
                    .err()
                    .as_ref()
                    == Some(&error) =>
        {
            return Some(Err(error));
        }
        Err(_) => return None,
    };
    if opts.step_errors
        && !plan_settings_ok(
            &settings,
            Opts {
                step_errors: false,
                ..opts
            },
        )
    {
        return None;
    }
    let team = settings
        .get("selected_team")
        .and_then(Value::as_str)
        .unwrap_or("");
    // Read before the gate: it starts the on-call command (issue #35).
    let signin = opts.after_start() && signin_failed(root, day).at(Stage::SIGN_IN)?;
    let (found, skipped) = careerbrew_workday::gate::apply(
        root,
        found,
        team,
        &crate::handover::program_started,
        &|| super::oncall::pagerduty(root, &installed),
    )
    .ok()?;
    // `start.late`: today's failed sign-in probe moves the sign-in steps last.
    let mut late = std::collections::BTreeSet::new();
    if signin {
        for step in &found {
            let browser = step
                .get("uses")
                .and_then(Value::as_array)
                .is_some_and(|uses| {
                    uses.iter()
                        .any(|u| u.as_str().is_some_and(|u| u.starts_with("browser:")))
                });
            if browser {
                late.insert(step.get("step").and_then(Value::as_str)?.to_owned());
            }
        }
    }
    let (steps, stages) = match careerbrew_workday::stages::build(&found, &late) {
        Ok(plan) => plan,
        Err(error) => return Some(Err(error)),
    };
    let stages = stages.len();
    let names = steps
        .iter()
        .map(|s| s.get("step").and_then(Value::as_str).map(str::to_owned))
        .collect::<Option<Vec<_>>>()?;
    let Ok(prior) = careerbrew_day::promises::view::sent_lookup(
        root,
        day,
        &|date| work_days.contains(&weekday(date)),
        reader.is_some(),
    ) else {
        return linked_input();
    };
    Some(Ok(Plan {
        steps,
        stages,
        names,
        prior: prior.to_string(),
        work_days,
        installed,
        skipped,
    }))
}

/// Python's message when the configured steps cannot make a plan: a bad
/// field, or steps that wait for each other or for one that never ends.
fn staging_fault(ctx: &Ctx) -> Option<String> {
    let installed = plan_plugins(ctx)?;
    let mut settings = pin_clock(&ctx.root)?;
    // Without it, a field spelt both ways can print a fault Python has not.
    keep_later_aliases(&ctx.root, &mut settings)?;
    let configured = settings.get("work_steps").cloned();
    let configured = configured.unwrap_or_else(|| Value::Array(Vec::new()));
    let timeout = settings.get("work_step_timeout").and_then(Value::as_i64);
    let sets = plugin_steps(&installed);
    // A bad step of a plugin is a fault of its manifest: Python words that one.
    if sets
        .iter()
        .any(|(origin, raw)| careerbrew_workday::steps::validate(raw, origin).is_err())
    {
        return None;
    }
    let own = careerbrew_workday::steps::validate(&configured, "settings").err();
    let found =
        careerbrew_workday::steps::declared(&ctx.root, &configured, &sets, timeout.unwrap_or(30));
    found
        .map_or(own, |found| {
            careerbrew_workday::stages::build(&found, &Default::default()).err()
        })
        .filter(|error| error.class == "StepError")
        .map(|error| error.message.to_string())
}

/// Each plugin's `work_steps`, under the origin Python gives them.
pub(super) fn plugin_steps(installed: &[Installed]) -> Vec<(String, Value)> {
    installed
        .iter()
        .map(|p| {
            let steps = p.manifest.get("work_steps").cloned();
            (format!("plugin:{}", p.name), steps.unwrap_or(Value::Null))
        })
        .collect()
}

pub(super) fn unread_record(rel: &str) -> Outcome {
    super::rust28c::damaged_stop(format!("Cannot read {rel}. Restore it from a good backup."))
}

pub(super) fn pm_input_stop(root: &Path, prior: &str) -> Option<Outcome> {
    let rel = careerbrew_day::pm_learn::damaged_input(root, prior)?;
    if rel == careerbrew_day::pm_learn::sent_relative(prior) {
        let mut stop = super::rust28c::damaged_stop(format!(
            "Cannot read the previous workday's sent PM update ({rel}). Restore it from a good backup before sending."
        ));
        stop.code = 2;
        return Some(stop);
    }
    Some(unread_record(&rel))
}

/// Read the plan's PM inputs under the previous workday's sent-day lock
/// and then the feed lock, as `pm_promises.view` does.
pub(super) fn plan_locks(root: &Path, plan: &Plan) -> Option<()> {
    careerbrew_day::promises::view::check_snapshot(root, &plan.prior).ok()
}

fn plan_lock_paths(root: &Path, prior: &str) -> [std::path::PathBuf; 2] {
    [
        root.join(format!("day/.pm-sent-{prior}.lock")),
        root.join("work/feed/.lock"),
    ]
}

/// Reject a known bad lock or parent before creating either lock file.
pub(super) fn plan_locks_ready(root: &Path, plan: &Plan) -> Option<()> {
    use std::io::ErrorKind::NotFound;
    for path in plan_lock_paths(root, &plan.prior) {
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => {}
            Err(error) if error.kind() == NotFound => {}
            _ => return None,
        }
        for parent in path
            .ancestors()
            .skip(1)
            .take_while(|parent| *parent != root)
        {
            match std::fs::metadata(parent) {
                Ok(meta) if meta.is_dir() => {}
                Err(error) if error.kind() == NotFound => {}
                _ => return None,
            }
        }
    }
    Some(())
}

pub(super) fn lock_plan_inputs(root: &Path, prior: &str) -> Option<()> {
    let [sent, feed] = plan_lock_paths(root, prior);
    let _sent = careerbrew_vault::lock::acquire_exact(&sent).ok()?;
    let _feed = careerbrew_vault::lock::acquire_exact(&feed).ok()?;
    Some(())
}

// ---------- day run (rust-28) ----------

/// `start.step_source`: a plugin step's source folder, else the checkout
/// that holds the step's file, unless the file is one of careerbrew's plugin
/// copies (`start._copies`).
pub(super) fn step_source(
    root: &Path,
    step: &Value,
    installed: &[Installed],
    lookup: &mut super::rust28b::start::CheckoutLookup,
) -> Option<Option<String>> {
    let origin = step.get("from").and_then(Value::as_str).unwrap_or("");
    if let Some(name) = origin.strip_prefix("plugin:") {
        let source = installed
            .iter()
            .find(|p| p.name == name)
            .map_or("", local_path);
        return Some(if source.is_empty() {
            None
        } else {
            super::rust28b::start::toplevel_in(Path::new(source), lookup)
        });
    }
    let Some(path) = step.get("path").and_then(Value::as_str) else {
        return Some(None);
    };
    let home = std::env::var("HOME").ok()?;
    let expanded = if path == "~" || path.starts_with("~/") {
        format!("{}{}", home.trim_end_matches('/'), &path[1..])
    } else if path.starts_with('/') {
        path.to_owned()
    } else {
        return None;
    };
    let real = careerbrew_setup::resolved(Path::new(&expanded));
    let repo = crate::steps::unowned::repo_root()?;
    let commands = match std::env::var("CAREERBREW_COMMANDS_DIR") {
        Ok(dir) if dir.starts_with('/') => std::path::PathBuf::from(dir),
        Ok(dir) if dir.is_empty() => repo.join(".claude/commands"),
        Ok(_) => return None,
        Err(_) => repo.join(".claude/commands"),
    };
    let plugins = root.join("plugins");
    let copies = [
        careerbrew_setup::resolved(&plugins),
        careerbrew_setup::resolved(&commands),
    ];
    if copies.iter().any(|c| real.starts_with(c)) {
        return Some(None);
    }
    Some(super::rust28b::start::toplevel_in(&real, lookup))
}

/// `plugins.plugins_dir()` makes its folder when `start._copies` reads it
/// for a step's file. Call this only past the last hand-over: a command that
/// hands over writes nothing.
pub(super) fn make_copies_dir(root: &Path, steps: &[Value]) -> Option<()> {
    let asked = steps.iter().any(|step| {
        let from = step.get("from").and_then(Value::as_str).unwrap_or("");
        !from.starts_with("plugin:") && step.get("path").and_then(Value::as_str).is_some()
    });
    if asked {
        std::fs::create_dir_all(root.join("plugins")).ok()?;
    }
    Some(())
}

/// `machine.role()` is `personal`: no file, no `role` key, or that word.
fn personal_role(root: &Path) -> Option<()> {
    if !root.join("machine.yaml").exists() {
        return Some(());
    }
    let machine =
        careerbrew_workday::read_yaml(root, "machine.yaml", Value::Object(Default::default()))
            .ok()?;
    machine
        .as_object()?
        .get("role")
        .is_none_or(|role| role == "personal")
        .then_some(())
}

/// `day run` (text) for the plan home `plan` accepts, with business text
/// hidden: `cmd_day_run`'s lines. `--json` (its `start_of_day` runs the
/// shell and MCP preflight) stays with Python.
pub(super) fn day_run(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    use chrono::Datelike;
    if args.flag("json") || !business_hidden(ctx) {
        return None;
    }
    let root = ctx.root.as_path();
    // The lines below name a personal machine and its rules. Any other role,
    // the corporate one with its never-push rule, is not this function's.
    personal_role(root)?;
    let plan = plan(ctx)?;
    if let Some(stop) = pm_input_stop(root, &plan.prior) {
        return Some(stop);
    }
    let day = careerbrew_workday::today();
    let at = careerbrew_workday::now();
    let mut sources = Vec::new();
    // Each folder's git root is asked once in one plan.
    let mut lookup = Default::default();
    for step in &plan.steps {
        let from = step.get("from").and_then(Value::as_str)?;
        if !matches!(from, "careerbrew" | "settings") {
            return None;
        }
        sources.push(step_source(root, step, &plan.installed, &mut lookup)?);
    }
    let rows = careerbrew_workday::status::rows(root, &plan.names, day).ok()?;
    let open = careerbrew_workday::questions::open_records(root, day).ok()?;
    let handled = careerbrew_workday::status::handled(root, day).ok()?;
    let counts = careerbrew_workday::status::counts(&rows);
    let count = |key: &str| counts.get(key).copied();
    let weekday = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let title = format!(
        "Work day {} {} {}",
        weekday[day.weekday().num_days_from_monday() as usize],
        month[day.month0() as usize],
        day.day()
    );
    let mut text = format!(
        "{title} (personal machine): {} step(s); {} done, {} running, {} waiting, {} blocked, {} failed, {} need(s) you\n",
        plan.steps.len(),
        count("done")?,
        count("running")?,
        count("waiting")?,
        count("blocked")?,
        count("failed")?,
        count("needs_you")?,
    );
    text.push_str("Personal machine: no company content on this machine. Every public issue, PR, message, or comment stays a draft until the user says yes; show the exact text first.\n");
    for name in careerbrew_workday::steps::missing_about(&plan.steps) {
        text.push_str(&format!("warn: {name} has no `about` and its file has no description; add `about:` to its work step (docs/plugins.md)\n"));
    }
    for (n, ((step, row), source)) in plan.steps.iter().zip(&rows).zip(&sources).enumerate() {
        let name = step.get("step").and_then(Value::as_str)?;
        let from = step.get("from").and_then(Value::as_str)?;
        let status = row.get("status").and_then(Value::as_str)?;
        let stage = step.get("stage").and_then(Value::as_i64)?;
        let origin = if from == "careerbrew" {
            String::new()
        } else {
            format!(" (from {from})")
        };
        let missing = if step.get("path").and_then(Value::as_str).is_some() {
            ""
        } else {
            "  [not installed here]"
        };
        let long = step.get("long_running").and_then(Value::as_bool)?;
        let overdue = if long {
            false
        } else {
            let minutes = step.get("timeout").and_then(Value::as_i64)?;
            careerbrew_workexec::gate::overdue(row, minutes, at)
        };
        let flag = if overdue {
            "  [overdue: run careerbrew day check]"
        } else {
            ""
        };
        let commit = source
            .as_ref()
            .map(|top| super::rust28b::start::commit(Path::new(top)))
            .unwrap_or_default();
        let src = if commit.is_empty() {
            String::new()
        } else {
            format!("  [{}]", commit.chars().take(8).collect::<String>())
        };
        text.push_str(&format!(
            "  {}. {name:<24} {status:<8} stage {stage}{origin}{missing}{flag}{src}\n",
            n + 1
        ));
    }
    text.push_str(&format!(
        "stages: {}; why each step waits: careerbrew day run --json (steps[].why)\n",
        plan.stages
    ));
    for s in &plan.skipped {
        text.push_str(&format!("skipped {}: {}\n", s.step, s.why));
    }
    if !open.is_empty() {
        text.push_str(&format!(
            "questions: {} open; asked at 09:00 and 16:00: careerbrew day question due\n",
            open.len()
        ));
    }
    if !handled.is_empty() {
        text.push_str(&format!(
            "handled today: {} checkout(s) or PR(s); later steps skip them\n",
            handled.len()
        ));
    }
    text.push_str("agents: careerbrew day run --json; update a row: careerbrew day update <step> --status <status>; the page: careerbrew day render\n");
    plan_locks_ready(root, &plan)?;
    make_copies_dir(root, &plan.steps)?;
    if plan_locks(root, &plan).is_none() {
        return Some(day_write_recovery());
    }
    Some(out(text, 0))
}

/// `_workday_fail`: `error: <msg> (breaks <story>)`, exit 2.
pub(super) fn workday_fail(message: &str, story: &str) -> Outcome {
    out(format!("error: {message} (breaks {story})\n"), 2)
}

fn json_names(names: &[String], text: &mut String) {
    text.push('[');
    for (i, name) in names.iter().enumerate() {
        if i > 0 {
            text.push_str(", ");
        }
        crate::render::py_string(name, text);
    }
    text.push(']');
}

fn value_names(value: Option<&Value>) -> Option<Vec<String>> {
    value?
        .as_array()?
        .iter()
        .map(|v| v.as_str().map(str::to_owned))
        .collect()
}

// ---------- day check ----------

fn day_check(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let root = ctx.root.as_path();
    let opts = Opts {
        read_unmarked: true,
        team: true,
        step_errors: true,
        ..day_opts()
    };
    let plan = match plan_result(ctx, opts).at(Stage::PLAN)? {
        Ok(plan) => plan,
        Err(error) if error.class == "StepError" => {
            return super::said(workday_fail(&error.message, "US-100"), terms, Said::One);
        }
        Err(_) => return None,
    };
    if let Some(stop) = pm_input_stop(root, &plan.prior) {
        return Some(stop);
    }
    // `workflow_check.plugin_preflight`: before the gate's writes.
    let findings = super::rust28b::day::plugin_preflight(ctx, &plan).at(Stage::PLUGIN_CHECKS)?;
    let day = careerbrew_workday::today();
    let wrap = careerbrew_workexec::end::view(root, careerbrew_workday::now())
        .ok()
        .at(Stage::WRAP)?;
    let wrap_text = |key: &str| wrap.get(key).and_then(Value::as_str).map(str::to_owned);
    let (wrap_at, wrap_phase, wrap_command, wrap_end) = (
        wrap_text("at")?,
        wrap_text("phase")?,
        wrap_text("command")?,
        wrap_text("end_at")?,
    );
    let wrap_hold = wrap.get("hold").and_then(Value::as_bool)?;
    let held = wrap_phase == "held";
    let mut limits = Vec::new();
    for step in &plan.steps {
        // A long-running step never ends, so it has no timeout (`gate.check`).
        if step.get("long_running").and_then(Value::as_bool)? {
            continue;
        }
        let name = step.get("step").and_then(Value::as_str)?;
        let minutes = step.get("timeout").and_then(Value::as_i64)?;
        limits.push((name.to_owned(), minutes));
    }
    plan_locks_ready(root, &plan).at(Stage::LOCK_PATH)?;
    let answer = (|| {
        plan_locks(root, &plan).at(Stage::LOCKED_SNAPSHOT)?;
        let got = careerbrew_workexec::gate::check(root, &plan.steps, day)
            .ok()
            .at(Stage::GATE)?;
        let checked = got.get("checked").and_then(Value::as_i64)?;
        let retry = value_names(got.get("retry"))?;
        let failed = value_names(got.get("failed"))?;
        let rows = careerbrew_workday::status::rows(root, &plan.names, day)
            .ok()
            .at(Stage::STATUS)?;
        // A failed preflight check holds every step.
        let ready = if findings.is_empty() {
            careerbrew_workday::stages::ready(&plan.steps, &rows)
        } else {
            Vec::new()
        };
        let code = i32::from(!findings.is_empty());
        let mut text = String::new();
        if args.flag("json") {
            text.push_str(&format!("{{\"checked\": {checked}, \"retry\": "));
            json_names(&retry, &mut text);
            text.push_str(", \"failed\": ");
            json_names(&failed, &mut text);
            text.push_str(", \"ready\": ");
            json_names(&ready, &mut text);
            if !findings.is_empty() {
                text.push_str(", \"preflight\": ");
                // A finding names plugin paths and steps, so each one is redacted
                // as a `say` text. Keys and step names stay as Python prints them.
                let shown: Vec<String> = findings
                    .iter()
                    .map(|f| say_text(f, terms).trim_end_matches('\n').to_owned())
                    .collect();
                json_names(&shown, &mut text);
            }
            if held {
                text.push_str(", \"wrap_up\": {\"at\": ");
                crate::render::py_string(&wrap_at, &mut text);
                text.push_str(", \"phase\": ");
                crate::render::py_string(&wrap_phase, &mut text);
                text.push_str(", \"command\": ");
                crate::render::py_string(&wrap_command, &mut text);
                text.push_str(if wrap_hold {
                    ", \"hold\": true, \"end_at\": "
                } else {
                    ", \"hold\": false, \"end_at\": "
                });
                crate::render::py_string(&wrap_end, &mut text);
                text.push('}');
            }
            text.push_str("}\n");
            return Some(out(text, code));
        }
        let limit = |step: &str| {
            limits
                .iter()
                .find(|(name, _)| name == step)
                .map(|(_, n)| *n)
        };
        let most = careerbrew_workexec::gate::MAX_ATTEMPTS;
        for finding in &findings {
            text.push_str(&say_text(finding, terms));
        }
        for step in &retry {
            let n = limit(step)?;
            let line = format!(
                "  {step} timed out after {n} min: retry {most} of {most} (run {step} again)"
            );
            text.push_str(&say_text(&line, terms));
        }
        for step in &failed {
            let n = limit(step)?;
            let line = format!("  {step} timed out again after {n} min: failed (tool); careerbrew day run shows its next action");
            text.push_str(&say_text(&line, terms));
        }
        if held {
            text.push_str(&say_text(
                "automatic day end is paused. Resume with careerbrew day wrap --at HH:MM.",
                terms,
            ));
        }
        let shown = if ready.is_empty() {
            "none".to_owned()
        } else {
            ready.join(", ")
        };
        text.push_str(&say_text(&format!("ready: {shown}"), terms));
        let total = format!(
            "work day check: {checked} running, {} to retry, {} failed after a timeout",
            retry.len(),
            failed.len()
        );
        text.push_str(&say_text(&total, terms));
        Some(out(text, code))
    })();
    answer.or_else(|| Some(day_write_recovery()))
}

// ---------- day update ----------

fn day_update_error(message: &str) -> Outcome {
    let us100 = [
        "blocked needs",
        "failed needs",
        "error class",
        "--error-class",
        "--allow-exec",
    ]
    .iter()
    .any(|word| message.contains(word));
    workday_fail(message, if us100 { "US-100" } else { "US-94" })
}

/// A `--handled` item `status.HANDLED` accepts, with no whitespace at all
/// (Python's `$` also matches before a final line break).
fn handled_ok(item: &str) -> bool {
    let rest = item
        .strip_prefix("checkout:")
        .or_else(|| item.strip_prefix("pr:"));
    rest.is_some_and(|rest| (1..=200).contains(&rest.chars().count()))
        && !item.chars().any(py_space)
}

/// Validate the question carry window before building the plan or taking a writer lock.
fn day_write_ready(root: &Path) -> Option<bool> {
    let Some((_, date, _)) = super::rust16::local_now(root) else {
        return Some(true); // The regular clock guard handles unsupported clocks.
    };
    let Ok(today) = date.parse::<chrono::NaiveDate>() else {
        return Some(true);
    };
    let day_dir = root.join("day");
    if std::fs::symlink_metadata(&day_dir).is_ok() && !day_dir.is_dir() {
        return Some(false);
    }
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    for offset in 0..=CARRY_DAYS {
        let Some(day) = today.checked_sub_days(chrono::Days::new(offset as u64)) else {
            return Some(false);
        };
        let rel = format!("day/work-{day}.json");
        match store.read_json(&root.join(rel), Canon::Map(Vec::new()), false) {
            Ok(Canon::Map(_)) => {}
            // Python reads a record that is not a map as empty (#2110, #2413).
            // The plan says which commands take one of today or yesterday.
            Ok(_) => {}
            Err(
                careerbrew_vault::atomic::StoreError::Vault
                | careerbrew_vault::atomic::StoreError::NoKey,
            ) => return None,
            // Python words a damaged record of today or yesterday, or works
            // beside it: it is Python's.
            _ if offset <= 1 => return None,
            _ => return Some(false),
        }
        if std::fs::symlink_metadata(root.join(format!("day/.work-{day}.json.lock")))
            .is_ok_and(|meta| !meta.is_file())
        {
            return Some(false);
        }
    }
    Some(true)
}

fn day_write_recovery() -> Outcome {
    out(
        "error: saved work-day records or their lock cannot be opened safely. Restore the work-day record or repair its lock path before retrying.\n".into(),
        2,
    )
}

fn day_update(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let root = ctx.root.as_path();
    let raw_step = args.text("step")?;
    let status = args.text("status");
    let summary = args.text("summary");
    let needs_you = args.text("needs_you");
    let link = args.text("link");
    let handled = args.list("handled");
    let class = args.text("error_class");
    let skip = args.text("skip");
    let goal = args.text("goal").map(str::trim);
    let goal_line = args.text("goal_line");
    if goal.is_some() != goal_line.is_some() {
        return Some(workday_fail(
            "--goal and --goal-line go together: pass both",
            "US-94",
        ));
    }
    // A goal line alone leaves the step row as it is.
    let row_unchanged = skip.is_none()
        && status.is_none()
        && summary.is_none()
        && needs_you.is_none()
        && link.is_none()
        && handled.is_empty()
        && class.is_none();
    if row_unchanged && goal.is_none() {
        return Some(workday_fail(
            "nothing to change: pass --status, --summary, --needs-you, --error-class, --link, or --handled",
            "US-94",
        ));
    }
    if [
        Some(raw_step),
        summary,
        needs_you,
        link,
        skip,
        goal,
        goal_line,
    ]
    .iter()
    .flatten()
    .any(|text| odd_space(text))
    {
        return None;
    }
    // Python's `$` accepts one final line break, which the update does not.
    if handled
        .iter()
        .any(|item| item.strip_suffix('\n').is_some_and(handled_ok))
    {
        return blame("--handled value ends");
    }
    if !day_write_ready(root)? {
        return Some(day_write_recovery());
    }
    let opts = Opts {
        team: true,
        linked_day: true,
        step_errors: true,
        empty_days: true,
        ..day_opts()
    };
    let Some(result) = plan_result(ctx, opts) else {
        // A file of a newer schema also fails the plan: say so (issue #1).
        let header = careerbrew_workday::status::header(root, careerbrew_workday::today());
        if let Some(error) = header
            .err()
            .filter(|e| e.message.contains("schema version"))
        {
            return Some(workday_fail(&error.message, "US-94"));
        }
        return staging_fault(ctx).map(|why| workday_fail(&why, "US-94"));
    };
    let plan = match result {
        Ok(plan) => plan,
        Err(error) if error.class == "StepError" => return Some(day_update_error(&error.message)),
        Err(_) => return None,
    };
    plan_locks_ready(root, &plan)?;
    // `normalize` raises with a `repr` of the name: Python prints that one.
    let name = careerbrew_workday::steps::normalize(raw_step).ok()?;
    let proof = plan.steps.iter().find_map(|step| {
        let verify = step["verify"].as_str()?;
        (!verify.is_empty() && step["step"].as_str() == Some(&name)).then_some((step, verify))
    });
    if class.is_some() && !matches!(status, None | Some("failed")) {
        if plan_locks(root, &plan).is_none() {
            return Some(day_write_recovery());
        }
        return Some(workday_fail(
            "--error-class goes only with --status failed: a failed row says what broke (blocked rows wait on you instead)",
            "US-100",
        ));
    }
    let proof = if let (Some("done"), None, Some((step, command))) = (status, skip, proof) {
        let origin = step["from"].as_str()?;
        if !careerbrew_workexec::gate::may_run(root, origin).ok()? {
            if plan_locks(root, &plan).is_none() {
                return Some(day_write_recovery());
            }
            return Some(workday_fail(
                &format!("the verify of {name} comes from {origin}, which may not run commands: careerbrew plugin add <src> --allow-exec"),
                "US-100",
            ));
        }
        careerbrew_vault::cli::editor_argv(command).ok()?;
        Some(command)
    } else {
        None
    };
    let day = careerbrew_workday::today();
    if plan_locks(root, &plan).is_none() {
        return Some(day_write_recovery());
    }
    let mut change = careerbrew_workday::status::Update {
        status: status.map(str::to_owned),
        summary: summary.map(str::to_owned),
        needs_you: needs_you.map(str::to_owned),
        link: link.map(str::to_owned),
        handled_items: handled.to_vec(),
        error_class: class.map(str::to_owned),
        verify: None,
        skip: skip.map(str::to_owned),
    };
    // Before the verify: Python takes no goal options, so nothing may hand
    // over once the command has run.
    if let Some(goal) = goal {
        let Ok(every) = careerbrew_projects::projects::load(root) else {
            return Some(workday_fail(
                "work/projects.yaml cannot be read, so the goal cannot be checked",
                "US-94",
            ));
        };
        let known = every.as_object().is_some_and(|every| {
            every
                .values()
                .any(|project| project["goal"].as_str() == Some(goal))
        });
        // A goal with no project would show nowhere.
        if !known {
            return Some(workday_fail(
                "no project is under this goal (fix: careerbrew work project set <name> --goal \"<text>\")",
                "US-94",
            ));
        }
    }
    let mut verify_failure = None;
    if let Some(command) = proof {
        let (ok, why) = careerbrew_workexec::gate::run_verify(command);
        if careerbrew_workday::emit(root, "workday.verify", serde_json::json!({"ok": ok})).is_err()
        {
            return Some(day_write_recovery());
        }
        if ok {
            change.verify = Some("pass".into());
        } else {
            change.status = Some("failed".into());
            change.error_class = Some("tool".into());
            change.verify = Some(format!("fail: {why}"));
            verify_failure = Some(why);
        }
    }
    if let Some((goal, line)) = goal.zip(goal_line).filter(|_| row_unchanged) {
        if careerbrew_workday::status::set_goal_line(root, day, goal, line).is_err() {
            return Some(day_write_recovery());
        }
        return Some(out("goal line saved\n".into(), 0));
    }
    let row = match careerbrew_workday::status::update_with_goal(
        root,
        raw_step,
        &plan.names,
        &change,
        day,
        goal.zip(goal_line),
    ) {
        Ok(row) => row,
        Err(error) if error.class == "ValueError" => return Some(day_update_error(&error.message)),
        Err(_) => return Some(day_write_recovery()),
    };
    if needs_you.is_some() || status.is_some() || skip.is_some() {
        let reopen = status == Some("blocked");
        if careerbrew_workday::questions::from_row(root, &row, day, reopen).is_err() {
            return Some(day_write_recovery());
        }
    }
    let Ok(rows) = careerbrew_workday::status::rows(root, &plan.names, day) else {
        return Some(day_write_recovery());
    };
    let done = careerbrew_workday::status::counts(&rows)
        .get("done")
        .copied()
        .unwrap_or(0);
    let field = |key: &str| row.get(key).and_then(Value::as_str).unwrap_or("");
    let state = field("status");
    let class_note = if state == "failed" {
        format!(" ({})", field("error_class"))
    } else {
        String::new()
    };
    let ask = if field("needs_you").is_empty() {
        ""
    } else {
        "; needs you"
    };
    let head = format!(
        "work day: {} is {state}{class_note}{ask} ({done}/{} done); the page: careerbrew day render",
        field("step"),
        plan.steps.len()
    );
    let mut text = say_text(&head, terms);
    if let Some(why) = verify_failure {
        text.push_str(&say_text(
            &format!(
                "  verify {why}: the step is not done until its verify passes; next: {}",
                field("next")
            ),
            terms,
        ));
        return Some(out(text, 1));
    }
    let next = field("next");
    if !next.is_empty() {
        text.push_str(&say_text(&format!("  next: {next}"), terms));
    }
    Some(out(text, 0))
}

// ---------- day question add ----------

fn question_add(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let root = ctx.root.as_path();
    let raw_step = args.text("step")?;
    let urgent = args.text("urgent");
    let raw = args.text("text")?;
    let options = args.list("option");
    let pick = args.text("pick").unwrap_or("");
    let recheck = args.text("recheck").unwrap_or("");
    let plugin = args.text("plugin").unwrap_or("");
    if [raw_step, raw, pick, recheck, plugin]
        .iter()
        .any(|text| odd_space(text))
        || options.iter().any(|text| odd_space(text))
    {
        return None;
    }
    let recheck = recheck.trim_matches(py_space);
    let kind = careerbrew_workday::questions::kind(recheck);
    let provider = match kind.as_str() {
        "signin" | "review-pr" => Some(ask_provider(ctx, &kind)?),
        _ => None,
    };
    if !day_write_ready(root)? {
        return Some(day_write_recovery());
    }
    let plan = writable_plan(ctx, false, provider.is_some())?;
    plan_locks_ready(root, &plan)?;
    let step = careerbrew_workday::steps::normalize(raw_step).ok()?;
    let fail = |message: String| -> Option<Outcome> {
        if plan_locks(root, &plan).is_none() {
            return Some(day_write_recovery());
        }
        Some(workday_fail(&message, "US-104"))
    };
    let plan_track = serde_json::json!({"from":"agent"});
    let Some(declared) = plan
        .steps
        .iter()
        .find(|row| row["step"] == step)
        .or_else(|| (raw_step == "plan").then_some(&plan_track))
    else {
        return fail(format!(
            "step {step} is not in today's plan (steps: {}; see `careerbrew day run`)",
            plan.names.join(", ")
        ));
    };
    if !plugin.is_empty() && !plan.installed.iter().any(|p| p.name == plugin) {
        return fail(format!(
            "plugin {plugin} is not installed (see `careerbrew plugin list`)"
        ));
    }
    let origin = declared["from"].as_str()?;
    let source = if let Some(name) = origin.strip_prefix("plugin:") {
        if !plugin.is_empty() && plugin != name {
            return fail(format!("step {step} comes from {origin}: its question's recheck is that plugin's, so leave out --plugin"));
        }
        origin.to_owned()
    } else if !plugin.is_empty() {
        format!("plugin:{plugin}")
    } else {
        "agent".to_owned()
    };
    let checked = careerbrew_workday::questions::record(
        &step,
        raw,
        Some(options),
        pick,
        recheck,
        &source,
        "",
        None,
    );
    let record = match checked {
        Ok(record) => record,
        // record checks the question and options before parsing the recheck.
        Err(error) if error.message == "--recheck: the command has an unclosed quote" => {
            return Some(workday_fail("The --recheck command has an unclosed quote, so close the quote and add the question again.", "US-104"));
        }
        Err(error) if error.class == "ValueError" => return fail(error.message),
        Err(_) => return None,
    };
    if kind == "command" {
        super::rust28b::day::rest::probe_ok(recheck)?;
    }
    if kind == "none" && !person_at_terminal(ctx) {
        return fail(MISSING_RECHECK.to_owned());
    }
    let day = careerbrew_workday::today();
    let text = record["text"].as_str()?;
    matching_asks(root, day, text, recheck, false)?;
    let run_command =
        kind == "command" && careerbrew_workexec::gate::may_run(root, &source).ok()?;
    if plan_locks(root, &plan).is_none() {
        return Some(day_write_recovery());
    }
    if run_command {
        let (ok, why) = careerbrew_workexec::gate::run_verify(recheck);
        if !ok && why.starts_with("exit ") {
            return Some(workday_fail(
                &format!(
                    "question {} already closed: recheck: closed ({why})",
                    record["id"].as_str()?
                ),
                "US-104",
            ));
        }
    }
    if let Some(provider) = provider.as_deref() {
        let Ok((state, why)) =
            careerbrew_workday::questions::check_one(root, &record, provider, None)
        else {
            return Some(day_write_recovery());
        };
        if state == "closed" {
            return Some(workday_fail(
                &format!("question {} already closed: {why}", record_id(&record)),
                "US-104",
            ));
        }
    }
    let Some(_projects) = lock_beside(root, "work", "projects.yaml") else {
        return Some(day_write_recovery());
    };
    // Only an urgent add must hold the day lock across two writes.
    // Repeating an ordinary question must not create a lock file.
    let _day = if urgent.is_some() {
        let Some(day_lock) = due::lock(root) else {
            return Some(day_write_recovery());
        };
        Some(day_lock)
    } else {
        None
    };
    let Some(matches) = matching_asks(root, day, text, recheck, false) else {
        return Some(day_write_recovery());
    };
    if let Some(closed) = matches
        .iter()
        .find(|q| q["closed"].as_str().is_some_and(|v| !v.is_empty()))
    {
        let id = closed["id"].as_str().unwrap_or("");
        return Some(workday_fail(
            &format!("question {id} already closed"),
            "US-104",
        ));
    }
    let q = if let Some(previous) = matches.into_iter().next() {
        previous
    } else {
        let Ok(saved) = careerbrew_workday::questions::save(root, &record, day, false) else {
            // The other files are sealed and the key is gone: Python's sentence.
            return careerbrew_vault::transfer::Context::from_env()
                .ok()
                .and_then(|vault| super::rust28a::missing_key_text(&vault))
                .and_then(|why| ctx.python_error("day.question", "vaulterror", &why))
                .or_else(|| Some(day_write_recovery()));
        };
        saved
    };
    // The person approved this command here, also when the question was
    // already saved.
    careerbrew_workday::questions::trust(root, recheck);
    let field = |key: &str| q.get(key).and_then(Value::as_str).unwrap_or("");
    let line = if field("closed").is_empty() {
        let when = match urgent {
            Some("leak") => "now",
            Some("main-broken") => "after an hour if still broken",
            _ => "at 09:00 or 16:00",
        };
        format!(
            "question {} saved for {} ({} recheck); asked {when}: careerbrew day question due\n",
            field("id"),
            field("step"),
            careerbrew_workday::questions::kind(field("recheck"))
        )
    } else {
        format!(
            "question {} for {step} was already closed ({}): it is not asked again\n",
            field("id"),
            field("closed")
        )
    };
    let mut result = out(line, 0);
    if let Some(kind) = urgent {
        result.stderr = due::mark(root, &q, kind);
    }
    Some(result)
}

// ---------- wave 9: day question recheck, day render, day end ----------

/// Today's day file and the `CARRY_DAYS` before it, each in the shape
/// `day_file_shape_ok` accepts (with `day end`'s records): the files
/// `questions.open_records` reads.
fn carried_days_ok(root: &Path) -> Option<()> {
    carried_days_with(
        root,
        Opts {
            ended: true,
            stamped: true,
            daily: true,
            used: true,
            pages_off: false,
            ..Opts::default()
        },
    )
}

/// `carried_days_ok` with the records `opts` names.
fn carried_days_with(root: &Path, opts: Opts) -> Option<()> {
    let mut at = careerbrew_workday::today();
    for n in 0..=CARRY_DAYS {
        let rel = format!("day/work-{at}.json");
        if root.join(&rel).exists() {
            let empty = Value::Object(Default::default());
            let data = careerbrew_workday::read_json(root, &rel, empty).ok()?;
            if !day_file_shape_ok(&data, opts) {
                return None;
            }
        }
        if n < CARRY_DAYS {
            at = at.pred_opt()?;
        }
    }
    Some(())
}

/// `questions.public(q)` of one asked record (with its `state` and `why`),
/// as `json.dumps` spells it.
fn asked_json(q: &Value, state: &str, why: &str, text: &mut String) -> Option<()> {
    fn key(name: &str, first: &mut bool, text: &mut String) {
        if !*first {
            text.push_str(", ");
        }
        *first = false;
        crate::render::py_string(name, text);
        text.push_str(": ");
    }
    text.push('{');
    let mut first = true;
    for name in [
        "id",
        "step",
        "steps",
        "source",
        "createdAt",
        "day",
        "closed",
        "closedAt",
        "age",
    ] {
        if let Some(value) = q.get(name) {
            key(name, &mut first, text);
            match value.as_str() {
                Some(source) if name == "source" && source.starts_with("plugin:") => {
                    crate::render::py_string("plugin", text)
                }
                _ => py_json(value, text)?,
            }
        }
    }
    key("state", &mut first, text);
    crate::render::py_string(state, text);
    key("why", &mut first, text);
    crate::render::py_string(why, text);
    key("recheck", &mut first, text);
    let recheck = q.get("recheck").and_then(Value::as_str).unwrap_or("");
    crate::render::py_string(&careerbrew_workday::questions::kind(recheck), text);
    key("options", &mut first, text);
    let options = q
        .get("options")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    text.push_str(&options.to_string());
    text.push('}');
    Some(())
}

type OwnerQuestionKeys = std::collections::BTreeMap<String, Vec<String>>;

/// Use the same stored snapshot for owner JSON field order and rechecks.
fn owner_questions(
    day: chrono::NaiveDate,
    mut read: impl FnMut(chrono::NaiveDate) -> Option<Canon>,
) -> Option<(Vec<Value>, OwnerQuestionKeys)> {
    let mut keys = OwnerQuestionKeys::new();
    let invalid =
        || careerbrew_projects::ProjectError::value("saved questions changed during preparation");
    let open = careerbrew_workday::questions::listed_from(day, false, |current| {
        let file = read(current).ok_or_else(invalid)?;
        let Some(questions) = get(&file, "questions") else {
            return Ok(Vec::new());
        };
        let opts = Opts {
            stamped: true,
            daily: true,
            used: true,
            ..Opts::default()
        };
        let mut snapshot = Vec::new();
        for raw in list(Some(questions)).ok_or_else(invalid)? {
            let question = careerbrew_setup::value::from_canon(raw);
            let Canon::Map(fields) = raw else {
                return Err(invalid());
            };
            if !question_ok(&question, opts) || !sortable(raw) {
                return Err(invalid());
            }
            let mut ordered = fields
                .iter()
                .filter_map(|(key, _)| match key {
                    Canon::Str(key) => Some(key.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            ordered.extend(["day", "age", "state", "why"].map(str::to_owned));
            keys.insert(
                question["id"].as_str().ok_or_else(invalid)?.to_owned(),
                ordered,
            );
            snapshot.push(question);
        }
        Ok(snapshot)
    })
    .ok()?;
    Some((open, keys))
}

#[cfg(test)]
#[test]
fn owner_recheck_uses_field_order_from_the_read_after_plan_validation() {
    use careerbrew_vault::json_yaml::json_read;
    let day = chrono::NaiveDate::from_ymd_opt(2026, 11, 20).unwrap();
    let first = r#"{"questions":[{"id":"q-old","text":"First ask","step":"/careerbrew"}]}"#;
    let second = r#"{"questions":[{"id":"q-old","text":"First ask","step":"/careerbrew"},{"text":"Late ask","step":"/careerbrew","id":"q-new"}]}"#;
    let preflight: Value = serde_json::from_str(first).unwrap();
    assert!(day_file_shape_ok(&preflight, Opts::default()));
    let (mut open, keys) = owner_questions(day, |date| {
        json_read(if date == day { second } else { "{}" }).ok()
    })
    .unwrap();
    assert_eq!(open.len(), 2);
    for question in &mut open {
        question["state"] = Value::from("open");
        question["why"] = Value::from("no recheck");
    }
    let got =
        serde_json::json!({"checked": 2, "ask": open, "dropped": [], "agent": [], "deferred": []});
    let result = render_question_recheck(got, true, true, Some(&keys), &[]).unwrap();
    assert_eq!(result.code, 0);
    assert!(result
        .stdout
        .contains(r#"{"text": "Late ask", "step": "/careerbrew", "id": "q-new""#));
}

fn owner_asked_json(q: &Value, keys: &[String], text: &mut String) -> Option<()> {
    let fields = q.as_object()?;
    if fields.len() != keys.len() {
        return None;
    }
    text.push('{');
    for (index, key) in keys.iter().enumerate() {
        if index > 0 {
            text.push_str(", ");
        }
        crate::render::py_string(key, text);
        text.push_str(": ");
        py_json(fields.get(key)?, text)?;
    }
    text.push('}');
    Some(())
}

fn review_file(rel: &str) -> bool {
    matches!(rel, "work/sources.yaml" | "work/connectors.yaml")
}

fn probe_preflight(settings: &Value) -> Option<()> {
    super::rust28b::day::rest::signin_probe(settings).map(|_| ())
}

fn ask_provider(
    ctx: &Ctx,
    kind: &str,
) -> Option<Box<dyn careerbrew_workday::questions::RecheckProvider>> {
    if kind == "signin" {
        let settings =
            careerbrew_workday::read_yaml(&ctx.root, "settings.yaml", Value::Null).ok()?;
        probe_preflight(&settings)?;
        Some(Box::new(super::rust28b::day::rest::StartRechecks))
    } else {
        Some(Box::new(reviews::Reviews::prepare(ctx)?))
    }
}

/// Run local rechecks through the same provider as day start.
fn question_recheck(
    args: &Parsed,
    ctx: &Ctx,
    terms: &[String],
    show: bool,
    due: bool,
) -> Option<Outcome> {
    use careerbrew_workday::questions;
    let root = ctx.root.as_path();
    if !plan_store_ok(root, false)? {
        return None;
    }
    let ordinary_home = plan_home_ok(root, root).is_some();
    if !ordinary_home {
        plan_home_with(root, root, None, None, &|rel| {
            plugin_file(rel) || used_day_file(rel) || review_file(rel)
        })?;
    }
    let settings = pin_clock(root)?;
    carried_days_ok(root)?;
    let day = careerbrew_workday::today();
    let json = args.flag("json");
    let limit = settings
        .get("batched_ask_cap")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let (open, owner_keys) = if due {
        let open = due::candidates(root)?;
        if open.is_empty() {
            return due::claim(root, &[], limit, json, show, terms);
        }
        (open, None)
    } else if show && json {
        let (open, keys) = owner_questions(day, |date| {
            read_json(root, &format!("day/work-{date}.json"))
        })?;
        (open, Some(keys))
    } else {
        (questions::open_records(root, day).ok()?, None)
    };
    let mut has_reviews = false;
    let mut has_links = false;
    for q in &open {
        if show {
            super::rust16::question_text(q)?;
        }
        let _id = q["id"].as_str()?;
        let _step = q["step"].as_str()?;
        let recheck = q["recheck"].as_str()?;
        if !q["createdAt"].as_str().is_some_and(aware_stamp) {
            return None;
        }
        match questions::kind(recheck).as_str() {
            "command" => super::rust28b::day::rest::probe_ok(recheck)?,
            "signin" => probe_preflight(&settings)?,
            "review-pr" => has_reviews = true,
            "url" => has_links = true,
            _ => {}
        }
    }
    if !ordinary_home && !has_reviews {
        return None;
    }
    // A link needs GitHub only to close early: without it the agent looks.
    let reviews = match has_reviews || has_links {
        true => reviews::Reviews::prepare(ctx),
        false => None,
    };
    let provider: &dyn questions::RecheckProvider = match &reviews {
        Some(reviews) => reviews,
        None if has_reviews => return None,
        None => &super::rust28b::day::rest::StartRechecks,
    };
    if !due
        && show
        && !json
        && person_at_terminal(ctx)
        && ask_yes_for_checks(root, day, terms).is_err()
    {
        let failed = "could not read your answer at the terminal, so no check was approved";
        return Some(workday_fail(failed, "US-104"));
    }
    let failed = || workday_fail("could not recheck the saved questions", "US-104");
    let Ok(mut got) = questions::recheck_records(root, day, provider, open) else {
        return Some(failed());
    };
    if due {
        return due::claim(root, got["ask"].as_array()?, limit, json, show, terms);
    }
    questions::cap(&mut got, limit);
    let mut outcome =
        render_question_recheck(got, json, show, owner_keys.as_ref(), terms).unwrap_or_else(failed);
    if let Some(line) = waiting_line(root, day).filter(|_| !json && outcome.code == 0) {
        outcome.stdout.push_str(&say_text(&line, terms));
    }
    Some(outcome)
}

/// The saved command checks that wait for a yes on this machine, as an id, a
/// command and the file that holds it: of the open questions, and of the
/// handoffs a day start reads.
fn unapproved_checks(root: &Path, day: chrono::NaiveDate) -> Vec<(String, String, String)> {
    use careerbrew_day::handoff;
    let mut items = Vec::new();
    for item in careerbrew_workday::questions::open_records(root, day).unwrap_or_default() {
        let saved = item["day"].as_str().unwrap_or("").to_owned();
        items.push((item, format!("day/work-{saved}.json")));
    }
    let older = handoff::latest_before(root, day)
        .ok()
        .and_then(|(saved, items)| Some((saved?, items)));
    let today = handoff::load(root, day).ok().map(|items| (day, items));
    for (saved, handed) in older.into_iter().chain(today) {
        let file = format!("day/handoff-{}.json", saved.format("%Y-%m-%d"));
        // A handoff question is checked from its own record above.
        for item in handed {
            if item["section"] != "questions" {
                items.push((item, file.clone()));
            }
        }
    }
    let mut found: Vec<(String, String, String)> = Vec::new();
    for (item, file) in items {
        let text = |key: &str| item[key].as_str().unwrap_or("");
        let (id, recheck) = (text("id"), text("recheck"));
        if found.iter().all(|(_, known, _)| known != recheck)
            && careerbrew_workday::questions::waits_for_yes(
                root,
                recheck,
                text("source"),
                &super::rust28b::day::rest::StartRechecks,
            )
        {
            found.push((id.to_owned(), recheck.to_owned(), file));
        }
    }
    found
}

/// The one line that says how many checks wait, and names the command.
pub(super) fn waiting_line(root: &Path, day: chrono::NaiveDate) -> Option<String> {
    let count = unapproved_checks(root, day).len();
    (count > 0).then(|| {
        format!(
            "  {count} saved check(s) wait for your yes on this machine: run careerbrew day question recheck at a terminal"
        )
    })
}

/// Show each waiting command to the person, and run none without a `yes`. A
/// command that the screen would not show in full gets no yes.
fn ask_yes_for_checks(
    root: &Path,
    day: chrono::NaiveDate,
    terms: &[String],
) -> std::io::Result<()> {
    use std::io::Write;
    let waiting = unapproved_checks(root, day);
    if waiting.is_empty() {
        return Ok(());
    }
    let mut text = say_text(
        "These saved checks have no yes on this machine (saved before the update, or on another machine):",
        terms,
    );
    let mut readable = Vec::new();
    for (id, command, file) in &waiting {
        // Stored text must not move the cursor or hide a part of itself.
        let plain: String = command
            .chars()
            .flat_map(|c| match c {
                '\'' | '"' | '\\' => vec![c],
                _ => c.escape_debug().collect(),
            })
            .collect();
        let line = format!("  {id}  {plain}");
        let said = say_text(&line, terms);
        if said == format!("{line}\n") && say_text(command, terms) == format!("{command}\n") {
            text.push_str(&said);
            readable.push(command);
        } else {
            let elsewhere = format!(
                "  {id}  not shown in full here, so a yes does not cover it: read it with careerbrew data edit {file}"
            );
            text.push_str(&say_text(&elsewhere, terms));
        }
    }
    let mut stdout = std::io::stdout().lock();
    write!(stdout, "{text}")?;
    if readable.is_empty() {
        return stdout.flush();
    }
    write!(
        stdout,
        "Type yes to approve and run the commands shown on this machine: "
    )?;
    stdout.flush()?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    if answer.trim() == "yes" {
        for command in readable {
            careerbrew_workday::questions::trust(root, command);
        }
    }
    Ok(())
}

fn render_question_recheck(
    got: Value,
    json: bool,
    show: bool,
    owner_keys: Option<&OwnerQuestionKeys>,
    terms: &[String],
) -> Option<Outcome> {
    let ask = got["ask"].as_array()?;
    let dropped = got["dropped"].as_array()?;
    let agent = value_names(got.get("agent"))?;
    let deferred = value_names(got.get("deferred"))?;
    let mut text = String::new();
    if json {
        text.push_str(&format!("{{\"checked\": {}, \"ask\": [", got["checked"]));
        for (index, q) in ask.iter().enumerate() {
            if index > 0 {
                text.push_str(", ");
            }
            if let Some(keys) = owner_keys {
                owner_asked_json(q, keys.get(q["id"].as_str()?)?, &mut text)?;
            } else {
                asked_json(q, q["state"].as_str()?, q["why"].as_str()?, &mut text)?;
            }
        }
        text.push_str("], \"dropped\": [");
        for (index, q) in dropped.iter().enumerate() {
            if index > 0 {
                text.push_str(", ");
            }
            text.push('{');
            for (index, name) in ["id", "step", "age", "why"].into_iter().enumerate() {
                if index > 0 {
                    text.push_str(", ");
                }
                text.push_str(&format!("\"{name}\": "));
                py_json(&q[name], &mut text)?;
            }
            text.push('}');
        }
        text.push_str("], \"agent\": ");
        json_names(&agent, &mut text);
        text.push_str(", \"deferred\": ");
        json_names(&deferred, &mut text);
        if let Some(waiting) = got.get("waiting") {
            text.push_str(", \"waiting\": ");
            json_names(&value_names(Some(waiting))?, &mut text);
        }
        text.push_str("}\n");
        return Some(out(text, 0));
    }
    for q in ask {
        let state = q["state"].as_str()?;
        let tag = if state == "open" {
            String::new()
        } else {
            format!(" [{state}]")
        };
        let detail = if show {
            super::rust16::question_text(q)?
        } else {
            "  (text hidden)".to_owned()
        };
        let why = if state == "unknown" {
            format!(" ({})", q["why"].as_str()?)
        } else {
            String::new()
        };
        let (id, step, age) = (q["id"].as_str()?, q["step"].as_str()?, q["age"].as_str()?);
        text.push_str(&say_text(
            &format!("  {id}  {step}  {age} old{tag}{why}{detail}"),
            terms,
        ));
    }
    for q in dropped {
        let (id, step, age, why) = (
            q["id"].as_str()?,
            q["step"].as_str()?,
            q["age"].as_str()?,
            q["why"].as_str()?,
        );
        text.push_str(&say_text(
            &format!("  {id}  {step}  {age} old  dropped: {why}"),
            terms,
        ));
    }
    if !agent.is_empty() {
        let line = format!(
            "  check each [agent] item's link yourself, then: careerbrew day question close <id> ({} item(s))",
            agent.len()
        );
        text.push_str(&say_text(&line, terms));
    }
    if let Some(waiting) = got.get("waiting") {
        let line = format!(
            "  {} more wait for the next ask (batched_ask_cap)",
            value_names(Some(waiting))?.len()
        );
        text.push_str(&say_text(&line, terms));
    }
    let total = format!(
        "questions: {} to ask, {} dropped as closed, {} for an agent to check",
        ask.len(),
        dropped.len(),
        agent.len()
    );
    text.push_str(&say_text(&total, terms));
    Some(out(text, 0))
}

/// `runs.MAX_NEXT`.
const MAX_NEXT: usize = 12;

/// `runs.work_day`: done rows, blocked or failed rows as blockers, then
/// what is left.
fn work_day_run(
    day: chrono::NaiveDate,
    plan: &Plan,
    rows: &[Value],
    flags: &Value,
    open: &[Value],
) -> Option<careerbrew_day::page::Run> {
    use careerbrew_day::page::{Item, Run};
    use careerbrew_workexec::timing::shown;
    let field = |row: &Value, key: &str| row.get(key).and_then(Value::as_str).map(str::to_owned);
    let seconds = |row: &Value| match row.get("seconds") {
        None => Some(None),
        Some(value) if value.is_null() => Some(None),
        Some(value) => value.as_i64().map(Some),
    };
    // A missing or null text is empty, as Python drops it. Any other type
    // goes to Python.
    let text = |row: &Value, key: &str| match row.get(key) {
        None | Some(Value::Null) => Some(String::new()),
        Some(value) => value.as_str().map(str::to_owned),
    };
    let mut abouts = std::collections::BTreeMap::new();
    for step in &plan.steps {
        abouts.insert(field(step, "step")?, text(step, "about")?);
    }
    let detail = |row: &Value| -> Option<String> {
        let needs = field(row, "needs_you")?;
        let parts = [
            abouts
                .get(&field(row, "step")?)
                .cloned()
                .unwrap_or_default(),
            text(row, "summary")?,
            if needs.is_empty() {
                needs
            } else {
                format!("Needs you: {needs}")
            },
            text(row, "link")?,
        ];
        let kept: Vec<String> = parts.into_iter().filter(|part| !part.is_empty()).collect();
        Some(kept.join(" \u{b7} "))
    };
    let slow_of = |step: &str| flags.get(step)?.get("slow")?.as_bool();
    let took = |row: &Value| -> Option<String> {
        let Some(spent) = seconds(row)? else {
            return Some(String::new());
        };
        let step = field(row, "step")?;
        let mut text = format!("took {}", shown(Some(spent)));
        if slow_of(&step)? {
            let median = flags.get(&step)?.get("median")?.as_i64()?;
            text.push_str(&format!(" (slow: median {})", shown(Some(median))));
        }
        Some(text)
    };
    let update = |step: &str| format!("careerbrew day update {step} --status done");
    let item = |id: &str, label: String, command: String, detail: String| Item {
        id: id.to_owned(),
        label,
        command,
        detail,
        ..Item::default()
    };
    let mut done = Vec::new();
    let mut blockers = Vec::new();
    for row in rows {
        let step = field(row, "step")?;
        match field(row, "status")?.as_str() {
            "done" => {
                let at = field(row, "at").unwrap_or_default();
                let updated = match at.is_empty() {
                    true => String::new(),
                    false => format!("updated {}", at.get(11..16)?),
                };
                let parts = [updated, took(row)?];
                let kept: Vec<String> = parts.into_iter().filter(|p| !p.is_empty()).collect();
                let mut entry = item(&step, format!("{step} done"), step.clone(), detail(row)?);
                entry.evidence = kept.join(", ");
                done.push(entry);
            }
            status @ ("blocked" | "failed") => {
                let next = field(row, "next").unwrap_or_default();
                let fallback = |text: &str| match next.is_empty() {
                    true => text.to_owned(),
                    false => next.clone(),
                };
                let (mut why, command) = if status == "blocked" {
                    let why = format!(
                        "blocked: waits on you; next: {}",
                        fallback("answer the ask")
                    );
                    (why, update(&step))
                } else {
                    let class = field(row, "error_class").filter(|c| !c.is_empty());
                    let class = class.unwrap_or_else(|| "tool".to_owned());
                    let why = format!("failed ({class}): {}", fallback("run it again"));
                    (why, step.clone())
                };
                let spent = took(row)?;
                if !spent.is_empty() {
                    why.push_str(&format!("; {spent}"));
                }
                let mut entry = item(&step, format!("{step} {status}"), command, detail(row)?);
                entry.why = why;
                blockers.push(entry);
            }
            "skipped" => {
                let mut entry = item(
                    &step,
                    format!("{step} skipped"),
                    String::new(),
                    detail(row)?,
                );
                entry.evidence = "skipped on purpose".to_owned();
                done.push(entry);
            }
            _ => {}
        }
    }
    let mut next = Vec::new();
    for q in open {
        let id = field(q, "id")?;
        if id == "signin" {
            next.push(item(
                &format!("ask-{id}"),
                "Sign in once for today's sign-in steps".to_owned(),
                "careerbrew day start".to_owned(),
                field(q, "text")?,
            ));
        }
    }
    for q in open {
        let id = field(q, "id")?;
        if id == "signin" || field(q, "source").as_deref() == Some("row") {
            continue;
        }
        let options = match q.get("options") {
            None => Vec::new(),
            Some(list) => list
                .as_array()?
                .iter()
                .map(Value::as_str)
                .collect::<Option<Vec<_>>>()?,
        };
        let mut parts = vec![field(q, "text")?];
        if !options.is_empty() {
            parts.push(format!("options: {}", options.join(", ")));
        }
        if let Some(pick) = field(q, "pick").filter(|pick| !pick.is_empty()) {
            parts.push(format!("pick: {pick}"));
        }
        next.push(item(
            &format!("ask-{id}"),
            format!(
                "Question from {} ({} old)",
                field(q, "step")?,
                field(q, "age")?
            ),
            "careerbrew day question recheck".to_owned(),
            parts.join(" \u{b7} "),
        ));
    }
    for row in rows {
        let step = field(row, "step")?;
        let status = field(row, "status")?;
        if !field(row, "needs_you")?.is_empty() && status != "blocked" && status != "failed" {
            next.push(item(
                &format!("ask-{step}"),
                format!("{step} needs you"),
                update(&step),
                detail(row)?,
            ));
        }
    }
    for row in rows {
        let step = field(row, "step")?;
        let status = field(row, "status")?;
        if (status == "waiting" || status == "running") && field(row, "needs_you")?.is_empty() {
            let retry = row.get("retry").and_then(Value::as_bool) == Some(true);
            let verb = match (status.as_str(), retry) {
                ("running", _) => "Finish",
                (_, true) => "Retry",
                _ => "Run",
            };
            next.push(item(
                &step,
                format!("{verb} {step}"),
                step.clone(),
                detail(row)?,
            ));
        }
    }
    if next.len() > MAX_NEXT {
        let extra = next.len() - MAX_NEXT + 1;
        next.truncate(MAX_NEXT - 1);
        next.push(item(
            "more",
            format!("{extra} more step(s)"),
            "careerbrew day run".to_owned(),
            String::new(),
        ));
    }
    let totals = careerbrew_workday::status::counts(rows);
    let count = |key: &str| totals.get(key).copied();
    let mut slow = 0i64;
    let mut spent = 0i64;
    for row in rows {
        if slow_of(&field(row, "step")?)? {
            slow += 1;
        }
        spent += seconds(row)?.unwrap_or(0);
    }
    let mut counts = Vec::new();
    for key in [
        "waiting",
        "running",
        "done",
        "blocked",
        "failed",
        "needs_you",
    ] {
        counts.push((key, count(key)?));
    }
    counts.push(("slow", slow));
    counts.push(("seconds", spent));
    let mut headline = format!(
        "work day {day}: {} done, {} running, {} waiting, {} blocked, {} failed, {} need(s) you, {slow} slow",
        count("done")?,
        count("running")?,
        count("waiting")?,
        count("blocked")?,
        count("failed")?,
        count("needs_you")?,
    );
    if spent != 0 {
        headline.push_str(&format!(", {} of steps", shown(Some(spent))));
    }
    Some(Run {
        run: "work-day",
        title: format!("Work day {}", day.format("%a %b %-d")),
        headline,
        counts,
        done,
        blockers,
        next,
        commands: ["run", "render", "history"]
            .iter()
            .map(|sub| format!("careerbrew day {sub}"))
            .collect(),
    })
}

/// `day render`: `runs.work_day`'s run page, or only its summary line with
/// `run_pages` off.
fn day_render(ctx: &Ctx) -> Option<Outcome> {
    let root = ctx.root.as_path();
    let settings = pin_clock(root)?;
    match settings.get("work_steps") {
        None | Some(Value::Null | Value::Array(_)) => {}
        Some(Value::String(text)) if text.is_empty() => {}
        Some(_) => {
            return Some(workday_fail(
                "work_steps from settings must be a list of step names",
                "US-94",
            ))
        }
    }
    let pages = settings.get("run_pages").and_then(Value::as_bool) != Some(false);
    let plan = plan_with(
        ctx,
        Opts {
            ended: true,
            daily: true,
            stamped: true,
            used: true,
            records: true,
            reader: Some(DayReader::Render),
            pages_off: !pages,
            extra_rows: true,
            team: true,
            ..Opts::default()
        },
    )?;
    if let Some(stop) = pm_input_stop(root, &plan.prior) {
        return Some(stop);
    }
    let day = careerbrew_workday::today();
    let rows = careerbrew_workday::status::rows(root, &plan.names, day).ok()?;
    let flags = careerbrew_workexec::timing::flags(root, &rows, day).ok()?;
    let open = careerbrew_workday::questions::open_records(root, day).ok()?;
    let mut run = work_day_run(day, &plan, &rows, &flags, &open)?;
    if super::rust28b::start::work_update::record(root)
        .is_some_and(|row| row["old_day"] == day.to_string())
    {
        run.headline.insert_str(0, "This day runs on old parts. ");
    }
    plan_locks_ready(root, &plan)?;
    if !pages {
        if plan_locks(root, &plan).is_none() {
            return Some(day_write_recovery());
        }
        return Some(out(
            format!(
                "{} (no page: run_pages is off; careerbrew config set run_pages true)\n",
                run.summary_line()
            ),
            0,
        ));
    }
    // The page's folder and terms, checked before the first write.
    if !careerbrew_day::page::writable(root) {
        return None;
    }
    let terms = ctx.say_terms()?;
    let now = careerbrew_workday::now();
    if plan_locks(root, &plan).is_none() {
        return Some(day_write_recovery());
    }
    let redact = |text: &str| careerbrew_policy::outputs::redact(text, &terms);
    let vault = careerbrew_sessions::context().ok()?;
    let drafts = careerbrew_workday::work_session::waiting_drafts(&vault, now, &terms).ok()?;
    let Some(written) = careerbrew_day::page::write_with_drafts(
        root,
        &run,
        now,
        crate::events::version(),
        &redact,
        &drafts,
    ) else {
        return Some(workday_fail("could not write the work-day report", "US-94"));
    };
    super::unowned::emit_fields(
        root,
        "report.write",
        &[
            ("command", Canon::Str(run.run.into())),
            ("status", Canon::Str(written.status.into())),
            ("done", super::unowned::canon_int(run.done.len())),
            ("blockers", super::unowned::canon_int(run.blockers.len())),
            ("next", super::unowned::canon_int(run.next.len())),
        ],
    );
    let line = format!("{} (agents: careerbrew report latest --json)", written.line);
    // Raw text: the caller redacts it once.
    Some(out(
        format!("page: {}\n{line}\n", written.page.display()),
        0,
    ))
}

/// Finish a new work day or read back the saved end result.
fn day_end(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let root = ctx.root.as_path();
    let settings = pin_clock(root)?;
    let day = careerbrew_workday::today();
    let rel = format!("day/work-{day}.json");
    let data = read_json(root, &rel);
    let record = data.as_ref().and_then(|data| get(data, "end"));
    // A record that stops Python is refused here: the reads below hand over.
    if data.is_none() || record.is_some_and(|end| !matches!(end, Canon::Map(_))) {
        let command = crate::steps::rust28c::DayCommand::End;
        if let Some(stop) = crate::steps::rust28c::day_input_stop(ctx, &day.to_string(), command)? {
            return Some(stop);
        }
    }
    let mut data = data?;
    let pages = settings.get("run_pages").and_then(Value::as_bool) != Some(false);
    if get(&data, "end").is_none_or(|value| matches!(value, Canon::Map(items) if items.is_empty()))
        || end_first::stopped_claim(root, &day.to_string())
    {
        // An ended day never reads the edits again, so only a first end stops.
        if let Some(stop) = end_first::pm_edit_stop(root)? {
            args.accept(&["json"]);
            return Some(stop);
        }
        let taken = std::cell::Cell::new(false);
        let first = end_first::first_end(args, ctx, pages, &taken, terms);
        if !taken.get() {
            return first;
        }
        // Another run ended the day meanwhile. Python says so.
        data = read_json(root, &rel)?;
    }
    let end = get(&data, "end")?;
    let at = string(end, "at")?;
    let by = string(end, "by")?;
    if !printable(at) || !printable(by) {
        return None;
    }
    let hidden = business_hidden(ctx);
    let plan = plan_with(
        ctx,
        Opts {
            ended: true,
            ending: true,
            reader: Some(DayReader::End),
            team: true,
            daily: true,
            used: true,
            stamped: true,
            pages_off: !pages,
            growth: true,
            records: true,
            kept_plans: true,
            ..Opts::default()
        },
    )?;
    crate::steps::rust30::counts_readable(ctx)?;
    read_json(root, "day/loops.json")?;
    let loops = careerbrew_workexec::watch::status(root).ok()?;
    let running = loops["running"].as_array()?;
    let status = i32::from(!running.is_empty());
    let unsaved = careerbrew_sessions::sessions::unsaved(root).unwrap_or_default();
    let answer = if args.flag("json") {
        let json =
            super::rust28b::day::run::ended_json(end, running, hidden, &plan.steps, &unsaved)?;
        Some(out(json, status))
    } else if running.is_empty() {
        let mut said = say_text(
            &format!("end of day: already ended at {at} (by {by}); nothing changed. The PM draft is on the Dashboard: careerbrew open --view dashboard"),
            terms,
        );
        for id in &unsaved {
            said.push_str(&say_text(
                &careerbrew_sessions::sessions::rebuild_line(id),
                terms,
            ));
        }
        Some(out(said, 0))
    } else if get(end, "pm").is_none() {
        None
    } else {
        Some(end_first::ended_text(
            root,
            end,
            running,
            hidden,
            &plan.steps,
            terms,
        )?)
    };
    if hidden {
        plan_locks_ready(root, &plan)?;
    }
    if lock_beside(root, "day", &format!("work-{day}.json")).is_none()
        || (hidden && plan_locks(root, &plan).is_none())
    {
        return Some(day_write_recovery());
    }
    crate::steps::rust30::keep_counts(ctx);
    Some(answer.unwrap_or_else(|| {
        let mut error = cli_error(ctx, "day.end", "keyerror", "'edited'");
        error.stdout.insert_str(
            0,
            &say_text(&end_first::waiting_text(at, running.len()), terms),
        );
        error
    }))
}

fn session_pr_state(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    use careerbrew_sessions::sessions;
    let target = args.text("id")?;
    let state = args.text("state")?;
    read_json(&ctx.root, "work/sessions.json")?;
    let store = sessions::load(&ctx.root).ok()?;
    super::rust16::pin_local_clock(&ctx.root)?;
    if sessions::find(&store, target, true).is_none() {
        let terms = ctx.say_terms()?;
        let mut message = no_session(&hidden_target(target, &terms))?;
        message.push_str(&live_names(target, ctx, &terms)?);
        return store_error(&ctx.root, message);
    }
    // Resolve again under the session lock. A reused id can also name an
    // ended session, so match the exact row returned by find.
    let changed = sessions::changing(&ctx.root, |data| {
        let missing = || careerbrew_sessions::error("SessionError", "no open session");
        let selected = sessions::find(data, target, true)
            .ok_or_else(missing)?
            .clone();
        let row = data["sessions"]
            .as_array_mut()
            .and_then(|rows| rows.iter_mut().rev().find(|r| **r == selected))
            .and_then(Value::as_object_mut)
            .ok_or_else(missing)?;
        if state == "none" {
            row.remove("pr_state");
        } else {
            row.insert("pr_state".into(), Value::from(state));
        }
        Ok(())
    });
    if changed.is_err() {
        return Some(cli_error(
            ctx,
            "work.session",
            "sessionerror",
            "could not record session PR state",
        ));
    }
    Some(out(format!("session PR state recorded: {state}\n"), 0))
}

fn day_active(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let hours = args.int("window_hours")?;
    if hours < 1 {
        return Some(cli_error(
            ctx,
            "day.active",
            "valueerror",
            "--window-hours must be a positive whole number",
        ));
    }
    pin_clock(&ctx.root)?;
    let now = careerbrew_teacher::now_local(&ctx.root);
    let day = now.date_naive();
    let data = read_json(&ctx.root, &format!("day/work-{day}.json"))?;
    let mut active = false;
    if get(&data, "end").is_none() {
        if let Some(at) = get(&data, "start").and_then(|s| string(s, "at")) {
            let Some(careerbrew_workexec::Stamp::Aware(start)) = careerbrew_workexec::parse_iso(at)
            else {
                return Some(out(String::new(), 1));
            };
            let elapsed = now.signed_duration_since(start);
            let zone = careerbrew_tutor::local_zone(&ctx.root);
            active = start.with_timezone(&zone).date_naive() == day
                && elapsed >= chrono::Duration::zero()
                && elapsed.num_hours() < hours;
        }
    }
    Some(out(String::new(), i32::from(!active)))
}

// ---------- #302: day question check-text and stamp ----------

/// `questions.STAMP_MINUTES`: how long a live check stays fresh.
const STAMP_MINUTES: i64 = 15;

/// The home both commands read: plain text, the plan home, the local clock,
/// and carried day files whose questions may hold a live stamp.
fn stamp_home_ok(ctx: &Ctx) -> Option<()> {
    let root = ctx.root.as_path();
    if !plan_store_ok(root, false)? {
        return None;
    }
    plan_home_ok(root, root)?;
    super::rust16::pin_local_clock(root)?;
    carried_days_with(
        root,
        Opts {
            ended: true,
            stamped: true,
            daily: true,
            used: true,
            ..Opts::default()
        },
    )
}

/// `datetime.isoformat()`: microseconds only when they are not zero.
fn py_isoformat(at: chrono::DateTime<chrono::FixedOffset>) -> String {
    use chrono::Timelike;
    let micros = at.nanosecond() % 1_000_000_000 / 1_000;
    let mut text = at.format("%Y-%m-%dT%H:%M:%S").to_string();
    if micros != 0 {
        text.push_str(&format!(".{micros:06}"));
    }
    text.push_str(&at.format("%:z").to_string());
    text
}

/// The clock `questions._now()` reads, at Python's microsecond resolution.
fn py_now() -> Option<chrono::DateTime<chrono::FixedOffset>> {
    use chrono::Timelike;
    let now = careerbrew_workday::now();
    now.with_nanosecond(now.nanosecond() / 1_000 * 1_000)
}

/// A `checkedAt` in the form `py_isoformat` writes, as
/// `datetime.fromisoformat` reads it. None for any other form.
fn live_stamp(text: &str) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    let head = text.get(..19)?;
    let mut tail = text.get(19..)?;
    if let Some(rest) = tail.strip_prefix('.') {
        let digits = rest.get(..6)?;
        if !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        tail = rest.get(6..)?;
    }
    if !aware_stamp(&format!("{head}{tail}")) {
        return None;
    }
    careerbrew_vault::clock::aware_at(text)
}

/// Python's `urlsplit(...).hostname` for an already split authority.
fn url_has_host(netloc: &str) -> Option<bool> {
    use unicode_normalization::UnicodeNormalization;

    if !netloc.is_ascii()
        && netloc
            .chars()
            .filter(|c| !matches!(c, '@' | ':' | '#' | '?'))
            .nfkc()
            .any(|c| matches!(c, '/' | '?' | '#' | '@' | ':'))
    {
        return None;
    }
    let host = netloc.rsplit('@').next().unwrap_or("");
    if netloc.contains(['[', ']']) {
        let (address, tail) = host.strip_prefix('[')?.split_once(']')?;
        if tail.contains(['[', ']']) || !(tail.is_empty() || tail.starts_with(':')) {
            return None;
        }
        address.parse::<std::net::Ipv6Addr>().ok()?;
        return Some(true);
    }
    Some(!host.split(':').next().unwrap_or("").is_empty())
}

/// Match Python's HTTPS evidence check while leaving unusual authorities to it.
fn evidence_ok(evidence: &str) -> Option<bool> {
    let Some(rest) = evidence.strip_prefix("https://") else {
        return Some(false);
    };
    if evidence.chars().count() > careerbrew_workday::questions::MAX_RECHECK
        || evidence.chars().any(py_space)
    {
        return Some(false);
    }
    if evidence.chars().any(char::is_control) {
        return None;
    }
    let netloc = rest.split(['/', '?', '#']).next().unwrap_or("");
    let read = url_has_host(netloc);
    // Blamed here: `ask_refs` recovers from a None of `url_has_host`. A zone
    // id and the `[v...]` form are addresses that Python takes.
    let host = netloc.rsplit('@').next().unwrap_or("");
    let bracket_host = host.starts_with('[') && !host.starts_with("[v") && !host.contains('%');
    if read.is_none() && netloc.is_ascii() && bracket_host {
        return blame("malformed bracketed host");
    }
    read
}

fn record_id(q: &Value) -> &str {
    q.get("id").and_then(Value::as_str).unwrap_or("")
}

/// `questions._find`: the newest carried day that holds a record `ident`.
fn newest_day(
    root: &Path,
    ident: &str,
    today: chrono::NaiveDate,
) -> Option<Option<chrono::NaiveDate>> {
    let mut day = today;
    for n in 0..=CARRY_DAYS {
        let saved = careerbrew_workday::questions::records(root, day).ok()?;
        if saved.iter().any(|q| record_id(q) == ident) {
            return Some(Some(day));
        }
        if n < CARRY_DAYS {
            day = day.pred_opt()?;
        }
    }
    Some(None)
}

/// `day question stamp`: record that an agent checked an open question's
/// HTTPS link live. The day file is rewritten under its lock only when the
/// stamp changes it, as `questions._change` does.
fn question_stamp(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let ident = args.text("id")?;
    let evidence = args.text("evidence")?;
    stamp_home_ok(ctx)?;
    if !evidence_ok(evidence)? {
        return Some(workday_fail("evidence must be an HTTPS link", "US-104"));
    }
    let root = ctx.root.as_path();
    let Some(day) = newest_day(root, ident, careerbrew_workday::today())? else {
        return Some(workday_fail("no matching question", "US-104"));
    };
    let at = py_isoformat(py_now()?);
    let stamped = careerbrew_workday::questions::change(root, day, |have| {
        let Some(q) = have.iter_mut().find(|q| {
            record_id(q) == ident
                && q.get("closed")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .is_empty()
                && q.get("recheck")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .starts_with("https://")
        }) else {
            return Ok(false);
        };
        q["checkedAt"] = Value::from(at.as_str());
        q["evidence"] = Value::from(evidence);
        Ok(true)
    });
    let Ok(stamped) = stamped else {
        return Some(day_write_recovery());
    };
    if !stamped {
        return Some(workday_fail(
            "a live stamp needs an open question with an HTTPS recheck",
            "US-104",
        ));
    }
    Some(out("live check recorded\n".to_owned(), 0))
}

/// `day question check-text`: the one open question a proposed ask
/// matches, when its link was checked live in the last 15 minutes.
fn question_check_text(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let raw = args.text("text")?;
    if odd_space(raw) {
        return None;
    }
    stamp_home_ok(ctx)?;
    let fail = |message: &str| Some(workday_fail(message, "US-104"));
    let text = one_line(raw);
    let length = text.chars().count();
    if length > MAX_QUESTION {
        return fail(&format!(
            "keep the question short: {length} characters, at most {MAX_QUESTION}",
        ));
    }
    let root = ctx.root.as_path();
    let today = careerbrew_workday::today();
    let mut matches = matching_asks(root, today, &text, "", false)?;
    if matches.is_empty() {
        // The check before an ask also finds a saved question in other words.
        matches = matching_asks(root, today, &text, "", true)?;
    }
    let [q] = matches.as_slice() else {
        return fail("ask needs exactly one matching question");
    };
    let field = |key: &str| q.get(key).and_then(Value::as_str).unwrap_or("");
    if !field("closed").is_empty() {
        return fail("matching question already closed");
    }
    if field("recheck").is_empty() {
        return fail("matching question needs a recheck");
    }
    let recheck = field("recheck");
    let id = field("id");
    match careerbrew_workday::questions::kind(recheck).as_str() {
        "url" => {
            if field("evidence").is_empty() || field("checkedAt").is_empty() {
                return fail("question needs a fresh live stamp");
            }
            let elapsed = py_now()?.signed_duration_since(live_stamp(field("checkedAt"))?);
            if elapsed < chrono::Duration::zero()
                || elapsed > chrono::Duration::minutes(STAMP_MINUTES)
            {
                return fail("question needs a fresh live stamp");
            }
        }
        "command" => {
            super::rust28b::day::rest::probe_ok(recheck)?;
            let Ok((state, why)) = careerbrew_workday::questions::check_one(
                root,
                q,
                &careerbrew_workday::questions::LocalRechecks,
                None,
            ) else {
                return fail("could not check the saved question");
            };
            if state != "open" {
                return fail(&why);
            }
            // The command may have changed the question while the CLI waited.
            let same = (|| {
                let day = newest_day(root, id, today)??;
                let saved = careerbrew_workday::questions::records(root, day)
                    .ok()?
                    .into_iter()
                    .find(|record| record_id(record) == id)?;
                let mut expected = q.as_object()?.clone();
                expected.remove("age");
                expected.remove("day");
                Some(saved == Value::Object(expected))
            })();
            if same != Some(true) {
                return fail("question changed during its live check");
            }
        }
        _ => return None,
    }
    Some(out(format!("question {id} is still open\n"), 0))
}
