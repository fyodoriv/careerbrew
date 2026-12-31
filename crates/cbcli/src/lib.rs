//! careerbrew-native: the rust-03 pilot of the native CLI. It serves
//! `careerbrew actions [name] [--json]` and static `-h/--help` from the
//! generated registry, byte-equal to Python's argparse at 80 columns.
//! rust-26 adds the parity-tested read-only commands of merged domain crates
//! (`routed`), and each later step adds its handlers in `steps`. Anything else exits 64 (`UNSUPPORTED`), and the console
//! script runs it in Python and logs `cli.native_unsupported`.
pub mod agent_hooks;
pub mod args;
pub mod checkup_runs;
pub use careerbrew_setup::entry as events;
pub(crate) use careerbrew_setup::entry::checkout;
pub(crate) use careerbrew_setup::scan::all_terms;
mod handover;
pub use careerbrew_reports::handovers;
pub mod help;
mod interrupt;
pub mod linkedin_mcp;
pub mod pyyaml;
pub mod registry;
pub mod render;
pub mod review_inventory;
pub mod routed;
pub mod steps;

/// The exit code for argv outside the pilot.
pub const UNSUPPORTED: i32 = 64;

/// What one run prints and returns. `emit_event` is true when Python would
/// append its `cli.run` row (a successful `actions`).
#[derive(Debug, PartialEq)]
pub struct Outcome {
    pub stdout: String,
    pub stderr: String,
    pub code: i32,
    pub emit_event: bool,
}

fn done(stdout: String) -> Outcome {
    Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: false,
    }
}

/// The exit-64 refusal. It names only a registry command, never free text.
fn unsupported(args: &[String], reg: &registry::Registry) -> Outcome {
    let first = args.first().map(String::as_str).unwrap_or("");
    let shown = if !first.is_empty() && !first.contains(' ') && reg.help(first).is_some() {
        first
    } else {
        "argv"
    };
    handover::refuse(
        shown,
        if shown == "actions" {
            "arguments"
        } else {
            "route"
        },
    )
}

/// The groups whose subcommand argparse stores as `action`; the rest say
/// `sub`.
const ACTION_GROUPS: [&str; 17] = [
    "settings",
    "config",
    "learn replay",
    "learn tour",
    "work check",
    "work project",
    "work priority",
    "work feed",
    "work live",
    "work promise",
    "work agent",
    "work session",
    "work claim",
    "work team",
    "work proofs",
    "day question",
    "career gain",
];

/// One parse feeds the dispatcher, usage errors and every post-command action.
#[derive(Default)]
pub struct Invocation {
    globals: Vec<String>,
    path: Vec<String>,
    rest: Vec<String>,
    reply: Option<Outcome>,
    hidden: bool,
    query: bool,
    route: Option<&'static str>,
    domain: bool,
}

static CATALOG: std::sync::LazyLock<Option<registry::Registry>> =
    std::sync::LazyLock::new(|| registry::Registry::load().ok());

impl Invocation {
    pub fn parse(raw: Vec<String>, env: &Env) -> Self {
        let mut line = Self::default();
        line.reply = line.read(raw, env);
        if !line.hidden && line.reply.is_none() {
            let name = line.path.join(".");
            let domain = routed::command_of(&line.path).filter(|_| {
                line.rest.is_empty()
                    || line.group() == Some("backup")
                    || (name == "plugin.list" && line.rest == ["--json"])
            });
            line.domain = domain.is_some();
            line.route = domain.or_else(|| steps::commands().find(|key| *key == name));
            // A routed command takes no words: Python prints its usage error.
            if line.route.is_none() && routed::COMMANDS.contains(&name.as_str()) {
                line.reply = extra_words(&name, &line.rest, env);
            }
        }
        line
    }

    pub fn group(&self) -> Option<&str> {
        self.path.first().map(String::as_str)
    }

