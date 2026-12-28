//! Native CLI handlers owned by `rust-28c` (policy half, issue #388; see
//! `steps/mod.rs`).
//!
//! What each command serves:
//! - `connect`: the plugin policy check (`plugins.effective_policy`, the
//!   shared `careerbrew_setup::plugins::effective_policy`) runs first, as in
//!   Python, before any argument error. A denied connector, host, or
//!   secret backend stops before a token is resolved. With stdin not a
//!   terminal, a missing field prints the token
//!   guide and exits 2, and a run with no `--ref` prints the guide and the
//!   pipe refusal and exits 3. An explicit secret reference runs the
//!   who-am-I check over the bounded transport and saves only the reference.
//!   On a terminal it asks for each missing field and for the token, which
//!   goes to the Keychain once it passed. Connector defaults outside the
//!   plain configuration shape go to Python.
//! - `plugin new`: the two argument errors `wizard.scaffold` raises before
//!   it writes (a company name with no plugin name, unknown `--connect`
//!   tools), each a `PluginError`: `error: ...`, one `cli.error` row, exit 2.
//!   A run that creates the plugin is served by `rust28c_plugin.rs`.
//!
//! `machine ready` is served by `rust28c_ready.rs`.
use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;
use std::path::{Path, PathBuf};

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust28c_policy.rs`.
pub const COMMANDS: &[&str] = &["connect", "plugin.new"];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-28c_policy",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if name == "plugin.new" && ctx.plugins_present() && !ctx.root.join("plugins").is_dir() {
        return None;
    }
    let terms = ctx.say_terms()?;
    match name {
        "connect" => connect(args, ctx, &terms),
        "plugin.new" => {
            let out = plugin_new(args, ctx, &terms)?;
            if out.code == 0 {
                // The scaffold combines prior terms with the newly installed ones.
                return Some(out);
            }
            super::said(out, &terms, super::Said::One)
        }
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
pub(super) fn guide(kind: &str) -> Option<Guide> {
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
    if super::rust24::typed_line(text) && !text.contains(['\'', '"', '\\']) {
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

fn connect(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    use careerbrew_sources::{http, transport};
    use std::io::{ErrorKind, IsTerminal};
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
                args.accept(&["paste"]); // Nothing connects.
                let list = repr_list(allowed.iter().copied())?;
                args.accept(&["no_verify"]); // Nothing to verify.
                return served(
                    super::say_text(
                        &format!(
                            "connector {kind} is not allowed by plugin policy (allowed: {list})"
                        ),
                        terms,
                    ),
                    3,
                );
            }
        }
    }
    let reference = args.text("ref").filter(|text| !text.is_empty());
    if kind == "outlook" && reference.is_none() && !args.flag("paste") {
        return outlook_device(args, ctx, terms, &policy);
    }
    args.accept(&["paste"]); // Only the Outlook sign-in has a paste form.
    let interactive = std::io::stdin().is_terminal();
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
    let enterprise = (kind == "github")
        .then(|| http::parse_url(api?).ok())
        .flatten()
        .filter(|url| url.host != "api.github.com")
        .map(|url| format!("https://{}/settings/personal-access-tokens/new", url.host));
    let token_page = default("token_page")
        .or(enterprise.as_deref())
        .unwrap_or(page);
    let mut out = super::say_text(&format!("1. Create a {kind} token: {token_page}"), terms);
    out.push_str(&super::say_text(
        &format!("   It looks like {looks_like}. Scope: {scope}."),
        terms,
    ));
    let has = |key: &str| -> bool {
        if key == "days" {
            return args.int("days").is_some_and(|days| days != 0) || default("days").is_some();
        }
        args.text(key).is_some_and(|v| !v.is_empty()) || default(key).is_some()
    };
    // Once a prompt is shown the run is never handed over: Python would ask
    // again. So every check that could hand over runs before the first one.
    let asks = interactive && (reference.is_none() || needs.iter().any(|need| !has(need)));
    if asks {
        ready_to_ask(args, &policy, reference)?;
    }
    let mut answers = Vec::new();
    for need in needs {
        if !has(need) {
            if interactive {
                let prompt = format!("2. {}: ", need.replace('_', " "));
                let Some(answer) = ask(&mut out, &prompt) else {
                    return input_ended(out);
                };
                answers.push(((*need).to_owned(), Cfg::Text(answer.trim().to_owned())));
                continue;
            }
            let flag = need.replace('_', "-");
            let example = match *need {
                "base_url" => "https://your-site.atlassian.net",
                "email" => "you@example.com",
                _ => "your-login",
            };
            out.push_str(&super::say_text(
                &format!("missing --{flag} (fix: rerun with it, e.g. --{flag} {example})"),
                terms,
            ));
            args.accept(&["no_verify"]); // Nothing to verify.
            return served(out, 2);
        }
    }
    if reference.is_none() && !interactive {
        out.push_str(&super::say_text(
            "refusing to read a token from a pipe; run in your terminal, or pass --ref keychain:/op:/env:", terms,
        ));
        args.accept(&["no_verify"]); // Nothing to verify.
        return served(out, 3);
    }
    // The config Python builds, in its key order: flags win, then the
    // plugin's defaults; a falsy value is left out.
    let mut cfg: Vec<(String, Cfg)> = vec![("kind".into(), Cfg::Text(kind.into()))];
    for key in ["base_url", "email", "user", "api", "days"] {
        if key == "days" {
            match args.int("days") {
                Some(days) if days != 0 => cfg.push((key.into(), Cfg::Int(days))),
                _ => {
                    if let Some(text) = default(key) {
                        cfg.push((key.into(), Cfg::Text(text.into())));
                    }
                }
            }
            continue;
        }
        if let Some(text) = args.text(key).filter(|v| !v.is_empty()).or(default(key)) {
            cfg.push((key.into(), Cfg::Text(text.into())));
        }
    }
    cfg.extend(answers);
    // A new token never travels in the clear. A saved `http://` connector is
    // read as before.
    if (asks || !args.flag("no_verify")) && cfg.iter().any(clear_text_address) {
        out.push_str(&super::say_text(HTTPS_ONLY, terms));
        args.accept(&["no_verify"]); // Nothing to verify.
        return served(out, 1);
    }
    let Some(reference) = reference else {
        let prompt = format!("3. Paste the {kind} token (input hidden): ");
        flush(&mut out);
        let typed = rpassword::prompt_password(prompt);
        // The rest of a pasted text must not reach the shell.
        drop_typed_ahead();
        let token = match typed {
            Ok(token) => token,
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::UnexpectedEof | ErrorKind::Interrupted
                ) =>
            {
                super::rust04::error_row(ctx, "connect", "eoferror");
                return input_ended(out);
            }
            Err(error) => {
                out.push_str(&super::say_text(
                    &format!("error: the hidden input could not be read ({error}), so nothing was saved (fix: run it in your terminal)"),
                    terms,
                ));
                return failed(out);
            }
        };
        // An empty answer must not replace a saved token. Python saves it.
        if token.trim().is_empty() {
            out.push_str(&super::say_text("no token typed, nothing was saved", terms));
            args.accept(&["no_verify"]); // Nothing to verify.
            return served(out, 1);
        }
        let done = check_and_save(
            args,
            ctx,
            terms,
            &policy,
            kind,
            cfg,
            token.trim(),
            None,
            &mut out,
        );
        return done.or_else(|| unreadable_answer(terms, kind, out));
    };
    // Check policy before resolving a reference. A denied backend never runs.
    let Some(backend) = backend_of(reference) else {
        out.push_str(&super::say_text(LITERAL_SECRET, terms));
        args.accept(&["no_verify"]); // Nothing to verify.
        super::rust04::error_row(ctx, "connect", "secreterror");
        return failed(out);
    };
    if let Some(refused) = backend_refused(&policy, backend)? {
        out.push_str(&super::say_text(&refused, terms));
        args.accept(&["no_verify"]); // Nothing to verify.
        super::rust04::error_row(ctx, "connect", "secreterror");
        return failed(out);
    }
    let no_verify = args.flag("no_verify");
    if !no_verify && transport::Transport::from_env().requires_proxy_handoff() {
        return None;
    }
    let token = match transport::secret(reference) {
        Ok(token) => token,
        Err(error) if error.class == "MissingSecretError" => {
            super::rust10::work::emit(
                ctx,
                "secret.missing",
                &[("source_kind", super::rust10::work::quote(backend))],
            );
            super::rust04::error_row(ctx, "connect", "missingsecreterror");
            out.push_str(&super::say_text(
                &format!("error: {}", error.message),
                terms,
            ));
            return failed(out);
        }
        // The password program could not run or did not answer.
        Err(error) => {
            let fix = match error.class {
                "OSError" | "TimeoutError" => {
                    " (fix: install or unlock the password program, then run connect again)"
                }
                _ => "",
            };
            super::rust04::error_row(ctx, "connect", &error.class.to_ascii_lowercase());
            out.push_str(&super::say_text(
                &format!("error: {}, so nothing was saved{fix}", error.message),
                terms,
            ));
            return failed(out);
        }
    };
    let done = check_and_save(
        args,
        ctx,
        terms,
        &policy,
        kind,
        cfg,
        &token,
        Some((reference, backend)),
        &mut out,
    );
    match done {
        None if asks => unreadable_answer(terms, kind, out),
        done => done,
    }
}

