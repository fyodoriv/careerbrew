//! Native CLI handlers owned by `rust-28c` (policy half, issue #388; see
//! `steps/mod.rs`).
//!
//! Each command serves only the cases that make no network call, read no
//! terminal and write nothing but the event row:
//! - `connect`: the plugin policy check (`plugins.effective_policy`, the
//!   shared `careerbrew_setup::plugins::effective_policy`) runs first, as in
//!   Python, before any argument error. A denied kind prints one line and
//!   exits 3; today that case always goes to Python, since an installed
//!   plugin leaves `plugins.lock.json`, an input of `privacy.redact`. With stdin not a terminal, a missing field prints the token
//!   guide and exits 2, and a run with no `--ref` prints the guide and the
//!   pipe refusal and exits 3. `--ref` (a secret read and a who-am-I call),
//!   the outlook device sign-in, a terminal, a GitHub `--api` host and any
//!   connector default that is not plain text go to Python.
//! - `plugin new`: the two argument errors `wizard.scaffold` raises before
//!   it writes (a company name with no plugin name, unknown `--connect`
//!   tools), each a `PluginError`: `error: ...`, one `cli.error` row, exit 2.
//!   A run that would create the plugin goes to Python (it writes the
//!   plugin, installs it and writes a run page).
//!
//! `machine ready` stays Python: its last row runs `privacy.scan_repo` over
//! the staged tree (blobs, PNG pixels), which no native crate ports yet.
use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;
use std::path::{Path, PathBuf};

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust28c_policy.rs`.
pub const COMMANDS: &[&str] = &["connect", "plugin.new"];

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if ctx.redact_inputs_present() {
        return None;
    }
    match name {
        "connect" => connect(args),
        "plugin.new" => plugin_new(args, ctx),
        _ => None,
    }
}

/// `connectors.KINDS`, in order.
const KINDS: &[&str] = &[
    "github",
    "jira",
    "slack",
    "gdocs",
    "zoom",
    "outlook",
    "pagerduty",
];

/// One `connectors.GUIDE` entry: (token_page, looks_like, needs, scope).
type Guide = (
    &'static str,
    &'static str,
    &'static [&'static str],
    &'static str,
);

/// `connectors.GUIDE`.
fn guide(kind: &str) -> Option<Guide> {
    Some(match kind {
        "jira" => (
            "https://id.atlassian.com/manage-profile/security/api-tokens",
            "a long string that often starts with ATATT (Cloud) or a personal access token (Data Center)",
            &["base_url", "email"],
            "read:jira-work and read:jira-user (a scoped token works only through https://api.atlassian.com/ex/jira/<cloudId>; careerbrew finds it)",
        ),
        "github" => (
            "https://github.com/settings/personal-access-tokens/new",
            "github_pat_... or ghp_...",
            &["user"],
            "read-only: Pull requests, Metadata",
        ),
        "slack" => (
            "https://api.slack.com/apps (your app > OAuth & Permissions)",
            "xoxp-...",
            &[],
            "search:read, plus chat:write to send the PM update",
        ),
        "gdocs" => (
            "the place your admin names (use only a token from the OAuth client your admin approved)",
            "ya29....",
            &[],
            "drive.metadata.readonly",
        ),
        "zoom" => (
            "https://marketplace.zoom.us (Develop > Build App > Server-to-Server OAuth; a Zoom account admin must create or approve the app)",
            "a JWT-like access token",
            &[],
            "meeting:read",
        ),
        "outlook" => (
            "the place your admin names (manual token only, with --paste: use only a token your admin issued or allows)",
            "a long JWT that starts with eyJ0 (a manual token expires after about an hour; the device sign-in, the default, keeps working for weeks)",
            &[],
            "delegated, read-only: User.Read, Calendars.ReadBasic, Mail.ReadBasic",
        ),
        "pagerduty" => (
            "https://<your-subdomain>.pagerduty.com/users (My Profile > User Settings > Create API User Token)",
            "a 20-character user API token (an account-wide token cannot answer /users/me)",
            &[],
            "a user token; careerbrew only reads /users/me, incidents assigned to you, and your own log entries",
        ),
        _ => return None,
    })
}

/// Python's `repr` of a text, for the plain texts this module accepts:
/// printable ASCII with no quote or backslash. None for anything else.
fn repr(text: &str) -> Option<String> {
    if text
        .bytes()
        .all(|b| (b' '..=b'~').contains(&b) && !matches!(b, b'\'' | b'"' | b'\\'))
    {
        Some(format!("'{text}'"))
    } else {
        None
    }
}

/// Python's `repr` of a list of texts.
fn repr_list<'a>(items: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let parts = items.into_iter().map(repr).collect::<Option<Vec<_>>>()?;
    Some(format!("[{}]", parts.join(", ")))
}

fn served(stdout: String, code: i32) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: true,
    })
}

/// `connectors.plugin_defaults(kind)` with plain-text values only: the
/// first installed plugin that sets a key wins. None when a value is not
/// text (Python prints it through `str` or tests its truth).
fn plugin_defaults(kind: &str) -> Option<Vec<(String, String)>> {
    let mut out: Vec<(String, String)> = Vec::new();
    for plugin in careerbrew_setup::plugins::installed().ok()? {
        let Some(defaults) = plugin.manifest.get("connector_defaults") else {
            continue;
        };
        if defaults.is_null() {
            continue;
        }
        let Some(entry) = defaults.as_object()?.get(kind) else {
            continue;
        };
        if entry.is_null() {
            continue;
        }
        for (key, value) in entry.as_object()? {
            let text = value.as_str()?;
            if !out.iter().any(|(k, _)| k == key) {
                out.push((key.clone(), text.to_owned()));
            }
        }
    }
    Some(out)
}

fn connect(args: &Parsed) -> Option<Outcome> {
    use std::io::IsTerminal;
    let kind = args.text("kind")?;
    let (page, looks_like, needs, scope) = guide(kind)?;
    // `plugins.effective_policy()` comes before any prompt, token read or
    // sign-in call.
    let policy = careerbrew_setup::plugins::effective_policy().ok()?;
    match policy.get("allowed_connectors") {
        None => {}
        Some(value) if value.is_null() => {}
        Some(value) => {
            let allowed = value
                .as_array()?
                .iter()
                .map(|item| item.as_str())
                .collect::<Option<Vec<_>>>()?;
            if !allowed.contains(&kind) {
                let list = repr_list(allowed.iter().copied())?;
                return served(
                    format!("connector {kind} is not allowed by plugin policy (allowed: {list})\n"),
                    3,
                );
            }
        }
    }
    let reference = args.text("ref").filter(|text| !text.is_empty());
    if kind == "outlook" && reference.is_none() && !args.flag("paste") {
        return None; // the device sign-in calls Microsoft
    }
    if std::io::stdin().is_terminal() || reference.is_some() {
        return None;
    }
    let defaults = plugin_defaults(kind)?;
    let default = |key: &str| {
        defaults
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .filter(|v| !v.is_empty())
    };
    let api = args
        .text("api")
        .filter(|v| !v.is_empty())
        .or(default("api"));
    let token_page = match default("token_page") {
        Some(page) => page,
        // An Enterprise host would come from `urllib.parse.urlsplit`.
        None if kind == "github" && api.is_some() => return None,
        None => page,
    };
    let mut out = format!(
        "1. Create a {kind} token: {token_page}\n   It looks like {looks_like}. Scope: {scope}.\n"
    );
    let has = |key: &str| -> bool {
        if key == "days" {
            return args.int("days").is_some_and(|days| days != 0) || default("days").is_some();
        }
        args.text(key).is_some_and(|v| !v.is_empty()) || default(key).is_some()
    };
    for need in needs {
        if !has(need) {
            let flag = need.replace('_', "-");
            let example = match *need {
                "base_url" => "https://your-site.atlassian.net",
                "email" => "you@example.com",
                _ => "your-login",
            };
            out.push_str(&format!(
                "missing --{flag} (fix: rerun with it, e.g. --{flag} {example})\n"
            ));
            return served(out, 2);
        }
    }
    out.push_str(
        "refusing to read a token from a pipe; run in your terminal, or pass --ref keychain:/op:/env:\n",
    );
    served(out, 3)
}

/// `wizard.slug`: None when Python would raise.
fn slug(company: &str) -> Option<String> {
    let lower = company.to_ascii_lowercase();
    let mut out = String::new();
    let mut dash = false;
    for c in lower.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
            dash = false;
        } else if !dash {
            out.push('-');
            dash = true;
        }
    }
    let s = out.trim_matches('-');
    let mut chars = s.chars();
    let first = chars.next()?;
    let ok = first.is_ascii_lowercase()
        && (2..=40).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    ok.then(|| s.to_owned())
}

/// True when `path` (absolute, not existing) is surely outside `root`.
fn outside_root(path: &Path, root: &Path) -> Option<bool> {
    let root = root.canonicalize().ok()?;
    let mut base = path.to_path_buf();
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    while !base.exists() {
        rest.push(base.file_name()?.to_owned());
        base = base.parent()?.to_path_buf();
    }
    let mut full: PathBuf = base.canonicalize().ok()?;
    for part in rest.iter().rev() {
        full.push(part);
    }
    Some(!full.starts_with(&root))
}

fn plugin_new(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let company = args.text("company")?;
    // `machine.role()` runs before `wizard.scaffold`.
    careerbrew_setup::machine::role().ok()?;
    if !company.is_ascii() {
        return None;
    }
    let tools: Vec<&str> = args
        .text("connect")
        .unwrap_or("")
        .split(',')
        .filter(|t| !t.is_empty())
        .collect();
    let message = match slug(company) {
        None => format!(
            "cannot make a plugin name from {}; use letters, digits, and dashes",
            repr(company)?
        ),
        Some(_) => {
            let bad: Vec<&str> = tools
                .iter()
                .copied()
                .filter(|t| !KINDS.contains(t))
                .collect();
            if bad.is_empty() {
                return None; // it creates the plugin
            }
            // The folder checks come first: only a new absolute `--dir`
            // outside the data root passes them for sure.
            let dir = Path::new(args.text("dir")?);
            if !dir.is_absolute() || dir.symlink_metadata().is_ok() {
                return None;
            }
            if !outside_root(&dir.join("careerbrew-plugin.yaml"), &ctx.root)? {
                return None;
            }
            format!(
                "unknown tools {}; choose from {}",
                repr_list(bad)?,
                repr_list(KINDS.iter().copied())?
            )
        }
    };
    super::rust04::error_row(ctx, "plugin.new", "pluginerror");
    Some(Outcome {
        stdout: format!("error: {message}\n"),
        stderr: String::new(),
        code: 2,
        emit_event: false,
    })
}