    pub fn command(&self) -> &'static str {
        self.route.unwrap_or(if self.group() == Some("actions") {
            "actions"
        } else {
            "other"
        })
    }

    pub fn count_call(&self) -> bool {
        !self.query && self.group() != Some("backup")
    }

    pub fn hidden(&self) -> Option<(&str, &[String])> {
        self.hidden.then_some((self.group()?, &self.rest))
    }

    fn read(&mut self, mut raw: Vec<String>, env: &Env) -> Option<Outcome> {
        // Private protocols never pass through the command registry.
        if raw.first().is_some_and(|word| {
            word.starts_with("__")
                || word == "linkedin-mcp"
                || (word == "present" && raw.len() == 2)
        }) {
            self.hidden = true;
            self.path.push(raw.remove(0));
            self.rest = raw;
            return None;
        }
        if raw == ["where"] || raw == ["--version"] {
            self.query = true;
            return Some(if raw[0] == "where" {
                checkout()
                    .map(|root| done(format!("{root}\n")))
                    .unwrap_or_else(|| handover::refuse("argv", "route"))
            } else {
                version()
            });
        }
        // The two partial console queries have a dispatcher contract in cli.rs.
        if raw == ["where", "--json"] || raw == ["--version", "actions"] {
            return Some(handover::refuse("argv", "route"));
        }
        if raw.first().is_some_and(|word| word == "update") {
            raw.splice(..1, ["day", "start", "--update-only"].map(String::from));
        }
        if raw.get(..2).is_some_and(|p| p == ["jobs", "search"]) {
            return Some(Outcome {
                stdout: String::new(),
                stderr: "Find openings: careerbrew ops run scan\nStart tracking: careerbrew jobs search-start (sets week 1)\n".into(),
                code: 2,
                emit_event: false,
            });
        }
        if raw == ["metrics", "field", "--handovers"] {
            return Some(handover::report(env));
        }
        let Some(reg) = CATALOG.as_ref() else {
            return Some(handover::refuse("registry", "registry"));
        };
        let mut words = raw.into_iter();
        let mut unknown = Vec::new();
        loop {
            let path = self.path.join(" ");
            let Some(names) = choices(reg, &path) else {
                self.rest.extend(words);
                break;
            };
            let default = args::DEFAULT_GROUPS.iter().find(|(name, _)| *name == path);
            let dest = if path.is_empty() {
                "cmd"
            } else if ACTION_GROUPS.contains(&path.as_str()) {
                "action"
            } else {
                "sub"
            };
            let Some(word) = words.next() else {
                if path.is_empty() {
                    self.path.push("start".into());
                    self.rest.clone_from(&self.globals);
                } else if let Some((_, action)) = default {
                    self.path.push((*action).to_owned());
                } else {
                    return group_error(
                        &path,
                        &format!("the following arguments are required: {dest}"),
                        reg,
                        env,
                    );
                }
                break;
            };
            if args::option_like(&word) {
                if word == "-h" || (word.len() > 2 && "--help".starts_with(&word)) {
                    return Some(
                        if help::width_is_80(env.columns.as_deref(), env.stdout_is_terminal) {
                            done(reg.help(&path)?.to_owned())
                        } else {
                            unsupported(&self.path, reg)
                        },
                    );
                }
                if path.is_empty() && word.starts_with("--") && word.len() > 2 {
                    let flags: Vec<_> = args::START_FLAGS
                        .iter()
                        .copied()
                        .chain(["--version"])
                        .filter(|flag| flag.starts_with(&word))
                        .collect();
                    match flags.as_slice() {
                        ["--version"] => return Some(version()),
                        [flag] => {
                            self.globals.push((*flag).to_owned());
                            continue;
                        }
                        [] => {}
                        _ => {
                            return group_error(
                                "",
                                &format!(
                                    "ambiguous option: {word} could match {}",
                                    flags.join(", ")
                                ),
                                reg,
                                env,
                            )
                        }
                    }
                }
                // argparse keeps unknown options until all required choices
                // have been checked. A bad choice or help can take precedence.
                unknown.push(word);
                continue;
            }
            if !names.split(',').any(|name| name == word) {
                if word.contains(' ') && reg.help(&word).is_some() {
                    return Some(unsupported(&self.path, reg));
                }
                let message = format!(
                    "argument {dest}: invalid choice: {} (choose from {})",
                    careerbrew_career::py::repr(&word),
                    names.replace(',', ", ")
                );
                return group_error(&path, &message, reg, env);
            }
            self.path.push(word);
        }
        // Neither the normal parser nor the unknown-option path may echo a score value.
        if (self.path == ["sync", "export"] || self.path == ["sync", "import"])
            && unknown
                .iter()
                .chain(&self.rest)
                .take_while(|word| word.as_str() != "--")
                .any(|word| word.starts_with("--scores="))
        {
            return Some(Outcome {
                stdout: String::new(),
                stderr: format!("usage: careerbrew sync {} --scores <file>\n", self.path[1]),
                code: 2,
                emit_event: false,
            });
        }
        if !unknown.is_empty() {
            let name = self.path.join(".");
            return match args::read_with_extras(reg, &name, &self.rest, unknown) {
                Some(args::Read::Help) => Some(done(reg.help(&self.path.join(" "))?.to_owned())),
                Some(args::Read::Error(message))
                    if message == args::DATA_SET || message.starts_with(args::UNRECOGNIZED) =>
                {
                    group_error("", &message, reg, env)
                }
                Some(args::Read::Error(message)) => {
                    group_error(&self.path.join(" "), &message, reg, env)
                }
                _ => Some(unsupported(&self.path, reg)),
            };
        }
        None
    }

    pub fn run(self, env: &Env) -> Outcome {
        let (mut outcome, warnings) =
            careerbrew_vault::settings::with_repairs(|| self.execute(env));
        if outcome.code != UNSUPPORTED {
            outcome.stderr.push_str(&warnings);
        }
        outcome
    }

    fn execute(self, env: &Env) -> Outcome {
        careerbrew_day::meetings::forget_link();
        let outcome = match self.reply {
            Some(reply) => reply,
            None => {
                let Some(reg) = CATALOG.as_ref() else {
                    return handover::refuse("registry", "registry");
                };
                if self.group() == Some("actions") {
                    actions(&self.rest, reg, env)
                } else {
                    let args = [self.path.as_slice(), self.rest.as_slice()].concat();
                    if let Some(page) = help::page_for(&args, reg).filter(|_| {
                        help::width_is_80(env.columns.as_deref(), env.stdout_is_terminal)
                    }) {
                        done(page.to_owned())
                    } else {
                        self.route
                            .and_then(|name| {
                                let run = || {
                                    if self.domain {
                                        routed::run(name, &self.rest, env, reg)
                                    } else {
                                        steps::run(name, &self.rest, env, reg)
                                    }
                                };
                                if matches!(name, "plugin.list" | "checkup") {
                                    careerbrew_setup::plugins::with_inventory_read(run)
                                } else {
                                    run()
                                }
                            })
                            .unwrap_or_else(|| unsupported(&self.path, reg))
                    }
                }
            }
        };
        keep_link(keep_gone_terms(&self.path, outcome))
    }
}