/// The who-am-I check, then the save. With no `reference` the token was
/// typed, and it goes to the Keychain once it passed.
#[allow(clippy::too_many_arguments)]
fn check_and_save(
    args: &Parsed,
    ctx: &Ctx,
    terms: &[String],
    policy: &serde_json::Value,
    kind: &str,
    mut cfg: Vec<(String, Cfg)>,
    token: &str,
    reference: Option<(&str, &str)>,
    out: &mut String,
) -> Option<Outcome> {
    let no_verify = args.flag("no_verify");
    if !no_verify {
        let fixtures = std::env::var("CAREERBREW_HTTP_FIXTURES")
            .ok()
            .filter(|v| !v.is_empty());
        let allowed = careerbrew_sources::allowed_hosts().ok()?;
        let lookup = |key: &str| {
            cfg.iter()
                .find(|(k, _)| k == key)
                .and_then(|(_, v)| match v {
                    Cfg::Text(text) => Some(text.clone()),
                    Cfg::Int(_) => None,
                })
        };
        let Some(check) = verify(
            kind,
            &lookup,
            token,
            fixtures.as_deref().map(Path::new),
            allowed.as_deref(),
        ) else {
            return unreadable_answer(terms, kind, std::mem::take(out));
        };
        let prefix = if check.ok { "ok    " } else { "FAIL  " };
        out.push_str(&super::say_text(
            &format!("{prefix}{}", check.message),
            terms,
        ));
        if !check.ok {
            return served(std::mem::take(out), 1);
        }
        if let Some(base) = check.base_url {
            match cfg.iter_mut().find(|(k, _)| k == "base_url") {
                Some(pair) => pair.1 = Cfg::Text(base),
                None => cfg.push(("base_url".into(), Cfg::Text(base))),
            }
        }
    }
    let typed = reference.is_none();
    let (reference, backend) = match reference {
        Some((reference, backend)) => (reference.to_owned(), backend),
        None => {
            // `secrets.store_keychain`: the policy first, then the write.
            if let Some(refused) = backend_refused(policy, "keychain")? {
                out.push_str(&super::say_text(&refused, terms));
                super::rust04::error_row(ctx, "connect", "secreterror");
                return failed(std::mem::take(out));
            }
            let service = format!("careerbrew.{kind}");
            if let Err(error) = careerbrew_sources::transport::store_keychain(&service, token) {
                out.push_str(&super::say_text(
                    &format!("error: {}", error.message),
                    terms,
                ));
                super::rust04::error_row(ctx, "connect", &error.class.to_ascii_lowercase());
                return failed(std::mem::take(out));
            }
            (format!("keychain:{service}"), "keychain")
        }
    };
    cfg.push(("token".into(), Cfg::Text(reference.clone())));
    if let Err(why) = save_connector(kind, cfg) {
        let kept = if typed {
            format!("the token is in the Keychain ({reference}), but ")
        } else {
            String::new()
        };
        out.push_str(&super::say_text(
            &format!("error: {kept}the settings were not saved: {why} (fix that, then run connect again)"),
            terms,
        ));
        super::rust04::error_row(ctx, "connect", "oserror");
        return failed(std::mem::take(out));
    }
    out.push_str(&super::say_text(
        &format!(
            "connector {kind} saved with secret reference {backend} (no token stored in files)"
        ),
        terms,
    ));
    served(std::mem::take(out), 0)
}

