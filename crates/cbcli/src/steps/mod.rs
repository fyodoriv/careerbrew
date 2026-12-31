//! Native CLI handlers, one module per migration step, so that parallel step
//! pull requests edit only their own file (and their own test file
//! `crates/cbcli/tests/step_<module>.rs`).
//!
//! No list here names the modules: `build.rs` declares each file in this
//! folder as a module (a file another one loads with `#[path]` is a part of
//! it) and collects each module's `pub const STEP` into `STEPS` (#350).
//!
//! A step module lists its route keys in `COMMANDS` and serves them in
//! `run`. Arguments arrive parsed by `crate::args` from the registry spec;
//! any form the reader is unsure of never reaches `run`. A handler returns
//! None to refuse (exit 64): Python then runs the command, so a handler may
//! serve only the cases it has parity cases for.
//!
//! The rules of `crate::routed` hold here too: a refusal must come before
//! any write, and a handler must not print anything Python would redact
//! unless it applies the same redaction. A module that redacts reads the
//! terms first (`Ctx::say_terms`) and passes its outcome to `said`.
#[path = "saved_settings.rs"]
mod saved_settings;
use crate::args::Parsed;
use crate::handover::refuse;
use crate::registry::{Json, Registry};
use crate::{Env, Outcome};
use careerbrew_setup::scan::pathlib_str;
pub use careerbrew_setup::scan::say_text;
use careerbrew_web::actions_run::DayStage;
use std::path::PathBuf;

thread_local! {
    // First failed read on this handler thread. Reset before dispatch and
    // consumed only for a refused web day action. Never store input values.
    static DAY_FAILURE: std::cell::Cell<Option<DayStage>> = const { std::cell::Cell::new(None) };
}

trait DayRead {
    fn at(self, stage: DayStage) -> Self;
}

impl<T> DayRead for Option<T> {
    fn at(self, stage: DayStage) -> Self {
        if self.is_none() && DAY_FAILURE.get().is_none() {
            DAY_FAILURE.set(Some(stage));
        }
        self
    }
}

/// Metadata for a listed day input. Shared by both day planners.
#[doc(hidden)]
pub fn day_entry(path: &std::path::Path) -> std::io::Result<Option<std::fs::Metadata>> {
    // A vault temp name can disappear between read_dir and this lookup.
    let name = path.file_name().and_then(|s| s.to_str());
    if name.is_some_and(careerbrew_vault::atomic::is_tmp_name) {
        return Ok(None);
    }
    std::fs::symlink_metadata(path).map(Some)
}

/// Test seam (#1835): the watcher's evidence source on the home of this
/// process, with `between` run after its plan and before its writes.
#[doc(hidden)]
pub fn evidence_source_probe(day: &str, between: &dyn Fn()) -> Option<usize> {
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let env = Env {
        columns: None,
        stdout_is_terminal: false,
        caps: crate::events::Caps::from_env(|_| None),
    };
    let reg = Registry::load().ok()?;
    let ctx = Ctx {
        reason: Default::default(),
        root: vault.root.clone(),
        env: &env,
        reg: &reg,
    };
    rust28a::evidence_source(&ctx, &vault.store(), day.parse().ok()?, between)
}

/// The checkup's telemetry line (`checkup.sh` with no `.venv`): no command of
/// its own, so it is not counted and writes nothing.
pub fn telemetry_brief(env: &Env) -> Option<String> {
    let reg = Registry::load().ok()?;
    let ctx = Ctx {
        env,
        root: careerbrew_live::root().ok()?,
        reg: &reg,
        reason: Default::default(),
    };
    rust24::brief_line(&ctx)
}

/// Read in-memory launcher input. It retains the bytes for a pre-write
/// handover. A direct invocation can read its own nonterminal stdin.
fn stdin_text() -> Option<String> {
    use std::io::{IsTerminal, Read};

    let stdin = std::io::stdin();
    if stdin.is_terminal()
        || (std::env::var_os("CAREERBREW_NATIVE_REASON").is_some()
            && std::env::var_os("CAREERBREW_NATIVE_STDIN_BUFFERED").as_deref()
                != Some(std::ffi::OsStr::new("1")))
    {
        return None;
    }
    let mut text = String::new();
    stdin.lock().read_to_string(&mut text).ok()?;
    Some(text.replace("\r\n", "\n").replace('\r', "\n"))
}