fn version() -> Outcome {
    done(format!("careerbrew {}\n", events::version()))
}

fn choices<'a>(reg: &'a registry::Registry, path: &str) -> Option<&'a str> {
    let usage = reg.help(path)?.split_once("\n\n")?.0;
    let (names, suffix) = usage.split_once('{')?.1.split_once('}')?;
    (suffix.trim() == "...").then_some(names)
}

/// The usage error for words after a command that takes none.
fn extra_words(name: &str, rest: &[String], env: &Env) -> Option<Outcome> {
    let reg = CATALOG.as_ref()?;
    match args::read(reg, name, rest)? {
        args::Read::Error(message) if message.starts_with(args::UNRECOGNIZED) => {
            group_error("", &message, reg, env)
        }
        _ => None,
    }
}

fn group_error(path: &str, message: &str, reg: &registry::Registry, env: &Env) -> Option<Outcome> {
    Some(
        gone_stop()
            .or_else(|| usage_error(path, message, reg, env))
            .unwrap_or_else(|| handover::refuse("argv", "route")),
    )
}

fn usage_error(path: &str, message: &str, reg: &registry::Registry, env: &Env) -> Option<Outcome> {
    let prog = if path.is_empty() {
        "careerbrew".to_owned()
    } else {
        format!("careerbrew {path}")
    };
    let mut usage = reg.help(path)?.split_once("\n\n")?.0.to_owned();
    if !help::width_is_80(env.columns.as_deref(), env.stdout_is_terminal) {
        usage = help::usage_at(&usage, &prog, help::columns(env.columns.as_deref()), |_| {
            false
        })?;
    }
    Some(Outcome {
        stdout: String::new(),
        stderr: format!("{usage}\n{prog}: error: {message}\n"),
        code: 2,
        emit_event: false,
    })
}