fn failed(stdout: String) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 2,
        emit_event: false,
    })
}

fn backend_of(reference: &str) -> Option<&'static str> {
    ["keychain", "op", "env"]
        .into_iter()
        .find(|kind| match *kind {
            "op" => reference.starts_with("op://"),
            _ => reference
                .split_once(':')
                .is_some_and(|(prefix, _)| prefix == *kind),
        })
}

/// The line `secrets._check_policy` raises for a backend the policy leaves
/// out, or `Some(None)` for an allowed one.
fn backend_refused(policy: &serde_json::Value, backend: &str) -> Option<Option<String>> {
    let Some(allowed) = policy
        .get("secret_backends")
        .filter(|value| !value.is_null())
    else {
        return Some(None);
    };
    let allowed = allowed
        .as_array()?
        .iter()
        .map(serde_json::Value::as_str)
        .collect::<Option<Vec<_>>>()?;
    if allowed.contains(&backend) {
        return Some(None);
    }
    let list = repr_list(allowed.iter().copied())?;
    Some(Some(format!(
        "error: secret backend {backend} is not allowed by plugin policy (allowed: {list})"
    )))
}

/// Everything that could hand a prompted run over, decided before a prompt.
fn ready_to_ask(args: &Parsed, policy: &serde_json::Value, reference: Option<&str>) -> Option<()> {
    if !super::unowned::utf8_stdout() {
        return None;
    }
    connectors_file()?;
    // A literal value is refused after the questions, as Python does it.
    if let Some(backend) = reference.map_or(Some("keychain"), backend_of) {
        backend_refused(policy, backend)?;
    }
    if !args.flag("no_verify") {
        if careerbrew_sources::transport::Transport::from_env().requires_proxy_handoff() {
            return None;
        }
        careerbrew_sources::allowed_hosts().ok()?;
    }
    Some(())
}

/// Show what is buffered now, so it is read before a prompt waits.
fn flush(out: &mut String) {
    use std::io::Write;
    print!("{out}");
    // A closed terminal shows nothing either way.
    let _ = std::io::stdout().flush();
    out.clear();
}

