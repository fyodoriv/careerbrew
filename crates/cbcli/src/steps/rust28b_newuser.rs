//! Native `machine new-user` (`cli.cmd_machine_new_user`,
//! `machine.new_user`, `runs.machine_new_user`, `report.finish`; issue #452).
//!
//! It serves the usual run of a second person on a corporate machine with
//! one company plugin: the plugin is installed already, or `--plugin` names
//! a local folder and no plugin is installed yet (`plugin_install::prepare`
//! and `apply`, as `plugin add` does). Then, in Python's order: the role
//! becomes corporate (`careerbrew_setup::machine::set_role`), the profile
//! gets the name and the employer when they are placeholders, the git
//! repos under `--repos` become `work/sources.yaml`, the plugin's tools
//! become this person's connectors in `work/connectors.yaml`, and the
//! readiness rows (`machine_facts::readiness`) end the run with its step
//! lines or its run page. Every printed line and summary field is redacted
//! with the terms Python reads once the profile is written.
//!
//! It refuses (exit 64, Python runs it) when:
//! - no plugin is installed and no `--plugin` folder can be installed
//!   natively (a git URL, a second plugin, a lock that is not empty), or
//!   more than one plugin is installed;
//! - `git config` cannot run or prints text that is not UTF-8 (since
//!   rust-29n an empty email prints Python's `ValueError` line natively,
//!   after the `--plugin` install, as `no_email` shows);
//! - the repository search uses a special root spelling, a path is not
//!   UTF-8 or a folder under it cannot be listed;
//! - the manifest's policy, `allowed_connectors` or `connector_defaults`
//!   has a shape Python would read another way, or a tool name holds a dot
//!   or a character that is not printable ASCII;
//! - `work/connectors.yaml` or `profile.yaml` is not a map, a stored
//!   connector is not a map, or a value would not dump as PyYAML dumps it;
//! - a prepared plugin's `settings_defaults` sets more than the ladder and
//!   the level, `out/reports` holds a folder or a link when the role
//!   changes, a run page reads differently (`unowned::summaries`), or the
//!   clock or zone could differ from Python's.
//!
//! Once writes start, a later failure stops locally.
use super::super::machine_facts;
use super::super::plugin_install;
use super::super::rust28c_policy::guide;
use super::super::rust28c_ready::pages_on;
use super::super::unowned::{
    canon_int, emit_fields, html_esc, json_int, ok, printable, reports_folder, review_clock_ok,
    shown_root, summaries, PAGE_CSS,
};
use super::super::Ctx;
use crate::args::Parsed;
use crate::registry::Json;
use crate::Outcome;
use careerbrew_setup::serde_json::{json, Value};
use careerbrew_setup::value;
use careerbrew_vault::canon::Canon;
use std::path::{Path, PathBuf};

const RUN: &str = "machine-new-user";
const TITLE: &str = "Set up on this corporate machine";
const AGAIN: &str = "careerbrew machine ready";
const COMMANDS: [&str; 2] = ["careerbrew machine new-user", "careerbrew machine ready"];
const KEEP_PER_RUN: usize = 20;
/// `runs.BUG_REPORT`.
const BUG_LABEL: &str = "If careerbrew misbehaves, report it from here only if company policy allows, after `careerbrew privacy scan --file <draft>` passes (this clone is pull-only); else report it or open a PR from your personal machine";

/// `runs.BUG_REPORT.command`: `gh issue create -R {REPO}`, with `REPO` read
/// from the checkout's package root (`careerbrew.REPO`), so the project's
/// address lives in one file.
fn bug_command() -> Option<String> {
    let init = super::super::unowned::repo_root()?
        .join("src")
        .join("careerbrew")
        .join("__init__.py");
    let text = std::fs::read_to_string(init).ok()?;
    let slug = text
        .lines()
        .find_map(|line| line.strip_prefix("REPO = \"")?.strip_suffix('"'))?;
    let plain = !slug.is_empty()
        && slug
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b));
    plain.then(|| format!("gh issue create -R {slug}"))
}

fn s(text: &str) -> Canon {
    Canon::Str(text.to_owned())
}

/// Python's `d[key] = value`: replaced in place, or added at the end.
fn put(pairs: &mut Vec<(Canon, Canon)>, key: &str, value: Canon) {
    match pairs
        .iter_mut()
        .find(|(k, _)| matches!(k, Canon::Str(have) if have == key))
    {
        Some(slot) => slot.1 = value,
        None => pairs.push((s(key), value)),
    }
}