// The domain crates step modules may call, linked up front (Cargo.toml) so
// that parallel step pull requests never edit the manifest. A module that
// calls one makes its line redundant; leave the line until every step lands.
use careerbrew_career as _;
use careerbrew_day as _;
use careerbrew_exercises as _;
use careerbrew_feed as _;
use careerbrew_learn as _;
use careerbrew_live as _;
use careerbrew_memory as _;
use careerbrew_policy as _;
use careerbrew_projects as _;
use careerbrew_purevec as _;
use careerbrew_reports as _;
use careerbrew_sessions as _;
use careerbrew_sources as _;
use careerbrew_teacher as _;
use careerbrew_tutor as _;
use careerbrew_voice as _;
use careerbrew_web as _;
use careerbrew_workday as _;
use careerbrew_workexec as _;

// `step_modules!`, written by `build.rs`: every module file in this folder,
// then the modules that declare a `STEP`, both in file-name order.
include!(concat!(env!("OUT_DIR"), "/steps.rs"));
pub use rust28b::day::run::public_about;
pub use rust28b::github_headers;

macro_rules! declare_steps {
    ($($module:ident),*; $($step:ident),*) => {
        $(pub mod $module;)*

        /// Every step module's `STEP`, in file-name order (`build.rs`).
        pub const STEPS: &[Step] = &[$($step::STEP),*];
    };
}

step_modules!(declare_steps);

pub const PLUGIN_LOCK: &str = "plugins.lock.json";

/// PyYAML ignores one leading mark. Keep embedded marks out of editable keys.
fn saved_yaml(text: &str) -> Option<&str> {
    (!careerbrew_vault::json_yaml::stray_mark(text))
        .then(|| text.strip_prefix('\u{feff}').unwrap_or(text))
}

/// Reject links, directories and special files before reading or locking a record.
fn regular_or_missing(path: &std::path::Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => meta.is_file(),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Stop an unsafe operation without dispatching to another writer.
fn recovery(message: &str) -> Outcome {
    Outcome {
        stdout: format!("error: {message}\n"),
        stderr: String::new(),
        code: 2,
        emit_event: false,
    }
}

/// `actions.OWNER_UI`: set once, when the web server proved that this run is
/// an action its owner started.
static OWNER_UI: std::sync::OnceLock<()> = std::sync::OnceLock::new();

/// The web server sends its stored web token as the first line of stdin and
/// says so in `CAREERBREW_OWNER_PROOF`. A variable alone grants nothing: the
/// line must match the stored token while it still opens the web app, so an
/// expired token grants nothing.
pub fn claim_owner_ui() {
    use std::io::IsTerminal;
    if std::env::var_os("CAREERBREW_OWNER_PROOF").is_none() {
        return;
    }
    // No program this run starts may read a line as its own proof.
    std::env::remove_var("CAREERBREW_OWNER_PROOF");
    let stdin = std::io::stdin();
    let mut line = String::new();
    if stdin.is_terminal() || stdin.read_line(&mut line).is_err() {
        return;
    }
    let Ok(vault) = careerbrew_vault::transfer::Context::from_env() else {
        return;
    };
    let now = careerbrew_web::token::proof_now(&vault);
    let proved = careerbrew_web::token::stored_token(&vault).is_some_and(|(token, created)| {
        token == line.trim_end_matches('\n')
            && now < careerbrew_web::token::expires(&vault, created)
    });
    if proved {
        let _ = OWNER_UI.set(());
    }
}

fn owner_ui() -> bool {
    OWNER_UI.get().is_some()
}

/// What a handler may read: the run's environment, the resolved data root
/// (also exported as `CAREERBREW_HOME`) and the registry.
pub struct Ctx<'a> {
    pub env: &'a Env,
    pub root: PathBuf,
    pub reg: &'a Registry,
    // One invocation only. A served command never emits this hint.
    reason: std::cell::Cell<Option<&'static str>>,
}