/// The environment one run reads.
pub struct Env {
    pub columns: Option<String>,
    pub stdout_is_terminal: bool,
    pub caps: events::Caps,
}

/// How one `actions` argument reads, the way argparse reads it.
enum Token<'a> {
    Help,
    Json,
    Unknown(&'a str),
    Positional(&'a str),
    /// A form the pilot does not port (`--`, `--json=x`, `-hx`, `-1`, ...).
    Other,
}

fn token(arg: &str) -> Token<'_> {
    let prefix = |long: &str| arg.len() >= 3 && long.starts_with(arg);
    if arg == "-h" || (arg.starts_with("--") && prefix("--help")) {
        return Token::Help;
    }
    if arg.starts_with("--") && prefix("--json") {
        return Token::Json;
    }
    if !arg.starts_with('-') {
        return Token::Positional(arg);
    }
    let bytes = arg.as_bytes();
    let long_unknown = arg.len() > 2
        && arg.starts_with("--")
        && bytes[2].is_ascii_lowercase()
        && bytes[2..]
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-');
    let short_unknown = bytes.len() == 2 && bytes[1].is_ascii_alphabetic() && bytes[1] != b'h';
    if long_unknown || short_unknown {
        Token::Unknown(arg)
    } else {
        Token::Other
    }
}

/// `privacy.sensitive_terms()` for the data root `root`: the terms Python's
/// `say` redacts. Without a terms source file the list is empty and
/// nothing is read. None when a source could read differently from Python,
/// or when `CAREERBREW_HOME` is not `root` (the readers use that variable).
pub(crate) fn say_terms(root: &std::path::Path) -> Option<Vec<String>> {
    let (terms, ties) = all_terms(root)?;
    (!ties).then_some(terms)
}

/// Python's `say` for each line of `stdout`: `print(privacy.redact(line))`.
/// The caller knows that each line is one `say` call.
pub(crate) fn say_lines(stdout: &str, terms: &[String]) -> String {
    let red = |text: &str| careerbrew_policy::outputs::redact(text, terms);
    stdout
        .split_inclusive('\n')
        .map(|line| match line.strip_suffix('\n') {
            Some(text) => format!("{}\n", red(text)),
            None => red(line),
        })
        .collect()
}

/// `say_lines` for a text whose `say` calls are not known. None when the
/// text as one piece redacts to other bytes than its lines do, because a
/// `say` text with a line break in it could then print differently. The
/// lines still print when only the marks differ: normalizing changes nothing
/// and they hide all that the whole text hides.
pub(crate) fn say(stdout: String, terms: &[String]) -> Option<String> {
    if terms.is_empty() {
        return Some(stdout);
    }
    let lines = say_lines(&stdout, terms);
    let safe = lines == careerbrew_policy::outputs::redact(&stdout, terms)
        || (careerbrew_policy::text::normalize(&stdout) == stdout
            && careerbrew_policy::find_leaks(&lines, terms).is_empty()
            && lines_hide_all(&stdout, terms));
    safe.then_some(lines)
}