fn get<'a>(pairs: &'a [(Canon, Canon)], key: &str) -> Option<&'a Canon> {
    pairs
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(have) if have == key))
        .map(|(_, v)| v)
}

/// Python's truth value of a JSON-like value.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
        Value::String(t) => !t.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
    }
}

/// The spelling retained by Python's `Path` for a repository search root.
fn repos_path(path: &str) -> Option<PathBuf> {
    if path.contains('\0') || (path.starts_with("//") && !path.starts_with("///")) {
        return None;
    }
    let normalized: PathBuf = Path::new(path)
        .components()
        .filter(|part| *part != std::path::Component::CurDir)
        .collect();
    Some(if normalized.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        normalized
    })
}

/// `cli._git_config(key)`: `git config --get key`, stripped; None when git
/// cannot run or prints text that is not UTF-8.
fn git_config(key: &str) -> Option<String> {
    let out = std::process::Command::new("git")
        .args(["config", "--get", key])
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    Some(
        text.trim_matches(careerbrew_policy::text::is_space)
            .to_owned(),
    )
}

/// An option's text, with an empty one read as missing (Python's `or`).
fn opt<'a>(args: &'a Parsed, name: &str) -> Option<&'a str> {
    args.text(name).filter(|t| !t.is_empty())
}

/// `machine.find_repos(root)`: the folder itself and two levels below; None
/// when a folder cannot be listed or a name is not UTF-8.
fn find_repos(root: &Path) -> Option<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut frontier = vec![root.to_path_buf()];
    for _ in 0..3 {
        let mut next = Vec::new();
        for dir in frontier {
            if dir.join(".git").exists() {
                out.push(dir);
                continue;
            }
            if !dir.is_dir() {
                continue;
            }
            let mut kids = Vec::new();
            for entry in std::fs::read_dir(&dir).ok()? {
                let path = entry.ok()?.path();
                let name = path.file_name()?.to_str()?.to_owned();
                if path.is_dir() && !name.starts_with('.') {
                    kids.push(if dir == Path::new(".") {
                        path.strip_prefix(".").ok()?.to_path_buf()
                    } else {
                        path
                    });
                }
            }
            kids.sort();
            next.extend(kids);
        }
        frontier = next;
    }
    Some(out)
}

/// A tool name this port prints as Python does.
fn tool_ok(tool: &str) -> bool {
    !tool.is_empty() && !tool.contains('.') && tool.bytes().all(|b| (b' '..=b'~').contains(&b))
}

/// `list(pol.get("allowed_connectors") or (manifest.get("connector_defaults")
/// or {}).keys())`; None for a shape Python reads another way.
fn tools_of(manifest: &Value) -> Option<Vec<String>> {
    let pol = match manifest.get("policy") {
        None => json!({}),
        Some(v) if !truthy(v) => json!({}),
        Some(v @ Value::Object(_)) => v.clone(),
        Some(_) => return None,
    };
    let tools: Vec<String> = match pol.get("allowed_connectors") {
        Some(v) if truthy(v) => v
            .as_array()?
            .iter()
            .map(|t| t.as_str().map(str::to_owned))
            .collect::<Option<_>>()?,
        _ => match manifest.get("connector_defaults") {
            None => Vec::new(),
            Some(v) if !truthy(v) => Vec::new(),
            // The manifest map is read sorted; Python keeps the file's
            // order, so more than one key is left to Python.
            Some(Value::Object(map)) if map.len() == 1 => map.keys().cloned().collect(),
            Some(_) => return None,
        },
    };
    tools.iter().all(|t| tool_ok(t)).then_some(tools)
}

/// `connectors.plugin_defaults(tool)` for one plugin, without `token_page`;
/// None for a shape Python reads another way.
fn defaults_of(manifest: &Value, tool: &str) -> Option<Vec<(String, Value)>> {
    let all = match manifest.get("connector_defaults") {
        None => return Some(Vec::new()),
        Some(v) if !truthy(v) => return Some(Vec::new()),
        Some(Value::Object(map)) => map,
        Some(_) => return None,
    };
    match all.get(tool) {
        None => Some(Vec::new()),
        Some(v) if !truthy(v) => Some(Vec::new()),
        Some(Value::Object(map)) => {
            let kept: Vec<(String, Value)> = map
                .iter()
                .filter(|(k, _)| k.as_str() != "token_page")
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            // Read sorted (see `tools_of`): one key keeps Python's order.
            (kept.len() <= 1).then_some(kept)
        }
        Some(_) => None,
    }
}