impl Ctx<'_> {
    fn guard(&self, failed: bool, reason: &'static str) -> bool {
        if failed {
            self.reason.set(Some(reason));
        }
        failed
    }

    /// Python's `actions.OWNER_UI.get()`.
    pub(super) fn owner_in_web_app(&self) -> bool {
        owner_ui()
    }

    /// Fixtures mark one home beside its records so a backup cannot carry
    /// this permission. Match cli._test_owner without creating either path.
    fn owner_input(&self) -> bool {
        use std::io::IsTerminal;
        owner_ui() || std::io::stdin().is_terminal() || self.test_owner()
    }

    /// The marked test home alone, as `cli._test_owner` reads it.
    pub(super) fn test_owner(&self) -> bool {
        std::env::var("CAREERBREW_TEST_OWNER").as_deref() == Ok("1")
            && careerbrew_vault::test_home::is_marked(&self.root)
    }

    pub fn team_defaults_present(&self) -> bool {
        self.guard(
            careerbrew_career::strategy::team_defaults_present(&self.root),
            "team",
        )
    }

    /// The team layers of the saved settings
    /// (`careerbrew_career::strategy::team_layers`).
    pub fn team_layers(&self) -> Option<careerbrew_setup::team_settings::Layers> {
        let layers = careerbrew_career::strategy::team_layers(&self.root);
        self.guard(layers.is_none(), "team");
        layers
    }

    /// The terms Python's `say` redacts (`privacy.sensitive_terms()`), for a
    /// handler that redacts what it prints (`said`). Read them before any
    /// write: None means that a source could read differently from Python,
    /// and Python must run the whole command.
    pub fn say_terms(&self) -> Option<Vec<String>> {
        let terms = crate::say_terms(&self.root);
        self.guard(terms.is_none(), "redaction");
        terms
    }

    /// The terms of the privacy scan, which runs even when `say_terms` refuses
    /// for overlapping terms: no term is skipped. True asks for `redact`.
    pub fn scan_terms(&self) -> Option<(Vec<String>, bool)> {
        let terms = crate::all_terms(&self.root);
        self.guard(terms.is_none(), "redaction");
        terms
    }

    /// `cli.main` on an error it catches: `error: <message>` as `say` prints
    /// it, one `cli.error` row, exit 2 and no `cli.run` row. None when the
    /// terms could read differently from Python.
    pub fn python_error(&self, command: &str, class: &str, message: &str) -> Option<Outcome> {
        let terms = self.say_terms()?;
        Some(self.error_with_terms(command, class, message, &terms))
    }

    fn error_with_terms(
        &self,
        command: &str,
        class: &str,
        message: &str,
        terms: &[String],
    ) -> Outcome {
        let line = careerbrew_policy::outputs::redact(&format!("error: {message}"), terms);
        let mut outcome = rust14::cli_error(self, command, class, "");
        outcome.stdout = format!("{line}\n");
        outcome
    }

    /// Python crashes on a refused installed plugin, because `say` loads every
    /// plugin for its redaction (#2353). One line names the repair, and
    /// nothing runs. The line names no plugin: its terms are unknown here.
    pub(super) fn refused_plugin(&self, command: &str) -> Option<Outcome> {
        if !self.plugins_present() {
            return None;
        }
        let context = careerbrew_setup::context().ok()?;
        let refused = careerbrew_setup::plugins::refused_manifest(&context)?;
        let field = refused
            .field
            .map(|field| format!("field `{field}`; "))
            .unwrap_or_default();
        let mut outcome = rust14::cli_error(self, command, "pluginerror", "");
        outcome.stdout = format!(
            "error: an installed company plugin has an invalid manifest, so nothing ran ({field}fix: `careerbrew plugin add <its folder>` again, or `careerbrew plugin remove <its name>`) (breaks US-94)\n"
        );
        Some(outcome)
    }

    /// `python_error` for a `KeyError`: Python prints the message as a
    /// `repr`. None for a text whose `repr` needs escapes.
    pub fn python_key_error(&self, command: &str, message: &str) -> Option<Outcome> {
        let plain = message
            .chars()
            .all(|c| (' '..='~').contains(&c) && c != '\'' && c != '\\');
        if !plain {
            return None;
        }
        self.python_error(command, "keyerror", &format!("'{message}'"))
    }

    /// True when a plugin lock exists. A module whose Python side reads
    /// plugin resources or plugin policy keeps this refusal after it
    /// redacts natively.
    pub fn plugins_present(&self) -> bool {
        self.root.join(PLUGIN_LOCK).exists()
    }

    /// An interrupted plugin install must be repaired before feed commands
    /// can safely apply plugin policy or write records.
    pub(super) fn incomplete_feed_plugins(&self) -> bool {
        self.plugin_installation_incomplete().unwrap_or(true)
    }

    /// None when the installation metadata cannot be read.
    pub(super) fn plugin_installation_incomplete(&self) -> Option<bool> {
        if !self.plugins_present() {
            return Some(false);
        }
        let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
        careerbrew_setup::plugins::incomplete_installation(&vault).ok()
    }

    /// The answer for a half-installed plugin, before any read or write.
    /// Python stops on it too.
    pub(super) fn incomplete_plugin_stop(&self) -> Option<Outcome> {
        self.incomplete_feed_plugins()
            .then(Self::missing_plugin_files)
    }

    pub(super) fn missing_plugin_files() -> Outcome {
        Outcome {
            stdout: String::new(),
            stderr: "error: an installed plugin has no readable files, so add it again with `careerbrew plugin add <folder>` or remove it with `careerbrew plugin remove <name>`.\n".into(),
            code: 2,
            emit_event: false,
        }
    }

    /// Visibility for commands with both a full and a restricted renderer.
    pub fn business_visibility(&self) -> Option<bool> {
        if self.terminal() {
            return Some(true);
        }
        let shown = if self.plugins_present() {
            careerbrew_setup::plugins::effective_policy()
                .ok()
                .and_then(|policy| policy.get("agent_may_read_business")?.as_bool())
        } else {
            Some(false)
        };
        self.guard(shown.is_none(), "policy");
        shown
    }

    /// Check terminal writes before taking a lock. The result describes the
    /// terminal only, including for commands that print local secrets.
    pub fn terminal_write(&self) -> Option<bool> {
        self.check_terminal_write(self.terminal())
    }

    /// Validate the output and machine role before a write that names business data.
    pub(super) fn check_terminal_write(&self, shown: bool) -> Option<bool> {
        if !shown {
            return Some(false);
        }
        if !unowned::utf8_stdout() {
            return None;
        }
        let machine = careerbrew_setup::machine::info().ok()?;
        match machine.as_object()?.get("role") {
            None => Some(true), // machine.role() defaults to personal
            Some(role) if matches!(role.as_str(), Some("personal" | "corporate")) => Some(true),
            _ => None,
        }
    }

    /// Python's `sys.stdout.isatty()`, the terminal half of
    /// `may_show_business()`. The console script captures this binary's
    /// output, so its own stdout is never a terminal there: the script says
    /// whether its stdout is one in `CAREERBREW_NATIVE_STDOUT_TTY` (`1` or
    /// `0`), and a direct run falls back to the binary's own stdout. Every
    /// step reads this, never `Env::stdout_is_terminal` (#697).
    pub fn terminal(&self) -> bool {
        // The owner in the web app sees what a terminal shows. A step that
        // prints a key or a sign-in code asks stdout itself.
        owner_ui()
            || terminal(
                std::env::var("CAREERBREW_NATIVE_STDOUT_TTY")
                    .ok()
                    .as_deref(),
                self.env.stdout_is_terminal,
            )
    }
}