/// `input(prompt)`: None when the input ends.
fn ask(out: &mut String, prompt: &str) -> Option<String> {
    out.push_str(prompt);
    flush(out);
    let mut line = String::new();
    match std::io::stdin().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line),
    }
}

/// `secrets.backend_of` for a reference that is a value.
const LITERAL_SECRET: &str = "error: a secret must be a reference (keychain:<service>, op://vault/item/field, or env:NAME), never a literal value";

/// What a new connection says for a plain HTTP address (ledger row `connect`).
const HTTPS_ONLY: &str = "connect needs an https:// address, so nothing was saved (fix: run connect again with the https:// address, at the prompt or as --base-url or --api).";

/// True for an address with no `https://` that is not surely this machine's
/// `http://`: one that does not parse counts too.
fn clear_text_address((key, value): &(String, Cfg)) -> bool {
    let Cfg::Text(text) = value else {
        return false;
    };
    matches!(key.as_str(), "base_url" | "api")
        && !text
            .trim_start()
            .to_ascii_lowercase()
            .starts_with("https://")
        && !careerbrew_sources::http::parse_url(text).is_ok_and(|url| {
            url.scheme == "http" && matches!(url.host.as_str(), "127.0.0.1" | "localhost" | "::1")
        })
}

/// Drop what was typed or pasted after the hidden line.
fn drop_typed_ahead() {
    use std::os::fd::AsRawFd;
    if let Ok(terminal) = std::fs::File::open("/dev/tty") {
        // SAFETY: the descriptor is open for this call.
        unsafe { libc::tcflush(terminal.as_raw_fd(), libc::TCIFLUSH) };
    }
}

fn input_ended(mut stdout: String) -> Option<Outcome> {
    stdout.push_str("\nerror: the input ended, so nothing was saved\n");
    served(stdout, 1)
}

/// A web page, broken JSON or an address that is not one.
fn unreadable_answer(terms: &[String], kind: &str, mut stdout: String) -> Option<Outcome> {
    stdout.push_str(&super::say_text(
        &format!("FAIL  {kind} gave an answer careerbrew cannot read, so nothing was saved (fix: check the address, then run connect again)"),
        terms,
    ));
    served(stdout, 1)
}

