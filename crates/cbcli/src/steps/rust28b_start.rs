//! `day start --update-only` (`workday/self_update.run` and
//! `cmd_day_start`), owned by step rust28b: fast-forward careerbrew's own
//! checkout, then run the same repair commands, and print the same JSON or
//! text. It serves a home with no extra checkout or work step. A cached
//! result can use installed plugin terms. The refresh invokes the normal
//! plugin command after refreshing the checkouts.
//!
//! Outside marked test homes every git call matches `start._git`: the same argv, time limit and
//! environment, stripped stdout, and `(1, "")` when git cannot start or
//! runs too long. Each refusal happens before the first git write.
#[path = "work_hold.rs"]
pub(crate) mod work_hold;
#[path = "work_update.rs"]
pub(crate) mod work_update;
use crate::args::Parsed;
use crate::steps::rust14::{get, read_yaml};
use crate::steps::{say_union, Ctx};
use crate::Outcome;
use careerbrew_setup::preflight::{repair_output, RepairDetail};
use careerbrew_vault::canon::Canon;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// `start.FAST_FORWARDED`.
pub(crate) const FAST_FORWARDED: &str = "fast-forwarded";
/// `start.FF_KEPT`: upstream commits missed every edited file, so the edit stays.
pub(crate) const FF_KEPT: &str = "fast-forwarded (local changes kept)";

/// `start.NOT_TOUCHED`.
pub(crate) const NOT_TOUCHED: &[&str] = &[
    "local changes",
    "local commits",
    "diverged",
    "no upstream",
    "not on default branch",
    "detached",
    "fetch failed",
    "not a git checkout",
    "missing",
];

/// `agent_workflows.PRIMARY_AGENTS`.
const PRIMARY_AGENTS: &[(&str, &str)] = &[("claude-code", ".claude"), ("codex", ".codex")];

fn absent(path: &Path) -> bool {
    matches!(
        std::fs::symlink_metadata(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound
    )
}

/// `start._git`: (exit code, stripped stdout). Python reads stdout as UTF-8;
/// this reads it lossily, which only differs where Python would crash.
pub(crate) fn git(where_: &Path, args: &[&str], seconds: u64) -> (i32, String) {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(where_)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // #3428: a marked home may read the program checkout, but day start
    // must never change it. Give only the mutating child an invalid Git
    // directory so scripted Git fixtures still see their usual arguments.
    if matches!(args.first(), Some(&("fetch" | "merge" | "switch")))
        && std::env::var_os("CAREERBREW_HOME")
            .is_some_and(|root| careerbrew_vault::test_home::is_marked(Path::new(&root)))
        && where_.canonicalize().is_ok_and(|top| {
            careerbrew_vault::checkout::program()
                .canonicalize()
                .is_ok_and(|program| program == top)
        })
    {
        cmd.env("GIT_DIR", "/dev/null");
    }
    let Ok(mut child) = cmd.spawn() else {
        return (1, String::new());
    };
    let deadline = Instant::now() + Duration::from_secs(seconds);
    match careerbrew_vault::capture::read_within(&mut child, deadline) {
        Ok(Some(done)) => (
            done.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&done.stdout).trim().to_owned(),
        ),
        _ => (1, String::new()),
    }
}

/// `start.shown`: the path with the home folder as `~`.
pub(crate) fn shown(path: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    if !home.is_empty() && (path == home || path.starts_with(&format!("{home}/"))) {
        format!("~{}", &path[home.len()..])
    } else {
        path.to_owned()
    }
}

/// `start.CheckoutLookup`: the roots one command has asked git for, by folder.
/// It lives for one command, so the next one finds a new checkout.
pub(crate) type CheckoutLookup = std::collections::HashMap<PathBuf, Option<String>>;

/// `start.toplevel`: the git checkout that holds `path`, or None.
pub(crate) fn toplevel(path: &Path) -> Option<String> {
    toplevel_in(path, &mut CheckoutLookup::new())
}

/// [`toplevel`] that asks git once for each folder of `lookup`.
pub(crate) fn toplevel_in(path: &Path, lookup: &mut CheckoutLookup) -> Option<String> {
    let real = careerbrew_setup::resolved(path);
    let where_ = if real.is_dir() {
        real
    } else {
        real.parent()?.to_path_buf()
    };
    if !where_.is_dir() {
        return None;
    }
    if let Some(found) = lookup.get(&where_) {
        return found.clone();
    }
    let (rc, out) = git(&where_, &["rev-parse", "--show-toplevel"], 10);
    let top = (rc == 0 && !out.is_empty()).then_some(out);
    lookup.insert(where_, top.clone());
    top
}

pub(crate) fn commit(top: &Path) -> String {
    let (rc, out) = git(top, &["rev-parse", "--short=12", "HEAD"], 10);
    if rc == 0 {
        out
    } else {
        String::new()
    }
}

/// One `start.refresh_one` result.
pub(crate) struct Refresh {
    pub(crate) path: String,
    pub(crate) status: &'static str,
    pub(crate) before: String,
    pub(crate) after: String,
    pub(crate) behind: i64,
}

/// `start.refresh_one`: fast-forward only; never resets, stashes or discards.
pub(crate) fn refresh_one(top: &str) -> Refresh {
    refresh_source(top, None)
}

fn refresh_source(top: &str, guard: Option<&[String]>) -> Refresh {
    let where_ = PathBuf::from(top);
    let mut out = Refresh {
        path: shown(top),
        status: "",
        before: String::new(),
        after: String::new(),
        behind: 0,
    };
    let done = |mut out: Refresh, status| {
        out.status = status;
        out
    };
    if !where_.is_dir() {
        return done(out, "missing");
    }
    if toplevel(&where_).is_none() {
        return done(out, "not a git checkout");
    }
    out.before = commit(&where_);
    out.after = out.before.clone();
    let (rc, branch) = git(&where_, &["symbolic-ref", "--quiet", "--short", "HEAD"], 10);
    if rc != 0 || branch.is_empty() {
        return done(out, "detached");
    }
    let shared = guard.is_some_and(work_update::includes_tool);
    if shared && branch != default_branch(&where_) {
        return done(out, "not on default branch");
    }
    let (rc, upstream) = git(
        &where_,
        &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
        10,
    );
    if rc != 0 || (shared && upstream != format!("origin/{branch}")) {
        return done(out, "no upstream");
    }
    let (rc, dirty) = git(
        &where_,
        &["status", "--porcelain", "--untracked-files=no"],
        30,
    );
    if rc != 0 {
        return done(out, "local changes");
    }
    let dirty = !dirty.is_empty();
    if dirty && shared {
        return done(out, "local changes");
    }
    // Fetch first: a dirty checkout still reports its real `behind`.
    let (rc, _) = git(&where_, &["fetch", "--quiet", "--no-tags"], 60);
    if rc != 0 {
        return done(out, "fetch failed");
    }
    let (_, counts) = git(
        &where_,
        &["rev-list", "--left-right", "--count", "HEAD...@{u}"],
        10,
    );
    let parts: Vec<&str> = counts.split_whitespace().collect();
    let number = |text: &str| -> Option<i64> {
        let digits = text.strip_prefix('+').unwrap_or(text);
        if digits.is_empty() || digits.len() > 18 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        digits.parse().ok()
    };
    let (ahead, behind) = match parts.as_slice() {
        [a, b] => match (number(a), number(b)) {
            (Some(a), Some(b)) => (a, b),
            _ => return done(out, "fetch failed"),
        },
        _ => return done(out, "fetch failed"),
    };
    out.behind = behind;
    if dirty && (ahead != 0 || behind == 0) {
        return done(out, "local changes");
    }
    if ahead != 0 && behind != 0 {
        return done(out, "diverged");
    }
    if ahead != 0 {
        return done(out, "local commits");
    }
    if behind == 0 {
        return done(out, "current");
    }
    let (rc, _) = git(
        &where_,
        &[
            "merge",
            "--ff-only",
            "--no-overwrite-ignore",
            "--quiet",
            "@{u}",
        ],
        60,
    );
    if rc != 0 {
        return done(out, "local changes");
    }
    out.after = commit(&where_);
    done(out, if dirty { FF_KEPT } else { FAST_FORWARDED })
}