/// `Ctx::terminal` from the console script's flag and the binary's own
/// stdout.
fn terminal(flag: Option<&str>, own: bool) -> bool {
    match flag {
        Some("1") => true,
        Some("0") => false,
        _ => own,
    }
}

/// How a handler's stdout maps to Python's `say` calls
/// (`print(privacy.redact(text))`).
pub enum Said {
    /// The whole stdout is one `say` text, line breaks included.
    One,
    /// Each line is one `say` text.
    Lines,
    /// The `say` texts are not known. `said` then refuses when the result
    /// could depend on them (`crate::say`). Only for a handler that writes
    /// no record, so that this refusal follows no write.
    Unknown,
}

/// A handler's outcome with its stdout redacted as Python's `say` does.
/// None refuses (`Said::Unknown` only).
pub fn said(mut out: Outcome, terms: &[String], how: Said) -> Option<Outcome> {
    if terms.is_empty() {
        return Some(out);
    }
    out.stdout = match how {
        Said::One => {
            let red = |text: &str| careerbrew_policy::outputs::redact(text, terms);
            match out.stdout.strip_suffix('\n') {
                Some(text) => format!("{}\n", red(text)),
                None => red(&out.stdout),
            }
        }
        Said::Lines => crate::say_lines(&out.stdout, terms),
        Said::Unknown => crate::say(out.stdout, terms)?,
    };
    Some(out)
}

/// Terminal output when installed terms can overlap.
fn say_union(text: &str, terms: &[String]) -> String {
    format!("{}\n", careerbrew_policy::outputs::redact(text, terms))
}

/// One step's handlers.
pub struct Step {
    pub id: &'static str,
    pub commands: &'static [&'static str],
    pub run: fn(&str, &Parsed, &Ctx) -> Option<Outcome>,
}

/// The detached notifier child opens the same view as a waiting check.
pub fn present_notification(id: &str, env: &Env) -> bool {
    let Ok(reg) = Registry::load() else {
        return false;
    };
    let Ok(root) = careerbrew_live::root() else {
        return false;
    };
    let ctx = Ctx {
        env,
        root,
        reg: &reg,
        reason: Default::default(),
    };
    careerbrew_live::notify::present_with_browser(&ctx.root, id, &|view| {
        rust28a::open_notification_view(&ctx, view)
    })
    .is_ok()
}

/// Python's `telemetry.maybe_send()` after a command; it never fails.
pub fn daily_send(env: &Env) {
    let Ok(reg) = Registry::load() else {
        return;
    };
    let Ok(root) = careerbrew_live::root() else {
        return;
    };
    let ctx = Ctx {
        env,
        root,
        reg: &reg,
        reason: Default::default(),
    };
    rust24::daily_send(&ctx);
}