/// Whether the lines of `stdout`, redacted one by one, hide every char that
/// the matches on the whole text cover.
fn lines_hide_all(stdout: &str, terms: &[String]) -> bool {
    let hidden = |text: &str| careerbrew_policy::outputs::hidden(text, terms);
    let by_line = stdout.split_inclusive('\n').flat_map(hidden);
    hidden(stdout)
        .into_iter()
        .zip(by_line)
        .all(|(whole, line)| line || !whole)
}

fn actions(args: &[String], reg: &registry::Registry, env: &Env) -> Outcome {
    // The catalog has one optional name. Only accept the two exact forms
    // emitted by the action builder, keeping dash-prefixed names on fallback.
    let (args, mut name) = match args {
        [sep, name] if sep == "--" && !name.starts_with('-') => (&args[..0], Some(name.as_str())),
        [flag, sep, name] if flag == "--json" && sep == "--" && !name.starts_with('-') => {
            (&args[..1], Some(name.as_str()))
        }
        _ => (args, None),
    };
    let mut json = false;
    let mut unknown: Vec<&str> = Vec::new();
    let mut help = false;
    for arg in args {
        match token(arg) {
            Token::Help => help = true,
            Token::Json => json = true,
            Token::Unknown(arg) => unknown.push(arg),
            Token::Positional(arg) if name.is_none() => name = Some(arg),
            Token::Positional(arg) => unknown.push(arg),
            Token::Other => return unsupported(&["actions".to_owned()], reg),
        }
    }
    let wide = help::width_is_80(env.columns.as_deref(), env.stdout_is_terminal);
    if help {
        return match reg.help("actions") {
            Some(page) if wide => done(page.to_owned()),
            _ => unsupported(&["actions".to_owned()], reg),
        };
    }
    if !unknown.is_empty() {
        return match reg.root_usage() {
            Some(usage) if wide => Outcome {
                stdout: String::new(),
                stderr: format!(
                    "{usage}careerbrew: error: unrecognized arguments: {}\n",
                    unknown.join(" ")
                ),
                code: 2,
                emit_event: false,
            },
            _ => unsupported(&["actions".to_owned()], reg),
        };
    }
    // Python writes the event row into the data root after printing; a root
    // it cannot resolve would crash it there, so such a run goes to Python.
    if env.caps.events_on && env.caps.home.is_none() {
        return handover::refuse("actions", "home");
    }
    let rows = render::select(&reg.rows, name);
    let stdout = if json {
        format!(
            "{{\"actions\": {}}}\n",
            render::json_listing(&rows).trim_end()
        )
    } else {
        let Some(root) = env.caps.data_root() else {
            return handover::refuse("actions", "home");
        };
        // Each row and the count line are one `say` call in Python. A field
        // with a line break would print more lines than that.
        let listing = render::text_listing(&rows);
        if listing.lines().count() != rows.len() + 1 {
            return handover::refuse("actions", "handler");
        }
        match say_terms(&root) {
            Some(terms) => say_lines(&listing, &terms),
            None => return handover::refuse("actions", "redaction"),
        }
    };
    Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    }
}

/// One run: `args` are the arguments after the program name.
pub fn run(args: &[String], env: &Env) -> Outcome {
    Invocation::parse(args.to_vec(), env).run(env)
}

/// A command that fetched a calendar link is never handed over: see
/// `meetings::LINK_STOP`. Every command leaves through here.
fn keep_link(outcome: Outcome) -> Outcome {
    if let Some(error) = careerbrew_day::meetings::damage::take_problem() {
        return Outcome {
            code: 1,
            stdout: String::new(),
            stderr: format!("{error}\n"),
            emit_event: false,
        };
    }
    if outcome.code != UNSUPPORTED || !careerbrew_day::meetings::link_was_read() {
        return outcome;
    }
    steps::rust16::fail(
        careerbrew_day::meetings::link_stop(careerbrew_day::meetings::CalendarRead::Plan),
        "US-59",
    )
}