/// Refreshes all checkouts at once, so the fetches wait together, not one
/// after the other (#30). Results keep the order of `tops`. Checkouts that
/// share one git folder (worktrees) stay in turn: their fetches share refs.
fn refresh_all(tops: &[&str], guard: &[(String, Vec<String>)]) -> Vec<Refresh> {
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    for (index, top) in tops.iter().enumerate() {
        let args = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
        let (rc, folder) = git(Path::new(top), &args, 10);
        let key = if rc == 0 { folder } else { (*top).to_owned() };
        match groups.iter_mut().find(|(known, _)| *known == key) {
            Some((_, members)) => members.push(index),
            None => groups.push((key, vec![index])),
        }
    }
    let mut results: Vec<(usize, Refresh)> = std::thread::scope(|scope| {
        let running: Vec<_> = groups
            .iter()
            .map(|(_, members)| {
                scope.spawn(move || {
                    let refresh = |&index: &usize| {
                        (
                            index,
                            guard.get(index).map_or_else(
                                || refresh_one(tops[index]),
                                |(_, why)| refresh_source(tops[index], Some(why)),
                            ),
                        )
                    };
                    members.iter().map(refresh).collect::<Vec<_>>()
                })
            })
            .collect();
        running
            .into_iter()
            .flat_map(|thread| match thread.join() {
                Ok(done) => done,
                Err(panic) => std::panic::resume_unwind(panic),
            })
            .collect()
    });
    results.sort_by_key(|(index, _)| *index);
    results.into_iter().map(|(_, result)| result).collect()
}

/// Adds the Markdown files that differ between two commits of one checkout.
fn changed_markdown(top: &str, from: &str, to: &str, changed: &mut Vec<String>) {
    let (rc, names) = git(Path::new(top), &["diff", "--name-only", from, to], 60);
    if rc != 0 {
        return;
    }
    for name in names.lines().filter(|name| name.ends_with(".md")) {
        let joined = Path::new(top).join(name);
        changed.push(shown(&joined.display().to_string()));
    }
}

fn default_branch(top: &Path) -> String {
    let head = [
        "symbolic-ref",
        "--quiet",
        "--short",
        "refs/remotes/origin/HEAD",
    ];
    let (rc, name) = git(top, &head, 10);
    match name.strip_prefix("origin/") {
        Some(name) if rc == 0 => name.to_owned(),
        _ => "main".to_owned(),
    }
}

/// #249, `day_branch_return`: brings a clean and fully pushed branch back to
/// the default branch. It switches only: it deletes, resets and stashes
/// nothing. None: already there, or no branch.
fn return_branch(top: &Path) -> Option<(String, String)> {
    let (rc, branch) = git(top, &["symbolic-ref", "--quiet", "--short", "HEAD"], 10);
    if rc != 0 || branch.is_empty() {
        return None;
    }
    let main = default_branch(top);
    if branch == main {
        return None;
    }
    let kept = |why: &str| Some((branch.clone(), format!("kept: {why}")));
    let status = ["status", "--porcelain", "--untracked-files=normal"];
    let (rc, dirty) = git(top, &status, 30);
    if rc != 0 || !dirty.is_empty() {
        return kept("unsaved work");
    }
    let upstream = format!("branch.{branch}.merge");
    if git(top, &["config", "--get", &upstream], 10).0 != 0 {
        return kept("never pushed");
    }
    let unpushed = ["rev-list", "--count", "HEAD", "--not", "--remotes"];
    let (rc, count) = git(top, &unpushed, 30);
    if rc != 0 || count != "0" {
        return kept("unpushed commits");
    }
    // Git replaces an ignored file by default, and `status` never lists one.
    let switch = ["switch", "--quiet", "--no-overwrite-ignore", &main];
    if git(top, &switch, 60).0 != 0 {
        return kept("git refused the switch");
    }
    Some((branch, format!("returned to {main}")))
}

/// `day_recommended_items` (`program=install command`): the programs that are
/// not installed, each with its command. It only looks; [`install_missing`]
/// runs the commands.
fn missing_items(entries: &[&str], found: impl Fn(&str) -> bool) -> Vec<(String, String)> {
    entries
        .iter()
        .filter_map(|entry| {
            let (name, install) = entry.split_once('=').unwrap_or((entry, ""));
            let (name, install) = (name.trim(), install.trim());
            (!name.is_empty() && !found(name)).then(|| (name.to_owned(), install.to_owned()))
        })
        .collect()
}

/// The programs of `day_install_recommended` whose install ran today.
const TRIED: &str = "work/install-tried.json";

/// One install command and what it did.
struct Install {
    name: String,
    command: String,
    result: String,
}

/// The names tried on `day`. None: the record does not read.
fn tried_on(
    store: &careerbrew_vault::store::Store<'_>,
    record: &Path,
    day: &str,
) -> Option<Vec<String>> {
    let saved = store
        .read_json(record, Canon::Map(Vec::new()), false)
        .ok()?;
    if get(&saved, "day") != Some(&Canon::Str(day.to_owned())) {
        return Some(Vec::new());
    }
    match get(&saved, "names")? {
        Canon::List(names) => names
            .iter()
            .map(|name| match name {
                Canon::Str(text) => Some(text.clone()),
                _ => None,
            })
            .collect(),
        _ => None,
    }
}

/// #249, `day_install_recommended`: runs the owner's install command of each
/// missing program, one after the other, and drops the programs that it then
/// finds from `missing`. Each try is saved before its command runs, so a
/// failed, slow or stopped install runs once a day. `say` shows the command
/// before it runs and its result after. The caller holds the update lock.
fn install_missing(
    store: &careerbrew_vault::store::Store<'_>,
    record: &Path,
    day: &str,
    seconds: u64,
    missing: &mut Vec<(String, String)>,
    say: impl Fn(&str),
) -> Vec<Install> {
    let mut done = Vec::new();
    if missing.iter().all(|(_, command)| command.is_empty()) {
        return done;
    }
    let Some(mut tried) = tried_on(store, record, day) else {
        say(&format!(
            "recommended: nothing installed: {TRIED} does not read; delete it"
        ));
        return done;
    };
    missing.retain(|(name, command)| {
        // An earlier install can bring this program too.
        if which(name).is_some() {
            return false;
        }
        if command.is_empty() || tried.contains(name) {
            return true;
        }
        tried.push(name.clone());
        let names = tried.iter().cloned().map(Canon::Str).collect();
        let value = Canon::Map(vec![
            (Canon::Str("day".into()), Canon::Str(day.to_owned())),
            (Canon::Str("names".into()), Canon::List(names)),
        ]);
        if store.write_json(record, &value).is_err() {
            say(&format!(
                "recommended: {name} not installed: could not write {TRIED}"
            ));
            return true;
        }
        say(&format!("recommended: installing {name}: {command}"));
        // The last output line of an installer can hold a secret: not shown.
        let (found, result) = match super::day::sync(command, seconds) {
            Some((how, _)) => (false, format!("failed ({how})")),
            None if which(name).is_some() => (true, "installed".to_owned()),
            None => (false, format!("ran, but {name} is still not found")),
        };
        say(&format!("recommended: {name}: {result}"));
        done.push(Install {
            name: name.clone(),
            command: command.clone(),
            result,
        });
        !found
    });
    // A later installer can supply an earlier missing program.
    missing.retain(|(name, _)| which(name).is_none());
    done
}