/// Every route key a step module serves.
pub fn commands() -> impl Iterator<Item = &'static str> {
    STEPS.iter().flat_map(|step| step.commands.iter().copied())
}

/// The step command `args` names, longest registry key first (three words,
/// then two, then one), with the number of words it takes.
pub fn command_of(args: &[String]) -> Option<(&'static str, usize)> {
    // The root parser defaults to start. Only explicit startup flags
    // take that route. Leave every flag for the start argument reader.
    if !args.is_empty()
        && args
            .iter()
            .all(|arg| crate::args::START_FLAGS.contains(&arg.as_str()))
    {
        return Some(("start", 0));
    }
    for take in (1..=3.min(args.len())).rev() {
        if args[..take]
            .iter()
            .any(|word| word.starts_with('-') || word.contains('.'))
        {
            continue;
        }
        let key = args[..take].join(".");
        if let Some(name) = commands().find(|name| *name == key) {
            return Some((name, take));
        }
    }
    None
}

/// Run the selected step with only its own arguments. A handoff template
/// request is read-only and native on every path: it never hands over.
pub(crate) fn run(
    name: &'static str,
    rest: &[String],
    env: &Env,
    reg: &Registry,
) -> Option<Outcome> {
    let outcome = selected(name, rest, env, reg);
    if matches!(name, "sync.export" | "sync.import")
        && rest
            .iter()
            .take_while(|word| word.as_str() != "--")
            .any(|word| word == "--scores")
        && outcome
            .as_ref()
            .is_none_or(|out| out.code == crate::UNSUPPORTED)
    {
        return Some(Outcome {
            stdout: String::new(),
            stderr: "Check the data folder and use careerbrew sync export or import with --scores <file>.\n".into(),
            code: 2,
            emit_event: false,
        });
    }
    if name == "work.session.handoff"
        && rest.iter().any(|word| word == "template")
        && outcome
            .as_ref()
            .is_none_or(|out| out.code == crate::UNSUPPORTED)
    {
        return rust15::template_refused("the saved data or settings cannot be read here");
    }
    outcome
}