fn outlook_device(
    args: &Parsed,
    ctx: &Ctx,
    terms: &[String],
    policy: &serde_json::Value,
) -> Option<Outcome> {
    use careerbrew_setup::oauth;
    use careerbrew_sources::{allowed_hosts, http, transport};
    use std::io::{IsTerminal, Write};

    let cfg = careerbrew_live::settings(&ctx.root).ok()?;
    let defaults = plugin_defaults("outlook")?;
    let default = |key| {
        defaults
            .iter()
            .find(|(name, _)| name == key)
            .map_or("", |(_, value)| value)
    };
    let (client, tenant) = oauth::settings(
        args.text("client_id").unwrap_or_default(),
        args.text("tenant").unwrap_or_default(),
        cfg["outlook_client_id"].as_str().unwrap_or_default(),
        cfg["outlook_tenant"].as_str().unwrap_or_default(),
        default("client_id"),
        default("tenant"),
    );
    let say = |text: &str| super::say_text(text, terms);
    if client.is_empty() {
        let out = say("outlook sign-in needs your company's approved app registration (its client ID). Fix: careerbrew config set outlook_client_id <client-id> (a company plugin can set connector_defaults.outlook.client_id).")
            + &say("A manual token instead: careerbrew connect outlook --paste (only a token your admin issued or allows; it expires after about an hour).");
        args.accept(&["no_verify"]); // Nothing to verify.
        return served(out, 2);
    }
    if ctx.owner_in_web_app() {
        return served(say("Outlook sign-in waits for you to type a code: run `careerbrew connect outlook` in your terminal"), 3);
    }
    let transport = transport::Transport::from_env();
    // A pipe can only display a recorded prompt in a marked test home.
    if !std::io::stdout().is_terminal() {
        if !ctx.test_owner() {
            args.accept(&["no_verify"]); // Nothing to verify.
            return served(say("Outlook sign-in shows a one-time code: run `careerbrew connect outlook` in your own terminal"), 3);
        }
        if !matches!(transport, transport::Transport::Recorded(_)) {
            return None;
        }
    }
    if !policy["secret_backends"].is_null()
        && !policy["secret_backends"]
            .as_array()?
            .iter()
            .any(|backend| backend == "keychain")
    {
        return None;
    }
    if transport.requires_proxy_handoff() {
        return None;
    }
    let allowed = allowed_hosts().ok()?;
    let fail = |error: careerbrew_sources::SourceError| {
        let message = match error.class {
            "URLError" | "OSError" | "TimeoutError" | "HTTPError" => format!(
                "outlook: could not reach Microsoft sign-in ({}) (fix: check your network and VPN)",
                error.class
            ),
            _ => error.message,
        };
        args.accept(&["no_verify"]); // Nothing to verify.
        served(say(&format!("FAIL  {message}")), 1)
    };
    let scope = guide("outlook")?.3;
    let flow =
        match transport::outlook_device_start(&transport, &client, &tenant, allowed.as_deref()) {
            Ok(flow) => flow,
            Err(error) => return fail(error),
        };
    let verified_uri = http::parse_url(&flow.verification_uri).is_ok_and(|url| {
        url.scheme == "https"
            && ["microsoft.com", "microsoftonline.com", "aka.ms"]
                .iter()
                .any(|host| url.host == *host || url.host.ends_with(&format!(".{host}")))
    });
    if !verified_uri
        || flow.user_code.len() > 64
        || !flow
            .user_code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        args.accept(&["no_verify"]); // Nothing to verify.
        return served(
            say("FAIL  outlook: Microsoft returned an invalid device code prompt"),
            1,
        );
    }
    let prompt = say(&format!("1. Open {} and enter the code {}", flow.verification_uri, flow.user_code))
        + &say(&format!("2. Sign in with your work account and accept read-only access ({scope}). careerbrew waits here for up to {} minutes.", flow.expires.as_secs() / 60));
    if std::io::stdout()
        .write_all(prompt.as_bytes())
        .and_then(|()| std::io::stdout().flush())
        .is_err()
    {
        args.accept(&["no_verify"]); // Nothing to verify.
        return served(String::new(), 1);
    }
    let tokens = match transport::outlook_device_poll(
        &transport,
        &client,
        &tenant,
        flow,
        allowed.as_deref(),
    ) {
        Ok(tokens) => tokens,
        Err(error) => return fail(error),
    };
    let mut connector = vec![
        ("kind".into(), Cfg::Text("outlook".into())),
        ("auth".into(), Cfg::Text("device".into())),
        ("client_id".into(), Cfg::Text(client)),
        ("tenant".into(), Cfg::Text(tenant)),
    ];
    let api = args
        .text("api")
        .filter(|text| !text.is_empty())
        .unwrap_or(default("api"));
    if !api.is_empty() {
        connector.push(("api".into(), Cfg::Text(api.into())));
    }
    if let Some(days) = args.int("days").filter(|days| *days != 0) {
        connector.push(("days".into(), Cfg::Int(days)));
    } else if !default("days").is_empty() {
        connector.push(("days".into(), Cfg::Text(default("days").into())));
    }
    let mut out = String::new();
    if !args.flag("no_verify") {
        let fixtures =
            std::env::var_os("CAREERBREW_HTTP_FIXTURES").filter(|value| !value.is_empty());
        let lookup = |key: &str| (key == "api" && !api.is_empty()).then(|| api.to_owned());
        let Some(check) = verify(
            "outlook",
            &lookup,
            &tokens.access,
            fixtures.as_deref().map(Path::new),
            allowed.as_deref(),
        ) else {
            return served(say("FAIL  outlook: could not verify the new sign-in"), 1);
        };
        out.push_str(&say(&format!(
            "{}{}",
            if check.ok { "ok    " } else { "FAIL  " },
            check.message
        )));
        if !check.ok {
            return served(out, 1);
        }
    }
    const SERVICE: &str = "careerbrew.outlook.refresh";
    if let Err(error) = transport::store_keychain(SERVICE, &tokens.refresh) {
        super::rust04::error_row(ctx, "connect", "secreterror");
        out.push_str(&say(&format!("error: {}", error.message)));
        return Some(Outcome {
            stdout: out,
            stderr: String::new(),
            code: 2,
            emit_event: false,
        });
    }
    connector.push(("token".into(), Cfg::Text(format!("keychain:{SERVICE}"))));
    if oauth::write_reconnect(false).is_err() || save_connector("outlook", connector).is_err() {
        out.push_str(&say(
            "error: could not save the Outlook connection after storing the refresh token",
        ));
        return served(out, 2);
    }
    out.push_str(&say(
        "connector outlook saved with secret reference keychain (no token stored in files)",
    ));
    out.push_str(&say("careerbrew refreshes the sign-in before each read; if Microsoft ends it, Setup and Today show one step: Reconnect Outlook."));
    served(out, 0)
}

/// One connector config value.
enum Cfg {
    Text(String),
    Int(i64),
}

/// False when `work/connectors.yaml` is no file or has a shape only Python
/// reads.
fn connectors_file() -> Option<()> {
    use careerbrew_vault::canon::Canon;
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = vault.store();
    let path = vault.root.join("work").join("connectors.yaml");
    match std::fs::symlink_metadata(&path) {
        Ok(meta) if meta.file_type().is_file() => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(()),
        _ => return None,
    }
    let Canon::Map(top) = store.read_yaml(&path, Canon::Map(Vec::new()), false).ok()? else {
        return None;
    };
    top.iter()
        .find(|(key, _)| matches!(key, Canon::Str(key) if key == "connectors"))
        .is_none_or(|(_, items)| {
            matches!(items, Canon::List(items) if items.iter().all(|item| matches!(item, Canon::Map(_))))
        })
        .then_some(())
}