/// Python's `repr` of a list of plain strings, or None when a string needs
/// escapes `repr` would add.
fn py_list(items: &[String]) -> Option<String> {
    let mut out = Vec::new();
    for item in items {
        if item.contains('\'')
            || item.contains('\\')
            || item.chars().any(|c| !(' '..='~').contains(&c))
        {
            return None;
        }
        out.push(format!("'{item}'"));
    }
    Some(format!("[{}]", out.join(", ")))
}

/// `machine.yaml` as `set_role("corporate")` writes it: `{**info(), "role":
/// "corporate", "label": info().get("label") or "corporate"}`; None for a
/// file or label Python could read another way.
fn machine_yaml(store: &careerbrew_vault::store::Store, ctx: &Ctx) -> Option<String> {
    let path = ctx.root.join("machine.yaml");
    let mut pairs = match store.read_yaml(&path, Canon::Map(Vec::new()), false).ok()? {
        Canon::Map(pairs) => pairs,
        Canon::Null => Vec::new(),
        _ => return None,
    };
    let label = match get(&pairs, "label") {
        None | Some(Canon::Null) => s("corporate"),
        Some(Canon::Str(text)) if text.is_empty() => s("corporate"),
        Some(value @ Canon::Str(_)) => value.clone(),
        Some(_) => return None,
    };
    put(&mut pairs, "role", s("corporate"));
    put(&mut pairs, "label", label);
    crate::pyyaml::safe_dump(&Canon::Map(pairs))
}

/// One `report.Item`.
struct Item {
    id: String,
    label: String,
    evidence: String,
    why: String,
    command: String,
}

fn item(id: &str, label: String, command: &str) -> Item {
    Item {
        id: id.to_owned(),
        label,
        evidence: String::new(),
        why: String::new(),
        command: command.to_owned(),
    }
}

fn item_html(it: &Item, kind: &str) -> String {
    let mut out = format!("<li>{}", html_esc(&it.label));
    if !it.evidence.is_empty() {
        out.push_str(&format!(
            "<div class=\"muted small\">{}</div>",
            html_esc(&it.evidence)
        ));
    }
    if !it.why.is_empty() {
        out.push_str(&format!(
            "<div><span class=\"muted\">Why:</span> {}</div>",
            html_esc(&it.why)
        ));
    }
    if !it.command.is_empty() {
        let label = match kind {
            "done" => "Ran",
            "blockers" => "Fix",
            _ => "Run",
        };
        out.push_str(&format!(
            "<div class=\"fix\"><b>{label}:</b> <code>{}</code></div>",
            html_esc(&it.command)
        ));
    }
    out.push_str("</li>");
    out
}

fn section_html(title: &str, kind: &str, items: &[Item], empty: &str) -> String {
    let tag = if kind == "next" { "ol" } else { "ul" };
    let body = if items.is_empty() {
        format!("<p class=\"empty\">{}</p>", html_esc(empty))
    } else {
        let inner: String = items.iter().map(|it| item_html(it, kind)).collect();
        format!("<{tag} class=\"items\">{inner}</{tag}>")
    };
    format!(
        "<section class=\"{kind}\" aria-labelledby=\"h-{kind}\"><h2 id=\"h-{kind}\">{} <span class=\"count\">({})</span></h2>{body}</section>",
        html_esc(title),
        items.len()
    )
}

struct Run {
    at: String,
    id: String,
    headline: String,
    counts: Vec<(&'static str, usize)>,
    done: Vec<Item>,
    blockers: Vec<Item>,
    next: Vec<Item>,
}

impl Run {
    fn status(&self) -> &'static str {
        if self.blockers.is_empty() {
            "ok"
        } else {
            "blocked"
        }
    }
}