fn selected(name: &'static str, rest: &[String], env: &Env, reg: &Registry) -> Option<Outcome> {
    let Some(row) = reg
        .rows
        .iter()
        .find(|row| row.get("name").and_then(Json::as_str) == Some(name))
    else {
        return Some(refuse(name, "registry"));
    };
    if rest.is_empty() && env.columns.as_deref() == Some("80") {
        if let Some(stderr) = crate::args::missing_required(reg, row, name) {
            return Some(Outcome {
                stdout: String::new(),
                stderr,
                code: 2,
                emit_event: false,
            });
        }
    }
    let Some(root) = env.caps.data_root() else {
        return Some(refuse(name, "home"));
    };
    if std::env::var_os("CAREERBREW_HOME")
        .map(PathBuf::from)
        .as_deref()
        != Some(root.as_path())
    {
        return Some(refuse(name, "home"));
    }
    use crate::args::{Read, DATA_SET, UNRECOGNIZED};
    let parsed = match crate::args::read(reg, name, rest) {
        Some(Read::Parsed(parsed)) => parsed,
        // The page as argparse renders it at 80 columns.
        Some(Read::Help) => {
            return Some(Outcome {
                stdout: reg.help(&name.replace('.', " "))?.to_owned(),
                stderr: String::new(),
                code: 0,
                emit_event: false,
            });
        }
        Some(Read::Error(message)) if message.starts_with(UNRECOGNIZED) || message == DATA_SET => {
            let (usage, _) = reg.help("")?.split_once("\n\n")?;
            let mut usage = usage.to_owned();
            if !crate::help::width_is_80(env.columns.as_deref(), env.stdout_is_terminal) {
                let columns = crate::help::columns(env.columns.as_deref());
                usage = crate::help::usage_at(&usage, "careerbrew", columns, |_| false)?;
            }
            return Some(Outcome {
                stdout: String::new(),
                stderr: format!("{usage}\ncareerbrew: error: {message}\n"),
                code: 2,
                emit_event: false,
            });
        }
        Some(Read::Error(message)) => {
            let path = name.replace('.', " ");
            let (usage, _) = reg.help(&path)?.split_once("\n\n")?;
            let mut usage = usage.to_owned();
            if !crate::help::width_is_80(env.columns.as_deref(), env.stdout_is_terminal) {
                usage = crate::help::usage_at(
                    &usage,
                    &format!("careerbrew {path}"),
                    crate::help::columns(env.columns.as_deref()),
                    |flag| crate::args::takes_value(reg, name, flag),
                )?;
            }
            return Some(Outcome {
                stdout: String::new(),
                stderr: format!("{usage}\ncareerbrew {path}: error: {message}\n"),
                code: 2,
                emit_event: false,
            });
        }
        None => return Some(refuse(name, "arguments")),
    };
    let step = STEPS.iter().find(|step| step.commands.contains(&name))?;
    let ctx = Ctx {
        env,
        root,
        reg,
        reason: Default::default(),
    };
    crate::handover::clear_blame();
    crate::handover::clear_started();
    DAY_FAILURE.set(None);
    let view = match saved_settings::prepare(&ctx, name, &parsed) {
        Ok(view) => view,
        Err(stop) => return Some(stop),
    };
    let checks_calendar = matches!(name, "start" | "day.plan" | "day.next" | "work.focus")
        || (name == "day.watch" && parsed.text("action") == Some("once"));
    if checks_calendar {
        if let Ok(vault) = careerbrew_vault::transfer::Context::from_env() {
            if let Some(error) = careerbrew_day::meetings::damage::local_problem(
                &vault.store(),
                &ctx.root,
                &vault.home,
            ) {
                return Some(Outcome {
                    code: 1,
                    stdout: String::new(),
                    stderr: format!("{error}\n"),
                    emit_event: false,
                });
            }
        }
    }
    let outcome = careerbrew_vault::settings::with_view(view, || {
        if matches!(name, "work.gaps" | "work.plan" | "work.promo")
            && !ctx.plugins_present()
            && parsed.text("ladder").is_none()
            && parsed.text("level").is_none()
        {
            if let Some(message) = rust18::target_problem(&ctx, &parsed) {
                let refused = ctx.python_error(name, "laddererror", &message);
                return refused.map(|out| rust18::name_broken_ladder(name, &ctx, out));
            }
        }
        (step.run)(name, &parsed, &ctx)
    });
    assert_read(name, &parsed, outcome.as_ref().map(|out| out.code));
    let mut out = outcome.unwrap_or_else(|| {
        // The refusal keeps its exit code 64. Only its sentence gets exact.
        if name.starts_with("day.") {
            blame_closed_home(&ctx.root);
        }
        let mut refusal = refuse(name, ctx.reason.get().unwrap_or("handler"));
        if matches!(name, "day.check" | "day.plan")
            && refusal.code == crate::UNSUPPORTED
            && std::env::var("CAREERBREW_NATIVE_VIA").as_deref() == Ok("ui")
        {
            if let Some(stage) = DAY_FAILURE.take() {
                let label = stage.label();
                refusal.stderr.push_str(&format!("day read: {label}\n"));
            }
        }
        refusal
    });
    // Name CLI lists after redaction. Keep the row bytes and HTTP views intact.
    // cards next --answer already returns an object.
    let key = match name {
        "cards.explain-queue" | "cards.next" => "cards",
        "learn.replay.list" => "replays",
        "report.list" => "reports",
        "signals" => "signals",
        "work.project.list" => "projects",
        "work.team.list" => "members",
        _ => return Some(out),
    };
    if parsed.flag("json") && out.stdout.starts_with('[') {
        out.stdout = format!("{{\"{key}\": {}}}\n", out.stdout.trim_end());
    }
    Some(out)
}

fn blame_closed_home(root: &std::path::Path) {
    if !crate::handover::blamed() && closed_home(root) {
        crate::handover::blame::<()>("cannot write to its data folder");
    }
}

/// True when the data folder refuses a write, as in an agent sandbox (#3158).
/// Call it only after a command failed: it makes empty files and removes them,
/// and it touches no record. The mode bits do not show a sandbox, so only a
/// real write can tell.
pub(crate) fn closed_home(root: &std::path::Path) -> bool {
    use std::io::ErrorKind::{PermissionDenied, ReadOnlyFilesystem};
    // careerbrew opens the top folder again at each start, so `day` can be the
    // only closed one.
    [root.to_path_buf(), root.join("day")].iter().any(|folder| {
        tempfile::Builder::new()
            .prefix(".write-check-")
            .tempfile_in(folder)
            .is_err_and(|error| matches!(error.kind(), PermissionDenied | ReadOnlyFilesystem))
    })
}

/// Stops a debug build when a handler left a typed argument unread (#1846).
fn assert_read(name: &str, args: &crate::args::Parsed, code: Option<i32>) {
    if cfg!(debug_assertions) {
        let unread = crate::args::unread(args, code);
        assert!(
            unread.is_empty(),
            "{name}: the native handler never read {unread:?} (#1846)"
        );
    }
}

#[cfg(test)]
mod unread_tests {
    #[test]
    #[should_panic(expected = "indie.measure: the native handler never read")]
    fn a_success_that_read_nothing_stops_the_run() {
        let words = ["demo".to_owned(), "--remove-last".to_owned()];
        let registry = crate::registry::Registry::load().unwrap();
        let args = crate::args::parse(&registry, "indie.measure", &words).unwrap();
        super::assert_read("indie.measure", &args, Some(0));
    }
}