/// `_save_connector`: drop the old entry of this kind, append the new one,
/// and write `work/connectors.yaml` with `store.write_yaml`. Err says why
/// nothing was written.
fn save_connector(kind: &str, cfg: Vec<(String, Cfg)>) -> Result<(), String> {
    use careerbrew_vault::canon::Canon;
    const SHAPE: &str = "work/connectors.yaml is not a file careerbrew can rewrite";
    let vault = careerbrew_vault::transfer::Context::from_env()
        .map_err(|error| format!("the data folder cannot be opened: {}", error.message))?;
    let store = vault.store();
    let path = vault.root.join("work").join("connectors.yaml");
    match std::fs::symlink_metadata(&path) {
        Ok(meta) if meta.file_type().is_file() => {}
        Ok(_) => return Err(SHAPE.to_owned()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.to_string()),
    }
    let empty = || {
        Canon::Map(vec![(
            Canon::Str("connectors".into()),
            Canon::List(Vec::new()),
        )])
    };
    let _lock = careerbrew_vault::lock::acquire_parent(&path).map_err(|error| error.to_string())?;
    let data = store
        .read_yaml(&path, empty(), true)
        .map_err(store_reason)?;
    let Canon::Map(mut top) = data else {
        return Err(SHAPE.to_owned());
    };
    let entry = Canon::Map(
        cfg.into_iter()
            .map(|(key, value)| {
                let value = match value {
                    Cfg::Text(text) => Canon::Str(text),
                    Cfg::Int(number) => Canon::Int(number.into()),
                };
                (Canon::Str(key), value)
            })
            .collect(),
    );
    let at = top
        .iter()
        .position(|(key, _)| matches!(key, Canon::Str(key) if key == "connectors"));
    let mut kept = Vec::new();
    if let Some(at) = at {
        let Canon::List(items) = &top[at].1 else {
            return Err(SHAPE.to_owned());
        };
        for item in items {
            let Canon::Map(pairs) = item else {
                return Err(SHAPE.to_owned());
            };
            let same = pairs.iter().any(|(k, v)| {
                matches!((k, v), (Canon::Str(k), Canon::Str(v)) if k == "kind" && v == kind)
            });
            if !same {
                kept.push(item.clone());
            }
        }
    }
    kept.push(entry);
    match at {
        Some(at) => top[at].1 = Canon::List(kept),
        None => top.push((Canon::Str("connectors".into()), Canon::List(kept))),
    }
    if store.encryption_enabled() {
        careerbrew_vault::synthetic::key_for_data(&vault.root, &vault.key_file, true)
            .map_err(store_reason)?;
    }
    std::fs::create_dir_all(path.parent().ok_or(SHAPE)?).map_err(|error| error.to_string())?;
    // `store.write_yaml` is `yaml.safe_dump(data, sort_keys=False,
    // allow_unicode=True)`: the PyYAML port, not the vault's own writer.
    let text = crate::pyyaml::safe_dump(&Canon::Map(top)).ok_or(SHAPE)?;
    store.write_text(&path, &text).map_err(store_reason)?;
    Ok(())
}

/// A failed store call, in words.
fn store_reason(error: careerbrew_vault::atomic::StoreError) -> String {
    use careerbrew_vault::atomic::StoreError;
    match error {
        StoreError::NoKey => "the data key is missing".to_owned(),
        StoreError::Vault => "the data key does not open this file".to_owned(),
        StoreError::Utf8 => "the file is not UTF-8 text".to_owned(),
        StoreError::Codec(what) => what.to_owned(),
        StoreError::Io(error) => error.to_string(),
    }
}

/// `connectors.verify`'s answer.
struct Check {
    ok: bool,
    message: String,
    base_url: Option<String>,
}

/// How one recorded GET ended, as Python's `http_json` reads a fixture.
enum Got {
    Json(serde_json::Value),
    Http(i64),
    Connector(String),
    Os(&'static str),
}

/// `connectors.http_json` in fixture mode: the host check, then
/// `<fixtures>/<netloc>/<path key>.json`. None for anything Python would
/// raise outside `verify`'s handlers (a JSON error) or read another way.
fn get(url: &str, fixtures: &Path, allowed: Option<&[String]>) -> Option<Got> {
    let (scheme, rest) = url.split_once("://")?;
    if !matches!(scheme, "http" | "https") {
        return None;
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let netloc = &rest[..end];
    if netloc.is_empty()
        || netloc.contains(['@', '[', ']', '%', '\\'])
        || !netloc.is_ascii()
        || netloc
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
        return None;
    }
    let host = match netloc.split_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => host,
        Some(_) => return None,
        None => netloc,
    }
    .to_ascii_lowercase();
    if !careerbrew_sources::http::host_allowed(&host, allowed) {
        return Some(Got::Connector(format!(
            "host {host} is not in the plugin policy allowed_hosts"
        )));
    }
    let tail = &rest[end..];
    let path = &tail[..tail.find(['?', '#']).unwrap_or(tail.len())];
    if !path.is_ascii() {
        return None;
    }
    // `re.sub(r"[^A-Za-z0-9_.-]+", "_", path.strip("/")) or "root"`
    let mut key = String::new();
    let mut run = false;
    for c in path.trim_matches('/').chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
            key.push(c);
            run = false;
        } else if !run {
            key.push('_');
            run = true;
        }
    }
    if key.is_empty() {
        key = "root".into();
    }
    let file = fixtures.join(netloc).join(format!("{key}.json"));
    let bytes = match std::fs::read(&file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Some(Got::Os("FileNotFoundError"))
        }
        Err(_) => return None,
    };
    let text = String::from_utf8(bytes).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    if let Some(map) = value.as_object() {
        if let Some(status) = map.get("__status") {
            // `int(...)` of a plain JSON integer in the HTTP range only.
            let code = status.as_i64().filter(|c| (100..=599).contains(c))?;
            return Some(Got::Http(code));
        }
    }
    Some(Got::Json(value))
}