/// What #249 adds to the answer. Empty while its settings are off.
#[derive(Default)]
struct Notes {
    /// Checkout, branch and what happened to it.
    branches: Vec<(String, String, String)>,
    missing: Vec<(String, String)>,
    installs: Vec<Install>,
}

impl Notes {
    /// Whether a checkout is on another branch now, also at the same commit.
    fn returned(&self) -> bool {
        let done = |(_, _, result): &(String, String, String)| result.starts_with("returned");
        self.branches.iter().any(done)
    }

    fn lines(&self) -> Vec<String> {
        let branches = self
            .branches
            .iter()
            .map(|(path, branch, result)| format!("branch {branch} in {path}: {result}"));
        let missing = self.missing.iter().map(|(name, install)| {
            if install.is_empty() {
                format!("recommended: {name} is missing; its entry names no install command")
            } else {
                format!("recommended: {name} is missing. Install: {install}")
            }
        });
        let installs = self.installs.iter().map(|done| {
            let Install {
                name,
                command,
                result,
            } = done;
            format!("install of {name} ran: {command}: {result}")
        });
        branches.chain(installs).chain(missing).collect()
    }

    /// The JSON members after the ones every answer has.
    fn json(&self, terms: &[String]) -> String {
        let text = |value: &str| {
            let mut out = String::new();
            let shown = careerbrew_policy::outputs::redact_union(value, terms);
            crate::render::py_string(&shown, &mut out);
            out
        };
        let mut out = String::new();
        if !self.branches.is_empty() {
            let rows: Vec<String> = self
                .branches
                .iter()
                .map(|(path, branch, result)| {
                    let (path, branch, result) = (text(path), text(branch), text(result));
                    format!("{{\"path\": {path}, \"branch\": {branch}, \"result\": {result}}}")
                })
                .collect();
            out.push_str(&format!(", \"branches\": [{}]", rows.join(", ")));
        }
        if !self.missing.is_empty() {
            let rows: Vec<String> = self
                .missing
                .iter()
                .map(|(name, install)| {
                    let (name, install) = (text(name), text(install));
                    format!("{{\"name\": {name}, \"install\": {install}}}")
                })
                .collect();
            out.push_str(&format!(", \"recommended_missing\": [{}]", rows.join(", ")));
        }
        if !self.installs.is_empty() {
            let rows: Vec<String> = self
                .installs
                .iter()
                .map(|done| {
                    let (name, command) = (text(&done.name), text(&done.command));
                    let result = text(&done.result);
                    format!("{{\"name\": {name}, \"command\": {command}, \"result\": {result}}}")
                })
                .collect();
            out.push_str(&format!(
                ", \"recommended_installs\": [{}]",
                rows.join(", ")
            ));
        }
        out
    }
}

/// `start.moved`: a refresh moved the checkout, with or without local changes kept.
pub(crate) fn moved(status: &str) -> bool {
    status == FAST_FORWARDED || status == FF_KEPT
}

/// The file `steps.resolve("/careerbrew")` finds in careerbrew's own
/// Agentfile inventory, when it reads: its real path. None (outer) refuses:
/// no owned entry matches, so Python would look in the agent folders.
fn own_step_file(repo: &Path) -> Option<Option<PathBuf>> {
    let inventory = careerbrew_setup::workflow::repository(repo).ok()?;
    if !inventory.problems.is_empty() {
        return Some(None);
    }
    use careerbrew_setup::workflow::Kind;
    let mut first = None;
    'search: for (kind, lookup) in [
        (Kind::Skill, "careerbrew-careerbrew"),
        (Kind::Skill, "careerbrew"),
        (Kind::Command, "careerbrew"),
    ] {
        for entry in &inventory.entries {
            let name = match kind {
                Kind::Skill => entry.path.parent().and_then(Path::file_name),
                Kind::Command => entry.path.file_stem(),
            };
            if entry.kind == kind && name.and_then(|n| n.to_str()) == Some(lookup) {
                first = Some(entry.path.clone());
                break 'search;
            }
        }
    }
    let path = first.or_else(|| careerbrew_workday::steps::work_part(repo, "careerbrew"))?;
    let readable = careerbrew_setup::workflow::read(&path, repo, None)
        .ok()
        .is_some_and(|bytes| String::from_utf8(bytes).is_ok());
    Some(readable.then(|| careerbrew_setup::resolved(&path)))
}

/// The names `agent_workflows.primary_agent_roots()` returns. None refuses
/// a state file this port could read otherwise.
pub(crate) fn primary_agents(home: &Path) -> Option<Vec<&'static str>> {
    Some(
        primary_agent_clients(home)?
            .into_iter()
            .map(|(name, _)| name)
            .collect(),
    )
}

