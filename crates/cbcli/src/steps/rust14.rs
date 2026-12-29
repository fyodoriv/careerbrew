//! Native CLI handlers owned by `rust-14` (see `steps/mod.rs`): the live
//! feed's `work live stop`, `notify list`, `notify status` and `notify act`
//! over `careerbrew_live`, and the project sessions' `work session list`
//! and `work session end`. Configured live starts,
//! status, active cycles, recorded review asks and notification checks share
//! the domain adapters.
//!
//! Each handler checks, before any write, that the Python code would read
//! the same inputs the same way; any doubt refuses (exit 64) and Python runs
//! the command. Preflight reads use `Canon` without creating a key.
//!
//! Python prints every text line through `say`, which redacts the terms of
//! `sensitive-terms.txt` and `profile.yaml`. `run` reads those terms before
//! any write and redacts the same way (`steps::said`): a one-text result as
//! one text, the lines of `work live start` one by one, and a listing only
//! when the result cannot depend on how Python groups its lines. The
//! `--json` texts are plain `print` calls and stay as they are. Python
//! handles business grants, plugin live sources and team priority settings.
//!
//! `rust15` shares the small `Canon` and clock helpers marked `pub(super)`.
use super::{Ctx, Said};
use crate::args::Parsed;
use crate::handover::blame;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use std::path::Path;
use std::time::Instant;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust14.rs`.
pub const COMMANDS: &[&str] = &[
    "work.live.stop",
    "notify.list",
    "notify.status",
    "notify.act",
    "work.session.list",
    "work.session.end",
    "work.live.start",
    "work.live.cycle",
    "work.live.status",
    "notify.check",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-14",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let started = Instant::now();
    if !context_ok(ctx) {
        return None;
    }
    if name.starts_with("notify.") && ctx.plugins_present() {
        let settings = read_yaml(&ctx.root, "settings.yaml")?;
        let layers = ctx.team_layers()?;
        if get(&settings, "notify_min_priority").is_none() {
            if let Some((value, _)) = layers.get("notify_min_priority") {
                int(Some(value))?;
            }
        }
        if get(&settings, "project_priority").is_none() {
            if let Some((value, _)) = layers.get("project_priority") {
                list(Some(value))?
                    .iter()
                    .all(|entry| matches!(entry, Canon::Str(_)))
                    .then_some(())?;
            }
        }
    }
    // Read before any write: a refusal here leaves the home as it was.
    let terms = ctx.say_terms()?;
    let json = args.flag("json");
    let (out, how) = match name {
        "work.live.stop" => (live_stop(ctx, started)?, Said::One),
        "notify.list" => (notify_list(args, ctx)?, Said::Unknown),
        "notify.status" => (notify_status(ctx)?, Said::Unknown),
        "notify.act" => (notify_act(args, ctx, started)?, Said::One),
        // The JSON forms are plain `print` calls: not redacted.
        // Hides the terms itself: one complete text per session.
        "work.session.list" => return session_list(args, ctx, &terms),
        "work.session.end" => {
            let out = session_end(args, ctx)?;
            if json && out.code <= 1 {
                return Some(out);
            }
            (out, Said::One)
        }
        // The whole text at once: a term can span lines.
        "work.live.start" => (live_start(args, ctx, started, &terms)?, Said::One),
        "work.live.cycle" => (live_cycle(ctx, &terms)?, Said::One),
        "work.live.status" if json => return live_status(args, ctx),
        "work.live.status" => {
            let out = live_status(args, ctx)?;
            if out.code != 0 {
                return super::said(out, &terms, Said::One);
            }
            let shown = super::said(out, &terms, Said::Unknown)?;
            std::fs::create_dir_all(ctx.root.join("work/live")).ok()?;
            return Some(shown);
        }
        "notify.check" => (notify_check(ctx, args.flag("wait"))?, Said::One),
        _ => return None,
    };
    super::said(out, &terms, how)
}

// ---------- shared checks (also used by rust15) ----------

/// Recorded reviews, workday and replay callers outside this step still
/// require a home without plugins. They read additional connector inputs.
pub(super) fn inputs_ok(ctx: &Ctx) -> bool {
    !ctx.plugins_present() && context_ok(ctx)
}

/// A readable vault, clock and time zone that match Python.
pub(super) fn context_ok(ctx: &Ctx) -> bool {
    careerbrew_vault::transfer::Context::from_env().is_ok()
        && pinned_clock_ok()
        && zone_ok(&ctx.root)
}

/// The domain crates stamp event rows with `CAREERBREW_VERSION`, else the
/// installed version; Python always stamps the installed one. Refuse only a
/// variable that names another version.
pub(super) fn event_version_ok() -> bool {
    version_ok(
        std::env::var_os("CAREERBREW_VERSION").as_deref(),
        crate::events::version(),
    )
}

fn version_ok(set: Option<&std::ffi::OsStr>, installed: &str) -> bool {
    set.is_none_or(|set| set == installed)
}

/// `CAREERBREW_NOW`, when set, in a form both Python's `fromisoformat` and
/// the domain crates parse to the same instant.
pub(super) fn pinned_clock_ok() -> bool {
    match careerbrew_vault::clock::read() {
        Ok(value) => iso(&value).is_some(),
        Err(std::env::VarError::NotPresent) => true,
        Err(_) => false,
    }
}

/// The `timezone` setting, when set, names the zone the domain crates use
/// (Python raises on a zone it cannot load; the crates fall back to UTC).
pub(super) fn zone_ok(root: &Path) -> bool {
    let Some(settings) = read_yaml(root, "settings.yaml") else {
        return false;
    };
    match get(&settings, "timezone") {
        None | Some(Canon::Null) => true,
        Some(Canon::Str(name)) if name.is_empty() => true,
        Some(Canon::Str(name)) => careerbrew_feed::local_zone().name() == name,
        Some(_) => false,
    }
}

/// A data file as `Canon` (the default when missing), never creating a key.
/// None on any read or decode error.
pub(super) fn read_json(root: &Path, rel: &str) -> Option<Canon> {
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    context
        .store()
        .read_json(&root.join(rel), Canon::Map(Vec::new()), false)
        .ok()
}

pub(super) fn read_yaml(root: &Path, rel: &str) -> Option<Canon> {
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let value = context
        .store()
        .read_yaml(&root.join(rel), Canon::Map(Vec::new()), false)
        .ok()?;
    match value {
        // An empty YAML file reads as None; Python's `or {}` makes it a mapping.
        Canon::Null => Some(Canon::Map(Vec::new())),
        Canon::Map(_) => Some(value),
        _ => None,
    }
}

pub(super) fn get<'a>(map: &'a Canon, key: &str) -> Option<&'a Canon> {
    let Canon::Map(pairs) = map else {
        return None;
    };
    pairs
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(name) if name == key))
        .map(|(_, v)| v)
}

pub(super) fn string<'a>(map: &'a Canon, key: &str) -> Option<&'a str> {
    match get(map, key) {
        Some(Canon::Str(text)) => Some(text),
        _ => None,
    }
}

pub(super) fn int(value: Option<&Canon>) -> Option<i64> {
    match value {
        Some(Canon::Int(number)) => number.to_string().parse().ok(),
        _ => None,
    }
}

pub(super) fn list(value: Option<&Canon>) -> Option<&[Canon]> {
    match value {
        Some(Canon::List(items)) => Some(items),
        _ => None,
    }
}

/// A stamp `YYYY-MM-DDTHH:MM:SS[.f{1,6}][(+|-)HH:MM]` that Python's
/// `fromisoformat` and RFC 3339 read the same way. Returns the offset in
/// seconds (None inside the option for a naive stamp).
pub(super) fn iso(text: &str) -> Option<Option<i32>> {
    let b = text.as_bytes();
    let digits = |range: std::ops::Range<usize>| range.clone().all(|i| b[i].is_ascii_digit());
    if b.len() < 19
        || !digits(0..4)
        || b[4] != b'-'
        || !digits(5..7)
        || b[7] != b'-'
        || !digits(8..10)
        || b[10] != b'T'
        || !digits(11..13)
        || b[13] != b':'
        || !digits(14..16)
        || b[16] != b':'
        || !digits(17..19)
        || b[17] > b'5'
    {
        return None;
    }
    let mut at = 19;
    if b.get(at) == Some(&b'.') {
        let start = at + 1;
        let mut end = start;
        while end < b.len() && b[end].is_ascii_digit() {
            end += 1;
        }
        if end == start || end - start > 6 {
            return None;
        }
        at = end;
    }
    let rest = &text[at..];
    let aware = match rest.len() {
        0 => false,
        6 => {
            let r = rest.as_bytes();
            if !(r[0] == b'+' || r[0] == b'-')
                || !r[1].is_ascii_digit()
                || !r[2].is_ascii_digit()
                || r[3] != b':'
                || !r[4].is_ascii_digit()
                || !r[5].is_ascii_digit()
            {
                return None;
            }
            true
        }
        _ => return None,
    };
    let probe = if aware {
        text.to_owned()
    } else {
        format!("{text}+00:00")
    };
    let parsed = careerbrew_live::parse_time(&probe)?;
    Some(aware.then(|| parsed.offset().local_minus_utc()))
}

/// A one-line result with no domain `cli.run` row of its own: the handler
/// writes Python's row (`work.live`, not the route key) itself.
pub(super) fn written(ctx: &Ctx, command: &str, started: Instant, stdout: String) -> Outcome {
    let ms = started.elapsed().as_millis() as u64;
    crate::events::emit_command(&ctx.env.caps, command, true, ms);
    Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: false,
    }
}

// ---------- work live stop ----------

fn live_stop(ctx: &Ctx, started: Instant) -> Option<Outcome> {
    if !event_version_ok() {
        return None;
    }
    let root = &ctx.root;
    // Python's `_state` raises on a file it cannot read; read it first.
    let state = read_json(root, "work/live/state.json")?;
    if !matches!(state, Canon::Map(_)) && super::rust13::truthy(&state) {
        return blame("live worker record cannot be read");
    }
    // Python prints `str(cycles)` only for a running feed. Read it before
    // the write.
    let running = get(&state, "running").is_some_and(super::rust13::truthy);
    let line = if running {
        let cycles = match get(&state, "cycles") {
            Some(value) => super::rust05::py_str(value)?,
            None => "0".to_owned(),
        };
        format!(
            "live feed stopped after {cycles} cycle(s); cursors kept, so the next start continues\n"
        )
    } else {
        "the live feed was not running\n".to_owned()
    };
    careerbrew_live::live::stop(root).ok()?;
    Some(written(ctx, "work.live", started, line))
}

// ---------- notify list ----------

const OPEN: &[&str] = &["new", "snoozed", "read"];
const ROW_STRINGS: &[&str] = &["id", "kind", "source", "headline", "why", "next", "status"];
const ROW_PRESENT: &[&str] = &["priority_why", "snooze_until", "resolved"];

fn null_or_str(value: Option<&Canon>) -> bool {
    matches!(value, None | Some(Canon::Null) | Some(Canon::Str(_)))
}

fn null_or_map(value: Option<&Canon>) -> bool {
    matches!(value, None | Some(Canon::Null) | Some(Canon::Map(_)))
}

/// A watcher turn's check of its pop-ups before its first write: false when
/// `notify_events` is on and only Python reads the home's notices.
pub(super) fn watch_notify_readable(root: &Path) -> bool {
    // The turn already checked the saved records before collection.
    // The presenter resolves PATH at delivery, including relative entries.
    !watch_notify_on(root) || event_version_ok()
}

/// `notify_events` is saved as true.
pub(super) fn watch_notify_on(root: &Path) -> bool {
    read_yaml(root, "settings.yaml").is_some_and(|settings| {
        careerbrew_vault::settings::saved_opt_in("notify_events", get(&settings, "notify_events"))
    })
}

/// `watch._notify_events`: `notify.run`, which records its own row.
pub(super) fn watch_notify(ctx: &Ctx) -> careerbrew_live::Result<()> {
    careerbrew_live::notify::run_with_browser(&ctx.root, false, None, &|view| {
        super::rust28a::open_notification_view(ctx, view)
    })
    .map(|_| ())
}

/// The settings `notify.settings`, `notify.backend` and
/// `project_priority.entries` read, in the types Python's code reads
/// without raising and the domain crates read the same way.
fn notify_settings_ok(settings: &Canon) -> bool {
    let ints = [
        "notify_min_priority",
        "notify_daily_cap",
        "notify_batch_minutes",
        "notify_snooze_minutes",
    ];
    if ints
        .iter()
        .any(|key| get(settings, key).is_some() && int(get(settings, key)).is_none())
    {
        return false;
    }
    match get(settings, "notify_quiet_hours") {
        None => {}
        Some(Canon::Str(spec)) if spec.is_empty() => {}
        Some(Canon::Str(spec)) if careerbrew_live::notify::quiet_at("00:00", spec).is_some() => {}
        Some(_) => return false,
    }
    match get(settings, "notify_backend") {
        None => {}
        Some(Canon::Str(_)) => {}
        Some(_) => return false,
    }
    match get(settings, "project_priority") {
        None | Some(Canon::Null) => true,
        Some(Canon::List(items)) => items.iter().all(|item| matches!(item, Canon::Str(_))),
        Some(_) => false,
    }
}

/// `iso` for a stamp the app copies from a feed event, which may end in `Z`.
fn row_iso(text: &str) -> Option<Option<i32>> {
    match text.strip_suffix('Z') {
        Some(local) => iso(&format!("{local}+00:00")),
        None => iso(text),
    }
}

/// One stored notification as `notify.view` reads it without raising.
fn item_ok(row: &Canon) -> bool {
    if !matches!(row, Canon::Map(_))
        || ROW_STRINGS.iter().any(|key| string(row, key).is_none())
        || ROW_PRESENT.iter().any(|key| get(row, key).is_none())
        || int(get(row, "priority")).is_none()
        || int(get(row, "count")).is_none()
        || !null_or_str(get(row, "popup_id"))
        || !null_or_str(get(row, "popup"))
    {
        return false;
    }
    // `_dt(at)` sorts the rows: an aware stamp sorts the same everywhere.
    if !matches!(string(row, "at").and_then(row_iso), Some(Some(_))) {
        return false;
    }
    if string(row, "kind") == Some("suggestion") {
        return string(row, "item").is_some();
    }
    string(row, "key").is_some()
        && matches!(list(get(row, "refs")), Some(refs) if matches!(refs.last(), Some(Canon::Str(_))))
}

fn popup_ok(popup: &Canon) -> bool {
    if !matches!(popup, Canon::Map(_))
        || string(popup, "at").and_then(row_iso).is_none()
        || !null_or_str(get(popup, "launch_state"))
    {
        return false;
    }
    let launching = matches!(
        string(popup, "launch_state"),
        Some("reserved" | "launching")
    );
    !launching || string(popup, "id").is_some()
}

/// An inbox item as `inbox.explain` reads it without raising.
fn inbox_item_ok(item: &Canon) -> bool {
    matches!(item, Canon::Map(_))
        && string(item, "id").is_some()
        && null_or_str(get(item, "kind"))
        && null_or_map(get(item, "data"))
        && get(item, "data").is_none_or(|data| null_or_map(get(data, "rule")))
}

/// Check the persisted inputs before the notification view or check runs.
fn notify_inputs_ok(root: &Path) -> bool {
    if careerbrew_feed::feed::load(root).is_err() {
        return false;
    }
    let Some(settings) = read_yaml(root, "settings.yaml") else {
        return false;
    };
    if !notify_settings_ok(&settings) {
        return false;
    }
    let state = match read_json(root, "day/notifications.json") {
        Some(state) => state,
        // Python's notify step fails on these, and so does the native one.
        None if careerbrew_vault::transfer::Context::from_env().is_ok_and(|context| {
            crate::steps::rust13::watch::broken_notices(&context.store(), root)
        }) =>
        {
            Canon::Map(Vec::new())
        }
        None => return false,
    };
    if !matches!(state, Canon::Map(_)) {
        return false;
    }
    let items = match get(&state, "items") {
        None => &[][..],
        value => match list(value) {
            Some(items) => items,
            None => return false,
        },
    };
    let popups = match get(&state, "popups") {
        None => &[][..],
        value => match list(value) {
            Some(popups) => popups,
            None => return false,
        },
    };
    if !items.iter().all(item_ok) || !popups.iter().all(popup_ok) {
        return false;
    }
    let Some(inbox) = read_json(root, "day/inbox.json") else {
        return false;
    };
    if !matches!(inbox, Canon::Map(_)) {
        return false;
    }
    match get(&inbox, "items") {
        None => true,
        value => list(value).is_some_and(|items| items.iter().all(inbox_item_ok)),
    }
}

fn notify_list(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let all = args.flag("all");
    let show = args.flag("show");
    let show_titles = show && ctx.business_visibility()?;
    if show_titles && !super::unowned::utf8_stdout() {
        return None;
    }
    let root = &ctx.root;
    if !notify_inputs_ok(root) {
        return None;
    }
    let view = if show_titles {
        careerbrew_live::notify::view_with_suggestion_title(root, |item| {
            let item = careerbrew_setup::value::to_canon(item);
            let explained = careerbrew_day::inbox::explain(&item)
                .map_err(|_| careerbrew_live::notify_error("could not explain the suggestion"))?;
            Ok(string(&Canon::Map(explained), "what")
                .unwrap_or_default()
                .to_owned())
        })
    } else {
        careerbrew_live::notify::view(root)
    }
    .ok()?;
    let view = careerbrew_setup::value::to_canon(&view);
    let status = get(&view, "status")?;
    let open = int(get(status, "open"))?;
    let unread = int(get(status, "unread"))?;
    let enabled = match get(status, "enabled") {
        Some(Canon::Bool(value)) => *value,
        _ => return None,
    };
    let mut out = format!(
        "notifications: {open} open ({unread} unread), {}\n",
        if enabled { "on" } else { "off" }
    );
    if show && !show_titles {
        out.push_str("titles hidden: stdout is not a terminal and no plugin policy allows agents to read business data\n");
    }
    let mut shown = 0;
    for row in list(get(&view, "items"))? {
        let status = string(row, "status")?;
        if !(all || OPEN.contains(&status)) {
            continue;
        }
        let id = string(row, "id")?;
        let priority = int(get(row, "priority"))?;
        let count = int(get(row, "count"))?;
        out.push_str(&format!(
            "- {id} [{status}] p{priority} {}",
            string(row, "headline")?
        ));
        if count > 1 {
            out.push_str(&format!(" ({count}x)"));
        }
        if show_titles {
            let title = string(row, "title")?;
            if !title.is_empty() {
                out.push_str(": ");
                out.push_str(title);
            }
        }
        out.push('\n');
        let mut actions = Vec::new();
        for action in list(get(row, "actions"))? {
            match action {
                Canon::Str(name) => actions.push(name.as_str()),
                _ => return None,
            }
        }
        let actions = if actions.is_empty() {
            "read".to_owned()
        } else {
            actions.join("|")
        };
        out.push_str(&format!(
            "    why: {}. next: {}. act: careerbrew notify act {id} {actions}\n",
            string(row, "why")?,
            string(row, "next")?
        ));
        shown += 1;
    }
    if shown == 0 {
        out.push_str(if enabled {
            "nothing open\n"
        } else {
            "nothing open: careerbrew config set notify_events true turns notifications on\n"
        });
    }
    Some(Outcome {
        stdout: out,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

// ---------- notify status ----------

/// True when `CAREERBREW_NOW` is pinned with a UTC offset: Python's clock
/// then carries a fixed offset, as the crates' clock does. Otherwise it
/// carries the local zone, whose offset can change (daylight saving time).
fn clock_is_fixed() -> bool {
    careerbrew_vault::clock::read().is_ok_and(|value| matches!(iso(&value), Some(Some(_))))
}

/// The notifier lookup reads `PATH` the same way in Python (`shutil.which`)
/// and the crate, an empty or relative entry too, when every notifier found
/// there is an executable file (the crate does not check the mode). The
/// crate's test platform hook must be unset.
fn notifier_path_ok() -> bool {
    use std::os::unix::fs::PermissionsExt;
    if std::env::var_os("CAREERBREW_RUST14_PLATFORM").is_some() {
        return false;
    }
    let Ok(path) = std::env::var("PATH") else {
        return false;
    };
    for dir in path.split(':') {
        for name in ["alerter", "terminal-notifier", "osascript"] {
            let file = Path::new(dir).join(name);
            if let Ok(meta) = std::fs::metadata(&file) {
                if !meta.is_file() || meta.permissions().mode() & 0o111 != 0o111 {
                    return false;
                }
            }
        }
    }
    true
}

/// The stored notifications as `notify.load` reads them without raising:
/// a mapping whose `items` and `popups` are lists (or absent).
fn notify_state(root: &Path) -> Option<(Canon, Vec<Canon>, Vec<Canon>)> {
    let state = read_json(root, "day/notifications.json")?;
    if !matches!(state, Canon::Map(_)) {
        return None;
    }
    let items = match get(&state, "items") {
        None => Vec::new(),
        value => list(value)?.to_vec(),
    };
    let popups = match get(&state, "popups") {
        None => Vec::new(),
        value => list(value)?.to_vec(),
    };
    Some((state, items, popups))
}

/// One pop-up's `at` is aware, and its day is the same in the clock's
/// fixed offset (the crate) and in the local zone (Python, unless the
/// clock is pinned with an offset).
fn popup_day_ok(popup: &Canon, fixed_clock: bool) -> bool {
    let Some(at) = string(popup, "at") else {
        return false;
    };
    if !matches!(iso(at), Some(Some(_))) {
        return false;
    }
    if fixed_clock {
        return true;
    }
    let Some(time) = careerbrew_live::parse_time(at) else {
        return false;
    };
    let now = careerbrew_feed::now();
    let zone = careerbrew_feed::local_zone();
    time.with_timezone(&now.timezone()).date_naive() == time.with_timezone(&zone).date_naive()
}

fn notify_status(ctx: &Ctx) -> Option<Outcome> {
    let root = &ctx.root;
    if !notifier_path_ok() {
        return None;
    }
    let settings = read_yaml(root, "settings.yaml")?;
    if !notify_settings_ok(&settings) {
        return None;
    }
    let (_, items, popups) = notify_state(root)?;
    if !items
        .iter()
        .all(|row| matches!(row, Canon::Map(_)) && string(row, "status").is_some())
    {
        return None;
    }
    let fixed = clock_is_fixed();
    if !popups.iter().all(|popup| popup_day_ok(popup, fixed)) {
        return None;
    }
    let state = careerbrew_live::notify::status(root).ok()?;
    let state = careerbrew_setup::value::to_canon(&state);
    let flag = |key: &str| match get(&state, key) {
        Some(Canon::Bool(value)) => Some(*value),
        _ => None,
    };
    let number = |key: &str| int(get(&state, key));
    let enabled = flag("enabled")?;
    let quiet = string(&state, "quiet_hours")?;
    let mut out = format!(
        "notifications: {}\n",
        if enabled {
            "on"
        } else {
            "off (opt in: careerbrew config set notify_events true)"
        }
    );
    out.push_str(&format!("pop-ups: {}\n", string(&state, "backend_note")?));
    out.push_str(&format!(
        "rules: priority >= {} (5 a page on you, 4 a DM or review request, 3 a mention, important mail, or suggestion), \
         quiet hours {}{}, cap {} a day ({} today), batch {} min, snooze {} min\n",
        number("min_priority")?,
        if quiet.is_empty() { "none" } else { quiet },
        if flag("quiet_now")? { " (now)" } else { "" },
        number("daily_cap")?,
        number("sent_today")?,
        number("batch_minutes")?,
        number("snooze_minutes")?,
    ));
    out.push_str(&format!(
        "open: {} ({} unread): careerbrew notify list, or the web app's Notifications view\n",
        number("open")?,
        number("unread")?
    ));
    Some(Outcome {
        stdout: out,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

// ---------- notify act ----------

/// A JSON value the crate's `serde_json` round trip writes back as Python's
/// `json.dumps` does: no floats and no integers past `i64`.
fn plain(value: &Canon) -> bool {
    match value {
        Canon::Null | Canon::Bool(_) | Canon::Str(_) => true,
        Canon::Int(_) => int(Some(value)).is_some(),
        Canon::List(items) => items.iter().all(plain),
        Canon::Map(pairs) => pairs
            .iter()
            .all(|(k, v)| matches!(k, Canon::Str(_)) && plain(v)),
        _ => false,
    }
}

pub(super) fn printable(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| (' '..='~').contains(&c))
}

/// The lists `notify.act` reads from a row have the types it can change.
fn row_lists_ok(row: &Canon) -> bool {
    let refs_ok = match get(row, "held_refs") {
        None | Some(Canon::Null) => true,
        Some(Canon::List(refs)) => refs.iter().all(|r| matches!(r, Canon::Str(_))),
        Some(_) => false,
    };
    refs_ok
        && null_or_map(get(row, "snoozed_until_by_ref"))
        && matches!(get(row, "snoozes"), None | Some(Canon::List(_)))
}

/// Some when `notify.act <id> read` will succeed here; nothing is written.
pub(super) fn readable(ctx: &Ctx, id: &str) -> Option<()> {
    if !event_version_ok() || !printable(id) {
        return None;
    }
    if !notify_settings_ok(&read_yaml(&ctx.root, "settings.yaml")?) {
        return None;
    }
    let (state, items, _) = notify_state(&ctx.root)?;
    let known = |row: &Canon| matches!(row, Canon::Map(_)) && string(row, "id").is_some();
    if !plain(&state) || !items.iter().all(known) {
        return None;
    }
    let row = items.iter().find(|row| string(row, "id") == Some(id))?;
    string(row, "status")?;
    string(row, "kind")?;
    row_lists_ok(row).then_some(())
}

/// A queue that reads in full and holds no notification `id`: Python's
/// "no notification" error.
pub(super) fn unknown_notification(ctx: &Ctx, id: &str) -> Option<bool> {
    if !event_version_ok() {
        return None;
    }
    if !notify_settings_ok(&read_yaml(&ctx.root, "settings.yaml")?) {
        return None;
    }
    let (state, items, _) = notify_state(&ctx.root)?;
    let known = |row: &Canon| matches!(row, Canon::Map(_)) && string(row, "id").is_some();
    if !plain(&state) || !items.iter().all(known) {
        return None;
    }
    Some(!items.iter().any(|row| string(row, "id") == Some(id)))
}

/// Apply a project source or a feed rule with the locked inbox plan.
fn accept_notification_suggestion(ctx: &Ctx, id: &str) -> careerbrew_live::Result<()> {
    use careerbrew_day::inbox::{self, Action, Stop};
    use careerbrew_live::error;

    let unsupported = || {
        error(
            "UnsupportedSuggestion",
            "an unusable home folder or key file setting",
        )
    };
    let vault = super::rust16::inbox_vault().ok_or_else(unsupported)?;
    let store = vault.store();
    let checked = |item: Option<&Canon>| {
        if matches!(
            item.and_then(|item| string(item, "kind")),
            Some("source" | "feed-rule")
        ) {
            Ok(())
        } else {
            Err(Stop::Refuse("the current item has another kind"))
        }
    };
    let stopped = |stop| match stop {
        Stop::Refuse(reason) => error("UnsupportedSuggestion", reason),
        Stop::Raise {
            class: "InboxError",
            message,
        } => careerbrew_live::notify_error(message),
        Stop::Raise { class, message } => error(class, message),
    };
    let mut plan = inbox::decide_with_sources(
        &store,
        &ctx.root,
        || Ok(careerbrew_live::stamp()),
        id,
        Action::AcceptNotification,
        checked,
        Some(super::rust28absorb::accepted_source),
    )
    .map_err(stopped)?;
    plan.commit(&mut |event| super::rust16::inbox_event(ctx, event))
        .map_err(stopped)?
        .map_err(|_| error("InboxWriteError", "could not save the suggestion and inbox"))
}

/// A `notify.act` input no command writes: say what to do, before any write.
fn notify_refusal(message: &str) -> Option<Outcome> {
    Some(Outcome {
        stdout: String::new(),
        stderr: format!("error: {message}\n"),
        code: 2,
        emit_event: false,
    })
}

const NOTIFY_SETTINGS: &str =
    "a notification setting cannot be read, so correct it with careerbrew data edit settings.yaml.";
const NOTIFY_SUGGESTION: &str = "the suggestion cannot be read, so restore day/inbox.json, day/notifications.json and the feed from a good backup.";

fn notify_act(args: &Parsed, ctx: &Ctx, started: Instant) -> Option<Outcome> {
    if !event_version_ok() {
        return notify_refusal(
            "CAREERBREW_VERSION names another version, so unset it and try again.",
        );
    }
    let id = args.text("id")?;
    let action = args.text("action")?;
    if !["read", "snooze", "dismiss", "accept"].contains(&action) {
        return None; // the argument parser's own error
    }
    if !printable(id) {
        return notify_refusal(
            "that is not a notification id, so copy one from careerbrew notify list.",
        );
    }
    let root = &ctx.root;
    if !read_yaml(root, "settings.yaml").is_some_and(|settings| notify_settings_ok(&settings)) {
        return notify_refusal(NOTIFY_SETTINGS);
    }
    let invalid_state = || {
        Outcome {
        stdout: String::new(),
        stderr: "error: notification queue could not be safely read. Restore a readable copy of day/notifications.json from your backup before retrying.\n".into(),
        code: 2,
        emit_event: false,
    }
    };
    let Some((state, items, _)) = notify_state(root) else {
        return Some(invalid_state());
    };
    if !plain(&state)
        || !items.iter().all(|row| {
            matches!(row, Canon::Map(_))
                && ["id", "status", "kind"]
                    .iter()
                    .all(|key| string(row, key).is_some())
                && row_lists_ok(row)
        })
    {
        return Some(invalid_state());
    }
    let reviewed = items.iter().find(|row| string(row, "id") == Some(id));
    if let Some(row) = reviewed {
        if string(row, "kind") == Some("suggestion") && matches!(action, "accept" | "dismiss") {
            if !notify_inputs_ok(root) {
                return notify_refusal(NOTIFY_SUGGESTION);
            }
            let (Some(item_id), Some(inbox)) =
                (string(row, "item"), read_json(root, "day/inbox.json"))
            else {
                return notify_refusal(NOTIFY_SUGGESTION);
            };
            let items = match get(&inbox, "items") {
                None => &[][..],
                value => match list(value) {
                    Some(items) => items,
                    None => return notify_refusal(NOTIFY_SUGGESTION),
                },
            };
            if let Some(item) = items.iter().find(|item| {
                string(item, "id") == Some(item_id) && string(item, "status") == Some("open")
            }) {
                if !careerbrew_live::notify::cli_inbox_action(
                    &careerbrew_setup::value::from_canon(item),
                    action,
                ) {
                    return notify_refusal(NOTIFY_SUGGESTION);
                }
            }
        }
    } else if super::rust16::pin_naive_clock(root).is_none() {
        return notify_refusal("CAREERBREW_NOW is not a time, so unset it and try again.");
    }
    careerbrew_vault::write_mark::reset();
    let reviewed = reviewed.map(careerbrew_setup::value::from_canon);
    let done = match careerbrew_live::notify::act_for_cli(
        root,
        id,
        action,
        reviewed.as_ref(),
        |item| accept_notification_suggestion(ctx, item),
    ) {
        Ok(done) => done,
        Err(error) => {
            // Under the queue lock, the action may have already saved a row.
            // Report the failure without asking the launcher to retry it.
            let class = match error.class {
                "UnsupportedSuggestion" if !careerbrew_vault::write_mark::started() => {
                    return notify_refusal(&format!(
                        "the suggestion was not applied because of {}, so check the inbox, projects and feed rule files.",
                        error.message
                    ))
                }
                "NotifyError" => "notifyerror",
                "ValueError" => "valueerror",
                "ProjectError" => "projecterror",
                "InboxWriteError" => "oserror",
                _ => return Some(invalid_state()),
            };
            return Some(cli_error(ctx, "notify.act", class, &error.message));
        }
    };
    let done = careerbrew_setup::value::to_canon(&done);
    let status = match string(&done, "status") {
        Some(status) => status,
        None => return Some(invalid_state()),
    };
    let mut line = format!("{id}: {status}");
    if status == "snoozed" {
        let Some(until) = string(&done, "snooze_until").and_then(|until| until.get(11..16)) else {
            return Some(invalid_state());
        };
        line.push_str(" until ");
        line.push_str(until);
    }
    if string(&done, "kind") == Some("suggestion") && matches!(action, "accept" | "dismiss") {
        line.push_str(" (the suggestion is decided in the inbox too)");
    }
    line.push('\n');
    Some(written(ctx, "notify.act", started, line))
}

// ---------- wave 4: work live start, cycle, status; notify check ----------

/// `cli.main` on a caught `ValueError`: one `cli.error` row, `error: <message>`,
/// exit 2, and no `cli.run` row. `command` is Python's two-word name and
/// `class` the lowercase class name; the message is fixed text.
pub(super) fn cli_error(ctx: &Ctx, command: &str, class: &str, message: &str) -> Outcome {
    let _ = careerbrew_feed::emit(
        &ctx.root,
        "cli.error",
        vec![
            ("command", Canon::Str(command.into())),
            ("error", Canon::Str(class.into())),
            ("via", Canon::Str(ctx.env.caps.via.into())),
        ],
    );
    Outcome {
        stdout: format!("error: {message}\n"),
        stderr: String::new(),
        code: 2,
        emit_event: false,
    }
}

/// True when nothing (a file, a folder or a link) is at `rel`.
fn absent(root: &Path, rel: &str) -> bool {
    matches!(
        std::fs::symlink_metadata(root.join(rel)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound
    )
}

/// The caller already excluded plugin sources. Check the owner file.
fn no_live_sources(root: &Path) -> bool {
    absent(root, "work/live-sources.yaml")
}

/// Resolve a regular file input for a CLI command.
fn input_file(name: &str) -> Option<std::path::PathBuf> {
    if name == "-" {
        return None;
    }
    if crate::events::expand_user(name, Some("/".into())).is_none() {
        if crate::events::own_shorthand(name) {
            return None;
        }
        return blame("names another user's home directory");
    }
    let path = std::path::PathBuf::from(crate::events::expand_user(
        name,
        std::env::var("HOME").ok(),
    )?);
    path.is_file().then_some(path)
}

/// Keep the source field order of Python's check_source and the caller's
/// nested pull order. The component JSON representation sorts mapping keys.
fn source_yaml(config: &Canon) -> Option<String> {
    if !plain(config) {
        return None;
    }
    let raw = list(get(config, "sources"))?;
    let parsed = careerbrew_live::live::read_sources(
        &careerbrew_setup::value::from_canon(config),
        "the source config",
    )
    .ok()?;
    if parsed.is_empty() {
        return None;
    }
    let mut sources = Vec::new();
    for (row, source) in raw.iter().zip(parsed) {
        let mut fields = Vec::new();
        for key in [
            "max_age_minutes",
            "name",
            "kind",
            "required",
            "adapter",
            "inbox",
            "connector",
            "pull",
        ] {
            let Some(value) = source.get(key) else {
                continue;
            };
            let normalized = careerbrew_setup::value::to_canon(value);
            let field = match (key, get(row, key)) {
                ("pull", Some(original @ Canon::Map(_))) => original.clone(),
                // read_sources defaults a false pull to {} and a false adapter to file.
                ("pull", Some(_)) | ("adapter", Some(_)) => normalized,
                ("required", Some(Canon::Bool(_)))
                | ("max_age_minutes", Some(Canon::Int(_)))
                | (_, None) => normalized,
                ("name" | "kind" | "inbox" | "connector", Some(Canon::Str(_))) => normalized,
                _ => return None,
            };
            fields.push((Canon::Str(key.to_owned()), field));
        }
        sources.push(Canon::Map(fields));
    }
    crate::pyyaml::safe_dump(&Canon::Map(vec![(
        Canon::Str("sources".into()),
        Canon::List(sources),
    )]))
}

/// True when no text in `value` holds a line break. `work live start`
/// prints source and cursor texts, one `say` per line; a line break inside
/// one would let a term match across two printed lines.
fn one_line_texts(value: &Canon) -> bool {
    match value {
        Canon::Str(text) => !text.contains('\n'),
        Canon::List(items) => items.iter().all(one_line_texts),
        Canon::Map(pairs) => pairs
            .iter()
            .all(|(k, v)| one_line_texts(k) && one_line_texts(v)),
        _ => true,
    }
}

fn live_start(args: &Parsed, ctx: &Ctx, started: Instant, terms: &[String]) -> Option<Outcome> {
    use careerbrew_live::{cli, live};
    let root = &ctx.root;
    if !event_version_ok() {
        return None;
    }
    let input = args.text("sources").filter(|name| !name.is_empty());
    let plugin_sources = careerbrew_live::live::plugin_files("sources").ok()?;
    if input.is_none() && no_live_sources(root) && plugin_sources.is_empty() {
        return Some(cli_error(
            ctx, "work.live", "liveerror",
            "no live sources (fix: careerbrew work live start --sources <file.yaml>, or install a plugin with live sources)",
        ));
    }
    let show = ctx.business_visibility()?;
    if show && !super::unowned::utf8_stdout() {
        return None;
    }
    let replacement = if let Some(name) = input {
        let text = match super::rust13::read_feed_input(name)? {
            Ok(text) => text,
            Err(message) => {
                return Some(cli_error(ctx, "work.live", "filenotfounderror", &message));
            }
        };
        let config = careerbrew_vault::json_yaml::yaml_read(&text).ok()?;
        if !terms.is_empty() && !one_line_texts(&config) {
            return None;
        }
        if let Err(error) = live::read_sources(
            &careerbrew_setup::value::from_canon(&config),
            "the source config",
        ) {
            return Some(cli_error(ctx, "work.live", "liveerror", &error.message));
        }
        Some(source_yaml(&config)?)
    } else if !no_live_sources(root) {
        let config = read_yaml(root, "work/live-sources.yaml")?;
        if !terms.is_empty() && !one_line_texts(&config) {
            return None;
        }
        source_yaml(&config)?;
        None
    } else {
        // The installed plugin supplies the sources. Check them before
        // saving state, including multiline values that affect redaction.
        let sources = live::sources(root).ok()?;
        if sources.is_empty()
            || (!terms.is_empty()
                && sources
                    .iter()
                    .any(|source| !one_line_texts(&careerbrew_setup::value::to_canon(source))))
        {
            return None;
        }
        None
    };
    let state = read_json(root, "work/live/state.json")?;
    if !matches!(state, Canon::Map(_))
        || !plain(&state)
        || (!terms.is_empty() && !one_line_texts(&state))
        || !matches!(get(&state, "cursors"), None | Some(Canon::Map(_)))
    {
        return None;
    }
    // A failed save may already have installed the roster. Never replay it.
    let result = replacement
        .map_or(Ok(()), |yaml| {
            careerbrew_live::write_text(root, "work/live-sources.yaml", &yaml)
        })
        .and_then(|()| live::start(root, ""))
        .and_then(|result| cli::start_text_with_view(&result, show));
    Some(match result {
        Ok(stdout) => written(ctx, "work.live", started, stdout),
        Err(_) => cli_error(
            ctx,
            "work.live",
            "liveerror",
            "could not start the live feed",
        ),
    })
}

pub(super) fn configured_review(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    if !context_ok(ctx)
        || !event_version_ok()
        || (ctx.plugins_present() && !ctx.root.join("plugins").is_dir())
    {
        return None;
    }
    let check_name = args.text("check").filter(|name| !name.is_empty());
    // An unreadable plugin policy still goes to Python.
    let show = check_name.is_none() && ctx.business_visibility()?;
    if show && !super::unowned::utf8_stdout() {
        return None;
    }
    // `review::open` says when no GitHub source is configured.
    careerbrew_feed::sources::inventory(&ctx.root).ok()?;
    if careerbrew_sources::transport::Transport::from_env().requires_proxy_handoff() {
        return None;
    }
    let check = match check_name {
        Some("-") => Some(Ok(super::stdin_text()?)),
        Some(name) => Some(careerbrew_live::read_plain(&input_file(name)?)),
        None => None,
    };
    use careerbrew_live::cli::ReviewDraft;
    let draft = match (show, ctx.terminal()) {
        (false, _) => ReviewDraft::Hidden,
        (true, false) => ReviewDraft::Redacted,
        (true, true) => ReviewDraft::Terminal,
    };
    let result = careerbrew_live::cli::review_ask_with_view(
        &ctx.root,
        args.text("url")?,
        args.list("reviewer"),
        check,
        draft,
        terms,
    );
    Some(Outcome {
        stdout: result["stdout"].as_str()?.to_owned(),
        stderr: String::new(),
        code: result["exit"].as_i64()? as i32,
        emit_event: true,
    })
}

/// What a running feed's cycle needs.
pub(in crate::steps) struct LiveReady {
    pub(in crate::steps) sources: Vec<serde_json::Value>,
    pub(in crate::steps) show: bool,
}

/// Every check of a running feed's cycle. None of them writes.
pub(in crate::steps) fn live_ready(
    ctx: &Ctx,
    terms: &[String],
    allow_empty_sources: bool,
) -> Option<LiveReady> {
    use careerbrew_live::live;
    if !event_version_ok() {
        return None;
    }
    let root = &ctx.root;
    let state = read_json(root, "work/live/state.json")?;
    let sources = live::sources(root).ok()?;
    let show = ctx.business_visibility()?;
    if (show && !super::unowned::utf8_stdout())
        || terms.iter().any(|term| term.contains('\n'))
        || !plain(&state)
        || (!allow_empty_sources && sources.is_empty())
    {
        return None;
    }
    if show
        && careerbrew_live::setting_bool(root, "live_open_links", false).ok()?
        && careerbrew_sources::transport::Transport::from_env().public_page_requires_handoff()
    {
        return None;
    }
    standup_ready(root)?;
    // The adapter is called only once. A failed cycle may
    // have already stored events or advanced a receipt.
    if sources
        .iter()
        .any(|source| source["adapter"] == "connector")
        && careerbrew_sources::transport::Transport::from_env().requires_proxy_handoff()
    {
        return None;
    }
    super::rust09::populated::ready_for_live(ctx)?;
    Some(LiveReady { sources, show })
}

/// One locked cycle of a running feed. Call it once: a failed cycle may have
/// already stored events or advanced a receipt.
pub(in crate::steps) fn run_live(
    ctx: &Ctx,
    terms: &[String],
    show: bool,
) -> careerbrew_live::Result<serde_json::Value> {
    use careerbrew_live::live;
    let root = &ctx.root;
    let ingest = super::rust09::populated::Ingest(root);
    let publish = |state: &mut serde_json::Value, new: &[serde_json::Value]| {
        publish_cycle_standup(ctx, terms, state, new)
    };
    live::cycle_with_publish(root, show, &ingest, publish)
}

pub(super) fn standup_ready(root: &std::path::Path) -> Option<()> {
    if !absent(root, "work/standup.json") {
        let raw = read_json(root, "work/standup.json")?;
        match get(&raw, "rows") {
            None | Some(Canon::Null) => {}
            Some(Canon::List(rows)) if rows.is_empty() => {}
            Some(Canon::List(rows)) if rows.iter().all(|row| string(row, "status").is_some()) => {
                careerbrew_day::standup::load_rows(root)?;
                careerbrew_day::standup::view(root)?;
            }
            _ => return None,
        }
    }
    Some(())
}

pub(super) fn publish_cycle_standup(
    ctx: &Ctx,
    terms: &[String],
    state: &mut serde_json::Value,
    new: &[serde_json::Value],
) -> serde_json::Value {
    use serde_json::json;
    let root = &ctx.root;
    if absent(root, "work/standup.json") {
        return json!({"status": "skipped", "reason": "no rows"});
    }
    match careerbrew_day::standup::live_due(root, state, new) {
        Some(Some(reason)) => {
            if let Some(rows) = super::rust18::publish_live_standup(ctx, terms) {
                state["standup_at"] = json!(careerbrew_live::stamp());
                return json!({"status": "published", "rows": rows, "reason": reason});
            }
        }
        Some(None) => return careerbrew_live::live::standup(root, state, new),
        None => {}
    }
    let _ = careerbrew_live::emit(
        root,
        "work.live.error",
        vec![
            ("source_kind", Canon::Str("standup".into())),
            ("error", Canon::Str("StandupError".into())),
            ("story", Canon::Str("us-97".into())),
        ],
    );
    json!({"status": "failed", "error": "StandupError"})
}

/// A running feed uses the same locked cycle and health path as the domain
/// adapter. When stopped, keep the existing lock and diagnostic.
fn live_cycle(ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    if !event_version_ok() {
        return None;
    }
    let root = &ctx.root;
    let state = read_json(root, "work/live/state.json")?;
    match &state {
        Canon::Null => {}
        Canon::Map(_) => match get(&state, "running") {
            Some(Canon::Bool(true)) => {
                use careerbrew_live::cli;
                let LiveReady { sources, show } = live_ready(ctx, terms, false)?;
                return Some(match run_live(ctx, terms, show) {
                    Ok(rec) => {
                        let feed = if show
                            && rec["followups"]
                                .as_array()
                                .is_some_and(|rows| !rows.is_empty())
                        {
                            match careerbrew_feed::feed::load(root) {
                                Ok(rows) => rows,
                                Err(error) => {
                                    return Some(cli_error(
                                        ctx,
                                        "work.live",
                                        &error.class.to_ascii_lowercase(),
                                        &error.message,
                                    ))
                                }
                            }
                        } else {
                            Vec::new()
                        };
                        let (code, stdout) =
                            cli::cycle_output_with_view(&rec, &sources, show, &feed);
                        Outcome {
                            code,
                            stdout,
                            stderr: String::new(),
                            emit_event: true,
                        }
                    }
                    Err(error) => cli_error(
                        ctx,
                        "work.live",
                        &error.class.to_ascii_lowercase(),
                        &error.message,
                    ),
                });
            }
            None | Some(Canon::Null) | Some(Canon::Bool(false)) => {}
            _ => return None,
        },
        _ => return None,
    }
    let dir = root.join("work/live");
    std::fs::create_dir_all(&dir).ok()?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .read(true)
        .open(dir.join(".cycle.lock"))
        .ok()?;
    let message = match lock.try_lock() {
        Ok(()) => "the live feed is stopped (fix: careerbrew work live start)",
        Err(std::fs::TryLockError::WouldBlock) => {
            "another live cycle is running (wait for it to finish, then run the next one)"
        }
        Err(_) => return None,
    };
    let out = cli_error(ctx, "work.live", "liveerror", message);
    drop(lock);
    Some(out)
}

/// What `work live status` prints from the state file when no source exists.
struct LiveState {
    running: bool,
    cycles: i64,
    started_at: String,
}

/// The state and settings `live.status` and `health.snapshot` read, in the
/// shapes whose output this handler copies: no source, no cycle record, no
/// direct-cycle receipt and no saved standup (whose age is a float).
fn live_status_inputs(root: &Path) -> Option<LiveState> {
    if !no_live_sources(root)
        || !["work/live/cycles.jsonl", "work/feed/direct-cycle.json"]
            .iter()
            .all(|rel| absent(root, rel))
    {
        return None;
    }
    let settings = read_yaml(root, "settings.yaml")?;
    match get(&settings, "feed_tool_sources") {
        None => {}
        Some(Canon::List(items)) if items.is_empty() => {}
        Some(_) => return None,
    }
    if get(&settings, "live_source_max_age_minutes").is_some()
        && int(get(&settings, "live_source_max_age_minutes")).is_none()
    {
        return None;
    }
    let state = read_json(root, "work/live/state.json")?;
    let state = match state {
        Canon::Null => Canon::Map(Vec::new()),
        Canon::Map(_) => state,
        _ => return None,
    };
    let running = match get(&state, "running") {
        None => false,
        Some(Canon::Bool(value)) => *value,
        Some(_) => return None,
    };
    let cycles = match get(&state, "cycles") {
        None => 0,
        value => int(value)?,
    };
    let started_at = match get(&state, "started_at") {
        None => String::new(),
        Some(Canon::Str(text)) => text.clone(),
        Some(_) => return None,
    };
    match get(&state, "last") {
        None | Some(Canon::Null) => {}
        Some(Canon::Map(pairs)) if pairs.is_empty() => {}
        Some(_) => return None,
    }
    Some(LiveState {
        running,
        cycles,
        started_at,
    })
}

/// Python's `datetime.isoformat()` of a UTC time: microseconds only when they
/// are not zero.
pub fn as_of_text(at: chrono::DateTime<chrono::Utc>) -> String {
    use chrono::Timelike;
    let fraction = match at.nanosecond() / 1000 {
        0 => String::new(),
        micros => format!(".{micros:06}"),
    };
    format!("{}{fraction}+00:00", at.format("%Y-%m-%dT%H:%M:%S"))
}

/// `calendar.now_utc().isoformat()`: the pinned clock, else the real one.
/// None for a pin with a fraction or one that is not a time.
fn now_utc_text() -> Option<String> {
    match careerbrew_vault::clock::read() {
        Ok(pin) if !pin.is_empty() && (pin.contains('.') || iso(&pin).is_none()) => return None,
        Ok(_) | Err(std::env::VarError::NotPresent) => {}
        Err(_) => return None,
    }
    Some(as_of_text(careerbrew_feed::now_utc()))
}

const START_FIX: &str = "careerbrew work live start --sources <file.yaml>";

/// No live sources and no saved cycle, but the settings map a feed tool: the
/// source is required, and no cycle has read it yet.
fn unread_tools(root: &Path) -> Option<bool> {
    let settings = read_yaml(root, "settings.yaml")?;
    let Some(Canon::List(tools)) = get(&settings, "feed_tool_sources") else {
        return Some(false);
    };
    if tools.is_empty() || !no_live_sources(root) {
        return Some(false);
    }
    let named = tools
        .iter()
        .all(|tool| matches!(tool, Canon::Str(text) if text.contains('=')));
    let limit = get(&settings, "live_source_max_age_minutes");
    Some(
        named
            && (limit.is_none() || int(limit).is_some())
            && absent(root, "work/live/cycles.jsonl")
            && absent(root, "work/feed/direct-cycle.json")
            && absent(root, "work/standup.json"),
    )
}

/// What a saved direct cycle can hold that only damage or a hand edit puts
/// there. Each one ends the command with a sentence.
const KIND: &str = "a field of the wrong type";
const LINE: &str = "content that cannot be read";
const FORM: &str = "a time that is not YYYY-MM-DDTHH:MM:SS with Z or an offset";
const YEAR: &str = "a time before 2000 or after 2099";

type Check = Result<(), &'static str>;

/// A time in the one form that `datetime.fromisoformat` and the native reader
/// read the same way: `YYYY-MM-DDTHH:MM:SS[.ffffff](Z|+HH:MM|-HH:MM)`.
/// The app writes only that form; `null` is no time.
fn stamp(value: &Canon) -> Check {
    let text = match value {
        Canon::Null => return Ok(()),
        Canon::Str(text) => text,
        _ => return Err(KIND),
    };
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let Some((clock, rest)) = text.split_at_checked(19) else {
        return Err(FORM);
    };
    let zone = rest.strip_prefix('.').map_or(Some(rest), |fraction| {
        let end = fraction.find(|c: char| !c.is_ascii_digit())?;
        (1..=6).contains(&end).then(|| &fraction[end..])
    });
    let offset = |zone: &str| {
        zone == "Z"
            || (zone.len() == 6
                && zone.starts_with(['+', '-'])
                && zone.get(1..3).is_some_and(|h| digits(h) && h < "24")
                && zone.get(3..4) == Some(":")
                && zone.get(4..6).is_some_and(|m| digits(m) && m < "60"))
    };
    // A second of 60 is chrono's.
    if clock.get(10..11) != Some("T")
        || !clock.get(17..19).is_some_and(|second| second < "60")
        || !zone.is_some_and(offset)
        || careerbrew_live::parse_utc(text).is_none()
    {
        return Err(FORM);
    }
    // A year near the edge overflows in Python.
    clock.starts_with("20").then_some(()).ok_or(YEAR)
}

/// A saved value that is absent or passes `check`.
fn optional(map: &Canon, key: &str, check: impl Fn(&Canon) -> Check) -> Check {
    get(map, key).map_or(Ok(()), check)
}

fn kind(right: bool) -> Check {
    right.then_some(()).ok_or(KIND)
}

fn flag(value: &Canon) -> Check {
    kind(matches!(value, Canon::Bool(_)))
}

fn text_value(value: &Canon) -> Check {
    kind(matches!(value, Canon::Str(_)))
}

fn texts(value: &Canon) -> Check {
    let Canon::List(items) = value else {
        return Err(KIND);
    };
    items.iter().try_for_each(text_value)
}

fn map_of(value: &Canon, check: impl Fn(&Canon) -> Check) -> Check {
    let Canon::Map(pairs) = value else {
        return Err(KIND);
    };
    pairs.iter().try_for_each(|(_, value)| check(value))
}

/// A saved JSON record: a mapping, `null`, or no file.
fn record(root: &Path, rel: &str) -> Option<Canon> {
    let value = read_json(root, rel)?;
    matches!(value, Canon::Null | Canon::Map(_)).then_some(value)
}

fn direct_record(direct: &Canon) -> Check {
    optional(direct, "identity", text_value)?;
    optional(direct, "status", text_value)?;
    for key in ["required", "stored", "failed_sources"] {
        optional(direct, key, texts)?;
    }
    optional(direct, "errors", flag)?;
    optional(direct, "acquired", |rows| match rows {
        Canon::Null => Ok(()),
        rows => map_of(rows, stamp),
    })?;
    optional(direct, "checked_at", stamp)
}

/// Only the text view indexes the last cycle. Empty values mean no cycle.
fn last_cycle(last: &Canon) -> Check {
    if !super::rust13::truthy(last) {
        return Ok(());
    }
    kind(
        ["n", "status", "at"]
            .iter()
            .all(|key| get(last, key).is_some()),
    )?;
    optional(last, "not_stored", |names| {
        if !super::rust13::truthy(names) || matches!(names, Canon::Str(_) | Canon::Map(_)) {
            return Ok(());
        }
        texts(names)
    })
}

fn state_record(state: &Canon, sources: &[serde_json::Value], json: bool) -> Check {
    if !json {
        optional(state, "last", last_cycle).map_err(|_| "last")?;
    }
    // Tool bindings do not read adapter cursors or validation receipts.
    if sources.is_empty() {
        return Ok(());
    }
    optional(state, "cursors", |rows| kind(matches!(rows, Canon::Map(_))))
        .map_err(|_| "cursors")?;
    optional(state, "validated", |rows| {
        if !super::rust13::truthy(rows) {
            return Ok(());
        }
        kind(matches!(rows, Canon::Map(_)))?;
        for source in sources {
            let name = source["name"].as_str().ok_or(KIND)?;
            optional(rows, name, |receipt| kind(matches!(receipt, Canon::Map(_))))?;
        }
        Ok(())
    })
    .map_err(|_| "validated")
}

/// The newest saved cycle row. Python parses every line before it takes it.
fn cycle_rows(root: &Path) -> Check {
    let rows = careerbrew_live::read_jsonl(root, "work/live/cycles.jsonl").map_err(|_| LINE)?;
    let Some(last) = rows.last() else {
        return Ok(());
    };
    let last = careerbrew_setup::value::to_canon(last);
    kind(matches!(last, Canon::Map(_)))?;
    optional(&last, "at", stamp)?;
    optional(&last, "actions", texts)?;
    optional(&last, "sources", |rows| {
        map_of(rows, |row| {
            kind(matches!(row, Canon::Map(_)))?;
            optional(row, "source_identity", text_value)?;
            optional(row, "health", text_value)?;
            optional(row, "stored", flag)
        })
    })
}

/// A `pull` that the source identity can hold as Python writes it: plain
/// values, whole numbers of any size and finite decimal numbers.
/// Python's source identity is `json.dumps` of the source, which stops on a
/// date.
fn holds_date(value: &Canon) -> bool {
    match value {
        Canon::Date(_) | Canon::DateTime(_) => true,
        Canon::List(items) => items.iter().any(holds_date),
        Canon::Map(pairs) => pairs
            .iter()
            .any(|(key, value)| holds_date(key) || holds_date(value)),
        _ => false,
    }
}

/// `json.dumps(sort_keys=True)` stops on a mapping with keys of kinds it
/// cannot compare, such as a text and a number.
fn mixed_keys(value: &Canon) -> bool {
    let kind = |key: &Canon| match key {
        Canon::Str(_) => 0,
        Canon::Bool(_) | Canon::Int(_) | Canon::Float(_) => 1,
        _ => 2,
    };
    match value {
        Canon::List(items) => items.iter().any(mixed_keys),
        Canon::Map(pairs) => {
            pairs
                .windows(2)
                .any(|two| kind(&two[0].0) != kind(&two[1].0))
                || pairs.iter().any(|(_, value)| mixed_keys(value))
        }
        _ => false,
    }
}

/// The live sources as the status reads them. None hands over; an error is the
/// sentence where Python stops too.
fn status_sources(config: &Canon) -> Option<Result<(), String>> {
    let mut checked = config.clone();
    careerbrew_live::live::keep_non_finite_pulls(&mut checked);
    let value = careerbrew_setup::value::from_canon(&checked);
    if let Err(error) = careerbrew_live::live::read_sources(&value, "work/live-sources.yaml") {
        // Python stops with this sentence; other faults stay with Python.
        return error
            .message
            .contains(": pull is a mapping")
            .then_some(Err(error.message));
    }
    // The other fields are checked without the pulls, which may hold numbers.
    let mut rest = config.clone();
    if let Canon::Map(pairs) = &mut rest {
        for (_, sources) in pairs
            .iter_mut()
            .filter(|(key, _)| matches!(key, Canon::Str(name) if name == "sources"))
        {
            let Canon::List(sources) = sources else {
                continue;
            };
            for source in sources {
                let Canon::Map(fields) = source else {
                    continue;
                };
                let is_pull = |key: &Canon| matches!(key, Canon::Str(name) if name == "pull");
                if let Some((_, pull)) = fields.iter().find(|(key, _)| is_pull(key)) {
                    if holds_date(pull) {
                        return Some(Err("a pull in work/live-sources.yaml holds a date (fix: write the date in quotes)".into()));
                    }
                    if mixed_keys(pull) {
                        return Some(Err("a pull in work/live-sources.yaml mixes kinds of key (fix: write every key as text)".into()));
                    }
                    // `read_sources` let only a mapping or an empty value by.
                    careerbrew_live::live::python_json(pull)?;
                }
                fields.retain(|(key, _)| !is_pull(key));
            }
        }
    }
    source_yaml(&rest)?;
    Some(Ok(()))
}

fn damaged(rel: &str, fault: &str) -> String {
    // Only the direct receipt is rebuilt whole by the next cycle.
    let fix = if rel == "work/feed/direct-cycle.json" {
        "move it away and run careerbrew work feed cycle"
    } else {
        "restore the file from a backup"
    };
    format!("{rel} holds {fault} (fix: {fix})")
}

/// Every file that the status of a home with a saved direct cycle reads, in
/// the shapes that both readers judge alike. None hands over; an error is the
/// sentence for a value that only damage or a hand edit puts there.
fn direct_status_inputs(root: &Path) -> Option<Result<Vec<serde_json::Value>, String>> {
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    for rel in ["settings.yaml", "work/live-sources.yaml"] {
        let text = context
            .store()
            .read_text(&root.join(rel), None, false)
            .ok()?;
        if text.is_some_and(|text| careerbrew_vault::json_yaml::stray_mark(&text)) {
            return None;
        }
    }
    let settings = read_yaml(root, "settings.yaml")?;
    let tools_ok = get(&settings, "feed_tool_sources").is_none_or(|tools| {
        matches!(tools, Canon::List(items) if items
            .iter()
            .all(|tool| matches!(tool, Canon::Str(text) if text.contains('='))))
    });
    if !tools_ok {
        return None;
    }
    // Python takes any whole number. Past a thousand million minutes its
    // expiry time overflows.
    let limit_ok = get(&settings, "live_source_max_age_minutes").is_none_or(|limit| {
        int(Some(limit)).is_some_and(|limit| limit.unsigned_abs() <= 1_000_000_000)
    });
    if !limit_ok {
        return Some(Err(
            "live_source_max_age_minutes in settings.yaml is not a usable number of minutes (fix: careerbrew config set live_source_max_age_minutes 15)".into(),
        ));
    }
    if !no_live_sources(root) {
        let config = read_yaml(root, "work/live-sources.yaml")?;
        if let Err(sentence) = status_sources(&config)? {
            return Some(Err(sentence));
        }
    }
    let sources = careerbrew_live::live::sources(root).ok()?;
    if !inboxes_resolve(&sources)? {
        return Some(Err(
            "an inbox in work/live-sources.yaml cannot be resolved (fix: write its full path)"
                .into(),
        ));
    }
    let direct = record(root, "work/feed/direct-cycle.json")?;
    let standup = record(root, "work/standup.json")?;
    let checks = [
        ("work/feed/direct-cycle.json", direct_record(&direct)),
        ("work/standup.json", optional(&standup, "saved_at", stamp)),
        ("work/live/cycles.jsonl", cycle_rows(root)),
    ];
    Some(
        checks
            .into_iter()
            .try_for_each(|(rel, check)| check.map_err(|fault| damaged(rel, fault)))
            .map(|()| sources),
    )
}

/// The source identity is a digest that holds the resolved inbox. False is a
/// loop of links or an unknown `~name`, where Python stops.
fn inboxes_resolve(sources: &[serde_json::Value]) -> Option<bool> {
    for source in sources {
        if source["adapter"] != "file" {
            continue;
        }
        let inbox = source["inbox"].as_str().unwrap_or_default();
        // Only `~` needs a home.
        let home = std::env::var_os("HOME")
            .or_else(|| (!inbox.starts_with('~')).then(Default::default))?;
        let Ok(path) = careerbrew_vault::keyfile::expand_user(inbox, Path::new(&home)) else {
            return Some(false);
        };
        if careerbrew_live::resolve(&path).is_none() {
            return Some(false);
        }
    }
    Some(true)
}

/// The status over a saved direct cycle (#1995).
fn direct_status(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let root = &ctx.root;
    let sources = match direct_status_inputs(root)? {
        Ok(sources) => sources,
        Err(sentence) => return Some(cli_error(ctx, "work.live", "liveerror", &sentence)),
    };
    const FILE: &str = "work/live/state.json";
    let state = record(root, FILE)?;
    if let Err(key) = state_record(&state, &sources, args.flag("json")) {
        let context = careerbrew_vault::transfer::Context::from_env().ok()?;
        let line = match super::rust12::file_text(&context.store(), root, FILE) {
            Ok(Some((text, false))) => careerbrew_vault::damaged::line_of(&text, "json", &[key]),
            _ => None,
        };
        let place = line.map_or_else(
            || format!("item 1, key {key}"),
            |n| format!("line {n}, key {key}"),
        );
        return Some(super::rust28c::damaged_stop(
            careerbrew_vault::damaged::message(
                FILE,
                &place,
                "invalid live status record",
                "restore the file from a backup",
            ),
        ));
    }
    domain_status(args, root)
}

/// The crate's status over inputs that the caller checked.
fn domain_status(args: &Parsed, root: &Path) -> Option<Outcome> {
    let result = careerbrew_live::cli::live_status_with_labels(
        root,
        args.flag("json"),
        careerbrew_web::label,
    );
    if result["exit"] != 0 {
        return None;
    }
    // The text form makes the folder after the redaction check in `run`.
    if args.flag("json") {
        std::fs::create_dir_all(root.join("work/live")).ok()?;
    }
    Some(Outcome {
        stdout: result["stdout"].as_str()?.to_owned(),
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

fn live_status(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let root = &ctx.root;
    // Both acquisition paths read the same receipts, cursors and health.
    if !absent(root, "work/feed/direct-cycle.json")
        || !no_live_sources(root)
        || !careerbrew_live::live::plugin_files("sources")
            .ok()?
            .is_empty()
        || unread_tools(root)?
    {
        return direct_status(args, ctx);
    }
    let state = live_status_inputs(root)?;
    // A saved standup dates the row review, so the crate builds the answer.
    if !absent(root, "work/standup.json") {
        let standup = record(root, "work/standup.json")?;
        optional(&standup, "saved_at", stamp).ok()?;
        return domain_status(args, root);
    }
    let stdout = if args.flag("json") {
        let as_of = now_utc_text()?;
        let running = if state.running { "true" } else { "false" };
        let mut out = String::from("{\n  \"actions\": [],\n  \"cycles\": ");
        out.push_str(&state.cycles.to_string());
        out.push_str(",\n  \"health\": {\n    \"as_of\": ");
        crate::render::py_string(&as_of, &mut out);
        out.push_str(",\n    \"commands\": [\n      ");
        crate::render::py_string(START_FIX, &mut out);
        out.push_str(concat!(
            "\n    ],\n    \"healthy\": 0,\n    \"mode\": \"none\",\n",
            "    \"next_expiry\": null,\n    \"reason\": \"no-sources\",\n",
            "    \"required\": 0,\n    \"row_review\": {\n",
            "      \"age_seconds\": null,\n      \"checked_at\": null,\n",
            "      \"max_age_minutes\": 60,\n      \"status\": \"unknown\"\n",
            "    },\n    \"running\": ",
        ));
        out.push_str(running);
        out.push_str(concat!(
            ",\n    \"sources\": [],\n    \"status\": \"missing\",\n",
            "    \"version\": 1\n  },\n  \"last\": {},\n  \"running\": ",
        ));
        out.push_str(running);
        out.push_str(",\n  \"sources\": [],\n  \"started_at\": ");
        crate::render::py_string(&state.started_at, &mut out);
        out.push_str("\n}\n");
        out
    } else {
        format!(
            concat!(
                "live feed: {}; {} cycle(s)\n",
                "source health: missing; 0 of 0 required source(s); none coverage\n",
                "  fix: {fix}\n",
                "no live sources: {fix} (or a plugin with live sources)\n",
            ),
            if state.running { "running" } else { "stopped" },
            state.cycles,
            fix = START_FIX,
        )
    };
    // `live._dir()` makes the state folder on every call.
    std::fs::create_dir_all(root.join("work/live")).ok()?;
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

/// Disabled checks skip the feed. Idle checks may save an empty queue.
/// Defer any work requiring delivery before changing notification state.
fn notify_check(ctx: &Ctx, wait: bool) -> Option<Outcome> {
    if !event_version_ok() || !notifier_path_ok() {
        return None;
    }
    let root = &ctx.root;
    let settings = read_yaml(root, "settings.yaml")?;
    if !notify_settings_ok(&settings) {
        return None;
    }
    let enabled =
        careerbrew_vault::settings::saved_opt_in("notify_events", get(&settings, "notify_events"));
    let (kind, _, _) = careerbrew_live::notify::backend(root).ok()?;
    if !["none", "osascript", "alerter", "terminal-notifier"].contains(&kind.as_str()) {
        return None;
    }
    if enabled {
        let (_, items, popups) = notify_state(root)?;
        if !items.is_empty()
            || !popups.is_empty()
            || ![
                "work/feed/events.jsonl",
                "day/inbox.json",
                "work/projects.yaml",
            ]
            .iter()
            .all(|path| absent(root, path))
        {
            if !notify_inputs_ok(root) {
                return None;
            }
            return Some(populated_notify_check(ctx, wait));
        }
        match careerbrew_live::notify::check_idle(root) {
            Ok(true) => {}
            Ok(false) => return None,
            // The lock can exist now, so no hand-over.
            Err(error) => {
                let class = error.class.to_ascii_lowercase();
                // The message can name a path, so it hides the terms as `say`
                // does. Terms that cannot be applied leave the message out.
                return Some(
                    ctx.python_error("notify.check", &class, &error.message)
                        .unwrap_or_else(|| {
                            cli_error(
                                ctx,
                                "notify.check",
                                &class,
                                "the notification queue could not be saved",
                            )
                        }),
                );
            }
        }
    }
    let zero = || Canon::Int(0.into());
    let _ = careerbrew_feed::emit(
        root,
        "notify.check",
        vec![
            (
                "status",
                Canon::Str(if enabled { "ok" } else { "off" }.into()),
            ),
            ("source_kind", Canon::Str(kind)),
            ("new", zero()),
            ("sent", zero()),
            ("batched", zero()),
            ("held", zero()),
            ("capped", zero()),
        ],
    );
    Some(Outcome {
        stdout: if enabled { "checked: 0 new, 0 open; nothing new to pop up\n" } else { "notifications are off: turn them on with careerbrew config set notify_events true (careerbrew notify status shows the rules)\n" }.to_owned(),
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

fn populated_notify_check(ctx: &Ctx, wait: bool) -> Outcome {
    use careerbrew_live::notify;
    let run = || -> careerbrew_live::Result<String> {
        let report = notify::run_with_browser(&ctx.root, wait, None, &|view| {
            super::rust28a::open_notification_view(ctx, view)
        })?;
        let status = notify::status(&ctx.root)?;
        let count = &report["batched"];
        let reason = match report["reason"].as_str().unwrap_or_default() {
            "sent" => format!("1 pop-up ({count} together)"),
            "scheduled" => {
                format!("1 pop-up scheduled ({count} together); delivery is not yet confirmed")
            }
            "not_sent" => "pop-up not sent; check the Notifications view".into(),
            "quiet" => format!(
                "no pop-up: quiet hours ({}); {count} arrive together after them",
                status["quiet_hours"].as_str().unwrap_or_default()
            ),
            "cap" => format!(
                "no pop-up: the daily cap ({}) is reached; {count} wait in the Notifications view",
                status["daily_cap"]
            ),
            "batch" => {
                format!("no pop-up yet: {count} arrive with the next one (notify_batch_minutes)")
            }
            "off" => {
                let note = status["backend_note"].as_str().unwrap_or_default();
                let note = note.split(';').next().unwrap_or_default();
                format!("no pop-up ({note}); {count} wait in the Notifications view")
            }
            _ => "nothing new to pop up".into(),
        };
        Ok(format!(
            "checked: {} new, {} open; {reason}\n",
            report["new"], report["open"]
        ))
    };
    match run() {
        Ok(stdout) => Outcome {
            stdout,
            stderr: String::new(),
            code: 0,
            emit_event: true,
        },
        Err(error) => cli_error(
            ctx,
            "notify.check",
            &error.class.to_ascii_lowercase(),
            &error.message,
        ),
    }
}

// ---------- work session list ----------

/// `date.fromisoformat(day).isoformat() == day`.
fn plain_day(day: &str) -> bool {
    day.len() == 10 && iso(&format!("{day}T00:00:00")).is_some()
}

/// Days since 1970-01-01 for a `YYYY-MM-DD` day (Howard Hinnant).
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

/// One saved session as Python's `sessions._load` accepts it, in the forms
/// the listing below reads the same way.
fn session_ok(session: &Canon) -> bool {
    if !matches!(session, Canon::Map(_))
        || ["id", "project", "day", "started", "ended"]
            .iter()
            .any(|key| string(session, key).is_none())
    {
        return false;
    }
    let id = string(session, "id").unwrap_or("");
    let project = string(session, "project").unwrap_or("");
    let started = string(session, "started").unwrap_or("");
    let ended = string(session, "ended").unwrap_or("");
    let paired =
        get(session, "record_id").is_some() == get(session, "project_incarnation").is_some();
    let record_ok = match get(session, "record_id") {
        None => true,
        Some(Canon::Str(value)) => {
            value.len() == 32
                && value
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        }
        Some(_) => false,
    };
    printable(id)
        && !project.is_empty()
        && paired
        && record_ok
        && careerbrew_workexec::parse_iso(started).is_some()
        && plain_day(string(session, "day").unwrap_or(""))
        && (ended.is_empty() || careerbrew_workexec::parse_iso(ended).is_some())
        && get(session, "session_start_actual").is_none_or(|actual| {
            matches!(actual, Canon::Map(pairs) if pairs.len() == 2
                && string(actual, "model").is_some()
                && string(actual, "effort").is_some())
        })
        && ["handoff", "wrap_requested_at", "handoff_at"]
            .iter()
            .all(|key| matches!(get(session, key), None | Some(Canon::Str(_))))
}

/// One saved claim as Python's `_load` accepts it.
fn claim_ok(claim: &Canon) -> bool {
    matches!(claim, Canon::Map(_))
        && ["resource", "session", "until"]
            .iter()
            .all(|key| string(claim, key).is_some_and(|text| !text.is_empty()))
        && string(claim, "until")
            .and_then(careerbrew_workexec::parse_iso)
            .is_some()
}

/// Python's `_fresh_handoff`; None when Python could read a stamp this
/// reader does not.
fn fresh_handoff(session: &Canon) -> Option<bool> {
    if string(session, "handoff").unwrap_or("").is_empty()
        || matches!(get(session, "page_stale"), Some(Canon::Bool(true)))
    {
        return Some(false);
    }
    let wrap = string(session, "wrap_requested_at").unwrap_or("");
    if wrap.is_empty() {
        return Some(true);
    }
    let written = string(session, "handoff_at").unwrap_or("");
    if written.is_empty() {
        return Some(false);
    }
    use careerbrew_workexec::{parse_iso, Stamp};
    let (Stamp::Aware(written), Stamp::Aware(wrap)) = (parse_iso(written)?, parse_iso(wrap)?)
    else {
        return Some(false);
    };
    Some(written > wrap)
}

/// A setting Python reads with `int(config.get(key))`: absent, an int, or a
/// quoted number.
fn int_setting(settings: &Canon, key: &str, default: i64) -> Option<i64> {
    match get(settings, key) {
        None => Some(default),
        Some(Canon::Str(text))
            if !text.trim().is_empty() && text.trim().bytes().all(|b| b.is_ascii_digit()) =>
        {
            text.trim().parse().ok()
        }
        value => int(value),
    }
}

fn session_list(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let root = &ctx.root;
    let show = ctx.business_visibility()?;
    // Python cannot print stored text where stdout is not UTF-8.
    if show && !super::unowned::utf8_stdout() {
        return None;
    }
    let settings = read_yaml(root, "settings.yaml")?;
    let keep_days = int_setting(&settings, "agent_keep_days", 7)?;
    int_setting(&settings, "agent_quiet_minutes", 60)?;
    let store = if root.join("work/sessions.json").exists() {
        read_json(root, "work/sessions.json")?
    } else {
        Canon::Map(Vec::new())
    };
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
    if !sessions.iter().all(session_ok) || !claims.iter().all(claim_ok) {
        return None;
    }
    let mut records: Vec<&str> = sessions
        .iter()
        .filter_map(|s| string(s, "record_id"))
        .collect();
    let count = records.len();
    records.sort_unstable();
    records.dedup();
    if records.len() != count {
        return None;
    }
    super::rust16::pin_local_clock(root)?;
    let now = careerbrew_sessions::now();
    let today = now.date_naive().to_string();
    let keep = day_text(day_number(&today)?.checked_sub(keep_days)?)?;
    let open_ids: Vec<&str> = sessions
        .iter()
        .filter(|s| string(s, "ended") == Some(""))
        .filter_map(|s| string(s, "id"))
        .collect();
    let held: Vec<serde_json::Value> = claims
        .iter()
        .filter(|c| {
            string(c, "until")
                .and_then(|until| careerbrew_sessions::sessions::claim_time(until, *now.offset()))
                .is_some_and(|until| until > now)
                && string(c, "session").is_some_and(|s| open_ids.contains(&s))
        })
        .map(careerbrew_setup::value::from_canon)
        .collect();
    let mut inputs = Vec::new();
    for session in sessions {
        let mut input = careerbrew_setup::value::from_canon(session);
        if string(session, "wrap_requested_at") == Some("") {
            input.as_object_mut()?.remove("wrap_requested_at");
        }
        // Keep the CLI fallback for timestamp forms its validator cannot compare.
        if fresh_handoff(session)? != careerbrew_sessions::sessions::fresh_handoff(&input) {
            return None;
        }
        inputs.push(input);
    }
    let questions = careerbrew_workday::questions::open_records(root, now.date_naive()).ok()?;
    let runs = careerbrew_sessions::agents::runs_at(root, now).ok()?;
    let mut rows = careerbrew_workday::work_session::listing_rows(
        &inputs,
        &held,
        &runs,
        &questions,
        now.date_naive(),
        keep.parse().ok()?,
        args.flag("all"),
    )
    .ok()?;
    super::project_levels::sort_sessions(root, &mut rows);
    let mut stdout: String = if args.flag("json") {
        let cap = int_setting(&settings, "work_session_cap", 3)?;
        if show {
            owner_session_json(cap, &rows)?
        } else {
            session_json(cap, &rows)?
        }
    } else {
        // Only the JSON form converts the cap to an integer.
        let cap = match get(&settings, "work_session_cap") {
            Some(value) if !rows.is_empty() => careerbrew_day::py_str_ordered(value)?,
            _ => "3".to_owned(),
        };
        let mut says = careerbrew_workday::work_session::listing_says(&rows, &cap, show);
        super::project_levels::fold_sessions(root, &rows, show, &mut says);
        says.iter().map(|say| super::say_text(say, terms)).collect()
    };
    if show && root.join("drafts/waiting").exists() {
        let vault = careerbrew_sessions::context().ok()?;
        let drafts = careerbrew_workday::work_session::waiting_drafts(&vault, now, terms).ok()?;
        if !drafts.is_empty() {
            if args.flag("json") {
                let prefix = stdout.strip_suffix("}\n")?;
                stdout = format!(
                    "{prefix}, \"waiting_drafts\": {}}}\n",
                    serde_json::to_string(&drafts).ok()?
                );
            } else {
                stdout.push_str("Drafts waiting for you\n");
                for row in drafts {
                    if let Some(warning) = row["warning"].as_str() {
                        stdout.push_str(&format!("- {warning}\n"));
                        continue;
                    }
                    let s = |key: &str| row[key].as_str().unwrap_or_default();
                    stdout.push_str(&format!(
                        "- {} · {} · {} · {}",
                        s("recipient"),
                        s("topic"),
                        s("age"),
                        s("status")
                    ));
                    if !s("url").is_empty() && s("url") != s("recipient") {
                        stdout.push_str(&format!(" · {}", s("url")));
                    }
                    stdout.push('\n');
                }
            }
        }
    }
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

/// `json.dumps({"cap": ..., "sessions": rows})`, the owner's form: the keys in
/// the order `sessions.listing` builds them.
fn owner_session_json(cap: i64, rows: &[serde_json::Value]) -> Option<String> {
    let mut list = Vec::new();
    for row in rows {
        let text = |value: &serde_json::Value, key: &str| value.get(key)?.as_str().map(quote);
        let mut pairs = Vec::new();
        for key in [
            "id",
            "project",
            "day",
            "started",
            "ended",
            "handoff",
            "handoff_link",
            "wrap_requested_at",
            "handoff_at",
            "state",
        ] {
            pairs.push(format!("\"{key}\": {}", text(row, key)?));
        }
        pairs.push(format!("\"activity\": {}", activity_json(row, true)?));
        let claims = row
            .get("claims")?
            .as_array()?
            .iter()
            .map(|claim| {
                Some(format!(
                    "{{\"resource\": {}, \"until\": {}}}",
                    text(claim, "resource")?,
                    text(claim, "until")?
                ))
            })
            .collect::<Option<Vec<_>>>()?;
        pairs.push(format!("\"claims\": [{}]", claims.join(", ")));
        pairs.push(format!("\"questions\": {}", row["questions"].as_u64()?));
        pairs.push(format!(
            "\"has_handoff\": {}",
            row["has_handoff"].as_bool()?
        ));
        if row.get("handoff_missing").is_some() {
            pairs.push("\"handoff_missing\": true".to_owned());
        }
        if row.get("always_on").is_some() {
            pairs.push("\"always_on\": true".to_owned());
        }
        if let Some(actual) = row.get("session_start_actual") {
            pairs.push(format!(
                "\"session_start_actual\": {{\"effort\": {}, \"model\": {}}}",
                quote(actual["effort"].as_str()?),
                quote(actual["model"].as_str()?)
            ));
        }
        if row.get("pr_state").is_some() {
            pairs.push(format!("\"pr_state\": {}", text(row, "pr_state")?));
        }
        pairs.push(format!("\"attention\": {}", text(row, "attention")?));
        list.push(format!("{{{}}}", pairs.join(", ")));
    }
    Some(format!(
        "{{\"cap\": {cap}, \"sessions\": [{}]}}\n",
        list.join(", ")
    ))
}

fn quote(text: &str) -> String {
    let mut out = String::new();
    crate::render::py_string(text, &mut out);
    out
}

fn json_value(value: &serde_json::Value) -> Option<String> {
    let mut out = String::new();
    super::rust16::py_json(value, &mut out)?;
    Some(out)
}

fn activity_json(row: &serde_json::Value, show: bool) -> Option<String> {
    let activity = &row["activity"];
    let status = quote(activity["status"].as_str()?);
    let at = quote(activity["at"].as_str()?);
    let events = activity["events"].as_u64()?;
    let title = if show {
        format!(", \"title\": {}", quote(activity["title"].as_str()?))
    } else {
        String::new()
    };
    Some(format!(
        "{{\"status\": {status}, \"at\": {at}, \"events\": {events}{title}}}"
    ))
}

/// `json.dumps({"cap": ..., "sessions": [public(row), ...]})`.
fn session_json(cap: i64, rows: &[serde_json::Value]) -> Option<String> {
    use crate::render::py_string;
    let mut out = format!("{{\"cap\": {cap}, \"sessions\": [");
    for (n, row) in rows.iter().enumerate() {
        let s = |key: &str| row.get(key)?.as_str();
        if n > 0 {
            out.push_str(", ");
        }
        out.push('{');
        if let Some(actual) = row.get("session_start_actual") {
            if let Some(effort) = actual["effort"]
                .as_str()
                .filter(|effort| careerbrew_sessions::sessions::EFFORTS.contains(effort))
            {
                let models = careerbrew_setup::value::yaml_read(include_str!(
                    "../../../../config/models.yaml"
                ))
                .ok()?;
                let model = actual["model"].as_str().unwrap_or("");
                let known = models["session_models"].as_object()?.values().any(|value| {
                    value
                        .as_str()
                        .is_some_and(|name| !name.trim().is_empty() && name.trim() == model)
                });
                out.push_str(&format!(
                    "\"session_start_actual\": {{\"model\": {}, \"effort\": {}}}, ",
                    quote(if known { model } else { "(hidden)" }),
                    quote(effort)
                ));
            }
        }
        out.push_str("\"id\": ");
        py_string(s("id")?, &mut out);
        out.push_str(", \"project\": ");
        let hash = careerbrew_sessions::digest(s("project")?);
        py_string(hash.get(..8)?, &mut out);
        for key in ["day", "started", "ended"] {
            out.push_str(&format!(", \"{key}\": "));
            py_string(s(key)?, &mut out);
        }
        out.push_str(", \"state\": ");
        py_string(s("state")?, &mut out);
        out.push_str(&format!(
            ", \"questions\": {}, \"has_handoff\": ",
            row["questions"].as_u64()?
        ));
        out.push_str(if row["has_handoff"].as_bool()? {
            "true"
        } else {
            "false"
        });
        if row.get("handoff_missing").is_some() {
            out.push_str(", \"handoff_missing\": true");
        }
        if row.get("always_on").is_some() {
            out.push_str(", \"always_on\": true");
        }
        for key in ["wrap_requested_at", "handoff_at"] {
            out.push_str(&format!(", \"{key}\": "));
            py_string(s(key).unwrap_or(""), &mut out);
        }
        out.push_str(", \"attention\": ");
        py_string(s("attention")?, &mut out);
        out.push_str(&format!(
            ", \"activity\": {}, \"claims\": ",
            activity_json(row, false)?
        ));
        out.push_str(&row["claims"].as_array()?.len().to_string());
        out.push('}');
    }
    out.push_str("]}\n");
    Some(out)
}

// ---------- work session end ----------

fn session_end(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let id = args.text("id").unwrap_or("");
    let every = args.flag("all");
    if id.is_empty() == !every {
        return super::rust15::refused_session(
            "end needs a session id (or its project) or --all".into(),
        );
    }
    if !event_version_ok() {
        return None;
    }
    let root = &ctx.root;
    super::rust16::pin_local_clock(root)?;
    super::rust15::ask_sessions(root)?;
    int_setting(&read_yaml(root, "settings.yaml")?, "agent_keep_days", 7)?;
    let held = super::coach_page::held(root, id, every);
    if let (false, Some((_, reason))) = (every, &held) {
        let mut refused = super::rust16::out(String::new(), 1);
        refused.stderr = format!("careerbrew: nothing ended, the session is not done: {reason}\n");
        return Some(refused);
    }
    let keep = held.as_ref().map(|_| super::coach_page::SESSION);
    let result =
        careerbrew_workday::work_session::end_cli(root, id, every, args.flag("json"), keep);
    let code = result["exit"].as_i64()? as i32;
    let stdout = if code <= 1 && args.flag("json") {
        let value = &result["value"];
        format!(
            "{{\"ended\": {}, \"missing\": {}, \"unverified_loops\": {}}}\n",
            json_value(&value["ended"])?,
            json_value(&value["missing"])?,
            json_value(&value["unverified_loops"])?,
        )
    } else {
        result["stdout"].as_str()?.to_owned()
    };
    let mut outcome = super::rust16::out(stdout, code);
    if let Some((ids, reason)) = held {
        for id in ids {
            outcome.stderr.push_str(&format!(
                "careerbrew: session {id} stays open, it is not done: {reason}\n"
            ));
        }
        outcome.code = outcome.code.max(1);
    }
    Some(outcome)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_release_keeps_events_native() {
        use std::ffi::OsStr;
        let set = |text: &'static str| Some(OsStr::new(text));
        assert!(super::version_ok(None, "0.2.0"));
        assert!(super::version_ok(set("0.2.0"), "0.2.0"));
        assert!(!super::version_ok(set("0.1.0"), "0.2.0"));
    }

    /// A release changes the version at each release. A crate that
    /// falls back to a written number would then stamp the old one.
    #[test]
    fn no_crate_falls_back_to_a_written_version() {
        fn walk(dir: &std::path::Path) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path);
                } else if path.extension().is_some_and(|x| x == "rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    let read = concat!("var(\"CAREERBREW_", "VERSION\")");
                    for (at, _) in text.match_indices(read) {
                        let tail: String = text[at..].chars().take(160).collect();
                        assert!(
                            !tail.contains("unwrap_or") || tail.contains("project_version"),
                            "{}",
                            path.display()
                        );
                    }
                }
            }
        }
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        for entry in std::fs::read_dir(crates).unwrap() {
            let src = entry.unwrap().path().join("src");
            if src.is_dir() {
                walk(&src);
            }
        }
    }

    use super::{iso, popup_ok, row_iso};

    #[test]
    fn recorded_review_checks_the_lock_without_dispatch() {
        use crate::steps::Ctx;
        use std::{env, fs, process::Command};
        // Isolate the vault and fixtures from parallel tests.
        let Ok(dir) = env::var("REVIEW_TEST_HOME") else {
            let home = tempfile::tempdir().unwrap();
            let status = Command::new(env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap()])
                .env_clear()
                .env("HOME", home.path())
                .env("REVIEW_TEST_HOME", home.path())
                .env("CAREERBREW_HOME", home.path().join("records"))
                .env("CAREERBREW_HTTP_FIXTURES", home.path())
                .status()
                .unwrap();
            assert!(status.success());
            assert!(home.path().join("records/plugins.lock.json").exists());
            return;
        };
        let root = std::path::Path::new(&dir).join("records");
        fs::create_dir_all(root.join("work")).unwrap();
        fs::write(
            root.join("work/connectors.yaml"),
            "connectors: [{kind: github, token: 'env:SYNTHETIC_REFERENCE'}]\n",
        )
        .unwrap();
        let ctx = Ctx {
            reason: Default::default(),
            root,
            env: &crate::Env {
                columns: None,
                stdout_is_terminal: false,
                caps: crate::events::Caps::from_env(|_| None),
            },
            reg: &crate::registry::Registry::load().unwrap(),
        };
        let args = crate::args::parse(ctx.reg, "work.review-ask", &["invalid-url".into()]).unwrap();
        // Even a local URL validation error is a served review.
        assert!(super::configured_review(&args, &ctx, &[]).is_some());
        let lock = ctx.root.join("plugins.lock.json");
        fs::write(&lock, r#"{"plugins":{}}"#).unwrap();
        assert!(super::configured_review(&args, &ctx, &[]).is_none());

        let profile = ctx.root.join("profile.yaml");
        fs::write(&profile, "sensitive: [2026-11-20, '2026-11-21']\n").unwrap();
        let terms = super::super::machine_facts::terms_for(&ctx, &[]).unwrap();
        assert_eq!(terms, ["2026-11-21"]);
        assert_eq!(ctx.say_terms().unwrap(), terms);
        // Exercise the reader itself. The dispatcher rejects even a valid lock.
        fs::write(lock, "{").unwrap();
        assert!(ctx.say_terms().is_none());
    }

    #[test]
    fn iso_reads_only_forms_both_parsers_share() {
        assert_eq!(iso("2026-11-20T09:00:00"), Some(None));
        assert_eq!(iso("2026-11-20T09:00:00.123456+00:00"), Some(Some(0)));
        assert_eq!(iso("2026-11-20T09:00:00+02:00"), Some(Some(7200)));
        for bad in [
            "2026-11-20T09:00",
            "2026-11-20 09:00:00",
            "2026-11-20T09:00:60",
            "2026-11-20T09:00:00Z",
            "2026-11-20T09:00:00.1234567",
            "2026-02-30T09:00:00",
            "2026-11-20T25:00:00",
            "",
        ] {
            assert_eq!(iso(bad), None, "{bad}");
        }
    }

    /// A feed event keeps its `Z` in the notification made from it. One such
    /// row must not make every later Accept a refusal (us-62).
    #[test]
    fn a_saved_row_reads_a_feed_stamp_in_z() {
        assert_eq!(row_iso("2026-10-21T13:40:00Z"), Some(Some(0)));
        assert_eq!(row_iso("2026-10-21T13:40:00+02:00"), Some(Some(7200)));
        assert_eq!(row_iso("2026-10-21T13:40:00+02:00Z"), None);
        assert_eq!(row_iso("Z"), None);
        let popup = |at: &str| {
            popup_ok(&careerbrew_setup::value::to_canon(
                &serde_json::json!({"at": at}),
            ))
        };
        assert!(popup("2026-10-21T13:40:00Z"));
        assert!(!popup("soon"));
    }
}