fn check(ok: bool, message: String) -> Check {
    Check {
        ok,
        message,
        base_url: None,
    }
}

/// The `login` or `name` value Python formats, or `fallback` when missing.
fn name_in(
    map: Option<&serde_json::Map<String, serde_json::Value>>,
    key: &str,
    fallback: &str,
) -> Option<String> {
    match map.and_then(|m| m.get(key)) {
        None => Some(fallback.to_owned()),
        Some(serde_json::Value::String(text))
            if text.is_ascii() || super::unowned::utf8_stdout() =>
        {
            Some(text.clone())
        }
        Some(_) => None,
    }
}

/// `connectors.verify(cfg, token)` over recorded fixtures or a bounded read. None when Python
/// would raise or print a value this port does not format.
fn verify(
    kind: &str,
    cfg: &dyn Fn(&str) -> Option<String>,
    token: &str,
    fixtures: Option<&Path>,
    allowed: Option<&[String]>,
) -> Option<Check> {
    use careerbrew_sources::transport::Transport;
    use std::time::Duration;
    let auth = match kind {
        "jira" => {
            careerbrew_sources::connectors::jira_auth(&cfg("email").unwrap_or_default(), token)
        }
        "pagerduty" => format!("Token token={token}"),
        _ => format!("Bearer {token}"),
    };
    let mut headers = vec![("Authorization", auth)];
    if kind == "pagerduty" {
        headers.push(("Accept", "application/vnd.pagerduty+json;version=2".into()));
    }
    let fetch = |url: &str, headers: &[(&str, String)]| {
        if let Some(fixtures) = fixtures {
            return get(url, fixtures, allowed);
        }
        let transport = Transport::Network { deadline: None }.within(Duration::from_secs(30));
        Some(match transport.get_json(url, headers, allowed) {
            Ok(value) => Got::Json(value),
            Err(error) if error.http_error_status().is_some() => {
                Got::Http(i64::from(error.status?))
            }
            Err(error) if error.class == "ConnectorError" => Got::Connector(error.message),
            Err(error) if error.class == "TimeoutError" => Got::Os("TimeoutError"),
            Err(error) if matches!(error.class, "OSError" | "URLError") => Got::Os("URLError"),
            Err(_) => return None,
        })
    };
    let api = |default: &str| {
        cfg("api")
            .unwrap_or_else(|| default.to_owned())
            .trim_end_matches('/')
            .to_owned()
    };
    // Err(got): a failure `verify`'s outer handlers turn into a message.
    let outcome: Result<Check, Got> = match kind {
        "jira" => {
            let base = cfg("base_url")?.trim_end_matches('/').to_owned();
            match fetch(&format!("{base}/rest/api/3/myself"), &headers)? {
                Got::Json(_) => {
                    return Some(Check {
                        ok: true,
                        message: "jira: token works on the site URL".into(),
                        base_url: Some(base),
                    })
                }
                Got::Http(401 | 403) => {}
                other => return outer(kind, other),
            }
            let cloud = match fetch(&format!("{base}/_edge/tenant_info"), &[])? {
                Got::Json(value) => match value.as_object()?.get("cloudId") {
                    None | Some(serde_json::Value::Null) => None,
                    Some(serde_json::Value::String(id)) if id.is_empty() => None,
                    Some(serde_json::Value::String(id)) if id.is_ascii() => Some(id.clone()),
                    Some(_) => return None,
                },
                _ => None,
            };
            if let Some(cloud) = cloud {
                let gateway = format!("https://api.atlassian.com/ex/jira/{cloud}");
                match fetch(&format!("{gateway}/rest/api/3/myself"), &headers)? {
                    Got::Json(_) => return Some(Check {
                        ok: true,
                        message:
                            "jira: scoped token works through the API gateway; base_url set to it"
                                .into(),
                        base_url: Some(gateway),
                    }),
                    Got::Http(_) => {}
                    other => return outer(kind, other),
                }
            }
            Ok(check(
                false,
                format!(
                    "jira rejected the token on /rest/api/3/myself (fix: check the email is your Atlassian login, create a new token at {}, and paste it whole)",
                    guide("jira")?.0
                ),
            ))
        }
        "github" => match fetch(&format!("{}/user", api("https://api.github.com")), &headers)? {
            Got::Json(me) => {
                let login = name_in(Some(me.as_object()?), "login", "your account")?;
                Ok(check(true, format!("github: token works for {login}")))
            }
            other => Err(other),
        },
        "outlook" => match fetch(
            &format!("{}/me", api("https://graph.microsoft.com/v1.0")),
            &headers,
        )? {
            Got::Json(_) => Ok(check(
                true,
                "outlook: token works on Microsoft Graph /me".into(),
            )),
            other => Err(other),
        },
        "pagerduty" => match fetch(
            &format!("{}/users/me", api("https://api.pagerduty.com")),
            &headers,
        )? {
            Got::Json(me) => {
                // `(me.get('user') or {}).get('name', 'your user')`
                let user = match me.as_object()?.get("user") {
                    None | Some(serde_json::Value::Null) => None,
                    Some(serde_json::Value::Object(user)) if user.is_empty() => None,
                    Some(serde_json::Value::Object(user)) => Some(user),
                    Some(_) => return None,
                };
                let name = name_in(user, "name", "your user")?;
                Ok(check(true, format!("pagerduty: token works for {name}")))
            }
            other => Err(other),
        },
        _ => Ok(check(
            true,
            format!("{kind}: no check endpoint; the first `careerbrew work collect` tests it"),
        )),
    };
    match outcome {
        Ok(answer) => Some(answer),
        Err(got) => outer(kind, got),
    }
}