/// `agent_workflows.primary_agent_roots()`: each configured primary client's
/// name and root folder, in `PRIMARY_AGENTS` order.
pub(crate) fn primary_agent_clients(home: &Path) -> Option<Vec<(&'static str, PathBuf)>> {
    let state_path = home.join(".config/agentbrew/state.yaml");
    let state = if absent(&state_path) {
        Canon::Map(Vec::new())
    } else {
        let text = std::fs::read_to_string(&state_path).ok()?;
        match careerbrew_vault::json_yaml::yaml_read(&text).ok()? {
            Canon::Null => Canon::Map(Vec::new()),
            other => other,
        }
    };
    let records = match &state {
        Canon::Map(_) => match get(&state, "agents") {
            Some(Canon::List(items)) => items.clone(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    let mut clients = Vec::new();
    for (name, folder) in PRIMARY_AGENTS {
        // `by_name`: the last record with this name wins, as in a dict.
        let record = records.iter().rev().find(|r| {
            matches!(r, Canon::Map(_)) && matches!(get(r, "name"), Some(Canon::Str(n)) if n == name)
        });
        let field = |key: &str| record.and_then(|r| get(r, key));
        let detected = field("detected");
        if matches!(detected, Some(Canon::Bool(false))) {
            continue;
        }
        let configured = match field("skillsDir") {
            Some(Canon::Str(text)) if !text.is_empty() => Some(text.clone()),
            None | Some(Canon::Null) | Some(Canon::Str(_)) | Some(Canon::Bool(false)) => {
                match field("commandsDir") {
                    Some(Canon::Str(text)) if !text.is_empty() => Some(text.clone()),
                    None | Some(Canon::Null) | Some(Canon::Str(_)) | Some(Canon::Bool(false)) => {
                        None
                    }
                    Some(_) => return None,
                }
            }
            Some(_) => return None,
        };
        let root = match configured {
            Some(text) => {
                let expanded = if text == "~" || text.starts_with("~/") {
                    format!("{}{}", home.display(), &text[1..])
                } else if text.starts_with('~') {
                    return None;
                } else {
                    text
                };
                if !expanded.starts_with('/') {
                    return None;
                }
                let path = PathBuf::from(expanded);
                path.parent().map(Path::to_path_buf).unwrap_or(path)
            }
            None => home.join(folder),
        };
        if root.is_dir() || matches!(detected, Some(Canon::Bool(true))) {
            clients.push((*name, root));
        }
    }
    Some(clients)
}

/// `shutil.which(name)` on `PATH`.
pub(crate) fn which(name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::var("PATH").ok()?;
    path.split(':').find_map(|dir| {
        let dir = if dir.is_empty() { "." } else { dir };
        let candidate = Path::new(dir).join(name);
        let meta = std::fs::metadata(&candidate).ok()?;
        (meta.is_file() && meta.permissions().mode() & 0o111 != 0).then_some(candidate)
    })
}

/// `self_update.FRESH_SECONDS`: a successful refresh is reused for 30 minutes.
const FRESH_SECONDS: i64 = 30 * 60;

/// A repair whose failure does not stop the work day.
fn optional(name: &str) -> bool {
    matches!(name, "native program" | "web pages")
}

/// A build script with `--check`: false means that the next call really builds.
fn script_current(argv: &[String], repo: &Path) -> bool {
    std::process::Command::new(&argv[0])
        .args(&argv[1..])
        .arg("--check")
        .current_dir(repo)
        .output()
        .is_ok_and(|done| done.status.success())
}

/// `self_update._clean_heads`: `(top, git status --porcelain=v2 --branch)`
/// for every checkout, or None when any checkout is dirty, behind, ahead,
/// detached, or git fails (then no stamp is written or reused).
fn clean_heads(found: &[(String, Vec<String>)], kept: &[String]) -> Option<Vec<(String, String)>> {
    let mut heads = Vec::new();
    for (top, why) in found {
        if work_update::shared(why) && kept.contains(top) {
            let oid = commit(Path::new(top));
            if oid.is_empty() {
                return None;
            }
            heads.push((top.clone(), format!("# branch.oid {oid}\n# kept tool")));
            continue;
        }
        let (rc, status) = git(
            Path::new(top),
            &[
                "status",
                "--porcelain=v2",
                "--branch",
                "--untracked-files=no",
            ],
            10,
        );
        let rows: Vec<&str> = status.lines().collect();
        if rc != 0
            || rows.iter().any(|row| !row.starts_with("# branch."))
            || !rows.contains(&"# branch.ab +0 -0")
        {
            return None;
        }
        heads.push((top.clone(), status));
    }
    Some(heads)
}

fn sorted_map(pairs: &[(String, String)]) -> Vec<(String, String)> {
    let mut out = pairs.to_vec();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn canon_pairs(value: Option<&Canon>) -> Option<Vec<(String, String)>> {
    let Some(Canon::Map(pairs)) = value else {
        return None;
    };
    let mut out = Vec::new();
    for (key, val) in pairs {
        match (key, val) {
            (Canon::Str(k), Canon::Str(v)) => out.push((k.clone(), v.clone())),
            _ => return None,
        }
    }
    Some(sorted_map(&out))
}

/// `self_update._recent_success`: the age in whole minutes when the stamp
/// matches this checkout set, the agent clients and the current clean heads.
fn recent_success(
    store: &careerbrew_vault::store::Store<'_>,
    stamp: &Path,
    now: i64,
    own: &str,
    clients: &[(String, String)],
    found: &[(String, Vec<String>)],
) -> Option<(i64, Vec<serde_json::Value>)> {
    let saved = store.read_json(stamp, Canon::Map(Vec::new()), false).ok()?;
    if get(&saved, "root") != Some(&Canon::Str(own.to_owned()))
        || canon_pairs(get(&saved, "clients"))? != sorted_map(clients)
    {
        return None;
    }
    let Some(Canon::Int(at)) = get(&saved, "at") else {
        return None;
    };
    let at: i64 = at.to_string().parse().ok()?;
    if !(now - FRESH_SECONDS < at && at <= now) {
        return None;
    }
    let mut saved_heads = canon_pairs(get(&saved, "heads"))?;
    if saved_heads.is_empty() || !careerbrew_setup::preflight::launcher_ready() {
        return None;
    }
    let mut kept = Vec::new();
    let mut rows = Vec::new();
    for (top, status) in &mut saved_heads {
        if let Some((head, reason)) = status.split_once("\n# kept tool ") {
            if !NOT_TOUCHED.contains(&reason) {
                return None;
            }
            let (_, why) = found
                .iter()
                .find(|(path, why)| path == top.as_str() && work_update::shared(why))?;
            rows.push(serde_json::json!({"for":why,"status":reason}));
            kept.push(top.clone());
            *status = format!("{head}\n# kept tool");
        }
    }
    let current = sorted_map(&clean_heads(found, &kept)?);
    (current == saved_heads).then_some(((now - at) / 60, rows))
}

fn write_stamp(
    store: &careerbrew_vault::store::Store<'_>,
    stamp: &Path,
    now: i64,
    own: &str,
    clients: &[(String, String)],
    found: &[(String, Vec<String>)],
    refresh: &[(Refresh, Vec<String>)],
) -> Result<(), careerbrew_vault::atomic::StoreError> {
    let kept: Vec<_> = found
        .iter()
        .zip(refresh)
        .filter(|(_, (r, _))| NOT_TOUCHED.contains(&r.status))
        .map(|((top, _), _)| top.clone())
        .collect();
    let Some(mut heads) = clean_heads(found, &kept) else {
        return Ok(());
    };
    if heads.is_empty()
        || !found.iter().zip(refresh).all(|((top, _), (r, _))| {
            !r.after.is_empty()
                && heads.iter().any(|(t, status)| {
                    t == top
                        && status
                            .lines()
                            .any(|row| row.starts_with(&format!("# branch.oid {}", r.after)))
                })
        })
    {
        return Ok(());
    }
    for ((_, status), (result, _)) in heads.iter_mut().zip(refresh) {
        if status.ends_with("# kept tool") {
            status.push(' ');
            status.push_str(result.status);
        }
    }
    let map = |pairs: &[(String, String)]| {
        Canon::Map(
            sorted_map(pairs)
                .into_iter()
                .map(|(k, v)| (Canon::Str(k), Canon::Str(v)))
                .collect(),
        )
    };
    let value = Canon::Map(vec![
        (Canon::Str("at".into()), Canon::Int(now.into())),
        (Canon::Str("clients".into()), map(clients)),
        (Canon::Str("heads".into()), map(&heads)),
        (Canon::Str("root".into()), Canon::Str(own.to_owned())),
    ]);
    store.write_json(stamp, &value)
}

/// `day start --update-only` with or without `--json`.
pub fn update_only(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let start = Instant::now();
    let mut reason = "Cannot read installed plugins.";
    update_inner(args, ctx, start, &mut reason).or_else(|| {
        if args.flag("go_back") || args.flag("take_next_version") {
            return Some(work_hold::failure(args.flag("json"), reason));
        }
        args.text("loaded_stamp")
            .map(|_| work_update::unavailable(start.elapsed().as_secs_f64(), reason))
    })
}

fn update_inner(
    args: &Parsed,
    ctx: &Ctx,
    start: Instant,
    reason: &mut &'static str,
) -> Option<Outcome> {
    let json = args.flag("json");
    let back = args.flag("go_back");
    let next = args.flag("take_next_version");
    let consent = args.flag("go_on");
    let loaded = args.text("loaded_stamp").map(str::to_owned);
    let mut terms = match careerbrew_setup::redaction::terms_for_print(&ctx.root) {
        Ok(terms) => terms,
        Err(reason) => return Some(crate::steps::rust16::fail(&reason, "US-102")),
    };
    let plugins = careerbrew_setup::redaction::installed()?;
    *reason = "Cannot read settings.yaml.";
    let settings = read_yaml(&ctx.root, "settings.yaml")?;
    *reason = "settings.yaml work_checkouts must list checkout paths or careerbrew.";
    let wanted = match get(&settings, "work_checkouts") {
        None => vec!["careerbrew"],
        Some(Canon::List(items)) => items
            .iter()
            .map(|item| match item {
                Canon::Str(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?,
        _ => return None,
    };
    let wants_self = wanted.contains(&"careerbrew");
    *reason = "Cannot locate the checkout or agent configuration.";
    let repo = crate::steps::unowned::repo_root()?;
    let installation = work_hold::lock(&repo);
    let local_refresh = !plugins.is_empty()
        && plugins.iter().all(|plugin| {
            !crate::steps::rust15::local_path(plugin).is_empty() && plugin.entry["tag"].is_null()
        });
    let hands_over = !local_refresh
        && plugins.iter().any(|plugin| {
            !plugin.entry["tree_sha256"]
                .as_str()
                .is_some_and(|digest| !digest.is_empty())
        });
    // #3490: refuse before creating the update lock. A pending release
    // must still reach Version::open, even on a forced update.
    if hands_over
        && args.flag("force")
        && loaded.is_none()
        && !back
        && !next
        && !consent
        && work_hold::idle(&repo)
    {
        return crate::handover::blame("plugin entry in plugins.lock.json");
    }
    *reason = "Cannot read work_steps in settings.yaml.";
    let has_steps = get(&settings, "work_steps")
        .is_some_and(|value| !matches!(value, Canon::List(steps) if steps.is_empty()))
        || plugins.iter().any(|plugin| {
            plugin.manifest["work_steps"]
                .as_array()
                .is_some_and(|steps| !steps.is_empty())
        });
    // A stale declaration must not stop the refresh of its own source; a
    // success without the steps is neither reused nor saved.
    let mut discovery_ok = true;
    let declared = if has_steps {
        let plan = crate::steps::rust15::plan_with(
            ctx,
            crate::steps::rust15::Opts {
                discover_sources: true,
                team: get(&settings, "selected_team").is_some(),
                started: true,
                used: true,
                ended: true,
                stamped: true,
                pages_off: true,
                ..Default::default()
            },
        );
        match plan {
            Some(plan) => plan.steps,
            None => {
                let steps = get(&settings, "work_steps")?;
                let steps = careerbrew_setup::value::from_canon(steps);
                careerbrew_setup::plugins::work_step_error(Some(&steps), "settings.yaml")?;
                discovery_ok = false;
                Vec::new()
            }
        }
    } else {
        Vec::new()
    };
    let home = PathBuf::from(std::env::var("HOME").ok()?);
    if !home.is_absolute() {
        return None;
    }
    let step_file = own_step_file(&repo)?;
    let agent_clients = primary_agent_clients(&home)?;
    let agents = !agent_clients.is_empty();
    let clients: Vec<(String, String)> = agent_clients
        .iter()
        .map(|(name, root)| ((*name).to_owned(), root.display().to_string()))
        .collect();
    let agentbrew = which("agentbrew").and_then(|path| std::path::absolute(path).ok());

    // `start.checkouts(declared)`: careerbrew's own checkout, then the
    // `/careerbrew` step's source.
    let self_top = toplevel(&repo);
    let mut found: Vec<(String, Vec<String>)> = Vec::new();
    let mut add = |top: Option<String>, reason: String| {
        let Some(top) = top else { return };
        if !wants_self && Some(&top) == self_top.as_ref() {
            return;
        }
        match found.iter_mut().find(|(path, _)| *path == top) {
            Some((_, why)) if !why.contains(&reason) => why.push(reason),
            Some(_) => {}
            None => found.push((top, vec![reason])),
        }
    };
    if loaded.is_some() {
        for name in ["agentbrew", "dotfiles"] {
            let path = home.join("apps/tooling").join(name);
            if path.join(".git").exists() {
                add(toplevel(&path), name.into());
            }
        }
    }
    *reason = "Invalid work_checkouts path in settings.yaml. Use an absolute path or ~/ prefix.";
    for path in wanted {
        if path == "careerbrew" {
            add(self_top.clone(), "careerbrew".into());
        } else {
            let path = super::day::rest::checkout_path(path, &home)?;
            add(toplevel(Path::new(&path)), "setting".into());
        }
    }
    for plugin in &plugins {
        let path = crate::steps::rust15::local_path(plugin);
        if !path.is_empty() {
            add(toplevel(Path::new(path)), format!("plugin:{}", plugin.name));
        }
    }
    *reason = "Cannot resolve the command or work step sources.";
    if declared.is_empty() {
        // Python names no step source when the declaration is stale.
        if let Some(file) = step_file.as_ref().filter(|_| discovery_ok) {
            let commands = match std::env::var("CAREERBREW_COMMANDS_DIR") {
                Ok(dir) if dir.starts_with('/') => PathBuf::from(dir),
                Ok(dir) if dir.is_empty() => repo.join(".claude/commands"),
                Ok(_) => return None,
                Err(_) => repo.join(".claude/commands"),
            };
            let copies =
                [ctx.root.join("plugins"), commands].map(|path| careerbrew_setup::resolved(&path));
            if !copies.iter().any(|copy| file.starts_with(copy)) {
                add(toplevel(file), "step:/careerbrew".into());
            }
        }
    } else {
        for step in &declared {
            let name = step["step"].as_str()?;
            for resource in step["uses"]
                .as_array()?
                .iter()
                .filter_map(serde_json::Value::as_str)
            {
                if let Some(path) = resource.strip_prefix("checkout:") {
                    let path = super::day::rest::checkout_path(path, &home)?;
                    add(toplevel(Path::new(&path)), format!("uses:{name}"));
                }
            }
            let source = crate::steps::rust15::step_source(
                &ctx.root,
                step,
                &plugins,
                &mut Default::default(),
            )?;
            add(source, format!("step:{name}"));
        }
    }
    let own = self_top.unwrap_or_else(|| repo.display().to_string());
    if !found.iter().any(|(path, _)| path == &own) {
        found.insert(0, (own.clone(), vec!["careerbrew".to_owned()]));
    }
    let mut labels = Vec::new();
    if !ctx.business_visibility()? {
        for (top, reasons) in &found {
            if top != &own
                && reasons
                    .first()
                    .is_some_and(|reason| reason == "setting" || reason.starts_with("plugin:"))
            {
                labels.push((shown(top), reasons[0].clone()));
            }
        }
        super::day::plugin_labels(&plugins, &mut labels);
    }

    *reason = "Cannot open the data store or lock the update.";
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    // Not the data folder itself: the plugin repair's child process locks that (#1949).
    let update_lock = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(ctx.root.join(careerbrew_vault::lock::UPDATE_LOCK))
        .ok()?;
    update_lock.lock().ok()?;
    let mut version =
        match work_hold::Version::open(&repo, back, next, agents, installation.is_ok()) {
            Ok(value) => value,
            Err(message) => return Some(work_hold::failure(json, message)),
        };
    let chat =
        loaded.map(|stamp| work_update::Chat::begin(start, stamp, &repo, &agent_clients, &home));
    if version.notice.is_some() {
        let result = chat.map(|chat| {
            if consent {
                chat.accept(&ctx.root)
            } else {
                chat.finish(
                    &ctx.root,
                    r#"{"ok":true,"updated":false,"refresh":[],"repairs":[],"changed_files":[]}"#,
                    &terms,
                    false,
                    false,
                )
            }
        });
        return Some(version.held(&repo, json, result));
    }
    let force = args.flag("force") || version.releasing;
    if consent && !version.releasing {
        return Some(chat.as_ref()?.accept(&ctx.root));
    }
    let stamp = ctx.root.join("work").join("update-success.json");
    let now = || careerbrew_teacher::now_local(&ctx.root).timestamp();
    // A success is not reused while the web pages are gone or cut.
    let pages = repo.join("scripts/build-web.sh");
    let check = ["bash".to_owned(), "scripts/build-web.sh".to_owned()];
    // Python runs this check before it looks at the declaration.
    let whole = chat.is_some() || force || !pages.is_file() || script_current(&check, &repo);
    let returning = matches!(get(&settings, "day_branch_return"), Some(Canon::Bool(true)));
    let recent = || {
        (!force && discovery_ok && whole)
            .then(|| recent_success(&store, &stamp, now(), &own, &clients, &found))
            .flatten()
            .filter(|_| chat.is_none() || !pages.is_file() || script_current(&check, &repo))
    };
    // Python takes over only before a checkout changes: each hand-over check
    // runs before the branch return. The answer that decides it is kept, so no
    // installer runs before a hand-over.
    let before = (hands_over && !returning).then(recent).flatten();
    if hands_over && before.is_none() && chat.is_none() && !version.releasing {
        return None;
    }
    *reason = "Cannot prepare plugin copies or locate the program.";
    if step_file.is_some() {
        std::fs::create_dir_all(ctx.root.join("plugins")).ok()?;
    }
    crate::steps::rust15::make_copies_dir(&ctx.root, &declared)?;
    let program = if version.releasing {
        repo.join("target/release/careerbrew-native")
    } else {
        std::env::current_exe().ok()?
    }
    .display()
    .to_string();
    let mut notes = Notes::default();
    if returning {
        version.capture(&repo);
    }
    // The checkouts that the return moved, each with the head it had.
    let mut switched: Vec<(&str, String)> = Vec::new();
    if returning {
        for (top, why) in &found {
            if work_update::includes_tool(why) {
                continue;
            }
            let before = commit(Path::new(top));
            if let Some((branch, result)) = return_branch(Path::new(top)) {
                if result.starts_with("returned") && commit(Path::new(top)) != before {
                    switched.push((top.as_str(), before));
                }
                let path = super::day::rest::redact_paths(&shown(top), &labels);
                notes.branches.push((path, branch, result));
            }
        }
    }
    if let Some(Canon::List(items)) = get(&settings, "day_recommended_items") {
        let entries: Vec<&str> = items
            .iter()
            .filter_map(|item| match item {
                Canon::Str(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        notes.missing = missing_items(&entries, |name| which(name).is_some());
    }
    // Read before the installs: a slow one must not age the last success, or
    // this start would hand over to Python after it ran them.
    let recent_age = before.or_else(recent);
    if matches!(
        get(&settings, "day_install_recommended"),
        Some(Canon::Bool(true))
    ) {
        // One path redaction for stderr, the JSON answer and the plain text.
        let hide = |text: &str| super::day::rest::redact_paths(text, &labels);
        let seconds = match get(&settings, "work_gate_seconds") {
            Some(Canon::Int(n)) => n.to_string().parse().ok(),
            _ => None,
        };
        let today = careerbrew_teacher::now_local(&ctx.root).date_naive();
        notes.installs = install_missing(
            &store,
            &ctx.root.join(TRIED),
            &today.to_string(),
            seconds.unwrap_or(super::day::SECONDS),
            &mut notes.missing,
            |line| eprint!("{}", say_union(&hide(line), &terms)),
        );
        for done in &mut notes.installs {
            done.command = hide(&done.command);
        }
        for (_, command) in &mut notes.missing {
            *command = hide(command);
        }
    }
    if let Some((age, kept)) = recent_age {
        let mut changed = Vec::new();
        for (top, before) in &switched {
            changed_markdown(top, before, &commit(Path::new(top)), &mut changed);
        }
        for file in &mut changed {
            *file = super::day::rest::redact_paths(file, &labels);
        }
        let updated = !switched.is_empty();
        let stdout = if json {
            let mut names = String::new();
            for (i, name) in changed.iter().enumerate() {
                if i > 0 {
                    names.push_str(", ");
                }
                crate::render::py_string(name, &mut names);
            }
            let more = notes.json(&terms);
            let ok = kept.is_empty();
            let rows = serde_json::Value::Array(kept.clone());
            format!("{{\"ok\": {ok}, \"updated\": {updated}, \"changed_files\": [{names}], \"refresh\": {rows}, \"repairs\": [], \"skipped_minutes_ago\": {age}{more}}}\n")
        } else {
            let mut text = say_union(&format!("refresh: skipped, passed {age} min ago"), &terms);
            for row in &kept {
                text.push_str(&say_union(
                    &format!(
                        "kept {}: {}. Retry /work --force.",
                        row["for"][0], row["status"]
                    ),
                    &terms,
                ));
            }
            if updated {
                text.push_str(&say_union("updated: yes", &terms));
            }
            for name in &changed {
                text.push_str(&say_union(&format!("  changed: {name}"), &terms));
            }
            for line in notes.lines() {
                text.push_str(&say_union(&format!("  {line}"), &terms));
            }
            text
        };
        if let Some(chat) = chat {
            return Some(version.report(
                json,
                chat.finish(&ctx.root, &stdout, &terms, hands_over, false),
            ));
        }
        return Some(version.report(
            json,
            Outcome {
                stdout,
                stderr: String::new(),
                code: i32::from(!kept.is_empty()),
                emit_event: true,
            },
        ));
    }

    match std::fs::remove_file(&stamp) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) if chat.is_some() => {}
        Err(_) if !notes.returned() && notes.installs.is_empty() => return None,
        Err(error) => {
            let message = format!("could not remove work/update-success.json: {error}");
            return Some(crate::steps::rust14::cli_error(
                ctx,
                "day.start",
                "oserror",
                &message,
            ));
        }
    }

    if !returning {
        version.capture(&repo);
    }
    let mut refresh = Vec::new();
    let mut changed = Vec::new();
    let tops: Vec<&str> = found.iter().map(|(top, _)| top.as_str()).collect();
    for ((top, why), result) in found.iter().zip(refresh_all(
        &tops,
        if chat.is_some() { &found } else { &[] },
    )) {
        // From the head before the branch return, as Python measures the start.
        let returned = switched.iter().find(|(t, _)| *t == top.as_str());
        if returned.is_some() || moved(result.status) {
            let from = returned.map_or(&result.before, |(_, before)| before);
            changed_markdown(top, from, &result.after, &mut changed);
        }
        refresh.push((result, why.clone()));
    }
    let refused = refresh.iter().any(|(r, _)| NOT_TOUCHED.contains(&r.status));
    let updated = !switched.is_empty() || refresh.iter().any(|(r, _)| moved(r.status));
    let mut ok = !refused;
    let mut repairs: Vec<(String, bool, RepairDetail)> = Vec::new();
    let source_refused = refresh
        .iter()
        .any(|(r, why)| NOT_TOUCHED.contains(&r.status) && !work_update::shared(why));
    if !source_refused {
        let python_project = repo.join("pyproject.toml").is_file();
        let launcher = vec!["bash".into(), "scripts/install-launcher.sh".into()];
        let mut commands: Vec<(&str, Vec<String>)> = vec![("launcher", launcher)];
        // A machine without uv runs no Python: the program repairs itself
        // (#2251). So does one with a released program and no `.venv` (#2482).
        let program_only = !repo.join(".venv").exists()
            && repo
                .join("target/release/careerbrew-native.release")
                .is_file();
        let uv = python_project && !program_only && which("uv").is_some();
        // Local plugins take the path of `plugin refresh` itself: it ends
        // the usage data choice and deploys commands (#3063). The checkout
        // that just changed still runs this program, not Python (#1829).
        let plugin_refresh = if uv && !local_refresh {
            ["uv", "run", "careerbrew", "plugin", "refresh"]
                .map(String::from)
                .to_vec()
        } else {
            vec![program, "plugin".into(), "refresh".into()]
        };
        commands.push(("plugins", plugin_refresh));
        if uv {
            commands.insert(0, ("dependencies", vec!["uv".into(), "sync".into()]));
        }
        // The daily refresh keeps the native program and the web pages as new
        // as the source it pulls. Each script puts its result in place by a
        // rename, so a running process keeps the files it started from.
        // `native-program.sh` builds or downloads; an older checkout only builds.
        let native = ["scripts/native-program.sh", "scripts/build-native.sh"]
            .into_iter()
            .find(|script| repo.join(script).is_file());
        let after = usize::from(commands[0].0 == "dependencies");
        for (name, script) in [
            ("web pages", Some("scripts/build-web.sh")),
            ("native program", native),
        ] {
            if let Some(script) = script.filter(|script| repo.join(script).is_file()) {
                commands.insert(after, (name, vec!["bash".into(), script.into()]));
            }
        }
        let mut blocked = false;
        if agents && repo.join("Agentfile.yaml").is_file() {
            match &agentbrew {
                None => {
                    ok = false;
                    repairs.push((
                        "agent commands: install agentbrew".into(),
                        false,
                        RepairDetail::default(),
                    ));
                    blocked = true;
                }
                Some(path) => commands.push((
                    "agent commands",
                    vec![path.display().to_string(), "sync".into()],
                )),
            }
        }
        if !blocked || chat.is_some() {
            let rows = work_update::run(
                commands,
                &repo,
                chat.is_some(),
                python_project && (program_only || local_refresh),
            );
            for (name, good, detail) in rows {
                if name == "plugins" {
                    // Later repairs can mention both old and newly installed terms.
                    match careerbrew_setup::redaction::terms_for_print(&ctx.root) {
                        Ok(current) => terms.extend(current),
                        Err(reason) => return Some(crate::steps::rust16::fail(&reason, "US-102")),
                    }
                }
                if !good && !optional(&name) {
                    ok = false;
                }
                repairs.push((name, good, detail));
            }
        }
    }
    let mut stamp_failed = false;
    let built = !source_refused
        && repairs
            .iter()
            .any(|(name, good, _)| name == "native program" && *good);
    if let Err(message) = version.finish(&repo, built) {
        return Some(work_hold::failure(json, message));
    }
    if !source_refused && discovery_ok && repairs.iter().all(|(_, good, _)| *good) {
        if let Err(error) = write_stamp(&store, &stamp, now(), &own, &clients, &found, &refresh) {
            use careerbrew_vault::atomic::StoreError;
            use std::io::ErrorKind;

            let class = match &error {
                StoreError::Io(error) => match error.kind() {
                    ErrorKind::PermissionDenied => "permissionerror",
                    ErrorKind::NotFound => "filenotfounderror",
                    ErrorKind::IsADirectory => "isadirectoryerror",
                    ErrorKind::NotADirectory => "notadirectoryerror",
                    _ => "oserror",
                },
                _ => "vaulterror",
            };
            let message = "could not record the source update in work/update-success.json";
            let message = match error {
                StoreError::Io(error) => format!("{message}: {error}"),
                _ => message.to_owned(),
            };
            let mut outcome = crate::steps::rust14::cli_error(ctx, "day.start", class, &message);
            if !matches!(
                class,
                "permissionerror" | "filenotfounderror" | "vaulterror"
            ) {
                // Python reports unhandled I/O failures on stderr and exits 1.
                outcome.stderr = std::mem::take(&mut outcome.stdout);
                outcome.code = 1;
            }
            if chat.is_none() {
                return Some(outcome);
            }
            stamp_failed = true;
        }
    }

    // The final repair or a checkout can change the terms again, even on refusal.
    match careerbrew_setup::redaction::terms_for_print(&ctx.root) {
        Ok(current) => terms.extend(current),
        Err(reason) => return Some(crate::steps::rust16::fail(&reason, "US-102")),
    }
    let redact = |text: &str| super::day::rest::redact_paths(text, &labels);
    for file in &mut changed {
        *file = redact(file);
    }
    for (result, _) in &mut refresh {
        result.path = redact(&result.path);
    }
    let repairs: Vec<_> = repairs
        .into_iter()
        .map(|(name, good, detail)| (name, good, detail.render_with_paths(&terms, redact)))
        .collect();
    let mut stdout = String::new();
    if json {
        let mut out = format!("{{\"ok\": {ok}, \"updated\": {updated}, \"changed_files\": [");
        for (i, name) in changed.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            crate::render::py_string(name, &mut out);
        }
        out.push_str("], \"refresh\": [");
        for (i, (r, why)) in refresh.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str("{\"path\": ");
            crate::render::py_string(&r.path, &mut out);
            out.push_str(", \"status\": ");
            crate::render::py_string(r.status, &mut out);
            out.push_str(", \"before\": ");
            crate::render::py_string(&r.before, &mut out);
            out.push_str(", \"after\": ");
            crate::render::py_string(&r.after, &mut out);
            out.push_str(&format!(", \"behind\": {}, \"for\": [", r.behind));
            for (j, reason) in why.iter().enumerate() {
                if j > 0 {
                    out.push_str(", ");
                }
                crate::render::py_string(reason, &mut out);
            }
            out.push_str("]}");
        }
        out.push_str("], \"repairs\": [");
        for (i, (name, good, detail)) in repairs.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str("{\"check\": ");
            crate::render::py_string(name, &mut out);
            out.push_str(&format!(", \"ok\": {good}"));
            if !detail.is_empty() {
                out.push_str(", \"detail\": ");
                let shown = careerbrew_policy::outputs::redact_union(detail, &terms);
                crate::render::py_string(&shown, &mut out);
            }
            out.push('}');
        }
        out.push(']');
        if repairs
            .iter()
            .any(|(name, good, _)| name == "native program" && !good)
        {
            out.push_str(", \"native_up_to_date\": false");
        }
        out.push_str(&notes.json(&terms));
        out.push_str("}\n");
        stdout = out;
    } else {
        let yes = if updated { "yes" } else { "no" };
        stdout.push_str(&say_union(&format!("updated: {yes}"), &terms));
        for name in &changed {
            stdout.push_str(&say_union(&format!("  changed: {name}"), &terms));
        }
        for (r, _) in &refresh {
            stdout.push_str(&say_union(&format!("  {}: {}", r.path, r.status), &terms));
        }
        for (name, good, detail) in &repairs {
            let note = if *good {
                "ok"
            } else if name == "native program" {
                "not up to date; the work day still starts with the previous program"
            } else if name == "web pages" {
                "failed; the work day still starts, with the web app as it was"
            } else {
                "failed; repair this before starting /work"
            };
            stdout.push_str(&say_union(&format!("  {name}: {note}"), &terms));
            for line in detail.lines() {
                stdout.push_str(&say_union(&format!("    {line}"), &terms));
            }
        }
        for line in notes.lines() {
            stdout.push_str(&say_union(&format!("  {line}"), &terms));
        }
        stdout.push_str(&say_union("Re-read commands/work.md and the careerbrew-work-day skill after updated: yes; then read the new day plan.", &terms));
    }
    let result = if let Some(chat) = chat {
        chat.finish(&ctx.root, &stdout, &terms, hands_over, stamp_failed)
    } else {
        Outcome {
            stdout,
            stderr: String::new(),
            code: if ok { 0 } else { 1 },
            emit_event: true,
        }
    };
    Some(version.report(json, result))
}

#[cfg(test)]
mod start_of_day_tests {
    use super::{refresh_one, Command, Path};
    use serde_json::json;

    fn git(dir: &Path, args: &str) {
        let done = Command::new("git")
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env_remove("GIT_DIR")
            .env_remove("GIT_INDEX_FILE")
            .args(["-c", "user.name=Synthetic"])
            .args(["-c", "user.email=synthetic@example.com"])
            .args(args.split(' '))
            .output()
            .unwrap();
        assert!(done.status.success(), "{args}: {done:?}");
    }

    fn commit(repo: &Path, name: &str) {
        std::fs::write(repo.join(name), format!("{repo:?}\n")).unwrap();
        git(repo, "add .");
        git(repo, "commit -q -m synthetic");
    }

    #[test]
    fn local_work_is_reported_and_never_touched() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let seed = root.join("seed");
        git(&root, "init -q --bare -b main remote.git");
        git(&root, "clone -q remote.git seed");
        git(&seed, "checkout -q -b main");
        commit(&seed, "README.md");
        git(&seed, "push -q -u origin main");
        git(&root, "clone -q remote.git dirty");
        git(&root, "clone -q remote.git diverged");
        git(&root, "clone -q remote.git behind");
        std::fs::write(seed.join("README.md"), "upstream\n").unwrap();
        git(&seed, "commit -q -a -m upstream");
        git(&seed, "push -q");
        std::fs::write(root.join("dirty/README.md"), "my unsaved edit\n").unwrap();
        commit(&root.join("diverged"), "mine.txt");
        git(&root, "clone -q remote.git ahead");
        commit(&root.join("ahead"), "mine.txt");
        git(&root.join("ahead"), "checkout -q --detach");
        git(&root, "init -q lone");
        let status = |name: &str| refresh_one(root.join(name).to_str().unwrap()).status;
        for (name, want) in [
            ("dirty", "local changes"),
            ("diverged", "diverged"),
            ("ahead", "detached"),
            ("lone", "no upstream"),
            ("gone", "missing"),
            (".", "not a git checkout"),
        ] {
            let before = super::commit(&root.join(name));
            assert_eq!(status(name), want, "{name}");
            assert_eq!(super::commit(&root.join(name)), before, "{name}");
        }
        assert_eq!(status("behind"), "fast-forwarded");
        let edit = std::fs::read_to_string(root.join("dirty/README.md")).unwrap();
        assert_eq!(edit, "my unsaved edit\n");
        git(&root.join("ahead"), "checkout -q main");
        assert_eq!(status("ahead"), "local commits");
    }

    #[test]
    fn a_url_plugin_and_a_copied_step_have_no_source() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        git(&root, "init -q");
        let installed = [careerbrew_setup::plugins::Installed {
            name: "start-co".into(),
            entry: json!({"local_path": null}),
            manifest: json!({}),
            root: root.join("plugins/start-co"),
        }];
        std::fs::create_dir_all(&installed[0].root).unwrap();
        let source = |step| {
            crate::steps::rust15::step_source(&root, &step, &installed, &mut Default::default())
        };
        let file = |path: &str| {
            std::fs::write(root.join(path), "# synthetic\n").unwrap();
            json!({"from": "settings", "path": root.join(path)})
        };
        assert_eq!(source(json!({"from": "plugin:start-co"})), Some(None));
        assert_eq!(source(file("plugins/start-co/copied.md")), Some(None));
        let own = root.to_str().map(str::to_owned);
        assert_eq!(source(file("own.md")), Some(own));
    }

    #[cfg(unix)]
    #[test]
    fn checkouts_fetch_at_the_same_time_and_keep_their_order() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let seed = root.join("seed");
        git(&root, "init -q --bare -b main remote.git");
        git(&root, "clone -q remote.git seed");
        git(&seed, "checkout -q -b main");
        commit(&seed, "README.md");
        git(&seed, "push -q -u origin main");
        // Each fetch waits until the other one has started.
        let wait = root.join("upload-pack");
        let script = format!(
            "#!/bin/sh\nd='{}'\n: >\"$d/in.$$\"\nn=0\nwhile [ \"$(ls \"$d\" | grep -c '^in[.]')\" -lt 2 ]; do\n  n=$((n + 1))\n  [ $n -gt 100 ] && exit 1\n  sleep 0.1\ndone\nexec git-upload-pack \"$1\"\n",
            root.display()
        );
        std::fs::write(&wait, script).unwrap();
        std::fs::set_permissions(&wait, std::fs::Permissions::from_mode(0o755)).unwrap();
        for name in ["one", "two"] {
            git(&root, &format!("clone -q remote.git {name}"));
            let set = format!("config remote.origin.uploadpack {}", wait.display());
            git(&root.join(name), &set);
        }
        let tops = [root.join("one"), root.join("gone"), root.join("two")];
        let tops: Vec<&str> = tops.iter().map(|top| top.to_str().unwrap()).collect();
        let got: Vec<(String, &str)> = super::refresh_all(&tops, &[])
            .into_iter()
            .map(|r| (r.path, r.status))
            .collect();
        let want: Vec<(String, &str)> = tops
            .iter()
            .zip(["current", "missing", "current"])
            .map(|(top, status)| (super::shown(top), status))
            .collect();
        assert_eq!(got, want);
    }

    #[test]
    fn only_a_clean_pushed_branch_returns_to_main() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let seed = root.join("seed");
        git(&root, "init -q --bare -b main remote.git");
        git(&root, "clone -q remote.git seed");
        git(&seed, "checkout -q -b main");
        commit(&seed, "README.md");
        git(&seed, "push -q -u origin main");
        for name in ["pushed", "edited", "untracked", "unpushed", "local"] {
            git(&root, &format!("clone -q remote.git {name}"));
            let repo = root.join(name);
            git(&repo, &format!("checkout -q -b {name}"));
            commit(&repo, &format!("{name}.txt"));
            if name != "local" {
                git(&repo, &format!("push -q -u origin {name}"));
            }
        }
        std::fs::write(root.join("edited/README.md"), "my unsaved edit\n").unwrap();
        std::fs::write(root.join("untracked/new.txt"), "mine\n").unwrap();
        commit(&root.join("unpushed"), "more.txt");
        for (name, want) in [
            ("pushed", "returned to main"),
            ("edited", "kept: unsaved work"),
            ("untracked", "kept: unsaved work"),
            ("unpushed", "kept: unpushed commits"),
            ("local", "kept: never pushed"),
        ] {
            let repo = root.join(name);
            let got = super::return_branch(&repo);
            assert_eq!(got, Some((name.to_owned(), want.to_owned())), "{name}");
            let args = ["symbolic-ref", "--short", "HEAD"];
            let now = super::git(&repo, &args, 10).1;
            let stays = if name == "pushed" { "main" } else { name };
            assert_eq!(now, stays, "{name}");
        }
        assert_eq!(super::return_branch(&root.join("pushed")), None);
        let edit = std::fs::read_to_string(root.join("edited/README.md")).unwrap();
        assert_eq!(edit, "my unsaved edit\n");
    }

    #[test]
    fn missing_recommended_items_are_named_with_their_command() {
        let entries = [
            "here=brew install here",
            "gone = brew install gone",
            "bare",
            "",
        ];
        let got = super::missing_items(&entries, |name| name == "here");
        let want = [("gone", "brew install gone"), ("bare", "")];
        assert_eq!(got, want.map(|(a, b)| (a.to_owned(), b.to_owned())));
        let notes = super::Notes {
            missing: got,
            ..Default::default()
        };
        assert_eq!(
            notes.lines()[0],
            "recommended: gone is missing. Install: brew install gone"
        );
        assert!(super::Notes::default().lines().is_empty());
        assert_eq!(super::Notes::default().json(&[]), "");
    }
}