/// Whether a plugin run may send business text to `routes`. Each remote
/// route needs HTTPS, its name in the policy's `allowed_routes`, its host in
/// `allowed_hosts` and no proxy. Err holds what to tell the user. None means
/// the policy or a route address cannot be read here.
pub(super) fn remote_routes(
    routes: &[careerbrew_voice::models::Route],
) -> Option<Result<(), &'static str>> {
    use careerbrew_voice::models::on_this_machine;
    if routes.iter().all(on_this_machine) {
        return Some(Ok(()));
    }
    let policy = careerbrew_setup::plugins::effective_policy().ok()?;
    let names = policy["allowed_routes"].as_array();
    let hosts = careerbrew_sources::allowed_hosts().ok()?;
    let transport = careerbrew_sources::transport::Transport::from_env();
    for route in routes.iter().filter(|route| !on_this_machine(route)) {
        let url = careerbrew_sources::http::parse_url(&route.base_url).ok()?;
        let named = names.is_some_and(|names| {
            names
                .iter()
                .any(|name| name.as_str() == Some(route.name.as_str()))
        });
        let granted = hosts
            .as_deref()
            .is_some_and(|hosts| careerbrew_sources::http::host_allowed(&url.host, Some(hosts)));
        if url.scheme != "https" || !named || !granted {
            return Some(Err(
                "A remote business model lacks an explicit HTTPS host grant, so grant the configured HTTPS host in the plugin or choose a local route.",
            ));
        }
        if transport.proxied(&url.host) {
            return Some(Err(
                "A remote business model is behind a proxy, so unset the proxy for that host or choose a local route.",
            ));
        }
    }
    Some(Ok(()))
}

#[cfg(test)]
mod said_tests {
    use super::{said, Said};
    use crate::Outcome;

    fn printed(stdout: &str) -> Outcome {
        Outcome {
            stdout: stdout.to_owned(),
            stderr: String::new(),
            code: 0,
            emit_event: true,
        }
    }

    fn stdout(text: &str, how: Said) -> Option<String> {
        said(printed(text), &["alpha".to_owned()], how).map(|out| out.stdout)
    }

    /// A term of five characters also matches with a line break between
    /// its letters, so the three forms give three results for one text.
    /// The expected texts are what Python's `privacy.redact` returns.
    #[test]
    fn said_redacts_as_the_say_calls_would() {
        let text = "al\npha\nalpha here\n";
        assert_eq!(
            stdout(text, Said::One).as_deref(),
            Some("[REDACTED]\n[REDACTED] here\n")
        );
        assert_eq!(
            stdout(text, Said::Lines).as_deref(),
            Some("al\npha\n[REDACTED] here\n")
        );
        assert_eq!(stdout(text, Said::Unknown), None);
        // One line: the three forms agree.
        for how in [Said::One, Said::Lines, Said::Unknown] {
            assert_eq!(
                stdout("alpha here\n", how).as_deref(),
                Some("[REDACTED] here\n")
            );
        }
        // No term: the outcome is returned as it is.
        let same = said(printed(text), &[], Said::Unknown).unwrap();
        assert_eq!(same, printed(text));
    }

    /// A term that overlaps itself matches across two lines that each hold
    /// it. The lines hide every part, so they print. Synthetic term.
    #[test]
    fn a_self_overlap_over_two_lines_still_prints() {
        let printed = crate::say("holtholt\nholtholt\n".to_owned(), &["holtholt".to_owned()]);
        assert_eq!(printed.as_deref(), Some("[REDACTED]\n[REDACTED]\n"));
    }

    /// A mark on the second line can break the term that reaches into it
    /// from the first. The first part must not print. Synthetic terms.
    #[test]
    fn lines_that_show_part_of_a_term_are_refused() {
        for (text, terms) in [
            ("zorbin\nquellmarsh\n", &["zorbinquell", "quellmarsh"][..]),
            ("holt\nholtholt\n", &["holtholt"][..]),
        ] {
            let terms: Vec<String> = terms.iter().map(|t| (*t).to_owned()).collect();
            assert_eq!(crate::say(text.to_owned(), &terms), None, "{text:?}");
        }
    }
}

#[cfg(test)]
mod collection {
    use std::path::{Path, PathBuf};

    const STEP_LINE: &str = "pub const STEP: super::Step";

    /// Every `.rs` file in `src/steps/`, sorted.
    fn step_files() -> Vec<PathBuf> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/steps");
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
            .expect("src/steps")
            .map(|entry| entry.expect("entry").path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
            .collect();
        files.sort();
        files
    }