/// `verify`'s outer `except` arms.
fn outer(kind: &str, got: Got) -> Option<Check> {
    let message = match got {
        Got::Json(_) => return None,
        Got::Http(code) => format!(
            "{kind} rejected the token ({code}) (fix: create a new one at {})",
            guide(kind)?.0
        ),
        Got::Connector(text) => format!(
            "{text} (fix: for a host the plugin's owner approved, add it to the plugin's allowed_hosts, then careerbrew plugin refresh)"
        ),
        Got::Os(class) => format!(
            "{kind}: could not reach the server ({class}) (fix: check the URL and your VPN, or pass --no-verify)"
        ),
    };
    Some(check(false, message))
}

/// `wizard.slug`: None when Python would raise.
pub(super) fn slug(company: &str) -> Option<String> {
    let lower = company.to_lowercase();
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
pub(super) fn outside_root(path: &Path, root: &Path) -> Option<bool> {
    Some(!resolved(path)?.starts_with(root.canonicalize().ok()?))
}

/// The real path of `path`: the part that exists resolved, the rest kept.
pub(super) fn resolved(path: &Path) -> Option<PathBuf> {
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
    Some(full)
}

fn plugin_new(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    // One line: the name goes into the terms file and the manifest.
    let company = args.text("company")?.replace("\r\n", " ");
    let company = company.replace(['\t', '\r', '\n'], " ");
    let company = company.as_str();
    // `machine.role()` runs before `wizard.scaffold`.
    careerbrew_setup::machine::role().ok()?;
    if !super::rust24::typed_line(company) {
        return None;
    }
    let tools: Vec<&str> = args
        .text("connect")
        .unwrap_or("")
        .split(',')
        .filter(|t| !t.is_empty())
        .collect();
    // The folder that the wizard would fill, when it already holds a file.
    let home = std::env::var("HOME").ok().filter(|h| !h.is_empty());
    let full = slug(company)
        .and_then(|name| match args.text("dir") {
            Some(dir) => crate::events::expand_user(dir, home),
            None => Some(format!("{}/careerbrew-plugins/careerbrew-{name}", home?)),
        })
        .filter(|dir| std::fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_some()))
        // Python spells `././x/` as `x`: only `.` itself keeps its dot.
        .map(|dir| {
            let mut short = dir.as_str();
            while let Some(rest) = short
                .strip_prefix("./")
                .filter(|rest| !rest.starts_with('/'))
            {
                short = rest;
            }
            let short = short.trim_end_matches('/');
            if short.is_empty() {
                dir
            } else {
                short.to_owned()
            }
        });
    let message = match slug(company) {
        // Python looks at the folder before the tool names.
        Some(_) if full.is_some() => {
            let text = full?;
            let dir = Path::new(&text);
            // Python prints its own spelling of the path.
            if text.chars().any(char::is_control)
                || dir.components().collect::<std::path::PathBuf>().as_os_str() != dir.as_os_str()
                || !outside_root(&dir.join("careerbrew-plugin.yaml"), &ctx.root)?
            {
                return None;
            }
            format!("{text} is not empty (fix: choose --dir or remove it)")
        }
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
                return super::rust28c_plugin::plugin_new(args, ctx, company, &tools, terms);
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
    args.accept(&["no_prompt"]); // An error asks nothing.
    super::rust04::error_row(ctx, "plugin.new", "pluginerror");
    Some(Outcome {
        stdout: format!("error: {message}\n"),
        stderr: String::new(),
        code: 2,
        emit_event: false,
    })
}
