//! Native `plugin new` that creates the plugin (`cli.cmd_plugin_new`, step
//! `rust-28c`, issue #452). The argument errors are served by
//! `rust28c_policy.rs`, which calls `plugin_new` here once the name and the
//! tools pass.
//!
//! It ports `wizard.new` for the usual first run: `wizard.scaffold` (the
//! plugin folder, the ladder copied from `generic-swe`, the terms file, the
//! manifest with its policy and `git init`), `plugins.add` of that local
//! folder (the copy under `plugins/`, `settings.yaml`'s ladder default, the
//! lock entry and the `plugin.add` row), `wizard.write_user_connectors`
//! (`work/connectors.yaml`), the token commands with no prompt, then the
//! step lines and the run page of `runs.plugin_new` (`report.finish`).
//!
//! Once the plugin is installed its terms file names the company, so every
//! printed line and every summary field goes through `privacy.redact` with
//! that term (`careerbrew_policy::outputs::redact`); the page itself is not
//! redacted, as in Python.
//!
//! A prior terms-only plugin keeps its lock entry and contributes terms.
//! Python handles other plugin resources and policy. The scaffold refuses when:
//! - a token prompt could run (stdin is a terminal and no `--no-prompt`);
//! - an option or a path is not plain printable ASCII, or the company name
//!   has a control character;
//! - the plugin folder already exists, is relative, or sits in the data
//!   root, or an install folder or an agent command fragment already exists;
//! - `settings.yaml` holds a value PyYAML could write back differently, a
//!   non-text ladder, or a `run_pages` or `timezone` the crates read
//!   differently;
//! - an earlier run page reads differently natively (`unowned::summaries`),
//!   or the clock could differ from Python's.
use super::rust28c_policy::{guide, outside_root, slug};
use super::unowned::{
    canon_int, emit_fields, html_esc, json_int, ok, printable, repo_root, reports_folder,
    review_clock_ok, shown_root, summaries, PAGE_CSS,
};
use super::Ctx;
use crate::args::Parsed;
use crate::handover::blame;
use crate::registry::Json;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use std::path::{Path, PathBuf};

const KEEP_PER_RUN: usize = 20;
const RUN: &str = "plugin-new";
const TERMS_FIELD: &str = "sensitive_terms";
const TITLE: &str = "New company plugin";
const POLICY_LINE: &str =
    "policy: local model only, no export off this machine, agents may not read business data";

/// `wizard.WORK_HOSTS`.
const WORK_HOSTS: &[&str] = &[
    "api.github.com",
    "slack.com",
    "www.googleapis.com",
    "api.zoom.us",
    "graph.microsoft.com",
    "login.microsoftonline.com",
    "outlook.office365.com",
    "api.fastmail.com",
    "fastmail.com",
    "calendar.google.com",
    "icloud.com",
    "proton.me",
];

/// `wizard.TOOL_HOSTS`.
fn tool_hosts(tool: &str) -> &'static [&'static str] {
    match tool {
        "slack" => &["slack.com"],
        "gdocs" => &["www.googleapis.com"],
        "zoom" => &["api.zoom.us"],
        "outlook" => &["graph.microsoft.com", "login.microsoftonline.com"],
        _ => &[],
    }
}

/// Printable ASCII with no control character.
fn plain(text: &str) -> bool {
    text.bytes().all(|b| (b' '..=b'~').contains(&b))
}

/// True when `pathlib.Path` prints `path` unchanged.
fn plain_path(path: &str) -> bool {
    path.starts_with('/')
        && plain(path)
        && !(path.contains("//")
            || path.contains("/./")
            || path.contains("/../")
            || path.ends_with("/.")
            || path.ends_with("/..")
            || (path.len() > 1 && path.ends_with('/')))
}

fn s(text: &str) -> Canon {
    Canon::Str(text.to_owned())
}

fn map(pairs: Vec<(&str, Canon)>) -> Canon {
    Canon::Map(pairs.into_iter().map(|(k, v)| (s(k), v)).collect())
}