/// Python reads a plugin terms file that is gone as "no terms", so such a
/// home is never handed over (#1290). `plugin` commands still are: they
/// repair the plugin.
fn keep_gone_terms(args: &[String], outcome: Outcome) -> Outcome {
    if outcome.code != UNSUPPORTED || args.first().is_some_and(|a| a == "plugin") {
        return outcome;
    }
    gone_stop().unwrap_or(outcome)
}

/// The stop for a home whose plugin names a terms file that is gone.
fn gone_stop() -> Option<Outcome> {
    // The installer creates the folder as it reads the first manifest.
    // With no folder there is no manifest to name a missing terms file.
    let ctx = careerbrew_setup::context().ok()?;
    if matches!(ctx.root.join("plugins").try_exists(), Ok(false)) {
        return None;
    }
    let plugins = careerbrew_setup::plugins::installed_in(&ctx, true).ok()?;
    let reason = careerbrew_setup::redaction::gone_message(&plugins)?;
    Some(Outcome {
        stdout: String::new(),
        stderr: format!("error: {reason}\n"),
        code: 1,
        emit_event: false,
    })
}

/// Check a registry sample without running it. Runtime callers use Invocation.
pub fn command_name(args: &[String]) -> Option<&'static str> {
    Invocation::parse(
        args.to_vec(),
        &Env {
            columns: Some("80".into()),
            stdout_is_terminal: false,
            caps: events::Caps::from_env(|_| None),
        },
    )
    .route
}

/// Validate a saved measurement against the action registry without dispatching it.
pub fn check_measurement_argv(argv: &[String]) -> Option<bool> {
    Some(args::accepts_measurement(
        &registry::Registry::load().ok()?,
        argv,
    ))
}

#[cfg(test)]
mod tests {
    use super::{say, say_lines};

    #[test]
    fn failed_term_lookup_is_not_an_empty_list() {
        let file = tempfile::NamedTempFile::new().unwrap();
        assert!(super::all_terms(file.path()).is_none());
    }

    fn terms(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    /// The expected texts are what Python's `privacy.redact` returns for
    /// the same text and terms.
    #[test]
    fn say_redacts_each_line_on_its_own() {
        let text = "role: personal label: desk-1\nnext\n";
        let want = "role: personal label: [REDACTED]\nnext\n";
        assert_eq!(say_lines(text, &terms(&["desk-1"])), want);
        assert_eq!(
            say(text.to_owned(), &terms(&["desk-1"])).as_deref(),
            Some(want)
        );
        // No final line break: the last line is still one `say` text.
        assert_eq!(
            say_lines("label: desk", &terms(&["desk"])),
            "label: [REDACTED]"
        );
        // No term, or no match: the same bytes.
        assert_eq!(say(text.to_owned(), &[]).as_deref(), Some(text));
        assert_eq!(
            say(text.to_owned(), &terms(&["other"])).as_deref(),
            Some(text)
        );
        assert_eq!(say(String::new(), &terms(&["desk-1"])).as_deref(), Some(""));
    }

    /// A term of five characters or more also matches with a line break
    /// between its letters. One `say` text with that break is redacted in
    /// Python; two `say` texts are not. The lines cannot tell which.
    #[test]
    fn say_refuses_a_match_across_a_line_break() {
        let text = "al\npha\n";
        assert_eq!(say_lines(text, &terms(&["alpha"])), text);
        assert_eq!(say(text.to_owned(), &terms(&["alpha"])), None);
    }

    /// Python normalizes the whole `say` text when one term matches. A line
    /// that would change (the ellipsis becomes three dots) next to a
    /// redacted line could be part of the same `say` text.
    #[test]
    fn say_refuses_when_another_line_would_be_normalized() {
        let text = "label: desk\nwait\u{2026}\n";
        assert_eq!(
            say_lines(text, &terms(&["desk"])),
            "label: [REDACTED]\nwait\u{2026}\n"
        );
        assert_eq!(say(text.to_owned(), &terms(&["desk"])), None);
        // Without a match nothing is normalized.
        assert_eq!(
            say("wait\u{2026}\n".to_owned(), &terms(&["desk"])).as_deref(),
            Some("wait\u{2026}\n")
        );
    }
}