    /// `build.rs` collects every step file (#350): each file here that
    /// declares `pub const STEP` is in `STEPS` once, and nothing else is.
    #[test]
    fn every_step_file_is_in_steps_once() {
        let mut declared: Vec<String> = Vec::new();
        for path in step_files() {
            let text = std::fs::read_to_string(path).expect("UTF-8");
            let mut lines = text.lines().skip_while(|line| !line.starts_with(STEP_LINE));
            if lines.next().is_some() {
                let id = lines
                    .find_map(|line| line.trim().strip_prefix("id: \""))
                    .and_then(|rest| rest.strip_suffix("\","))
                    .expect("a STEP names its id");
                declared.push(id.to_owned());
            }
        }
        let mut collected: Vec<String> = super::STEPS.iter().map(|s| s.id.to_owned()).collect();
        declared.sort();
        collected.sort();
        assert!(!collected.is_empty());
        assert_eq!(collected, declared);
        collected.dedup();
        assert_eq!(
            collected.len(),
            declared.len(),
            "a step id is collected twice"
        );
    }

    /// `cargo fmt` finds a file only through a `mod` line, and a macro
    /// declares these modules, so the `rust-fmt` gate step never sees them.
    /// This test runs the toolchain's rustfmt on them instead. Fix a failure
    /// with `rustfmt --edition 2021 crates/cbcli/src/steps/*.rs`.
    #[test]
    fn every_step_file_is_formatted() {
        let rustfmt = std::env::var_os("CARGO")
            .map(PathBuf::from)
            .and_then(|cargo| cargo.parent().map(|bin| bin.join("rustfmt")))
            .filter(|path| path.exists())
            .unwrap_or_else(|| PathBuf::from("rustfmt"));
        let out = std::process::Command::new(rustfmt)
            .args(["--edition", "2021", "--check"])
            .args(step_files())
            .output()
            .expect("rustfmt runs");
        assert!(
            out.status.success(),
            "unformatted step files; run rustfmt --edition 2021 crates/cbcli/src/steps/*.rs\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn both_page_commands_stop_on_a_failed_machine_proxy_read() {
        use careerbrew_sources::transport::ProxyProblem;
        for command in ["jobs levels", "changes --fetch"] {
            let result = super::page_proxy_refusal(ProxyProblem::SystemRead, command, &[]).unwrap();
            assert_eq!(result.code, 2);
            assert!(result.stdout.is_empty());
            assert_eq!(
                result.stderr,
                "error: Could not read the macOS proxy settings after two attempts, so no request was sent.\n"
            );
        }
        assert!(super::page_proxy_refusal(ProxyProblem::Unknown, "changes --fetch", &[]).is_none());
    }

    #[test]
    fn the_console_script_flag_wins_over_the_binarys_own_stdout() {
        for own in [false, true] {
            assert!(super::terminal(Some("1"), own));
            assert!(!super::terminal(Some("0"), own));
            assert_eq!(super::terminal(None, own), own);
            assert_eq!(super::terminal(Some(""), own), own);
            assert_eq!(super::terminal(Some("yes"), own), own);
        }
    }
}

/// True when `json.loads` stops at the first character, so its error text is
/// `Expecting value: line 1 column 1 (char 0)`.
pub(crate) fn no_json_at_start(text: &str) -> bool {
    text.chars()
        .next()
        .is_some_and(|c| !(c.is_ascii_whitespace() || "{[\"-0123456789tfnNI\u{feff}".contains(c)))
}

/// The one answer for a proxy setting that a `urllib`-like read cannot use,
/// without its value (#2274).
pub(crate) fn unusable_proxy(setting: &str, command: &str) -> String {
    format!(
        "careerbrew cannot use the proxy in {setting}, so set it to an address such as http://proxy.example.com:8080 or unset it, then run `careerbrew {command}` again"
    )
}

// A failed scutil is a machine fault. Once the helper has started, retry
// once in transport and stop here before a request, without handing over.
fn page_proxy_refusal(
    problem: careerbrew_sources::transport::ProxyProblem,
    command: &str,
    terms: &[String],
) -> Option<Outcome> {
    use careerbrew_sources::transport::ProxyProblem;
    let message = match problem {
        ProxyProblem::SystemRead => {
            "Could not read the macOS proxy settings after two attempts, so no request was sent."
                .to_owned()
        }
        ProxyProblem::Stops(setting) => unusable_proxy(&setting, command),
        _ if command == "jobs levels" => unusable_proxy("your proxy settings", command),
        _ => return None,
    };
    Some(Outcome {
        stdout: String::new(),
        stderr: say_text(&format!("error: {message}"), terms),
        code: 2,
        emit_event: false,
    })
}