fn list(items: &[String]) -> Canon {
    Canon::List(items.iter().map(|t| s(t)).collect())
}

/// The host `re.sub(r"^https?://([^/]+).*$", r"\1", value)` leaves.
fn host_of(value: &str) -> String {
    let rest = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"));
    match rest {
        Some(rest) => {
            let host = rest.split('/').next().unwrap_or("");
            if host.is_empty() {
                value.to_owned()
            } else {
                host.to_owned()
            }
        }
        None => value.to_owned(),
    }
}

/// `privacy._read_terms` of the text written to `sensitive-terms.txt`.
fn terms_of(text: &str) -> Vec<String> {
    careerbrew_setup::redaction::term_lines(text, 3)
}

/// `report._clean`: whitespace folded, redacted, cut to 300 characters.
fn clean(text: &str, terms: &[String]) -> Json {
    let joined = text.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
    let red = careerbrew_policy::outputs::redact(&joined, terms);
    Json::Str(red.chars().take(300).collect())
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
    counts: [(&'static str, usize); 2],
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

/// `report.render` for `runs.plugin_new`.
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
    out.push_str("<section class=\"commands\" aria-labelledby=\"h-commands\"><h2 id=\"h-commands\">Commands run</h2><ul class=\"items\"><li><code>careerbrew plugin new</code></li></ul></section>");
    out.push_str(&format!(
        "<footer><p>Holds your own data. It stays on this machine: open it with <code>careerbrew open --report latest</code>; do not publish it.</p><p>Agents: <code>careerbrew report latest --json</code> gives the counts, ids, statuses, and commands, with no page text. careerbrew {}.</p></footer>",
        html_esc(crate::events::version())
    ));
    out.push_str("</main></body></html>");
    out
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
            Json::Array(vec![clean("careerbrew plugin new", terms)]),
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

/// `report.enabled()` over a settings map: `run_pages` (default on) and a
/// `timezone` Python and the crates read alike; None refuses.
fn pages_on(settings: &[(Canon, Canon)]) -> Option<bool> {
    let get = |key: &str| {
        settings
            .iter()
            .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
            .map(|(_, v)| v)
    };
    let pages = match get("run_pages") {
        None => true,
        Some(Canon::Bool(on)) => *on,
        Some(_) => return None,
    };
    match get("timezone") {
        None | Some(Canon::Null) => {}
        Some(Canon::Str(name)) => {
            if !name.is_empty() && careerbrew_feed::local_zone().name() != name {
                return None;
            }
        }
        Some(_) => return None,
    }
    Some(pages)
}

fn absent(path: &Path) -> bool {
    matches!(std::fs::symlink_metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

/// Copies the scaffolded plugin folder as `shutil.copytree(src, dest,
/// symlinks=True, ignore=ignore_patterns(".git"))` does for plain files and
/// folders; None for anything else.
fn copy_plain(from: &Path, to: &Path) -> Option<()> {
    std::fs::create_dir(to).ok()?;
    for entry in std::fs::read_dir(from).ok()? {
        let entry = entry.ok()?;
        if entry.file_name() == ".git" {
            continue;
        }
        let kind = entry.file_type().ok()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_plain(&entry.path(), &target)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &target).ok()?;
        } else {
            return None;
        }
    }
    Some(())
}

/// The plain options `cmd_plugin_new` passes on (its truthy ones).
fn option<'a>(args: &'a Parsed, name: &str) -> Option<Option<&'a str>> {
    match args.text(name) {
        None | Some("") => Some(None),
        Some(text) if plain(text) => Some(Some(text)),
        Some(_) => None,
    }
}

fn scaffold_entries(lock: &mut Canon) -> Option<&mut Vec<(Canon, Canon)>> {
    let Canon::Map(top) = lock else {
        return None;
    };
    let [(Canon::Str(key), Canon::Map(entries))] = top.as_mut_slice() else {
        return None;
    };
    (key == "plugins").then_some(entries)
}

fn scaffold_yaml(value: &Canon) -> Option<String> {
    // The wizard uses safe_dump without allow_unicode: a letter outside
    // ASCII is written as an escape.
    crate::pyyaml::safe_dump_ascii_width(value, 80)
}

fn check_prior_plugins(
    name: &str,
    entry_count: usize,
    plugins: &[careerbrew_setup::plugins::Installed],
) -> Option<()> {
    if entry_count != plugins.len() {
        return None;
    }
    for plugin in plugins {
        // Anything else can change conflict checks, defaults or deployment.
        if plugin.name == name
            || plugin.manifest.get("name")?.as_str()? != plugin.name
            || !plugin.entry.get("commands")?.as_array()?.is_empty()
            || !plugin.entry.get("extends")?.is_null()
            || plugin.manifest.as_object()?.keys().any(|key| {
                !matches!(
                    key.as_str(),
                    "name"
                        | "version"
                        | "description"
                        | "requires"
                        | "provides"
                        | "live"
                        | TERMS_FIELD
                )
            })
        {
            return None;
        }
    }
    Some(())
}

pub(super) fn plugin_new(
    args: &Parsed,
    ctx: &Ctx,
    company: &str,
    tools: &[&str],
    previous: &[String],
) -> Option<Outcome> {
    let mut writing = false;
    scaffold(args, ctx, company, tools, previous, &mut writing).or_else(|| {
        // Exit 64 after creating the folder would repeat the install in Python.
        if !writing {
            return None;
        }
        ok(
            "plugin creation failed, check the installed copy before retrying\n".into(),
            1,
        )
    })
}

fn merge_connectors(
    store: &careerbrew_vault::store::Store,
    path: &std::path::Path,
    tools: &[&str],
    conns: &[Canon],
) -> Option<String> {
    if std::fs::symlink_metadata(path).is_ok_and(|meta| !meta.is_file()) {
        return None;
    }
    let Canon::Map(mut saved) = store.read_yaml(path, Canon::Map(Vec::new()), false).ok()? else {
        return None;
    };
    if let Some((_, value)) = saved.iter_mut().find(|(key, _)| *key == s("connectors")) {
        let Canon::List(existing) = value else {
            return None;
        };
        for row in existing.iter() {
            super::rust14::string(row, "kind")?;
        }
        existing.retain(|row| {
            !super::rust14::string(row, "kind").is_some_and(|kind| tools.contains(&kind))
        });
        existing.extend_from_slice(conns);
    } else {
        saved.push((s("connectors"), Canon::List(conns.to_vec())));
    }
    crate::pyyaml::safe_dump(&Canon::Map(saved))
}

fn check_scaffold_lock(
    store: &careerbrew_vault::store::Store<'_>,
    lock: &mut Canon,
    name: &str,
    ladder_id: &str,
) -> Option<()> {
    let entries = scaffold_entries(lock)?;
    let plugins = careerbrew_setup::redaction::installed()?;
    check_prior_plugins(name, entries.len(), &plugins)?;
    for (_, path) in careerbrew_setup::redaction::plugin_resources(&plugins, "ladders")? {
        let ladder = store.read_yaml(&path, Canon::Map(Vec::new()), false).ok()?;
        let Canon::Map(_) = ladder else {
            return None;
        };
        let id = match super::rust14::get(&ladder, "id") {
            Some(Canon::Str(id)) => id,
            None => path.file_stem()?.to_str()?,
            _ => return None,
        };
        if id == ladder_id {
            return None; // Python reports the collision with its owning plugin.
        }
    }
    Some(())
}

fn scaffold(
    args: &Parsed,
    ctx: &Ctx,
    company: &str,
    tools: &[&str],
    previous: &[String],
    writing: &mut bool,
) -> Option<Outcome> {
    use std::io::IsTerminal;
    let interactive = !args.flag("no_prompt") && std::io::stdin().is_terminal();
    if !review_clock_ok() || !super::rust24::typed_line(company) {
        return None;
    }
    let name = slug(company)?;
    let jira_url = option(args, "jira_url")?;
    let email = option(args, "email")?;
    let github_user = option(args, "github_user")?;
    let github_api = option(args, "github_api")?;
    let mut guides = Vec::new();
    for tool in tools {
        guides.push(guide(tool)?);
    }

    // The plugin folder: `--dir` or `~/careerbrew-plugins/careerbrew-<name>`.
    let home = std::env::var("HOME").ok().filter(|h| !h.is_empty());
    let folder = match args.text("dir") {
        Some(dir) => crate::events::expand_user(dir, home)?,
        None => format!("{}/careerbrew-plugins/careerbrew-{name}", home?),
    };
    if !plain_path(&folder) || !absent(Path::new(&folder)) {
        return None;
    }
    let dest = PathBuf::from(&folder);
    // Like Python: inside the data folder, only a folder it never encrypts.
    let manifest = dest.join("careerbrew-plugin.yaml");
    let never_sealed = ["logs", "out", ".edit", "plugins", "career-ops"];
    let full = super::rust28c_policy::resolved(&manifest)?;
    let plain_folder = ctx.root.canonicalize().ok().is_some_and(|root| {
        never_sealed
            .iter()
            .any(|name| full.starts_with(root.join(name)))
    });
    if !outside_root(&manifest, &ctx.root)? && !plain_folder {
        return blame("plugin folder is inside the data folder");
    }

    // The data folder: a store that reads as Python does, and nothing this
    // run would replace or merge.
    let root_text = shown_root(ctx)?;
    if !root_text.is_ascii() {
        return None;
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    let lock_path = ctx.root.join(super::PLUGIN_LOCK);
    // Keep Canon for the rewrite. Rebuilding installed entries through
    // value::to_canon rounds integers outside the i64/u64 range to f64.
    let read_lock = || {
        store
            .read_json(
                &lock_path,
                map(vec![("plugins", Canon::Map(Vec::new()))]),
                false,
            )
            .ok()
    };
    let ladder_id = format!("{name}-eng");
    check_scaffold_lock(&store, &mut read_lock()?, &name, &ladder_id)?;
    let installed = ctx.root.join("plugins").join(&name);
    for path in [
        installed.clone(),
        ctx.root.join("plugins/.staging"),
        ctx.root.join("agentbrew/Agentfile.yaml"),
    ] {
        if !absent(&path) {
            return None;
        }
    }
    let role = careerbrew_setup::machine::role().ok()?;
    let corporate = role == "corporate";

    // `settings.yaml`: `run_pages`, then the plugin's ladder default.
    if let Err(message) = careerbrew_vault::settings::rewrite_preflight(&ctx.root, &store)? {
        return Some(super::rust05::settings_refusal(message));
    }
    let settings_path = ctx.root.join("settings.yaml");
    let scaffold_settings = || {
        let mut settings = match store
            .read_yaml(&settings_path, Canon::Map(Vec::new()), false)
            .ok()?
        {
            Canon::Map(pairs) => pairs,
            _ => return None,
        };
        let pages = pages_on(&settings)?;
        let at = settings
            .iter()
            .position(|(k, _)| matches!(k, Canon::Str(k) if k == "ladder"));
        let replace = match at.map(|i| &settings[i].1) {
            None | Some(Canon::Null) => true,
            Some(Canon::Str(current)) => current == "generic-swe",
            Some(_) => return None,
        };
        match at {
            Some(i) if replace => settings[i].1 = s(&ladder_id),
            None => settings.push((s("ladder"), s(&ladder_id))),
            Some(_) => {}
        }
        let settings_text = crate::pyyaml::safe_dump(&Canon::Map(settings))?;
        let kept = if pages {
            summaries(&reports_folder(ctx))?
        } else {
            Vec::new()
        };
        Some((settings_text, pages, kept))
    };
    scaffold_settings()?;

    // `wizard.scaffold`: every text first, so a refusal writes nothing.
    let generic_text =
        std::fs::read_to_string(repo_root()?.join("knowledge/ladders/generic-swe.yaml")).ok()?;
    let Canon::Map(mut ladder) = careerbrew_vault::json_yaml::yaml_read(&generic_text).ok()? else {
        return None;
    };
    for (key, value) in [
        ("id", ladder_id.clone()),
        (
            "name",
            format!("{company} engineering ladder (edit me with the real criteria)"),
        ),
    ] {
        match ladder
            .iter()
            .position(|(k, _)| matches!(k, Canon::Str(k) if k == key))
        {
            Some(i) => ladder[i].1 = s(&value),
            None => ladder.push((s(key), s(&value))),
        }
    }
    let ladder_text = scaffold_yaml(&Canon::Map(ladder))?;
    let terms_text = format!(
        "# Names that must never leave careerbrew: codenames, customers, people.\n{company}\n"
    );
    let evidence_text = "# Shared evidence sources only. Per-person connectors are generated by `careerbrew machine new-user`.\nsources: []\n";
    let mut defaults: Vec<(&str, Canon)> = Vec::new();
    let mut default_urls: Vec<String> = Vec::new();
    for tool in tools {
        if *tool == "jira" && !defaults.iter().any(|(k, _)| *k == "jira") {
            let url =
                jira_url.map_or_else(|| format!("https://jira.{name}.example.com"), str::to_owned);
            default_urls.push(url.clone());
            defaults.push(("jira", map(vec![("base_url", s(&url))])));
        }
        if *tool == "github" && !defaults.iter().any(|(k, _)| *k == "github") {
            if let Some(api) = github_api {
                default_urls.push(api.to_owned());
                defaults.push(("github", map(vec![("api", s(api))])));
            }
        }
    }
    let mut hosts: Vec<String> = default_urls
        .iter()
        .map(|u| host_of(u))
        .filter(|h| !h.is_empty())
        .collect();
    hosts.sort();
    hosts.dedup();
    if hosts.iter().any(|h| h.ends_with(".atlassian.net")) {
        hosts.push("api.atlassian.com".into());
    }
    let tool_names: Vec<String> = tools.iter().map(|t| (*t).to_owned()).collect();
    let mut policy = vec![
        ("allowed_routes", list(&["local".to_owned()])),
        ("allowed_connectors", list(&tool_names)),
    ];
    if !hosts.is_empty() || corporate {
        let mut all = hosts.clone();
        if corporate {
            for tool in tools {
                all.extend(tool_hosts(tool).iter().map(|h| (*h).to_owned()));
            }
        } else {
            all.extend(WORK_HOSTS.iter().map(|h| (*h).to_owned()));
        }
        all.sort();
        all.dedup();
        policy.push(("allowed_hosts", list(&all)));
    }
    policy.extend([
        ("export_to_personal", s("none")),
        ("agent_may_read_business", Canon::Bool(false)),
        ("public_metrics", Canon::Bool(!corporate)),
        ("require_encrypted_backup", Canon::Bool(true)),
    ]);
    let version = crate::events::version();
    let manifest = map(vec![
        ("name", s(&name)),
        ("version", s("0.1.0")),
        ("requires", s(&format!(">={version}"))),
        (
            "description",
            s(&format!(
                "{company}: ladder, connectors, sensitive terms, and data policy."
            )),
        ),
        (
            "provides",
            map(vec![
                ("ladders", s("ladders/*.yaml")),
                ("evidence_sources", s("evidence.yaml")),
            ]),
        ),
        (TERMS_FIELD, s("sensitive-terms.txt")),
        ("settings_defaults", map(vec![("ladder", s(&ladder_id))])),
        ("connector_defaults", map(defaults.clone())),
        ("policy", map(policy)),
    ]);
    let manifest_text = scaffold_yaml(&manifest)?;
    let readme_text = format!(
        "# careerbrew-{name}\n\nPrivate careerbrew plugin for {company}. Keep this repo private.\n\n\
1. Edit `ladders/{name}-eng.yaml` with the real promotion criteria (skill: promo-research).\n\
2. Add codenames, customers, and people to `sensitive-terms.txt`.\n\
3. Reinstall after edits: `careerbrew plugin add <this folder>`.\n"
    );

    // `wizard.user_connectors`: the plugin's defaults (all but
    // `token_page`), then who this person is on the tool.
    let prefix = format!(
        "careerbrew.p-{}",
        &careerbrew_vault::helpers::digest(&[s(&name)]).ok()?[..6]
    );
    let mut conns = Vec::new();
    let mut todo = Vec::new();
    for tool in tools {
        let mut c = vec![
            ("kind", s(tool)),
            ("token", s(&format!("keychain:{prefix}.{tool}"))),
        ];
        if let Some((_, Canon::Map(fields))) = defaults.iter().find(|(k, _)| k == tool) {
            for (k, v) in fields {
                if let Canon::Str(k) = k {
                    if k != "token_page" {
                        c.push((if k == "base_url" { "base_url" } else { "api" }, v.clone()));
                    }
                }
            }
        }
        if *tool == "jira" {
            if let Some(email) = email {
                c.push(("email", s(email)));
            }
        }
        if *tool == "github" {
            if let Some(user) = github_user {
                c.push(("user", s(user)));
            }
        }
        conns.push(map(c));
        todo.push(format!("careerbrew secret set {prefix}.{tool}"));
    }
    let connectors_path = ctx.root.join("work/connectors.yaml");
    merge_connectors(&store, &connectors_path, tools, &conns)?;
    let now = careerbrew_feed::now();
    let installed_at = now
        .with_timezone(&chrono::Utc)
        .format("%Y-%m-%dT%H:%M:%S+00:00")
        .to_string();

    let mut terms = previous.to_vec();
    terms.extend(terms_of(&terms_text));
    super::machine_facts::dedupe_longest_first(&mut terms);
    if careerbrew_policy::canary::overlapping_ties(&terms) {
        return None;
    }
    *writing = true;
    std::fs::create_dir_all(dest.join("ladders")).ok()?;
    std::fs::write(dest.join(format!("ladders/{name}-eng.yaml")), &ladder_text).ok()?;
    std::fs::write(dest.join("sensitive-terms.txt"), &terms_text).ok()?;
    std::fs::write(dest.join("evidence.yaml"), evidence_text).ok()?;
    std::fs::write(dest.join("careerbrew-plugin.yaml"), &manifest_text).ok()?;
    std::fs::write(dest.join("README.md"), &readme_text).ok()?;
    let _ = std::process::Command::new("git")
        .args(["init", "-q", "-b", "main"])
        .arg(&dest)
        .stdin(std::process::Stdio::null())
        .output();

    // `plugins.add(str(folder))`.
    let local_path = std::fs::canonicalize(&dest).ok()?;
    let local_text = local_path.to_str()?.to_owned();
    // Git can take long enough for another plugin to be installed.
    let registration_lock = careerbrew_vault::lock::acquire_parent(&lock_path).ok()?;
    let mut lock = read_lock()?;
    check_scaffold_lock(&store, &mut lock, &name, &ladder_id)?;
    let (settings_text, pages, kept) = scaffold_settings()?;
    let mut terms = ctx.say_terms()?;
    terms.extend(terms_of(&terms_text));
    super::machine_facts::dedupe_longest_first(&mut terms);
    if careerbrew_policy::canary::overlapping_ties(&terms) {
        return None;
    }
    let entries = scaffold_entries(&mut lock)?;
    if !absent(&installed) {
        return None;
    }
    let plugins_dir = ctx.root.join("plugins");
    std::fs::create_dir_all(&plugins_dir).ok()?;
    let staging = plugins_dir.join(".staging");
    copy_plain(&dest, &staging)?;
    std::fs::rename(&staging, &installed).ok()?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&installed, std::fs::Permissions::from_mode(0o700)).ok()?;
    store.write_text(&settings_path, &settings_text).ok()?;
    let tree = careerbrew_setup::plugins::tree_hash(&installed).ok()?;
    let entry = map(vec![
        ("name", s(&name)),
        ("version", s("0.1.0")),
        ("source", s("local-folder")),
        ("local_path", s(&local_text)),
        ("tree_sha256", s(&tree)),
        ("installed_at", s(&installed_at)),
        ("first_installed_at", s(&installed_at)),
        ("exec_allowed", Canon::Bool(false)),
        ("extends", Canon::Null),
        ("commands", Canon::List(Vec::new())),
        ("origin", s(&format!("plugin:{name}"))),
    ]);
    entries.push((s(&name), entry));
    store.write_json(&lock_path, &lock).ok()?;
    drop(registration_lock);
    emit_fields(&ctx.root, "plugin.add", &[("status", s("ok"))]);
    std::fs::create_dir_all(ctx.root.join("work")).ok()?;
    // The scaffold and install may take time. Merge the file as it exists
    // now so a connector saved during those steps is kept.
    let _connector_lock = careerbrew_vault::lock::acquire_parent(&connectors_path).ok()?;
    let connectors_text = merge_connectors(&store, &connectors_path, tools, &conns)?;
    store.write_text(&connectors_path, &connectors_text).ok()?;
    drop(_connector_lock);

    let mut pending = Vec::new();
    for (cmd, (tool, guide)) in todo.iter().zip(tools.iter().zip(&guides)) {
        if interactive {
            let prompt = format!("{tool} token for {name} (input hidden, Enter to skip): ");
            let token = match rpassword::prompt_password(prompt) {
                Ok(token) => token,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
                    return ok(String::new(), 130);
                }
                Err(_) => {
                    return Some(super::rust14::cli_error(
                        ctx,
                        "plugin.new",
                        "oserror",
                        "could not read the hidden input; use your terminal",
                    ));
                }
            };
            if !token.is_empty() {
                if let Err(error) = careerbrew_sources::transport::store_keychain(
                    &format!("{prefix}.{tool}"),
                    &token,
                ) {
                    return Some(super::rust14::cli_error(
                        ctx,
                        "plugin.new",
                        &error.class.to_ascii_lowercase(),
                        &error.message,
                    ));
                }
                continue;
            }
        }
        pending.push((cmd, tool, guide));
    }

    // From here `privacy.redact` reads the plugin's terms.
    let say = |text: &str| format!("{}\n", careerbrew_policy::outputs::redact(text, &terms));
    let origin = format!("plugin:{name}");
    let joined = if tools.is_empty() {
        "none".to_owned()
    } else {
        tools.join(", ")
    };
    let needs_email = tools.contains(&"jira") && email.is_none();
    let mut lines = String::new();
    lines.push_str(&say(&format!(
        "plugin {name} created at {folder} and installed ({origin})"
    )));
    lines.push_str(&say(&format!("connectors: {joined}; {POLICY_LINE}")));
    for (cmd, tool, g) in &pending {
        lines.push_str(&say(&format!(
            "  {tool}: create a token at {} (it looks like {}), then run: {cmd}",
            g.0, g.1
        )));
    }
    if needs_email {
        lines.push_str(&say("  jira also needs your Atlassian login email: rerun with --email you@example.com, or add `email:` to the plugin's evidence.yaml"));
    }
    lines.push_str(&say(&format!(
        "next: edit {folder}/ladders/*.yaml with the real promotion criteria, then `careerbrew plugin refresh`"
    )));

    // `runs.plugin_new`.
    let done = vec![
        Item {
            evidence: format!("at {folder} ({origin})"),
            ..item(
                "plugin",
                format!("Created plugin {name} and installed it"),
                "careerbrew plugin list",
            )
        },
        Item {
            evidence: POLICY_LINE.to_owned(),
            ..item(
                "connectors",
                format!(
                    "Connected {}",
                    if tools.is_empty() {
                        "no tools".to_owned()
                    } else {
                        tools.join(", ")
                    }
                ),
                "careerbrew connectors list",
            )
        },
    ];
    let mut next: Vec<Item> = pending
        .iter()
        .map(|(cmd, tool, g)| {
            item(
                &format!("token-{tool}"),
                format!(
                    "Type your {tool} token in your terminal: create it at {} (it looks like {})",
                    g.0, g.1
                ),
                cmd,
            )
        })
        .collect();
    let mut blockers = Vec::new();
    if needs_email {
        blockers.push(Item {
            why: "the Jira connector signs in with it; rerun with --email you@example.com, or add `email:` to its entry".to_owned(),
            ..item(
                "jira-email",
                "Jira needs your Atlassian login email".to_owned(),
                "careerbrew data edit work/connectors.yaml",
            )
        });
        next.push(item(
            "jira-email",
            "Add your Atlassian login email to the jira connector".to_owned(),
            "careerbrew data edit work/connectors.yaml",
        ));
    }
    next.push(item(
        "ladder",
        format!("Fill {folder}/ladders/*.yaml with the real promotion criteria, then reinstall"),
        "careerbrew plugin refresh",
    ));
    next.push(item(
        "ready",
        "Check this machine is ready for work mode".to_owned(),
        "careerbrew machine ready",
    ));
    let headline = format!(
        "plugin created and installed: {} connector(s), {} token(s) to type",
        tools.len(),
        pending.len()
    );
    if !pages {
        return ok(printable(lines)?, 0);
    }

    // `report.finish`.
    let at = now.format("%Y-%m-%dT%H:%M:%S%:z").to_string();
    let digits: String = at[..19].chars().filter(char::is_ascii_digit).collect();
    if digits.len() != 14 {
        return None;
    }
    let reports = reports_folder(ctx);
    let seq = 1 + kept.iter().map(|s| s.seq).max().unwrap_or(0).max(0);
    let base = format!("{RUN}-{}-{}", &digits[..8], &digits[8..14]);
    let prefix = format!("{base}-");
    let same = kept.iter().any(|s| {
        s.get("id")
            .and_then(Json::as_str)
            .is_some_and(|id| id == base || id.starts_with(&prefix))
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
        counts: [
            ("connectors", tools.len()),
            ("tokens_to_type", pending.len()),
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
    ok(printable(stdout)?, 0)
}

#[cfg(test)]
mod tests {
    use super::{
        check_prior_plugins, guide, map, s, scaffold_entries, scaffold_yaml, Canon, TERMS_FIELD,
    };
    use careerbrew_setup::plugins::Installed;
    use serde_json::json;

    #[test]
    fn scaffold_checks_the_raw_lock_and_rendered_yaml_independently() {
        assert!(guide("unknown").is_none());
        // The dispatcher can already reject the lock or company name.
        // Exercise the rewrite checks directly so neither masks the other.
        for (key, accepted) in [("plugins", true), ("other", false)] {
            let mut lock = map(vec![(key, Canon::Map(Vec::new()))]);
            assert_eq!(scaffold_entries(&mut lock).is_some(), accepted);
        }
        for description in ["sample", "échantillon"] {
            let manifest = map(vec![("description", s(description))]);
            assert!(scaffold_yaml(&manifest).is_some_and(|text| text.is_ascii()));
        }
    }

    #[test]
    fn only_independent_terms_only_plugins_can_share_the_lock() {
        for case in [
            "valid",
            "name collision",
            "different manifest name",
            "commands",
            "extends",
            "policy",
            "changed count",
        ] {
            let mut prior = Installed {
                name: "demo".into(),
                entry: json!({"commands": [], "extends": null}),
                manifest: json!({"name":"demo","version":"1", (TERMS_FIELD):"terms.txt"}),
                root: Default::default(),
            };
            let mut name = "samplekit";
            let mut count = 1;
            match case {
                "name collision" => name = "demo",
                "different manifest name" => prior.manifest["name"] = json!("other"),
                "commands" => prior.entry["commands"] = json!(["demo.md"]),
                "extends" => prior.entry["extends"] = json!("base"),
                "policy" => prior.manifest["policy"] = json!({"public_metrics":false}),
                "changed count" => count = 2,
                _ => {}
            }
            assert_eq!(
                check_prior_plugins(name, count, &[prior]).is_some(),
                case == "valid",
                "{case}"
            );
        }
    }
}