/// `report.render` for `runs.machine_new_user`.
fn page(run: &Run, when: &str) -> String {
    let verdict = if run.blockers.is_empty() {
        "OK: nothing blocks"
    } else {
        "Blocked: fix the blockers first"
    };
    let kpis: String = run
        .counts
        .iter()
        .map(|(k, v)| format!("<li><b>{v}</b>{}</li>", html_esc(&k.replace('_', " "))))
        .collect();
    let commands: String = COMMANDS
        .iter()
        .map(|c| format!("<li><code>{}</code></li>", html_esc(c)))
        .collect();
    let mut out = String::new();
    out.push_str("<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">");
    out.push_str(&format!(
        "<title>{TITLE}</title><style>{PAGE_CSS}</style></head><body><main>"
    ));
    out.push_str(&format!(
        "<h1>{TITLE}</h1><p class=\"muted small\">{} \u{b7} run <code>{}</code></p>",
        html_esc(when),
        html_esc(&run.id)
    ));
    out.push_str(&format!(
        "<p class=\"status status-{}\" role=\"status\"><strong>Verdict:</strong> {verdict}</p>",
        run.status()
    ));
    out.push_str(&format!(
        "<p class=\"headline\">{}</p>",
        html_esc(&run.headline)
    ));
    out.push_str(&format!(
        "<p class=\"small jump\"><a href=\"#h-blockers\">Blockers ({})</a> \u{b7} <a href=\"#h-next\">Next ({})</a> \u{b7} <a href=\"#h-done\">Done ({})</a></p>",
        run.blockers.len(),
        run.next.len(),
        run.done.len()
    ));
    out.push_str(&format!("<ul class=\"kpis\">{kpis}</ul>"));
    out.push_str(&section_html(
        "Blockers",
        "blockers",
        &run.blockers,
        "No blockers.",
    ));
    out.push_str(&section_html(
        "Next",
        "next",
        &run.next,
        "Nothing to do next.",
    ));
    out.push_str(&section_html(
        "Done",
        "done",
        &run.done,
        "Nothing finished in this run.",
    ));
    out.push_str(&format!("<section class=\"commands\" aria-labelledby=\"h-commands\"><h2 id=\"h-commands\">Commands run</h2><ul class=\"items\">{commands}</ul></section>"));
    out.push_str(&format!(
        "<footer><p>Holds your own data. It stays on this machine: open it with <code>careerbrew open --report latest</code>; do not publish it.</p><p>Agents: <code>careerbrew report latest --json</code> gives the counts, ids, statuses, and commands, with no page text. careerbrew {}.</p></footer>",
        html_esc(crate::events::version())
    ));
    out.push_str("</main></body></html>");
    out
}

/// `report._clean`: whitespace folded, redacted, cut to 300 characters.
fn clean(text: &str, terms: &[String]) -> Json {
    let joined = text.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
    let red = careerbrew_policy::outputs::redact(&joined, terms);
    Json::Str(red.chars().take(300).collect())
}

/// `{f: _clean(item.f) for f in fields}` with the keys sorted.
fn item_json(it: &Item, kind: &str, terms: &[String]) -> Json {
    let mut pairs = vec![("command".to_owned(), clean(&it.command, terms))];
    if kind == "done" {
        pairs.push(("evidence".to_owned(), clean(&it.evidence, terms)));
    }
    pairs.push(("id".to_owned(), clean(&it.id, terms)));
    pairs.push(("label".to_owned(), clean(&it.label, terms)));
    if kind == "blockers" {
        pairs.push(("why".to_owned(), clean(&it.why, terms)));
    }
    Json::Object(pairs)
}

/// `json.dumps({**summary(r, page), "seq": seq}, indent=1, sort_keys=True)`.
fn summary(run: &Run, page: &str, seq: i64, terms: &[String]) -> String {
    let mut counts: Vec<(String, Json)> = run
        .counts
        .iter()
        .map(|(k, v)| ((*k).to_owned(), json_int(*v)))
        .collect();
    counts.sort_by(|a, b| a.0.cmp(&b.0));
    let items = |list: &[Item], kind: &str| {
        Json::Array(list.iter().map(|it| item_json(it, kind, terms)).collect())
    };
    crate::render::py_dumps(&Json::Object(vec![
        ("at".into(), Json::Str(run.at.clone())),
        ("blockers".into(), items(&run.blockers, "blockers")),
        (
            "commands".into(),
            Json::Array(COMMANDS.iter().map(|c| clean(c, terms)).collect()),
        ),
        ("counts".into(), Json::Object(counts)),
        ("done".into(), items(&run.done, "done")),
        ("headline".into(), clean(&run.headline, terms)),
        ("id".into(), Json::Str(run.id.clone())),
        ("next".into(), items(&run.next, "next")),
        ("page".into(), Json::Str(page.into())),
        ("personal".into(), Json::Bool(true)),
        ("run".into(), Json::Str(RUN.into())),
        ("seq".into(), Json::Number(seq.to_string())),
        ("status".into(), Json::Str(run.status().into())),
        ("title".into(), clean(TITLE, terms)),
    ]))
}

/// The company plugin: its lock name and manifest, and a folder still to
/// install when `--plugin` names one and none is installed.
struct Company {
    name: String,
    manifest: Value,
    install: Option<plugin_install::Prepared>,
}

fn company(
    args: &Parsed,
    ctx: &Ctx,
    installed: &[careerbrew_setup::plugins::Installed],
) -> Option<Company> {
    if let Some(first) = installed.first() {
        return Some(Company {
            name: first.name.clone(),
            manifest: first.manifest.clone(),
            install: None,
        });
    }
    let source = opt(args, "plugin")?;
    let local = crate::events::expand_user(source, std::env::var("HOME").ok())?;
    let local = std::env::current_dir().ok()?.join(local);
    let prepared = if local.is_dir() {
        plugin_install::prepare(ctx, local.to_str()?, false)?
    } else {
        super::super::plugin_git::prepare_new_user(ctx, source)?
    };
    // Defaults can affect report mode or clock settings before setup.
    if let Some(Value::Object(defaults)) = prepared.manifest.get("settings_defaults") {
        if defaults
            .keys()
            .any(|key| key != "ladder" && key != "target_level")
        {
            return None;
        }
    }
    Some(Company {
        name: prepared.name.clone(),
        manifest: prepared.manifest.clone(),
        install: Some(prepared),
    })
}

/// rust-29n: no email (`--email` empty and `git config` has none). Python
/// installs the `--plugin` folder, reads the name and the plugin terms,
/// then `new_user` raises its `ValueError`; `say` prints it redacted with
/// the terms read after the install.
fn no_email(ctx: &Ctx, company: &Company) -> Option<Outcome> {
    if let Some(prepared) = &company.install {
        prepared.apply(ctx)?;
    }
    let plugins = machine_facts::plugins()?;
    careerbrew_setup::redaction::plugin_terms(&plugins, 1)?;
    let terms = machine_facts::terms_for(ctx, &plugins)?;
    let line = careerbrew_policy::outputs::redact(
        "error: no email: set it with `git config --global user.email you@company.example` or pass --email",
        &terms,
    );
    let message = line.strip_prefix("error: ")?;
    Some(super::super::rust14::cli_error(
        ctx,
        "machine.new-user",
        "valueerror",
        message,
    ))
}

/// Runs `machine new-user` natively; None hands it over to Python.
pub(super) fn run(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let mut writing = false;
    run_checked(args, ctx, &mut writing).or_else(|| {
        writing.then(|| {
            super::super::rust14::cli_error(
                ctx,
                "machine.new-user",
                "oserror",
                "could not finish new-user setup; check the profile, plugin and data files before retrying",
            )
        })
    })
}

fn run_checked(args: &Parsed, ctx: &Ctx, writing: &mut bool) -> Option<Outcome> {
    if !review_clock_ok() {
        return None;
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    let settings = match store
        .read_yaml(
            &ctx.root.join("settings.yaml"),
            Canon::Map(Vec::new()),
            false,
        )
        .ok()?
    {
        Canon::Null => json!({}),
        value @ Canon::Map(_) => value::from_canon(&value),
        _ => return None,
    };
    let pages = pages_on(&settings)?;
    let root_text = shown_root(ctx)?;
    let bug = bug_command()?;

    // Every input is read and checked before the first write.
    let installed = machine_facts::plugins()?;
    if installed.is_empty() && opt(args, "plugin").is_none() {
        if opt(args, "email").is_none() {
            git_config("user.email")?;
        }
        if opt(args, "name").is_none() {
            git_config("user.name")?;
        }
        return ctx.python_error(
            "machine.new-user",
            "valueerror",
            "install the company plugin first: careerbrew plugin add <its git URL or folder>",
        );
    }
    let company = company(args, ctx, &installed)?;
    let email = match opt(args, "email") {
        Some(text) => text.to_owned(),
        None => git_config("user.email")?,
    };
    if email.is_empty() {
        if opt(args, "name").is_none() {
            git_config("user.name")?;
        }
        *writing = company.install.is_some();
        return no_email(ctx, &company);
    }
    machine_facts::readiness(ctx)?;
    if let Some(prepared) = &company.install {
        let plugin = careerbrew_setup::plugins::Installed {
            name: prepared.name.clone(),
            root: prepared.source.clone(),
            entry: json!({"origin": format!("plugin:{}", prepared.name)}),
            manifest: prepared.manifest.clone(),
        };
        machine_facts::ladders(ctx, &[plugin])?;
    }
    let name = match opt(args, "name") {
        Some(text) => text.to_owned(),
        None => {
            let found = git_config("user.name")?;
            if found.is_empty() {
                "Your Name".to_owned()
            } else {
                found
            }
        }
    };
    let github_user = opt(args, "github_user").unwrap_or("").to_owned();
    let repos_arg = args.text("repos").unwrap_or("~/apps");
    let repos_root = crate::events::expand_user(repos_arg, std::env::var("HOME").ok())?;
    let repos = find_repos(&repos_path(&repos_root)?)?;
    let repo_texts: Vec<String> = repos
        .iter()
        .map(|p| p.to_str().map(str::to_owned))
        .collect::<Option<_>>()?;
    let tools = tools_of(&company.manifest)?;
    let prefix = format!(
        "careerbrew.p-{}",
        &careerbrew_vault::helpers::digest(&[s(&company.name)]).ok()?[..6]
    );
    let mut conns = Vec::new();
    let mut todo = Vec::new();
    for tool in &tools {
        let mut c = vec![
            (s("kind"), s(tool)),
            (s("token"), s(&format!("keychain:{prefix}.{tool}"))),
        ];
        for (k, v) in defaults_of(&company.manifest, tool)? {
            put(&mut c, &k, value::to_canon(&v));
        }
        if tool == "jira" {
            put(&mut c, "email", s(&email));
        }
        if tool == "github" && !github_user.is_empty() {
            put(&mut c, "user", s(&github_user));
        }
        conns.push(Canon::Map(c));
        todo.push(format!("careerbrew secret set {prefix}.{tool}"));
    }
    let conn_path = ctx.root.join("work").join("connectors.yaml");
    let mut conn_data = match store
        .read_yaml(&conn_path, Canon::Map(Vec::new()), false)
        .ok()?
    {
        Canon::Map(pairs) if !pairs.is_empty() => pairs,
        Canon::Map(_) | Canon::Null => vec![(s("connectors"), Canon::List(Vec::new()))],
        _ => return None,
    };
    let old: Vec<Canon> = match get(&conn_data, "connectors") {
        None => Vec::new(),
        Some(Canon::List(items)) => items.clone(),
        Some(_) => return None,
    };
    let mut kept_conns = Vec::new();
    for c in old {
        let Canon::Map(pairs) = &c else {
            return None;
        };
        match get(pairs, "kind") {
            None | Some(Canon::Null) => kept_conns.push(c.clone()),
            Some(Canon::Str(kind)) => {
                if !tools.iter().any(|t| t == kind) {
                    kept_conns.push(c.clone());
                }
            }
            Some(Canon::List(_) | Canon::Map(_)) => return None,
            Some(_) => kept_conns.push(c.clone()),
        }
    }
    kept_conns.extend(conns);
    put(&mut conn_data, "connectors", Canon::List(kept_conns));
    let conn_text = crate::pyyaml::safe_dump(&Canon::Map(conn_data))?;
    let sources = Canon::Map(vec![(
        s("sources"),
        Canon::List(
            repo_texts
                .iter()
                .map(|path| {
                    Canon::Map(vec![
                        (s("kind"), s("git")),
                        (s("path"), s(path)),
                        (s("authors"), Canon::List(vec![s(&email)])),
                    ])
                })
                .collect(),
        ),
    )]);
    let sources_text = crate::pyyaml::safe_dump(&sources)?;
    let corporate = careerbrew_setup::machine::role().ok()? == "corporate";
    let transition = if corporate {
        None
    } else {
        match super::super::rust07::corporate_transition(ctx, &store)? {
            Ok(plan) => Some((plan, machine_yaml(&store, ctx)?)),
            Err(message) => return ctx.python_error("machine.new-user", "roleerror", &message),
        }
    };

    let prof_path = ctx.root.join("profile.yaml");
    let read_profile = || match store
        .read_yaml(&prof_path, Canon::Map(Vec::new()), false)
        .ok()?
    {
        Canon::Map(pairs) => Some(pairs),
        Canon::Null => Some(Vec::new()),
        _ => None,
    };
    let mut prof = read_profile()?;

    // Once writes start, a failure must not replay setup in Python.
    *writing = true;
    if let Some(prepared) = &company.install {
        prepared.apply(ctx)?;
    }
    // `machine.plugin_terms()` once the plugin is installed.
    let employer = match opt(args, "employer") {
        Some(text) => text.to_owned(),
        None => careerbrew_setup::redaction::plugin_terms(&machine_facts::plugins()?, 1)?
            .into_iter()
            .next()
            .unwrap_or_default(),
    };
    if let Some((plan, text)) = transition {
        plan.apply(&ctx.root, &store)?;
        store
            .write_text(&ctx.root.join("machine.yaml"), &text)
            .ok()?;
        prof = read_profile()?;
    }
    let placeholder = |v: Option<&Canon>, word: &str| match v {
        None | Some(Canon::Null) => true,
        Some(Canon::Str(t)) => t.is_empty() || t == word,
        Some(_) => false,
    };
    if placeholder(get(&prof, "name"), "Your Name") {
        put(&mut prof, "name", s(&name));
    }
    if placeholder(get(&prof, "employer"), "Your Employer") {
        put(&mut prof, "employer", s(&employer));
    }
    let prof_text = crate::pyyaml::safe_dump(&Canon::Map(prof))?;
    store.write_text(&prof_path, &prof_text).ok()?;
    std::fs::create_dir_all(ctx.root.join("work")).ok()?;
    store
        .write_text(&ctx.root.join("work").join("sources.yaml"), &sources_text)
        .ok()?;
    store.write_text(&conn_path, &conn_text).ok()?;

    // `machine.readiness()` and the redaction terms, read after the writes.
    let facts = machine_facts::readiness(ctx)?;
    let plugins = machine_facts::plugins()?;
    let terms = machine_facts::terms_for(ctx, &plugins)?;
    let mut rows = careerbrew_setup::machine::readiness_rows(&facts);
    let levels = value::strings(facts.get("active_levels"));
    let levels_text = py_list(&levels)?;
    for row in &mut rows {
        let check = row.get("check").and_then(Value::as_str).unwrap_or("");
        if check.starts_with("target_level '") && row.get("fix").and_then(Value::as_str) != Some("")
        {
            row["fix"] = Value::String(format!(
                "set target_level with `careerbrew data edit settings.yaml` to one of {levels_text}"
            ));
        }
    }
    rows.extend(machine_facts::native_problem());
    let mut checks = Vec::new();
    for row in &rows {
        checks.push((
            row.get("ok").and_then(Value::as_bool)?,
            row.get("check").and_then(Value::as_str)?.to_owned(),
            row.get("fix").and_then(Value::as_str)?.to_owned(),
        ));
    }
    let total = checks.len();
    let bad = checks.iter().filter(|(good, _, _)| !good).count();
    let joined = if tools.is_empty() {
        "none".to_owned()
    } else {
        tools.join(", ")
    };
    let say = |text: &str| format!("{}\n", careerbrew_policy::outputs::redact(text, &terms));
    let code = i32::from(bad > 0);
    let _ = std::fs::set_permissions(
        &ctx.root,
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    );

    if !pages {
        let mut lines = say(&format!(
            "set up for you with plugin {}: {} git repo(s) as evidence sources, connectors {joined}",
            company.name,
            repos.len()
        ));
        for cmd in &todo {
            lines.push_str(&say(&format!("  type your token: {cmd}")));
        }
        for (_, check, fix) in checks.iter().filter(|(good, _, _)| !good) {
            lines.push_str(&say(&format!("FAIL  {check}  -> {fix}")));
        }
        lines.push_str(&say(&format!(
            "corporate readiness: {}/{total}",
            total - bad
        )));
        lines.push_str(&say(&format!("{BUG_LABEL}: `{bug}`")));
        return ok(printable(lines)?, code);
    }

    // `runs.machine_new_user`.
    let mut done = vec![Item {
        evidence: format!(
            "{} git repo(s) as evidence sources, connectors {joined}",
            repos.len()
        ),
        ..item(
            "setup",
            format!("Set up for you with plugin {}", company.name),
            "careerbrew machine new-user",
        )
    }];
    let mut blockers = Vec::new();
    let mut fixes = Vec::new();
    for (n, (good, check, fix)) in checks.iter().enumerate() {
        let id = format!("check-{}", n + 1);
        if *good {
            done.push(item(&id, check.clone(), ""));
        } else {
            blockers.push(Item {
                why: "this check failed".to_owned(),
                ..item(&id, check.clone(), fix)
            });
            if !fix.is_empty() {
                fixes.push(item(&id, format!("Fix: {check}"), fix));
            }
        }
    }
    let mut next: Vec<Item> = todo
        .iter()
        .map(|cmd| {
            let tool = cmd.rsplit('.').next().unwrap_or("");
            let place = guide(tool)
                .map(|g| format!(": create it at {} (it looks like {})", g.0, g.1))
                .unwrap_or_default();
            item(
                &format!("token-{tool}"),
                format!("Type your {tool} token in your terminal{place}"),
                cmd,
            )
        })
        .collect();
    next.extend(fixes);
    next.push(item(
        "again",
        if blockers.is_empty() {
            "Run it again next week"
        } else {
            "Run it again after the fixes"
        }
        .to_owned(),
        AGAIN,
    ));
    next.push(item("report-bug", BUG_LABEL.to_owned(), &bug));
    let passed = total - bad;
    let headline = format!(
        "{} git repo(s) as evidence sources, {} connector(s), {} token(s) to type; corporate readiness: {passed}/{total}",
        repos.len(),
        tools.len(),
        todo.len()
    );

    // `report.finish`: the earlier pages are read after the role change
    // cleared them.
    let kept = summaries(&reports_folder(ctx))?;
    let now = careerbrew_feed::now();
    let at = now.format("%Y-%m-%dT%H:%M:%S%:z").to_string();
    let digits: String = at[..19].chars().filter(char::is_ascii_digit).collect();
    if digits.len() != 14 {
        return None;
    }
    let reports = reports_folder(ctx);
    let seq = 1 + kept.iter().map(|s| s.seq).max().unwrap_or(0).max(0);
    let base = format!("{RUN}-{}-{}", &digits[..8], &digits[8..14]);
    let prefix_id = format!("{base}-");
    let same = kept.iter().any(|s| {
        s.get("id")
            .and_then(Json::as_str)
            .is_some_and(|id| id == base || id.starts_with(&prefix_id))
    });
    let id = if same || reports.join(format!("{base}.html")).exists() {
        format!("{base}-{seq}")
    } else {
        base
    };
    let page_path = format!("{root_text}/out/reports/{id}.html");
    let run = Run {
        at,
        id,
        headline,
        counts: vec![
            ("repos", repos.len()),
            ("connectors", tools.len()),
            ("tokens_to_type", todo.len()),
            ("checks", total),
            ("passed", passed),
            ("failed", bad),
        ],
        done,
        blockers,
        next,
    };
    let when = format!(
        "{} {}, {}",
        now.format("%a %b"),
        now.format("%-d"),
        now.format("%H:%M")
    );
    let html = page(&run, &when);
    let data = summary(&run, &page_path, seq, &terms);
    std::fs::create_dir_all(&reports).ok()?;
    std::fs::write(reports.join(format!("{}.html", run.id)), &html).ok()?;
    std::fs::write(reports.join(format!("{}.json", run.id)), &data).ok()?;
    std::fs::write(reports.join("latest.html"), &html).ok()?;
    std::fs::write(reports.join("latest.json"), &data).ok()?;
    for old in kept
        .iter()
        .filter(|s| s.get("run").and_then(Json::as_str) == Some(RUN))
        .skip(KEEP_PER_RUN - 1)
    {
        if let Some(old_id) = old.get("id").and_then(Json::as_str) {
            let _ = std::fs::remove_file(reports.join(format!("{old_id}.json")));
            let _ = std::fs::remove_file(reports.join(format!("{old_id}.html")));
        }
    }
    let status = run.status();
    emit_fields(
        &ctx.root,
        "report.write",
        &[
            ("command", s(RUN)),
            ("status", s(status)),
            ("done", canon_int(run.done.len())),
            ("blockers", canon_int(run.blockers.len())),
            ("next", canon_int(run.next.len())),
        ],
    );
    let first = run
        .next
        .first()
        .filter(|it| !it.command.is_empty())
        .map(|it| format!("; next: {}", it.command))
        .unwrap_or_default();
    let mut stdout = say(&format!("page: {page_path}"));
    stdout.push_str(&say(&format!(
        "{RUN}: {status}: {}; {} done, {} blocker(s), {} next action(s){first} (agents: careerbrew report latest --json)",
        run.headline,
        run.done.len(),
        run.blockers.len(),
        run.next.len()
    )));
    ok(printable(stdout)?, code)
}
