//! Part B of the unit test map (#2088). A flow is a made-up data folder and a
//! script. Python's answers to the whole flow are recorded, and a normal run
//! compares the Rust program with them. Each flow sends the input of the Python
//! test that it proves (`docs/plans/unit-test-proofs.csv`).
//!
//! `$D` is the data folder, `$R` the folder that holds it and `<repo>` this
//! checkout. Script lines:
//! `@10-28T07:00` sets the clock; `!write <file> <text>` writes a file;
//! `!exists <file>` records whether a file is there; `!stamp` notes every data
//! file and `!unchanged` says whether none changed since; `!business` lets an
//! agent read business text.
mod common;
#[path = "common/day_checkout.rs"]
mod day_checkout;
#[path = "common/map_ids.rs"]
mod map_ids;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Default)]
struct Flow {
    name: String,
    files: Vec<(String, String)>,
    steps: Vec<Vec<String>>,
    env: Vec<(String, String)>,
    now: &'static str,
    /// Saved data is encrypted, as in a real home.
    sealed: bool,
    /// Compare the pages under `out/` too.
    pages: bool,
    /// Compare standard error too.
    errors: bool,
    /// Compare the event log too.
    events: bool,
    /// Folders beside the data folder to compare.
    beside: Vec<&'static str>,
    /// Text that no native standard output, standard error or event log may hold.
    deny: Vec<&'static str>,
    /// The local server of the flow, written as `$PORT`.
    port: u16,
}

/// The words of one line. Quotes hold a word that has spaces.
fn words(line: &str) -> Vec<String> {
    let (mut out, mut word, mut quote, mut any) = (Vec::new(), String::new(), None, false);
    for ch in line.chars() {
        match quote {
            Some(open) if ch == open => quote = None,
            Some(_) => word.push(ch),
            None if ch == '\'' || ch == '"' => (quote, any) = (Some(ch), true),
            None if ch == ' ' => {
                if any {
                    out.push(std::mem::take(&mut word));
                    any = false;
                }
            }
            None => {
                word.push(ch);
                any = true;
            }
        }
    }
    if any {
        out.push(word);
    }
    out
}

fn flow(name: &str, files: &[(&str, &str)], script: &str) -> Flow {
    let lines = script.lines().map(str::trim);
    Flow {
        name: name.into(),
        files: files
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect(),
        steps: lines.filter(|line| !line.is_empty()).map(words).collect(),
        now: "2026-10-20T09:00:00+00:00",
        ..Flow::default()
    }
}

impl Flow {
    fn env(mut self, name: &str, value: &str) -> Self {
        self.env.push((name.into(), value.into()));
        self
    }

    fn at(mut self, now: &'static str) -> Self {
        self.now = now;
        self
    }

    fn pages(mut self) -> Self {
        self.pages = true;
        self
    }

    fn deny(mut self, text: &'static str) -> Self {
        self.deny.push(text);
        self
    }
}

/// Folder names become marks, and random ids become `<idN>` in order.
/// FSRS names a card state by the wall clock in milliseconds.
fn without_card_clock(text: &str) -> String {
    let mut parts = text.split("\"card_id\": ");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let rest = part.trim_start_matches(|ch: char| ch.is_ascii_digit());
        let shown = if rest.len() < part.len() { "<ms>" } else { "" };
        out = out + "\"card_id\": " + shown + rest;
    }
    out
}

fn mask(text: &str, home: &Home, seen: &mut map_ids::Ids) -> String {
    let root = home._dir.path().to_str().unwrap();
    let text = text
        .replace(home.home.to_str().unwrap(), "<home>")
        .replace(root, "<root>")
        .replace(common::repo().to_str().unwrap(), "<repo>")
        // The made-up path that the LinkedIn scrub case types into a note.
        .replace(concat!("/", "Users/me/x"), "<typed path>");
    let text = without_card_clock(&text);
    seen.mask(&text)
}

/// A page without its fixed style and script.
fn body_only(text: &str) -> String {
    let mut out = text.to_owned();
    for tag in ["style", "script"] {
        while let (Some(from), Some(to)) =
            (out.find(&format!("<{tag}")), out.find(&format!("</{tag}>")))
        {
            out.replace_range(from..to + tag.len() + 3, "");
        }
    }
    out
}

/// The day file after `day start` holds facts of the machine: keep its shape.
fn day_shape(text: &str) -> String {
    let data: Value = serde_json::from_str(text).unwrap();
    let keys: Vec<&String> = data.as_object().unwrap().keys().collect();
    let start = data["start"].as_object();
    let start: Vec<&String> = start.into_iter().flat_map(|part| part.keys()).collect();
    let rows = data["rows"].as_array().map(Vec::len);
    json!([keys, data["questions"], data["handled"], start, rows]).to_string()
}

fn walk_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).into_iter().flatten() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            walk_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// Bytes and time of every data file but the event log.
fn stamps(data: &Path) -> Vec<(PathBuf, Vec<u8>, std::time::SystemTime)> {
    let mut paths = Vec::new();
    walk_files(data, &mut paths);
    paths.sort();
    paths
        .into_iter()
        .filter(|path| !path.starts_with(data.join("logs")))
        .map(|path| {
            let at = fs::metadata(&path).unwrap().modified().unwrap();
            (path.clone(), fs::read(&path).unwrap(), at)
        })
        .collect()
}

fn saved(home: &Home, flow: &Flow, seen: &mut map_ids::Ids) -> BTreeMap<String, String> {
    let root = home.data.parent().unwrap();
    let mut paths = Vec::new();
    walk_files(&home.data, &mut paths);
    for beside in &flow.beside {
        walk_files(&root.join(beside), &mut paths);
    }
    paths.sort();
    let started = flow
        .steps
        .iter()
        .any(|s| s.starts_with(&words("day start")));
    let mut out = BTreeMap::new();
    for path in paths {
        let (name, inside) = match path.strip_prefix(&home.data) {
            Ok(name) => (name.to_str().unwrap().to_owned(), true),
            Err(_) => {
                let name = path.strip_prefix(root).unwrap().to_str().unwrap();
                (format!("$R/{name}"), false)
            }
        };
        let page = inside && name.starts_with("out/");
        // Intentional difference (#101): only Rust saves the source counts.
        let skipped = name == common::SOURCE_COUNTS_FILE
            || name.starts_with("logs/")
            || name.starts_with("plugins/")
            || name.ends_with(".lock")
            || (name.contains("/.git/") && !name.ends_with(".git/HEAD"))
            || (page
                && !(flow.pages
                    && [".html", ".json", ".md"]
                        .iter()
                        .any(|end| name.ends_with(end))));
        if skipped {
            continue;
        }
        let raw = fs::read(&path).unwrap();
        if flow.name == "ask-sealed" && name == "day/work-2026-10-28.json" {
            assert!(!raw
                .windows(CANARY.len())
                .any(|bytes| bytes == CANARY.as_bytes()));
        }
        let text = if raw.starts_with(careerbrew_vault::MAGIC) {
            "<sealed>".to_owned()
        } else {
            String::from_utf8_lossy(&raw).into_owned()
        };
        // Intentional difference (#1): the saved work day says its schema
        // version and when it was written.
        let text = if name.starts_with("day/work-2") {
            common::before_schema(&text)
        } else if name == "out/standup.html" {
            // Intentional difference from Python (#3273), checked in step_rust18.
            common::before_proof_count(&text)
        } else {
            text
        };
        if flow.files.iter().any(|(n, t)| *n == name && *t == text) {
            continue;
        }
        let port = format!(":{}/", flow.port);
        let text = text.replace(&port, ":<port>/");
        let text = if page {
            body_only(&text)
        } else if started && name.starts_with("day/work-") && !flow.sealed {
            day_shape(&text)
        } else {
            text
        };
        out.insert(mask(&name, home, seen), mask(&text, home, seen));
    }
    out
}

/// `day start` and `checkup` read this machine, and `day run` lists its
/// tools: keep only the fields that the flow is about.
fn shown(args: &[&str], stdout: &str, home: &Home) -> Value {
    if args.first() == Some(&"checkup") {
        let Ok(text) = fs::read(home.data.join("out/reports/latest.json")) else {
            return json!("no report");
        };
        let report: Value = serde_json::from_slice(&text).unwrap();
        let rows: Vec<Value> = ["blockers", "done"]
            .into_iter()
            .flat_map(|key| {
                report[key]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(move |row| {
                        let label = row["label"].as_str()?;
                        label.starts_with("project ").then(|| json!([key, label]))
                    })
            })
            .collect();
        return json!(rows);
    }
    if args.starts_with(&["day", "start"]) || args.starts_with(&["plugin", "new"]) {
        return json!("");
    }
    if args.starts_with(&["day", "run"]) {
        let Ok(plan) = serde_json::from_str::<Value>(stdout) else {
            return json!("");
        };
        let ids = |list: &Value| -> Vec<Value> {
            list.as_array()
                .into_iter()
                .flatten()
                .map(|q| q["id"].clone())
                .collect()
        };
        return json!({
            "contract": plan["questions"],
            "records": ids(&plan["question_records"]),
            "start": ids(&plan["start_of_day"]["questions"]),
        });
    }
    json!(stdout)
}

/// An agent may read business text: an installed made-up plugin says so.
fn let_business(home: &Home) {
    let at = "2026-10-01T09:00:00+00:00";
    let tree = "11ac8f1c619944e0103f18ddf3b0dbd4aa7050f4505205f77cc2d1ccd64de659";
    let lock = json!({"plugins": {"acme": {"commands": [], "exec_allowed": false, "extends": null,
        "first_installed_at": at, "installed_at": at, "local_path": "/synthetic/p", "name": "acme",
        "origin": "plugin:acme", "source": "local-folder", "tree_sha256": tree, "version": "0.1.0"}}});
    let dir = home.data.join("plugins/acme");
    fs::create_dir_all(&dir).unwrap();
    let manifest = "name: acme\nversion: 0.1.0\npolicy:\n  agent_may_read_business: true\n";
    fs::write(dir.join("careerbrew-plugin.yaml"), manifest).unwrap();
    fs::write(home.data.join("plugins.lock.json"), lock.to_string()).unwrap();
}

fn play(flow: &Flow, side: &Side, mut seen: map_ids::Ids) -> Value {
    let mut home = oracle::prepare_setup(&Setup {
        id: "map-b",
        cli: &[],
        files: &[],
    });
    if matches!(side, Side::Native)
        && flow
            .steps
            .iter()
            .any(|step| step.starts_with(&words("day start")))
    {
        day_checkout::isolate(&mut home, &common::repo());
    }
    if flow.steps.iter().any(|step| step[0] == "checkup") {
        synthetic_index(&mut home);
        fake_tools(&mut home, &[("sysctl", "echo 0")]);
        with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    }
    let data = home.data.to_str().unwrap().to_owned();
    let root = home.data.parent().unwrap().to_str().unwrap().to_owned();
    let repo = common::repo().display().to_string();
    let port = flow.port.to_string();
    let fill = |text: &str| {
        text.replace("$D", &data)
            .replace("$R", &root)
            .replace("<repo>", &repo)
            .replace("$PORT", &port)
    };
    fs::create_dir_all(&home.data).unwrap();
    let folder = home.data.clone();
    let write = |name: &str, text: &str| {
        let path = folder.join(fill(name));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, fill(text)).unwrap();
    };
    for (name, text) in &flow.files {
        write(name, text);
    }
    if !flow.sealed {
        write(".plaintext", "");
    }
    // A fake tool, so that a keychain or 1Password reference resolves.
    let tools: Vec<(&str, &str)> = flow
        .env
        .iter()
        .filter_map(|(name, body)| Some((name.strip_prefix("tool:")?, body.as_str())))
        .collect();
    if !tools.is_empty() {
        fake_tools(&mut home, &tools);
    }
    let mut now = flow.now.to_owned();
    let mut stamp = Vec::new();
    let (mut said, mut last) = (Vec::new(), String::new());
    for step in &flow.steps {
        if let Some(day) = step[0].strip_prefix('@') {
            now = format!("2026-{day}:00+00:00");
            continue;
        }
        match step[0].as_str() {
            "!write" => {
                write(&step[1], &step[2]);
                continue;
            }
            "!exists" => {
                said.push(json!(home.data.join(fill(&step[1])).exists()));
                continue;
            }
            "!link" => {
                let link = home.data.join(fill(&step[1]));
                fs::create_dir_all(link.parent().unwrap()).unwrap();
                std::os::unix::fs::symlink(home.data.join(fill(&step[2])), link).unwrap();
                continue;
            }
            "!is-link" => {
                said.push(json!(home.data.join(fill(&step[1])).is_symlink()));
                continue;
            }
            "!read" => {
                let text = fs::read_to_string(home.data.join(fill(&step[1]))).unwrap();
                said.push(json!(text));
                continue;
            }
            "!stamp" => {
                stamp = stamps(&home.data);
                continue;
            }
            "!unchanged" => {
                said.push(json!(stamp == stamps(&home.data)));
                continue;
            }
            "!business" => {
                let_business(&home);
                continue;
            }
            _ => {}
        }
        let args: Vec<String> = step
            .iter()
            .map(|arg| fill(arg).replace("$ID", &last))
            .collect();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut cmd = match side {
            Side::Native => native_command(&home, &args),
            _ => {
                let mut cmd = python(&home, &args);
                cmd.env("CAREERBREW_NATIVE", "off");
                cmd
            }
        };
        cmd.env("CAREERBREW_NOW", &now);
        for (name, value) in &flow.env {
            if !name.starts_with("tool:") {
                cmd.env(name, fill(value));
            }
        }
        let got = cmd.output().unwrap();
        let mut out = String::from_utf8_lossy(&got.stdout).into_owned();
        let err = String::from_utf8_lossy(&got.stderr).into_owned();
        if matches!(side, Side::Native) {
            if got.status.success() {
                common::recorded_flow_rows(&args, &mut out);
            }
            // Intentional difference (#101): only Rust counts each source.
            if args == ["work", "collect"] {
                out = common::without_source_counts(&out);
            }
            assert_ne!(got.status.code(), Some(64), "{} handed over", flow.name);
            for text in &flow.deny {
                assert!(
                    !out.contains(text) && !err.contains(text),
                    "{}: {text}",
                    flow.name
                );
            }
        }
        if let Some(id) = map_ids::first(&out) {
            last = id.into();
        }
        let kept = shown(&args, &out, &home);
        // The exit code of `checkup` depends on the tools of the machine.
        let mut row = vec![json!(got.status.code().filter(|_| args[0] != "checkup"))];
        row.push(match kept {
            Value::String(text) => json!(mask(&text, &home, &mut seen)),
            other => json!(mask(&other.to_string(), &home, &mut seen)),
        });
        if flow.errors {
            row.push(json!(mask(&err, &home, &mut seen)));
        }
        said.push(json!(row));
    }
    let log = fs::read_to_string(home.data.join("logs/events.jsonl")).unwrap_or_default();
    if matches!(side, Side::Native) {
        for text in &flow.deny {
            assert!(!log.contains(text), "{}: {text} in the log", flow.name);
        }
    }
    let events: Vec<String> = if flow.events {
        log.lines()
            .map(|line| mask(&common::normalize(line), &home, &mut seen))
            .collect()
    } else {
        Vec::new()
    };
    if flow.name == "standup-sealed" && matches!(side, Side::Native) {
        let path = home.data.join("work/standup-notes.json");
        let raw = fs::read(&path).unwrap();
        let marker = b"PROJECTZEBRA";
        assert!(!raw.windows(marker.len()).any(|part| part == marker));
        let keys = |create| {
            careerbrew_vault::synthetic::key_for_data(&home.data, Path::new(&home.key), create)
        };
        let text = careerbrew_vault::store::Store::new(&home.data, true, &keys)
            .read_text(&path, None, false)
            .unwrap()
            .unwrap();
        let notes: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            notes["proof"]["Order export"]["proofs"][0]["quote"],
            "PROJECTZEBRA merged"
        );
    }
    let files = saved(&home, flow, &mut seen);
    json!({"said": said, "files": files, "events": events})
}

/// Intentional difference from Python (#3): a public card file holds no
/// `match` list and calls `prompt` `explainer`; the links are private.
fn without_private_links(answer: &Value) -> Value {
    let mut answer = answer.clone();
    let Some(files) = answer["files"].as_object_mut() else {
        return answer;
    };
    if !files.keys().any(|name| name.contains("public-cards/")) {
        return answer;
    }
    files.remove("tutor/public-links.json");
    for (name, text) in files.iter_mut() {
        if !name.contains("public-cards/") {
            continue;
        }
        let mut hidden = false;
        let mut kept = String::new();
        for line in text.as_str().unwrap().split_inclusive('\n') {
            hidden = line.starts_with("  match:") || (hidden && line.starts_with("  - "));
            if !hidden {
                kept += &line.replacen("  prompt: ", "  explainer: ", 1);
            }
        }
        *text = kept.into();
    }
    // A hidden hash leaves a gap in the id numbers: number them again.
    let text = answer.to_string();
    let mut parts = text.split("<id");
    let mut out = parts.next().unwrap_or_default().to_owned();
    let mut seen = Vec::new();
    for part in parts {
        let (number, rest) = part.split_once('>').unwrap();
        let at = seen.iter().position(|n| *n == number).unwrap_or_else(|| {
            seen.push(number);
            seen.len() - 1
        });
        out += &format!("<id{at}>{rest}");
    }
    serde_json::from_str(&out).unwrap()
}

/// #809: Rust says how many mail accounts were read, and names a scan that
/// read none first. Python counted the configured accounts.
fn mail_counts(want: Value) -> Value {
    match want {
        Value::String(text) => Value::String(common::mail_summary(&text)),
        Value::Array(rows) => rows.into_iter().map(mail_counts).collect(),
        Value::Object(map) => map
            .into_iter()
            .map(|(key, value)| (key, mail_counts(value)))
            .collect(),
        other => other,
    }
}

/// Intentional difference from Python (#3): `public-check` also fails on a
/// `match` key in a card file.
fn match_key_problem(mut want: Value, name: &str) -> Value {
    let (file, before, after) = match name {
        "cards-planted" => ("behavioural", 1, 2),
        "cards-gate" => ("general", 0, 1),
        _ => return want,
    };
    let count = |n| format!("public cards: 1 card(s), {n} problem(s)");
    let line = format!("public-cards/{file}.yaml:1: `match` can carry a value from a private card (fix: remove it)");
    let said = want["said"][0][1].as_str().unwrap();
    let said = said.replace(&count(before), &format!("{line}\n{}", count(after)));
    want["said"][0] = json!([1, said]);
    want
}

/// Compares the whole flow with Python.
fn same(flow: Flow) {
    let inputs = json!([
        flow.files,
        flow.steps,
        flow.env,
        flow.now,
        [flow.sealed, flow.pages, flow.errors, flow.events],
        flow.beside
    ]);
    let key = format!("flow/{}", flow.name);
    let want = oracle::answer(&key, inputs, || {
        play(&flow, &Side::Python, map_ids::Ids::default())
    });
    // #815: stop at work_end even with a later Outlook meeting.
    let judged = [
        "outlook-meetings",
        "outlook-after-an-expiry",
        "outlook-not-doubled",
    ];
    let want = if judged.contains(&flow.name.as_str()) {
        serde_json::from_str(&want.to_string().replace(
            "540 min free and nothing fits",
            "450 min free and nothing fits",
        ))
        .unwrap()
    } else {
        want
    };
    let want = match_key_problem(mail_counts(want), &flow.name);
    let mut got = play(&flow, &Side::Native, map_ids::Ids::recorded(&want));
    flow_before_session_contract(&mut got);
    let linked = want["files"].as_object().is_some_and(|files| {
        files.iter().any(|(name, text)| {
            name.contains("public-cards/") && text.as_str().unwrap().contains("\n  match:\n")
        })
    });
    let kept = got["files"].get("tutor/public-links.json").is_some();
    assert!(!linked || kept, "{}: no private links", flow.name);
    let (got, want) = (without_private_links(&got), without_private_links(&want));
    assert_eq!(got, want, "{}", flow.name);
}

fn run(name: &str, files: &[(&str, &str)], script: &str) {
    same(flow(name, files, script));
}

fn jsonl(rows: &[Value]) -> String {
    rows.iter().map(|row| format!("{row}\n")).collect()
}

const PERSON: &str = "CANARY-PERSON-7Q";
const EMPLOYER: &str = "CANARY-EMPLOYER-3X";
const PLUGIN: &str = "careerbrew-plugin.yaml";

// --- proof pack ---

fn note(id: &str, title: &str, at: &str) -> Value {
    json!({"id": id, "kind": "note", "title": title, "at": at, "tags": [], "origin": "user"})
}

fn notes(titles: &[&str]) -> String {
    let rows: Vec<Value> = titles
        .iter()
        .enumerate()
        .map(|(i, title)| note(&format!("n{i}"), title, &format!("2026-09-0{}", i + 1)))
        .collect();
    jsonl(&rows)
}

const PROOF_ROWS: &str = "proofs:\n  - title: Shipped the PROJECTZEBRA rollout to 3 regions\n    metric: error rate -25%\n    ticket: PROJ-5\n    links: [https://wiki.canary-internal.example/rollout]\n    tags: [impact]\n  - title: Mentored four engineers to promotion\n    tags: [leadership, PROJECTZEBRA]\n    links: [{url: 'https://github.com/example/open-tool/pull/30', public: true}]\n";

/// A flow with the proofs plugin of the Python test installed.
fn with_proofs(name: &str, rows: &str, policy: &str, files: &[(&str, &str)], script: &str) -> Flow {
    let manifest = format!("name: proofs-demo\nversion: 1.0.0\nprovides:\n  proofs: proofs.yaml\nsensitive_terms: terms.txt\n{policy}");
    let script = format!("plugin add $R/p\n{script}");
    let mut flow = flow(name, files, &script).pages();
    for (file, text) in [
        (PLUGIN, manifest.as_str()),
        ("terms.txt", "PROJECTZEBRA\n"),
        ("proofs.yaml", rows),
    ] {
        flow.files.push((format!("$R/p/{file}"), text.into()));
    }
    flow
}

fn seed() -> (String, String) {
    let row = |id: &str, kind: &str, title: &str, at: &str, tag: &str| json!({"id": id, "kind": kind, "title": title, "at": at, "tags": [tag], "origin": "user"});
    let pr = |id: &str, repo: &str, title: &str, url: &str, at: &str| {
        let mut out = row(id, "pr", title, at, "impact");
        out["repo"] = repo.into();
        out["url"] = url.into();
        out
    };
    let mut incident = row(
        "note:1",
        "note",
        "Led the PROJECTZEBRA incident review",
        "2026-09-20",
        "ownership",
    );
    incident["impact"] = "MTTR down from 3 hours to 40 minutes".into();
    let rows = [
        pr(
            "pr:1",
            "example/open-tool",
            "perf: cut p99 latency 40% in the parser",
            "https://github.com/example/open-tool/pull/12",
            "2026-09-01",
        ),
        pr(
            "pr:2",
            "corp/billing-core",
            "PROJ-77: migrate billing to the new queue",
            "https://github.com/corp/billing-core/pull/9",
            "2026-09-02",
        ),
        incident,
        row(
            "slack:1",
            "slack",
            "Recognition in #eng-wins",
            "2026-09-21",
            "collaboration",
        ),
    ];
    let profile =
        format!("name: {PERSON}\nemployer: {EMPLOYER}\npublic_repos: [example/open-tool]\n");
    (profile, jsonl(&rows))
}

const PACK: &str = "work linkedin --pack --role 'Staff Software Engineer'";

#[test]
fn blocked_packs_never_write_a_report() {
    let rejected = |mut case: Flow| {
        case.errors = true;
        let got = play(&case.pages(), &Side::Native, map_ids::Ids::default());
        assert_eq!(got["said"][0][0], 2, "{got}");
        assert!(
            !got["files"]
                .as_object()
                .unwrap()
                .keys()
                .any(|p| p.ends_with(".html")),
            "{got}"
        );
        got["said"][0].to_string()
    };
    for date in ["yesterday", "2026-13-01", "2026-9-1"] {
        rejected(flow(
            "invalid-date",
            &[],
            &format!("work linkedin --pack --since {date}"),
        ));
    }

    // Neither result contains the sensitive phrase alone. The builder
    // creates it when it joins the two numbered accomplishments in About.
    let rows = notes(&["Reduced build time by 30%", "Saved 20 hours on review"]);
    let phrase = "review. Reduced build";
    let result = rejected(
        flow(
            "joined-results",
            &[
                ("profile.yaml", "sensitive: ['review. Reduced build']\n"),
                ("work/evidence.jsonl", &rows),
            ],
            "work linkedin --pack",
        )
        .deny(phrase),
    );
    assert!(result.contains("proof pack blocked"), "{result}");
}

// Intentional difference from Python (#3253): a hyphen cannot hide a headcount.
#[test]
fn proof_pack_omits_hyphenated_team_size_when_metrics_are_private() {
    let case = with_proofs(
        "pack-private-team",
        PROOF_ROWS,
        "policy:\n  public_metrics: false\n",
        &[],
        "work linkedin --pack --role 'Lead of a ten-person team'",
    );
    let got = play(&case, &Side::Native, map_ids::Ids::default());
    let page = got["files"]["out/reports/latest.html"].as_str().unwrap();
    assert!(page.contains("Lead |") && page.contains("Lead. I focus on"));
    assert!(!page.contains("ten-person"));
}

// Intentional difference from Python (#3253): remove only listed headcounts.
#[test]
fn the_block_and_proof_pack_use_the_same_headcount_rule() {
    for (role, expected) in [
        // Intentional difference from Python: remove complete headcounts only.
        ("twenty-one-person team", "team"),
        ("ninety engineers", "engineers"),
        ("ninety-engineer team", "team"),
        ("two-person-review gate", "two-person-review gate"),
        (
            "Led the five-person-strong team",
            "Led the person-strong team",
        ),
        ("ten-engineer-team", "engineer-team"),
        ("10-engineer-team lead", "lead"),
        ("five-hundred-person team", "team"),
        ("Led a five-to-ten-person team", "Led team"),
        (
            "Led a five-to-ten-person-strong team",
            "Led a person-strong team",
        ),
        (
            "Led a five-ten-person-strong team",
            "Led a person-strong team",
        ),
        (
            "Led a five–ten-person-strong team",
            "Led a person-strong team",
        ),
        (
            "Led a five to ten-person-strong team",
            "Led a person-strong team",
        ),
        // The public scrub already removes an entire digit-bearing compound.
        ("Led a 5-10-person-strong team", "Led a team"),
        ("Led a 5-to-10-person-strong team", "Led a team"),
        ("Led a 5–10-person-strong team", "Led a team"),
        ("Led the 5 to ten-engineer-team", "Led the engineer-team"),
        ("five-to-one ratio", "five-to-one ratio"),
        ("two-to-three-week plan", "two-to-three-week plan"),
        ("Lead of a five-designer team", "Lead"),
        ("Lead of a five-designer engineering team", "Lead"),
        ("Lead of the zero-trust team", "Lead of the zero-trust team"),
        (
            "Built two-way group messaging",
            "Built two-way group messaging",
        ),
        ("Built one-click deploys", "Built one-click deploys"),
        ("Led a two-week team offsite", "Led a two-week team offsite"),
        (
            "Led a three-step group review",
            "Led a three-step group review",
        ),
        ("Built first-class tools", "Built first-class tools"),
    ] {
        let script = format!("work linkedin --role '{role}'\nwork linkedin --pack --role '{role}'");
        let case = with_proofs(
            "headcount-rule",
            PROOF_ROWS,
            "policy:\n  public_metrics: false\n",
            &[],
            &script,
        )
        .env("CAREERBREW_LLM", "off");
        let got = play(&case, &Side::Native, map_ids::Ids::default());
        let block = got["files"]["out/linkedin.md"].as_str().unwrap();
        let page = got["files"]["out/reports/latest.html"].as_str().unwrap();
        assert!(
            block.contains(&format!("{expected}. Focused on")),
            "{role}: {block}"
        );
        assert!(page.contains(&format!("{expected} |")), "{role}");
        assert!(page.contains(&format!("{expected}. I focus on")), "{role}");
        if role != expected {
            assert!(!block.contains(role) && !page.contains(role), "{role}");
        }
    }
}

/// #3347: the pack lists every accomplishment. Python stopped at 40 without a word.
#[test]
fn a_proof_pack_lists_more_than_40_accomplishments() {
    let words = [
        "parser",
        "exporter",
        "scheduler",
        "importer",
        "indexer",
        "router",
    ];
    let rows: Vec<Value> = (0..41)
        .map(|i| {
            let title = format!(
                "Improved the {} and {} checks",
                words[i % 6],
                words[(i / 6) % 6]
            );
            let day = format!("2026-{:02}-{:02}", 9 - i / 28, 28 - i % 28);
            note(&format!("n{i}"), &title, &day)
        })
        .collect();
    let case = flow(
        "pack-41",
        &[("work/evidence.jsonl", &jsonl(&rows))],
        "work linkedin --pack",
    )
    .pages();
    let got = play(&case, &Side::Native, map_ids::Ids::default());
    let said = got["said"][0].to_string();
    assert!(said.contains("proof pack: 41 accomplishment(s)"), "{said}");
    let page = got["files"]["out/reports/latest.html"].as_str().unwrap();
    assert!(page.contains("41 row(s)"));
    // The oldest row is the last one.
    assert!(page.contains("2026-08-16"));
}

#[test]
fn proof_pack() {
    let (profile, evidence) = seed();
    let files = [
        ("profile.yaml", profile.as_str()),
        ("work/evidence.jsonl", evidence.as_str()),
    ];
    let mut full = with_proofs("pack-full", PROOF_ROWS, "", &files, PACK);
    // Standard output holds counts only, never a row or a name.
    for text in ["CANARY", "PROJ-", "Mentored", "billing"] {
        full = full.deny(text);
    }
    same(full);
    let policy = "policy:\n  public_metrics: false\n";
    let script = "work linkedin --pack --role 'Staff Software Engineer on a team of 12'";
    same(with_proofs(
        "pack-no-metrics",
        PROOF_ROWS,
        policy,
        &files,
        script,
    ));
    let bad = "proofs:\n  - just text\n  - {title: Wrote the public design guide}\n";
    same(with_proofs(
        "pack-malformed-row",
        bad,
        "",
        &files,
        "work linkedin --pack",
    ));

    let evidence = |name: &str, rows: &str, script: &str| {
        same(flow(name, &[("work/evidence.jsonl", rows)], script).pages());
    };
    let ticket = jsonl(&[note(
        "n1",
        "PROJ-9 https://jira.example.com/browse/PROJ-9 fooBarService",
        "2026-09-01",
    )]);
    evidence("pack-ticket", &ticket, "work linkedin --pack");
    let common = notes(&[
        "Migrated services to gRPC",
        "Added server-side rendering",
        "Built an event-driven pipeline",
        "Shipped the iPhone app",
    ]);
    evidence("pack-common-words", &common, "work linkedin --pack");
    let unusual = notes(&[
        "Rebuilt the BillingHub exporter",
        "Mentored four engineers to promotion",
    ]);
    evidence("pack-unusual-word", &unusual, "work linkedin --pack");
    let approve = "work linkedin --pack\n!write profile.yaml 'approved_words: [billinghub]'\nwork linkedin --pack";
    evidence(
        "pack-approved",
        &notes(&["Rebuilt the BillingHub exporter"]),
        approve,
    );
    let profile = format!("name: {PERSON}\nemployer: {EMPLOYER}\napproved_words: [{EMPLOYER}]\n");
    let rows = notes(&[&format!(
        "Led the {EMPLOYER} migration of the BillingHub exporter"
    )]);
    let files = [
        ("profile.yaml", profile.as_str()),
        ("work/evidence.jsonl", rows.as_str()),
    ];
    same(
        flow("pack-approved-sensitive", &files, "work linkedin --pack")
            .pages()
            .deny(EMPLOYER),
    );
    let files = [
        ("profile.yaml", "sensitive: ['2026-09-01']\n"),
        ("work/evidence.jsonl", &notes(&["Reduced parser latency"])),
    ];
    same(
        flow("pack-blocked", &files, "work linkedin --pack")
            .pages()
            .deny("2026-09-01"),
    );

    let public = "  - {title: Wrote the public design guide for the parser, at: '2026-09-02', impact: cut review time 30%, tags: [design]}\n";
    for (name, row) in [
        (
            "date-at",
            "  - {title: Cut build time in half for the parser, at: 2026-09-01}\n",
        ),
        (
            "int-impact",
            "  - {title: Cut build time in half for the parser, impact: 40}\n",
        ),
        (
            "empty-tags",
            "  - title: Cut build time in half for the parser\n    tags:\n",
        ),
        (
            "nested-tags",
            "  - {title: Cut build time in half for the parser, tags: [[impact]]}\n",
        ),
    ] {
        let rows = format!("proofs:\n{public}{row}");
        same(
            with_proofs(
                &format!("pack-{name}"),
                &rows,
                "",
                &[],
                "work linkedin --pack",
            )
            .deny("Traceback"),
        );
    }
    let link = "proofs:\n  - {title: Wrote the public design guide for the parser, links: ['https://[bad/x/y']}\n";
    same(with_proofs("pack-bad-link", link, "", &[], "work linkedin --pack").deny("Invalid IPv6"));
    let yaml = "proofs: [unclosed, {title: x\n";
    same(with_proofs("pack-bad-yaml", yaml, "", &[], "work linkedin --pack").deny("Traceback"));

    let since = "work linkedin --pack --since yesterday\nwork linkedin --pack --since 2026-13-01\nwork linkedin --pack --since 2026-9-1";
    run("pack-bad-since", &[], since);
    let days = ["2026-08-31", "2026-09-01", "2026-09-02"];
    let titles = [
        "Reduced parser latency",
        "Improved parser throughput",
        "Added parser benchmarks",
    ];
    let rows: Vec<Value> = days
        .iter()
        .zip(titles)
        .map(|(day, title)| note(&format!("note:{day}"), title, day))
        .collect();
    evidence(
        "pack-since",
        &jsonl(&rows),
        "work linkedin --pack --since 2026-09-01",
    );
}

/// #793: a kept link loses its query and fragment, and a link with login
/// details is held back. The recorded Python answers hold no such link.
#[test]
fn a_kept_proof_link_holds_no_login_query_or_fragment() {
    let url = "https://github.com/example/open-tool/pull";
    let login = url.replace("://", "://zorbuser:zorbvalue@");
    let rows = format!(
        "proofs:\n  - title: Wrote the public design guide {url}/4?token=zorbvalue\n    links:\n      - {{url: '{url}/30?access_token=zorbvalue', public: true}}\n      - {{url: '{url}/31#zorbvalue', public: true}}\n      - {{url: '{login}/32', public: true}}\n"
    );
    let mut evidence = note("pr:1", "Cut parser latency", "2026-09-01");
    evidence["url"] = format!("{url}/12?access_token=zorbvalue#zorbvalue").into();
    let (profile, _) = seed();
    let evidence = jsonl(&[evidence]);
    let files = [
        ("profile.yaml", profile.as_str()),
        ("work/evidence.jsonl", evidence.as_str()),
    ];
    let case = with_proofs("pack-link-secrets", &rows, "", &files, PACK);
    let got = play(&case, &Side::Native, map_ids::Ids::default());
    let pages = got["files"].as_object().unwrap();
    let page = pages["out/reports/latest.html"].as_str().unwrap();
    for number in [12, 30, 31] {
        let link = format!("href=\"{url}/{number}\"");
        assert!(page.contains(&link), "{number}: {page}");
    }
    assert!(page.contains("3 link(s) kept, 1 held back"), "{page}");
    for (name, text) in pages.iter().filter(|(name, _)| name.starts_with("out/")) {
        let text = text.as_str().unwrap();
        assert!(!text.contains("zorbvalue"), "{name}");
        assert!(!text.contains("zorbuser"), "{name}");
    }
}

/// The made-up home of one hand-written case.
fn made_up_home() -> Home {
    let home = oracle::prepare_setup(&Setup {
        id: "map-b",
        cli: &[],
        files: &[],
    });
    fs::create_dir_all(&home.data).unwrap();
    fs::write(home.data.join(".plaintext"), "").unwrap();
    home
}

fn native(home: &Home, now: &str, args: &[&str]) -> (Option<i32>, String) {
    let mut cmd = Command::new(BIN);
    cmd.args(args);
    base(&mut cmd, home);
    let got = cmd.env("CAREERBREW_NOW", now).output().unwrap();
    (got.status.code(), String::from_utf8(got.stdout).unwrap())
}

// --- test_data_show.py ---

const ZEBRA: &str = "PROJECTZEBRA";
const CONNECTORS: &str = "connectors:
- kind: jira
  token: keychain:projectzebra.jira
  base_url: https://projectzebra.example
  port: 443
- kind: github
  token: keychain:careerbrew.github
  user: CANARY-PERSON-7Q
  verify: true
  note: null
";

#[test]
fn data_show() {
    let script = "config set work_end 18:00\nconfig set ladder generic-swe\n!stamp\ndata show settings.yaml\n!unchanged";
    let mut sealed = flow("show-sealed", &[], script);
    sealed.sealed = true;
    same(sealed);
    let profile = format!("name: {PERSON}\nemployer: {EMPLOYER}\ncurrent_level: 3\n");
    let files = [("profile.yaml", profile.as_str())];
    same(
        flow("show-redacted", &files, "data show profile.yaml")
            .deny(PERSON)
            .deny(EMPLOYER),
    );
    let files = [("work/connectors.yaml", CONNECTORS)];
    let script = "!stamp\ndata show work/connectors.yaml\n!unchanged";
    let mut refused = flow("show-business", &files, script);
    for secret in ["projectzebra", "keychain", "jira", "443"] {
        refused = refused.deny(secret);
    }
    same(refused);
    let text = format!("title: {ZEBRA}\n");
    let gated = [
        "day/log/2026-10-20.md",
        "ladders/acme.yaml",
        "out/promo-acme-L5.md",
        "plugins/acme/ladders/acme.yaml",
        "out/dashboard.html",
        "research/pages/abc.json",
        "newfolder/notes.yaml",
    ];
    let mut files: Vec<(&str, &str)> = gated.iter().map(|name| (*name, text.as_str())).collect();
    let cache = json!({"value": [{"title": format!("ship {ZEBRA} billing")}]}).to_string();
    files.push(("cache/abc.json", &cache));
    files.push(("jobs/target.yaml", "notice_weeks: 4\n"));
    let script: String = gated
        .iter()
        .chain(&["cache/abc.json"])
        .map(|name| format!("data show {name}\n"))
        .collect();
    let script = format!("{script}data show cache/abc.json --keys\ndata show jobs/target.yaml");
    same(flow("show-gated", &files, &script).deny(ZEBRA));

    let projects = "projects:
  projectzebra:
    created_at: '2026-10-01T09:00:00Z'
    stale_after_days: 7
    sources:
    - {kind: doc, ref: r1}
  projectzebra-two:
    created_at: '2026-10-02T09:00:00Z'
    owner: me
people:
  CANARY-PERSON-7Q: 3
";
    let files = [("work/projects.yaml", projects)];
    let script = "data show work/projects.yaml --keys";
    same(
        flow("show-key-names", &files, script)
            .deny("projectzebra")
            .deny(PERSON),
    );
    let named = format!("name: {PERSON}\n");
    let files = [
        ("work/connectors.yaml", CONNECTORS),
        ("profile.yaml", &named),
    ];
    same(
        flow(
            "show-allowed",
            &files,
            "!business\ndata show work/connectors.yaml",
        )
        .deny(PERSON),
    );

    let files = [("work/connectors.yaml", CONNECTORS)];
    let script = "data encrypt\n!stamp\ndata show work/connectors.yaml --keys\n!unchanged";
    let mut keys = flow("show-keys", &files, script)
        .deny("keychain")
        .deny(PERSON);
    for value in ["projectzebra", "jira", "github", "443", "True"] {
        keys = keys.deny(value);
    }
    keys.sealed = true;
    same(keys);
    let many: serde_json::Map<String, Value> =
        (0..40).map(|i| (format!("t{i:03}"), json!(i))).collect();
    let cards = json!({"What is a heap? (explain it to a junior)": {"due": "2026-10-23", "reps": 2}, ZEBRA: {"due": "2026-10-24", "reps": 1, "lapses": 0}});
    let state = json!({"cards": cards, "by_id": many, "rows": [[1, "a"], [2, null]]}).to_string();
    let script = "data encrypt\ndata show tutor/state.json --keys";
    let mut long = flow("show-long-maps", &[("tutor/state.json", &state)], script)
        .deny(ZEBRA)
        .deny("t000")
        .deny("What is a heap");
    long.sealed = true;
    same(long);
    let rows = jsonl(&[
        json!({"title": ZEBRA, "tags": ["delivery"]}),
        json!({"title": "second", "at": 3}),
    ]);
    let day = format!("# Day\n\nShipped {ZEBRA}\n");
    let rules = format!("rules:\n  - match: {ZEBRA}\n    bad: [unclosed\n");
    let files = [
        ("work/evidence.jsonl", rows.as_str()),
        ("day/log/2026-10-20.md", &day),
        ("work/feed-rules.yaml", &rules),
    ];
    let script = "data encrypt\ndata show work/evidence.jsonl --keys\ndata show day/log/2026-10-20.md --keys\ndata show work/feed-rules.yaml --keys";
    let mut kinds = flow("show-kinds", &files, script).deny(ZEBRA);
    kinds.sealed = true;
    same(kinds);
    let script = "data show ../outside.yaml\ndata show missing.yaml\ndata show work";
    run(
        "show-no-file",
        &[("$R/outside.yaml", "a: 1\n"), ("work/keep.txt", "x\n")],
        script,
    );
}

/// A case-insensitive disk opens `WORK/` as `work/`: the gate must still hold.
/// The answer depends on the disk, so no recording can give it.
#[test]
fn a_business_path_in_another_case_is_still_gated() {
    let home = made_up_home();
    let data = home.data.clone();
    for (name, text) in [
        ("work/connectors.yaml", CONNECTORS),
        ("out/promo-acme-L5.md", "# Promo\nPROJECTZEBRA\n"),
    ] {
        fs::create_dir_all(data.join(name).parent().unwrap()).unwrap();
        fs::write(data.join(name), text).unwrap();
    }
    for (path, real) in [
        ("WORK/connectors.yaml", "work"),
        ("Work/connectors.yaml", "work"),
        ("OUT/promo-acme-L5.md", "out"),
        ("out/PROMO-acme-L5.md", "out"),
    ] {
        let same_disk_name = data.join(real.to_uppercase()).exists();
        let (code, out) = native(&home, ASK, &["data", "show", path]);
        assert_eq!(
            code,
            Some(if same_disk_name { 3 } else { 1 }),
            "{path}: {out}"
        );
        assert!(
            !out.to_lowercase().contains("projectzebra"),
            "{path}: {out}"
        );
    }
}

#[test]
fn agents_are_told_to_use_keys() {
    let text = fs::read_to_string(repo().join("crates/cbcli/registry/registry.json")).unwrap();
    let registry: Value = serde_json::from_str(&text).unwrap();
    let rows = registry["rows"].as_array().unwrap();
    let row = rows.iter().find(|row| row["name"] == "data.show").unwrap();
    assert_eq!(row["ui"], true);
    assert!(row["confirm"].is_null() || row["confirm"] == false);
    assert!(row["agent_note"].as_str().unwrap().contains("--keys"));
}

// --- Work-day questions ---

const ASK: &str = "2026-10-28T09:00:00+00:00";
const CANARY: &str = "zq-question-canary-3";

fn ask(name: &str, files: &[(&str, &str)], script: &str) -> Flow {
    let mut flow = flow(name, files, &format!("init\n{script}")).at(ASK);
    // The programs of the rechecks: a replay has no system tools.
    for (tool, body) in [
        ("tool:true", "exit 0"),
        ("tool:false", "exit 1"),
        ("tool:sh", "exec /bin/sh \"$@\""),
        ("tool:echo", "exec /bin/echo \"$@\""),
        ("tool:touch", "exec /usr/bin/touch \"$@\""),
    ] {
        flow = flow.env(tool, body);
    }
    flow
}

/// A plugin folder for each name, with the work steps of the Python test.
fn steps_plugin(flow: &mut Flow, name: &str, steps: &str) {
    let manifest = format!("name: {name}\nversion: 1.0.0\nwork_steps: {steps}\n");
    flow.files.push((format!("$R/{name}/{PLUGIN}"), manifest));
}

#[test]
fn work_day_questions() {
    let add = "day question add /careerbrew";
    let script = format!("{add} 'Merge the {CANARY} draft?' --option merge --option wait --pick merge --recheck true");
    same(ask("ask-record", &[], &script).deny(CANARY));
    let mut sealed = ask("ask-sealed", &[], &script).deny(CANARY);
    sealed.sealed = true;
    same(sealed);
    let script = format!("@10-28T06:00\n{add} 'still open?' --recheck true\n{add} 'already closed?' --recheck false\n@10-28T08:30\n{add} 'check the link' --recheck https://example.com/pr/1\n@10-28T09:00\nday question recheck --json\nday question list");
    same(ask("ask-recheck", &[], &script).deny("example.com"));
    let script = format!("{add} 'open?' --recheck \"sh -c 'echo {CANARY}; echo {CANARY} >&2; exit 0'\"\n{add} 'shell words stay words' --recheck 'echo {CANARY} > $R/written'\nday question recheck\n!exists $R/written");
    let mut no_shell = ask("ask-no-shell", &[], &script).deny(CANARY);
    no_shell.events = true;
    same(no_shell);

    let script = "plugin add $R/ask-co\nday question add /plugin-step 'approve?' --recheck 'touch $R/ran'\nday question recheck --json\n!exists $R/ran\nplugin add $R/ask-co --allow-exec\nday question recheck --json\n!exists $R/ran";
    let mut exec = ask("ask-allow-exec", &[], script);
    steps_plugin(&mut exec, "ask-co", "[{step: /plugin-step, scope: x}]");
    same(exec);

    let script = format!("{add} 'Ship {CANARY}?' --option ship --option hold --pick ship --recheck true\nday question list\n!business\nday question list");
    same(ask("ask-business", &[], &script));
    let script = format!("{add} 'x?' --option a --pick b\nday question add /not-a-step 'x?' --recheck true\nday question close q-00000000");
    same(ask("ask-bad", &[], &script));
    let script = format!(
        "@10-28T07:00\n{add} 'same?' --recheck true\n@10-28T09:00\n{add} 'same?' --option yes --option no --recheck true"
    );
    same(ask("ask-twice", &[], &script));
    let script = format!("@10-27T17:00\n{add} \"yesterday's ask\" --recheck \"sh -c 'test ! -e $R/done'\"\n@10-28T09:00\nday question list\n!write $R/done x\nday question recheck --json");
    same(ask("ask-carry", &[], &script));
    let row = "day update /careerbrew --status";
    let script = format!("!business\n{row} blocked --needs-you 'Pick a reviewer'\nday question list\n{row} blocked --needs-you 'Pick a reviewer today'\nday question list\n{row} done --needs-you ''\nday question list");
    same(ask("ask-blocked-row", &[], &script));
    let script = format!("config set work_checkouts ''\n{add} 'kept?' --recheck true\n{row} running --handled pr:example/app#1\nday start\nday check\nday question list\n{add} another --recheck true");
    same(ask("ask-writers", &[], &script));

    let script = "config set work_checkouts ''\nplugin add $R/ask-co\nconfig set work_signin_probe false\nday start\nday question list\nday run --json\nday run\nday render\nconfig set work_signin_probe true\nday question recheck --json\nconfig set work_signin_probe false\nday start\nconfig set work_signin_probe true\nday start\nday question list";
    let mut signin = ask("ask-signin", &[], script).pages();
    steps_plugin(
        &mut signin,
        "ask-co",
        "[{step: /review, uses: ['browser:sso']}]",
    );
    same(signin);
    let script = format!("@10-28T07:00\n{add} 'Ship {CANARY}?' --option ship --option hold --pick ship --recheck true\n@10-28T09:00\nday run\nday render");
    same(ask("ask-page", &[], &script).pages().deny(CANARY));
    same(ask("ask-contract", &[], "day run --json"));
    let skill = fs::read_to_string(repo().join("skills/careerbrew-work-day/SKILL.md")).unwrap();
    for text in [
        "never asks the user itself",
        "careerbrew day question recheck",
    ] {
        assert!(skill.contains(text), "{text}");
    }

    let decide = "--recheck https://example.com/decision";
    let script = format!("{row} blocked --needs-you 'Pick a reviewer'\nday question list\nday question close b-$ID\n{row} running\nday question list\n{add} 'same?' {decide}\nday question close q-$ID\n{add} 'same?' {decide}\nday question list\n!business\nday question list");
    same(ask("ask-answered", &[], &script));
    let script = format!("@10-27T17:00\n{row} blocked --needs-you 'Pick a reviewer'\n{add} 'still?' --recheck true\n@10-28T09:00\n{row} blocked --needs-you 'Pick a reviewer'\n{add} 'still?' --recheck true\nday question list\nconfig set work_checkouts ''\nplugin add $R/ask-co\nconfig set work_signin_probe false\nday start\n@10-29T09:00\nday start\nday run --json");
    let mut carried = ask("ask-carried-again", &[], &script);
    steps_plugin(
        &mut carried,
        "ask-co",
        "[{step: /review, uses: ['browser:sso']}]",
    );
    same(carried);
    let script = "plugin add $R/secret-co\nplugin add $R/open-co --allow-exec\nday question add /plugin-step 'approve?' --recheck true --plugin open-co\nday question add /plugin-step 'approve?' --recheck true\nday question recheck --json\nday question list";
    let mut consent = ask("ask-consent", &[], script);
    steps_plugin(
        &mut consent,
        "secret-co",
        "[{step: /plugin-step, scope: x}]",
    );
    steps_plugin(&mut consent, "open-co", "[{step: /other-step, scope: y}]");
    same(consent);
    let script = format!("{row} blocked --needs-you 'Pick a reviewer'\nday question list\nday question close b-$ID\n{row} blocked --needs-you 'Pick a reviewer'\nday question list\nday question close b-$ID\n{add} 'Send the standup draft?' --recheck true\nday question close q-$ID\n@10-30T09:00\n{add} 'Send the standup draft?' --recheck true\nday question list");
    same(ask("ask-next-day", &[], &script));
}

// --- test_issues_38_39.py ---

fn acme(name: &str, body: &str, script: &str) -> Flow {
    let mut flow = flow(name, &[], &format!("plugin add $R/p\n{script}"));
    let manifest = format!("name: acme\nversion: 0.1.0\n{body}");
    flow.files.push((format!("$R/p/{PLUGIN}"), manifest));
    flow
}

fn online(flow: Flow) -> Flow {
    flow.env("CAREERBREW_HTTP_FIXTURES", "<repo>/tests/fixtures/http")
        .env("CB_T", "synthetic")
}

#[test]
fn notes_paths_and_connector_defaults() {
    let script = "work project add billing\nwork project memory billing $R/notes/MEMORY.md";
    run("notes-index", &[], script);
    let script = "work project add billing --memory $R/notes\nwork project show billing";
    let mut folder = flow("notes-folder", &[("$R/notes/.keep", "")], script);
    folder.beside = vec!["notes"];
    same(folder);
    let old = "projects:\n  billing:\n    memory: $R/MEMORY.md\n    sources: []\n";
    run(
        "notes-old-record",
        &[("work/projects.yaml", old)],
        "checkup --offline",
    );

    let defaults = "connector_defaults:\n  jira: {base_url: 'https://jira.example.com', email: me@example.com}\n  github: {api: 'https://github.example.com/api/v3'}\n";
    let script = "connect jira --ref env:CB_T\nconnect github --ref env:CB_T --user me --no-verify\nconnect jira --ref env:CB_T --base-url https://scoped.atlassian.example.com --no-verify";
    same(online(acme("defaults", defaults, script)));
    // Alone, so the saved file shows both values of the plugin before the flag wins.
    let first = "connect jira --ref env:CB_T";
    same(online(acme("defaults-jira", defaults, first)));
    let override_page =
        "connector_defaults:\n  jira: {token_page: 'https://sso.example.com/tokens'}\n";
    let script = "connect github --ref env:CB_T --user me --api https://ghe.example.com/api/v3 --no-verify\nconnect github --ref env:CB_T --user me --api https://api.github.com --no-verify\nconnect jira --ref env:CB_T --base-url https://jira.example.com --email me@example.com --no-verify";
    same(online(acme("token-page", override_page, script)));
    let script = "work project add billing\nwork project source billing chat '#billing-eng'\nwork project show billing\ncheckup --offline\nwork project source billing tracker PROJ-1\nwork project show billing";
    same(acme("agent-reads", "agent_reads: [slack]\n", script));
    same(acme("bad-shape", "agent_reads: slack\n", ""));
}

// Plugin source destinations

#[test]
fn a_plugin_source_outside_the_data_folder_is_written() {
    let script = "plugin new Synthetic --dir $R/plugin-source";
    let mut new = flow("plugin-source", &[], script);
    new.beside = vec!["plugin-source"];
    same(new);
}

// --- test_connectors_machines.py ---

fn connectors(name: &str, list: &[Value], script: &str) -> Flow {
    let text = json!({"connectors": list}).to_string();
    flow(name, &[("work/connectors.yaml", &text)], script)
        .at("2026-10-16T16:00:00+00:00")
        .env("CAREERBREW_HTTP_FIXTURES", "<repo>/tests/fixtures/http")
        .env("CB_TEST_TOKEN", "test-token-not-real")
}

fn every_connector() -> Vec<Value> {
    let token = "env:CB_TEST_TOKEN";
    vec![
        json!({"kind": "github", "token": token, "user": "me"}),
        json!({"kind": "jira", "token": token, "base_url": "https://jira.example.com", "email": "me@example.com"}),
        json!({"kind": "slack", "token": token}),
        json!({"kind": "gdocs", "token": token}),
        json!({"kind": "zoom", "token": token}),
    ]
}

#[test]
fn connectors_and_machine_roles() {
    let collect = "work collect\nwork collect";
    same(
        connectors("collect-all", &every_connector(), collect)
            .deny("PROJECTZEBRA")
            .deny(EMPLOYER),
    );
    let literal = [json!({"kind": "slack", "token": "xoxp-literal-token"})];
    same(
        connectors("collect-literal", &literal, "work collect\nreport latest")
            .deny("xoxp-literal-token"),
    );
    let missing = [json!({"kind": "gdocs", "token": "env:CB_UNSET"})];
    same(connectors(
        "collect-missing",
        &missing,
        "work collect\nreport latest",
    ));

    let policy = "policy:\n  allowed_routes: [local]\n  allowed_connectors: [jira, github]\n  allowed_hosts: [jira.example.com]\n  secret_backends: [keychain, op]\n";
    let list = [
        json!({"kind": "jira", "token": "env:CB_TEST_TOKEN", "base_url": "https://jira.example.com", "email": "me@example.com"}),
        json!({"kind": "github", "token": "op://Work/Jira/token", "user": "me"}),
    ];
    let mut limited = connectors(
        "collect-policy",
        &list,
        "plugin add $R/p\nwork collect\nreport latest",
    )
    .env("tool:op", "echo synthetic-op-token");
    let manifest = format!("name: acme\nversion: 0.1.0\n{policy}");
    limited.files.push((format!("$R/p/{PLUGIN}"), manifest));
    same(limited);

    let list = [
        json!({"kind": "jira", "token": "keychain:careerbrew.jira", "base_url": "https://jira.example.com", "email": "me@example.com"}),
        json!({"kind": "zoom", "token": "op://Work/Jira/token"}),
    ];
    let note = |tool: &str| format!("echo {tool} >> \"$CAREERBREW_HOME/tools.txt\"; echo s3cret");
    same(
        connectors("collect-references", &list, "work collect")
            .env("tool:security", &note("security"))
            .env("tool:op", &note("op"))
            .deny("s3cret"),
    );

    let corporate = [("machine.yaml", "role: corporate\n")];
    run(
        "role-corporate",
        &corporate,
        "jobs strategy\ndrill list\nwork gaps",
    );
    let script = "plugin add <repo>/tests/fixtures/plugin-acme\nmachine show";
    same(flow("role-no-hint", &[], script));
    same(flow("role-hint", &[], script).env("ACME_SSO_TOKEN", "x"));
    let plugin = |name: &str, level: &str| {
        format!("name: {name}\nversion: 1.0.0\npolicy:\n  export_to_personal: {level}\n")
    };
    let files = [
        (format!("$R/a/{PLUGIN}"), plugin("acme", "full")),
        (format!("$R/b/{PLUGIN}"), plugin("other", "none")),
    ];
    let mut strictest = flow(
        "policy-strictest",
        &[],
        "plugin add $R/a\nplugin add $R/b\nplugin list",
    );
    strictest.files.extend(files);
    same(strictest);
    let script = "init\nmachine set corporate\n!exists jobs\ninit\n!exists jobs\nmachine set personal\ninit\n!write jobs/applications.jsonl '{\"company\": \"x\", \"stage\": \"applied\"}'\nmachine set corporate";
    run("role-switch", &[], script);
}

// --- Standup rows and proof checks (#271) ---

const STANDUP: &str = "2026-10-19T09:40:00";

fn standup_files() -> Vec<(String, String)> {
    let rows = json!([
        {"title": "Order export", "status": "In review", "owner": "me", "keys": ["PROJ-21"]},
        {"title": "Billing ledger", "status": "Done", "owner": "me", "keys": ["PROJ-40"]},
        {"title": "Search ranking", "status": "In progress", "owner": "Ana", "keys": ["PROJ-50"]},
    ]);
    let pr = |n: u32, key: &str, at: &str| json!({"tags": [], "origin": "user", "id": format!("pr:acme/shop#{n}"), "kind": "pr", "repo": "acme/shop", "title": format!("{key} the export endpoint"), "url": format!("https://github.example.com/acme/shop/pull/{n}"), "at": at});
    let evidence = jsonl(&[
        pr(12, "PROJ-21 add", "2026-10-16T14:00:00-04:00"),
        pr(9, "PROJ-40 close", "2026-10-14T14:00:00-04:00"),
    ]);
    vec![
        ("$R/rows.json".into(), rows.to_string()),
        ("$R/empty.json".into(), "[]".into()),
        ("work/evidence.jsonl".into(), evidence),
    ]
}

/// A standup home with the rows of the Python test saved.
fn standup(name: &str, inputs: &[Value], script: &str) -> Flow {
    let script = format!("work standup --rows $R/rows.json\n{script}");
    let mut flow = flow(name, &[], &script).pages().env("TZ", "Etc/GMT+4");
    flow.now = STANDUP;
    flow.files = standup_files();
    for (n, input) in inputs.iter().enumerate() {
        flow.files
            .push((format!("$R/in{n}.json"), input.to_string()));
    }
    flow
}

fn proof(at: &str, url: &str, source: &str, quote: &str) -> Value {
    json!({"source": source, "url": url, "checked_at": at, "quote": quote})
}

const PULL: &str = "https://github.example.com/acme/shop/pull/12";

fn good() -> Value {
    proof("2026-10-19T09:30", PULL, "github", "Merged on Friday")
}

fn check(verdict: &str, proofs: &[Value], reason: &str) -> Value {
    json!({"verdict": verdict, "proofs": proofs, "reason": reason})
}

const PROVE: &str = "work standup --proof $R/in0.json";

#[test]
fn standup_rows_and_proofs() {
    same(standup(
        "standup-hidden",
        &[json!({"Billing ledger": "Closed the ledger."})],
        "work standup --talk $R/in0.json",
    ));
    same(standup("standup-first", &[], "work standup"));
    let talk = json!({"Billing ledger": "Closed the ledger. Next: the audit."});
    let extra = json!([{"title": "Ranking sync", "at": "2026-10-16T15:00", "kind": "meeting", "row": "Search ranking"}]);
    same(standup(
        "standup-talk-extra",
        &[talk, extra],
        "work standup --talk $R/in0.json --extra $R/in1.json",
    ));
    let chat = proof(
        "2026-10-19T09:30",
        "https://chat.example.com/archives/C1/p2",
        "chat",
        "Ana: shipped the ranking flag",
    );
    let both = json!({"Order export": check("pass", &[good()], ""), "Search ranking": check("pass", &[chat], "")});
    same(standup("standup-proved", &[both], PROVE));
    let changed_proof = |key: &str, value: &str| {
        let mut out = good();
        out[key] = value.into();
        out
    };
    let cases = [
        check("fail", &[good()], "the PR was reverted"),
        check("pass", &[], ""),
        check("pass", &[changed_proof("url", "ftp://example.com/x")], ""),
        check("pass", &[changed_proof("source", "")], ""),
        check("pass", &[changed_proof("quote", "")], ""),
        check("pass", &[changed_proof("checked_at", "soon")], ""),
        check(
            "pass",
            &[changed_proof("checked_at", "2026-10-16T09:00")],
            "",
        ),
        check(
            "pass",
            &[good(), changed_proof("checked_at", "2026-10-19T08:30")],
            "",
        ),
        check(
            "pass",
            &[changed_proof("checked_at", "2026-10-19T11:00")],
            "",
        ),
    ];
    for (n, case) in cases.into_iter().enumerate() {
        let input = json!({"Order export": case});
        same(standup(
            &format!("standup-failed-{n}"),
            &[input],
            &format!("!business\n{PROVE} --show"),
        ));
    }
    same(standup("standup-no-entry", &[json!({})], PROVE));
    let one = json!({"Order export": check("pass", &[good()], "")});
    let script = format!("{PROVE}\n@10-19T14:31\nwork standup\nconfig set standup_proof_minutes 120\nwork standup\nconfig set standup_proof_minutes 0");
    same(standup("standup-stale", &[one], &script));
    let zebra = proof("2026-10-19T09:30", PULL, "github", "PROJECTZEBRA merged");
    let secret = json!({"Order export": check("pass", &[zebra], "")});
    let shipped = json!({"Order export": "Shipped it."});
    // The first run keeps the notes, so their sealed form shows. The second drops them.
    for (name, later) in [
        ("standup-sealed", ""),
        ("standup-dropped", "\n@10-20T15:00\nwork standup"),
    ] {
        let script = format!("{PROVE}\nwork standup --talk $R/in1.json{later}");
        let mut sealed = standup(name, &[secret.clone(), shipped.clone()], &script);
        sealed.sealed = true;
        same(sealed);
    }
    let empty = [json!({}), json!([])];
    let script = "work standup --rows $R/empty.json\nwork standup --talk $R/in0.json --extra $R/in1.json --proof $R/in0.json";
    same(standup("standup-cleared", &empty, script));
    same(standup(
        "standup-next-day",
        &[],
        "work standup\n@10-20T13:00\nwork standup",
    ));
    let failed = json!({"Order export": check("fail", &[good()], "PROJECTOKAPI reverted"), "Search ranking": check("pass", &[good()], "")});
    let script = format!("{PROVE}\n!business\nwork standup --show");
    let mut shown = standup("standup-show", &[failed], &script);
    shown.events = true;
    same(shown);
}

// --- test_issue_438.py ---

const RULES: &str = "work project rules sample --json";
const SET: &str = "work project rules-set sample --yes";

fn rules(name: &str, script: &str) -> Flow {
    flow(
        name,
        &[],
        &format!("init\nwork project add sample\n{script}"),
    )
}

#[test]
fn project_rules() {
    let script = format!("!business\n{SET} --text 'Skip example repository'\n{RULES}");
    same(rules("rules-save", &script));
    let script = format!(
        "!business\n{SET} --text first\n{SET} --text second\n{RULES}\n{SET} --clear\n{RULES}"
    );
    same(rules("rules-replace", &script));
    let open = "work session open sample";
    let script = format!("!business\n{open} --id session-1\n{SET} --text old\n{RULES}\n{SET} --text new\n{open}\n{RULES}");
    same(rules("rules-latest", &script));
    let canary = "synthetic-rule-canary-438";
    let script = format!("{SET} --text {canary}\n{RULES}");
    same(rules("rules-restricted", &script).deny(canary));
    same(rules("rules-none", RULES));
    let script = format!("work project rules-set sample --text first\n{RULES}");
    same(rules("rules-unconfirmed", &script));
    let script = format!("{SET} --text {canary}\n{open} --id session-privacy\nwork project list --json\nwork session list --json\nday run --json");
    let mut private = rules("rules-private", &script).deny(canary);
    private.events = true;
    same(private);
}

// --- Weekly metrics sharing ---

fn metrics(name: &str, files: &[(&str, &str)], script: &str) -> Flow {
    let mut flow = flow(name, files, script)
        .env("CAREERBREW_METRICS_DIR", "$R/metrics")
        .env("TZ", "Etc/GMT+4");
    flow.beside = vec!["metrics"];
    flow
}

#[test]
fn machine_ids_can_be_all_digits_or_all_letters() {
    let home = made_up_home();
    let mut seen = map_ids::Ids::default();
    for id in ["1234567890123456", "abcdefabcdefabcd", "1234567890123456"] {
        let text = format!(r#""machine_id": "{id}", "value": 1234567890123456"#);
        let token = if id.starts_with('a') {
            "<id1>"
        } else {
            "<id0>"
        };
        assert_eq!(
            mask(&text, &home, &mut seen),
            format!(r#""machine_id": "{token}", "value": 1234567890123456"#)
        );
    }
}

#[test]
fn numeric_ids_keep_their_slots_without_hiding_dates() {
    let home = oracle::prepare_setup(&Setup {
        id: "numeric-ids",
        cli: &[],
        files: &[],
    });
    let mut seen = map_ids::Ids::default();
    let text = r#"{"machine_id": "9424124653285668", "id":"agent-task-20261020", "date":20261020}"#;
    assert_eq!(
        mask(text, &home, &mut seen),
        r#"{"machine_id": "<id0>", "id":"agent-task-<id1>", "date":20261020}"#
    );
    assert_eq!(
        mask("agent-task-20261020", &home, &mut seen),
        "agent-task-<id1>"
    );
    assert_eq!(
        map_ids::first("20261020 feed-task-12345678"),
        Some("12345678")
    );
    assert_eq!(map_ids::first("proof-pack-20261020 9424124653285668"), None);
    let mut recorded = map_ids::Ids::recorded(&json!("agent-task-12345678"));
    assert_eq!(
        recorded.mask("agent-task-12345678 agent-task-87654321"),
        "agent-task-12345678 agent-task-<id0>"
    );
}

#[test]
fn weekly_numbers() {
    let weekly = "metrics weekly";
    same(metrics(
        "metrics-off",
        &[],
        "metrics weekly\n!exists $R/metrics",
    ));
    let script = format!("work note 'Shipped for {EMPLOYER} with {PERSON}' --tags delivery\nwork task 'Call {PERSON}' --impact 3 --urgency 3 --hours 1 --why synthetic\nconfig set metrics_share true\n{weekly}");
    same(metrics("metrics-on", &[], &script));
    let script = "work note 'Shipped the importer' --tags delivery\nmetrics weekly --dry-run";
    let mut sunday = metrics("metrics-sunday", &[], script);
    sunday.now = "2026-10-25T20:09:00-04:00";
    same(sunday);
    let log = jsonl(&[
        json!({"ts": "2026-10-25T02:00:00Z", "event": "x"}),
        json!({"ts": "2026-10-25T14:00:00Z", "event": "x"}),
    ]);
    let mut days = metrics(
        "metrics-days",
        &[("logs/events.jsonl", &log)],
        "metrics weekly --dry-run",
    );
    days.now = "2026-10-25T20:09:00-04:00";
    same(days);
    let script =
        "plugin add $R/p\nconfig set metrics_share true\nmetrics weekly\n!exists $R/metrics";
    let mut forbidden = metrics("metrics-forbidden", &[], script);
    let manifest = "name: acme\nversion: 0.1.0\npolicy: {metrics_share: false}\n";
    forbidden
        .files
        .push((format!("$R/p/{PLUGIN}"), manifest.into()));
    same(forbidden);
}

/// An output file that is a link: Python replaces a link to a plain file, and
/// refuses a link to a protected record (#2592).
#[test]
fn weekly_numbers_over_an_output_link() {
    const OUT: &str = "$R/metrics/weekly-2026-W43.json";
    // The name, the file written first, and what the output link leads to.
    for (name, file, target) in [
        ("metrics-link-plain", "$R/plain.txt", "$R/plain.txt"),
        (
            "metrics-link-protected",
            "$D/work/protected.txt",
            "$D/work/protected.txt",
        ),
        ("metrics-link-folder", "$R/folder/kept.txt", "$R/folder"),
        (
            "metrics-link-plugins",
            "$D/plugins/plain.txt",
            "$D/plugins/plain.txt",
        ),
        ("metrics-link-out", "$D/out/plain.txt", "$D/out/plain.txt"),
    ] {
        let script = format!("config set metrics_share true\n!write {file} old\n!link {OUT} {target}\nmetrics weekly\n!is-link {OUT}\n!read {file}");
        let mut case = metrics(name, &[], &script);
        case.errors = true;
        case.events = true;
        same(case);
    }
    // A broken link is replaced, and nothing appears where it led.
    let script = format!("config set metrics_share true\n!link {OUT} $R/missing.txt\nmetrics weekly\n!is-link {OUT}\n!exists $R/missing.txt");
    let mut broken = metrics("metrics-link-broken", &[], &script);
    broken.errors = true;
    broken.events = true;
    same(broken);
}

/// The web paths of the owner: the standup view, the rules actions and a
/// reader's report on a card (public cards). One test, because the
/// web front reads the environment of this process.
#[test]
fn the_web_app_shows_no_failed_rows_and_saves_rules_only_when_confirmed() {
    use careerbrew_web::{actions_run, http::Request, server};
    let mut home = made_up_home();
    with_env(&mut home, "TZ", "Etc/GMT+4");
    let data = home.data.clone();
    let root = data.parent().unwrap().to_owned();
    fs::create_dir_all(data.join("work")).unwrap();
    fs::create_dir_all(data.join("day")).unwrap();
    // The stored web token is the owner's proof for a web action.
    // The command checks its age against the wall clock.
    let token = json!({"token": "a".repeat(43), "created": chrono::Utc::now().to_rfc3339()});
    fs::write(data.join("day/web-token.json"), token.to_string()).unwrap();
    for (name, text) in standup_files() {
        match name.strip_prefix("$R/") {
            Some(name) => fs::write(root.join(name), text).unwrap(),
            None => fs::write(data.join(name), text).unwrap(),
        }
    }
    let failed = json!({"Order export": check("fail", &[good()], "PROJECTOKAPI reverted")});
    fs::write(root.join("proof.json"), failed.to_string()).unwrap();
    let deck = root.join("public-cards");
    with_env(&mut home, DECK, deck.to_str().unwrap());
    let cli = |args: &[&str]| {
        let (code, out) = native(&home, STANDUP, args);
        assert_eq!(code, Some(0), "{args:?}: {out}");
    };
    for (flag, file) in [("--rows", "rows.json"), ("--proof", "proof.json")] {
        cli(&["work", "standup", flag, root.join(file).to_str().unwrap()]);
    }
    for (key, value) in [
        ("HOME", home.home.clone()),
        (
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(data.clone()),
        ),
        ("CAREERBREW_KEY_FILE", PathBuf::from(&home.key)),
        ("CAREERBREW_NATIVE_BIN", PathBuf::from(BIN)),
        ("CAREERBREW_NATIVE_REPO", repo()),
    ] {
        std::env::set_var(key, value);
    }
    std::env::set_var("CAREERBREW_NOW", STANDUP);
    std::env::set_var("CAREERBREW_EVENTS", "off");
    // The page's runs ask no model, as the runs above.
    std::env::set_var("CAREERBREW_LLM", "off");
    std::env::set_var("TZ", "Etc/GMT+4");
    std::env::set_var(DECK, &deck);
    let state = server::State::new(
        careerbrew_vault::transfer::Context::from_env().unwrap(),
        8765,
        Some("synthetic".into()),
        repo().join("web/dist"),
    );
    let request = Request {
        method: "GET".into(),
        target: "/api/standup".into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:8765".into()),
            ("X-Careerbrew-Token".into(), "synthetic".into()),
        ],
        http09: false,
    };
    let server::Outcome::Answer(answer) = state.handle(&request, b"") else {
        panic!("the standup view went to Python");
    };
    assert_eq!(answer.status, 200);
    let view: Value = serde_json::from_slice(&answer.body).unwrap();
    assert!(view.get("failed").is_none(), "{view}");
    assert_eq!(view["counts"]["failed"], 1);
    assert_eq!(view["updated"], "updated 09:40");
    assert!(!view.to_string().contains("PROJECTOKAPI"));
    assert!(!view["rows"].to_string().contains("Order export"));

    let act = |id: &str, body: Value| {
        let answer = actions_run::post(&format!("/api/actions/{id}"), &body);
        match answer.expect("run here") {
            Ok(answer) => careerbrew_web::json::dumps(&answer),
            Err((_, message)) => message,
        }
    };
    fs::write(data.join("work/connectors.yaml"), CONNECTORS).unwrap();
    let shown = act(
        "data.show",
        json!({"values": {"file": "work/connectors.yaml"}}),
    );
    assert!(
        shown.contains("\"exit\": 0") && shown.contains("kind: jira"),
        "{shown}"
    );
    let body = json!({"values": {"file": "work/connectors.yaml", "keys": true}});
    let shown = act("data.show", body);
    assert!(shown.contains("\"exit\": 0"), "{shown}");
    let projects = "projects:\n  projectzebra: {owner: me}\n";
    fs::write(data.join("work/projects.yaml"), projects).unwrap();
    let body = json!({"values": {"file": "work/projects.yaml", "keys": true}});
    let shown = act("data.show", body);
    assert!(
        shown.contains("\"exit\": 0") && shown.contains("projects.projectzebra: map"),
        "{shown}"
    );
    fs::remove_file(data.join("work/projects.yaml")).unwrap();
    cli(&["work", "project", "add", "sample"]);
    let read = json!({"values": {"name": "sample", "json": true}});
    let refused = act(
        "work.project.rules-set",
        json!({"values": {"name": "sample", "text": "second"}}),
    );
    assert!(refused.contains("confirm"), "{refused}");
    let shown = act("work.project.rules", read.clone());
    assert!(shown.contains(r#"\"rules\": \"\""#), "{shown}");
    let note = "Led the ZorblaxGateway migration";
    cli(&[
        "work",
        "note",
        note,
        "--tags",
        "impact",
        "--impact",
        "cut pages 40%",
    ]);
    let (code, hidden) = native(&home, STANDUP, &["work", "linkedin", "--show"]);
    assert_eq!(code, Some(0), "{hidden}");
    let saved = fs::read_to_string(data.join("out/linkedin.md")).unwrap();
    for term in ["ZorblaxGateway", "40%"] {
        assert!(!hidden.contains(term), "{hidden}");
        assert!(saved.contains(term), "{saved}");
    }
    let shown = act("work.linkedin", json!({"values": {"show": true}}));
    let response: Value = serde_json::from_str(&shown).unwrap();
    assert_eq!(response["exit"], 0, "{shown}");
    let output = response["output"].as_str().unwrap();
    assert!(
        output.contains("never posts")
            && output.contains("• Led the ZorblaxGateway migration: cut pages 40%.")
            && output.contains("may be internal names: ZorblaxGateway"),
        "{shown}"
    );
    let saved = act(
        "work.project.rules-set",
        json!({"values": {"name": "sample", "text": "Owner rule"}, "confirm": true}),
    );
    assert!(saved.contains("\"exit\": 0"), "{saved}");
    let shown = act("work.project.rules", read);
    assert!(
        shown.contains("\"exit\": 0") && shown.contains("Owner rule"),
        "{shown}"
    );

    let publish = |row: Value| {
        let input = data.join("in.json");
        fs::write(&input, json!({"cards": [row]}).to_string()).unwrap();
        native(
            &home,
            STANDUP,
            &["cards", "publish", input.to_str().unwrap()],
        )
        .0
    };
    let queue = || -> Value {
        let (_, out) = native(&home, STANDUP, &["cards", "explain-queue", "--json"]);
        serde_json::from_str::<Value>(&out).unwrap()["cards"].take()
    };
    let http = |method: &str, target: &str, body: String| -> (u16, Value) {
        let request = Request {
            method: method.into(),
            target: target.into(),
            headers: vec![
                ("Host".into(), "127.0.0.1:8765".into()),
                ("X-Careerbrew-Token".into(), "synthetic".into()),
                ("Content-Length".into(), body.len().to_string()),
            ],
            http09: false,
        };
        let server::Outcome::Answer(answer) = state.handle(&request, body.as_bytes()) else {
            panic!("{target} went to Python");
        };
        let value = serde_json::from_slice(&answer.body).unwrap();
        (answer.status, value)
    };
    let report = |id: &str| {
        let body = json!({"note": "the example is wrong"}).to_string();
        http("POST", &format!("/api/explanations/{id}/flag"), body)
    };
    let studied = || http("GET", "/api/cards", String::new()).1["queue"].clone();
    let explained = |card: &Value| {
        let text = card["explanation"].as_str().unwrap();
        assert!(text.starts_with("## In plain words"), "{card}");
    };
    assert_eq!(publish(card(HEAP)), Some(0));
    let id = format!("kb-{}", source_id(HEAP));
    let (status, response) = report(&id);
    assert_eq!(status, 200);
    assert_eq!(response["flag"]["note"], "the example is wrong");
    let waiting = queue();
    assert_eq!(waiting.as_array().unwrap().len(), 1, "{waiting}");
    assert_eq!(
        waiting[0]["reason"],
        "a reader reported: the example is wrong"
    );
    assert_eq!(waiting[0]["rewrite"], id.as_str());
    assert_eq!(
        publish(changed(card(HEAP), "rewrite", id.clone().into())),
        Some(0)
    );
    assert_eq!(careerbrew_tutor::public::flags(&data).unwrap(), json!({}));
    assert_eq!(queue(), json!([]));
    assert_eq!(report("kb-nope").0, 404);

    // A public card alone is studyable, with its explanation.
    let shown = studied();
    assert_eq!(shown.as_array().unwrap().len(), 1, "{shown}");
    assert_eq!(shown[0]["id"], id.as_str());
    assert_eq!(shown[0]["deck"], "public");
    explained(&shown[0]);

    // The owner's own card gets the explanation and hides the public one.
    cli(&[
        "cards",
        "add",
        "what is a HEAP",
        "my words",
        "--tags",
        "Computer Science",
        "--deck",
        "notion",
    ]);
    let shown = studied();
    assert_eq!(shown.as_array().unwrap().len(), 1, "{shown}");
    assert!(shown[0]["id"].as_str().unwrap().starts_with("notion-"));
    explained(&shown[0]);

    // One library page per public card, and one per private explanation.
    assert_eq!(publish(card("What is a stack?")), Some(0));
    let question = "What did I ship at my last job?";
    assert_eq!(
        publish(changed(card(question), "private", true.into())),
        Some(0)
    );
    let pages = http("GET", "/api/library", String::new()).1["pages"].clone();
    let listed: Vec<(&str, &str)> = pages
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["title"].as_str().unwrap(), p["section"].as_str().unwrap()))
        .collect();
    assert_eq!(
        listed,
        [
            (HEAP, "knowledge:computer science"),
            ("What is a stack?", "knowledge:computer science"),
            (question, "my-explanations"),
        ]
    );
    let page = http("GET", &format!("/api/library/{id}"), String::new()).1;
    let markdown = page["markdown"].as_str().unwrap();
    assert!(markdown.starts_with("**Short answer.**"), "{page}");

    // The owner's card of a personal question gets the private explanation.
    cli(&[
        "cards",
        "add",
        question,
        "x",
        "--tags",
        "Behavioural",
        "--deck",
        "notion",
    ]);
    let shown = studied();
    let own = shown.as_array().unwrap().iter().find(|card| {
        card["question"] == question && card["id"].as_str().unwrap().starts_with("notion-")
    });
    explained(own.unwrap_or_else(|| panic!("{shown}")));
}

#[test]
fn a_project_session_is_told_to_read_the_rules() {
    let (code, plan) = native(&made_up_home(), ASK, &["day", "run", "--json"]);
    assert_eq!(code, Some(0));
    for text in [
        "At the start of each project-session pass",
        "careerbrew work project rules <project>",
    ] {
        assert!(plan.contains(text), "{text}");
    }
}

// --- public cards ---

const DECK: &str = "CAREERBREW_PUBLIC_CARDS";

fn explanation() -> String {
    let body = ["word"; 40].join(" ");
    [
        "## In plain words",
        "## How it works",
        "## Example",
        "## Common mistakes",
        "## In the interview",
    ]
    .map(|section| format!("{section}\n{body}"))
    .join("\n\n")
}

/// The first 12 digits of the question's hash, as `public.qhash` gives them.
fn source_id(question: &str) -> String {
    let normal: Vec<String> = question
        .to_lowercase()
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect();
    let text = format!("{}\0", json!(normal.join(" ")));
    careerbrew_day::sha256_hex(&text)[..12].to_owned()
}

fn card(question: &str) -> Value {
    json!({"source_id": source_id(question), "question": question,
        "answer": "A tree where each parent is ordered before its children.",
        "topic": "computer science", "tags": ["heap"], "explanation": explanation()})
}

fn changed(mut card: Value, key: &str, value: Value) -> Value {
    card[key] = value;
    card
}

/// A flow with a public deck of its own, outside the data folder, and one
/// publish input per list.
fn cards(name: &str, inputs: &[Vec<Value>], files: &[(&str, &str)], script: &str) -> Flow {
    let mut flow = flow(name, files, script).env(DECK, "$R/public-cards");
    flow.beside = vec!["public-cards"];
    for (n, rows) in inputs.iter().enumerate() {
        flow.files
            .push((format!("in{n}.json"), json!({"cards": rows}).to_string()));
    }
    flow
}

const HEAP: &str = "What is a heap?";
const PUBLISH: &str = "cards publish $D/in0.json";
const DRY: &str = "cards publish $D/in0.json --dry-run";

fn owner_card(question: &str, answer: &str, tags: &str) -> String {
    format!("cards add '{question}' '{answer}' --tags '{tags}' --deck notion\n")
}

#[test]
fn public_cards() {
    let one = [vec![card(HEAP)]];
    let script = format!("{PUBLISH}\ncards public-check\ncards next --json");
    same(cards("cards-publish", &one, &[], &script));
    let short = changed(
        card(HEAP),
        "explanation",
        "## In plain words\ntoo short".into(),
    );
    let rows = [vec![card("What is a stack?"), short]];
    same(cards("cards-below-bar", &rows, &[], PUBLISH));
    let leaky = changed(
        card(HEAP),
        "explanation",
        format!("{}\nAt {EMPLOYER} we did this.", explanation()).into(),
    );
    let profile = format!("name: {PERSON}\nemployer: {EMPLOYER}\n");
    same(
        cards(
            "cards-personal",
            &[vec![leaky]],
            &[("profile.yaml", &profile)],
            PUBLISH,
        )
        .deny(EMPLOYER),
    );

    let script = format!(
        "{}{PUBLISH}\ncards next --json",
        owner_card("what is a HEAP", "my words", "Computer Science")
    );
    same(cards(
        "cards-owner",
        &[vec![card("what is a HEAP")]],
        &[],
        &script,
    ));
    let script = format!(
        "{}{}cards explain-queue --json",
        owner_card("What is a trie?", "prefix tree", "Computer Science"),
        owner_card(
            "Tell me about a conflict",
            &format!("my story with {PERSON}"),
            "Behavioural"
        )
    );
    same(cards("cards-queue", &[], &[], &script).deny(PERSON));

    let question = "What did I ship at my last job?";
    let skip = json!({"source_id": source_id(question), "skip": true, "reason": "personal"});
    let private = changed(card(question), "private", true.into());
    let script = format!(
        "{}{PUBLISH}\ncards explain-queue --json\ncards publish $D/in1.json\ncards explain-queue --json\ncards next --json",
        owner_card(question, "x", "Behavioural")
    );
    let mut sealed = cards("cards-private", &[vec![skip], vec![private]], &[], &script);
    sealed.sealed = true;
    same(sealed);

    let old = json!({"cards": [{"id": format!("kb-{}", source_id(HEAP)), "question": HEAP, "answer": "A tree where each parent is ordered before its children.", "topic": "computer science", "tags": ["heap"], "explanation": explanation(), "match": [], "prompt": "older000"}]});
    let files = [("$R/public-cards/computer-science.yaml", old.to_string())];
    let owner = owner_card(HEAP, "x", "Computer Science");
    let script = format!("{owner}cards explain-queue --json");
    same(cards(
        "cards-older-prompt",
        &[],
        &[(files[0].0, &files[0].1)],
        &script,
    ));
    let grade = "cards grade notion-$ID again\n";
    let script = format!("{PUBLISH}\ncards explain-queue --json\n{owner}{grade}{grade}{grade}cards explain-queue --json");
    same(cards("cards-lapses", &one, &[], &script));
    same(flow("cards-committed", &[], "cards public-check").env(DECK, "<repo>/knowledge/cards"));

    let link = |extra: &str| {
        changed(
            card(HEAP),
            "explanation",
            format!("{}{extra}", explanation()).into(),
        )
    };
    let inputs = [
        vec![link("\n`proxy_pass http://localhost:8080;`")],
        vec![link(" http://evil.test/x")],
        vec![link(
            "\n`<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">`",
        )],
    ];
    let script = format!(
        "{}{}cards explain-queue --json\n{DRY}\ncards publish $D/in1.json --dry-run\ncards publish $D/in2.json --dry-run",
        owner_card("What is a trie?", "x", "CS"),
        owner_card("what is a TRIE", "y", "CS")
    );
    same(cards("cards-duplicates", &inputs, &[], &script));
    let inputs = [
        vec![link(" At zzcorp we shipped it.")],
        vec![link(" Zzcorporation too.")],
    ];
    let script = format!("{DRY}\ncards publish $D/in1.json --dry-run");
    same(cards(
        "cards-strict",
        &inputs,
        &[("sensitive-terms.txt", "Zzcorp\n")],
        &script,
    ));

    let behavioural = |q: &str| changed(card(q), "topic", "behavioural".into());
    let inputs = [
        vec![behavioural("Why do you want to join Zentrovia?")],
        vec![behavioural("Why Stripe?")],
        vec![behavioural(
            "How do you answer \"Why this company?\" in an interview?",
        )],
    ];
    let script = format!("{PUBLISH}\ncards publish $D/in1.json\ncards publish $D/in2.json");
    same(cards("cards-why-company", &inputs, &[], &script));

    let applied = jsonl(&[
        json!({"company": "Quillbox", "tier": "practice", "stage": "applied", "at": "2026-11-01T10:00:00+00:00"}),
    ]);
    let inputs = [
        vec![card("What does Quillbox's interview loop look like?")],
        vec![card("What is a Quillboxes-free design?")],
    ];
    let script = format!("{PUBLISH}\ncards publish $D/in1.json");
    same(cards(
        "cards-applied",
        &inputs,
        &[("jobs/applications.jsonl", &applied)],
        &script,
    ));

    let planted = |id: &str, q: &str, topic: &str| {
        json!({"cards": [{"id": id, "question": q, "answer": "Because of its products and values.", "topic": topic, "tags": [], "explanation": explanation(), "match": []}]}).to_string()
    };
    let zentrovia = planted("kb-planted", "Why Zentrovia?", "behavioural");
    same(cards(
        "cards-planted",
        &[],
        &[("$R/public-cards/behavioural.yaml", &zentrovia)],
        "cards public-check",
    ));
    let named = planted("kb-q", "What does Quillbox ship?", "general");
    let log = jsonl(&[json!({"company": "Quillbox", "stage": "applied"})]);
    let files = [
        ("$R/public-cards/general.yaml", named.as_str()),
        ("jobs/applications.jsonl", log.as_str()),
    ];
    same(cards("cards-gate", &[], &files, "cards public-check"));

    // The last probe shows that the check sees a `jobs` folder when there is one.
    let script = format!("{PUBLISH}\n!exists $D/jobs\n!write jobs/.keep x\n!exists $D/jobs");
    let mut quiet = cards("cards-no-jobs-folder", &one, &[], &script);
    quiet.errors = true;
    same(quiet);

    let questions = [
        "Why Kafka over RabbitMQ?",
        "Why TCP uses a three-way handshake?",
        "Why do you want to join Stripe's team?",
        "Why do you want to join Google Cloud?",
        "Why did you apply to Zentrovia?",
        "Why are you interested in working at Zentrovia?",
    ];
    let inputs: Vec<Vec<Value>> = questions.iter().map(|q| vec![card(q)]).collect();
    let script: String = (0..questions.len())
        .map(|n| format!("cards publish $D/in{n}.json --dry-run\n"))
        .collect();
    same(cards("cards-technology", &inputs, &[], &script));

    let log = jsonl(&[
        json!({"company": "Linear", "stage": "applied"}),
        json!({"company": "Quillbox, Inc.", "stage": "applied"}),
    ]);
    let inputs: Vec<Vec<Value>> = [
        "What is linear search?",
        "How does Linear plan its cycles?",
        "What does Quillbox ship?",
    ]
    .iter()
    .map(|q| vec![card(q)])
    .collect();
    let script: String = (0..3)
        .map(|n| format!("cards publish $D/in{n}.json --dry-run\n"))
        .collect();
    same(cards(
        "cards-spelling",
        &inputs,
        &[("jobs/applications.jsonl", &log)],
        &script,
    ));
    let odd = "[\"not a row\"]\n{\"company\": \"Quillbox\"}\n";
    let inputs = [vec![card("What does Quillbox ship?")]];
    same(cards(
        "cards-odd-log",
        &inputs,
        &[("jobs/applications.jsonl", odd)],
        DRY,
    ));
}

#[test]
fn the_generic_why_card_is_in_the_committed_deck() {
    let mut files = Vec::new();
    walk_files(&repo().join("knowledge/cards"), &mut files);
    let holds = |path: &PathBuf| {
        fs::read_to_string(path)
            .unwrap()
            .contains("id: kb-182800cfcc4c\n")
    };
    assert!(files.iter().any(holds));
}

// --- Outlook connector ---

const OUTLOOK: &str = r#"{"connectors": [{"kind": "outlook", "token": "env:CB_TEST_TOKEN"}]}"#;
const DEVICE: &str = r#"{"connectors": [{"kind": "outlook", "auth": "device", "client_id": "test-client", "token": "keychain:careerbrew.outlook.refresh"}]}"#;

fn legacy(extra: Value) -> Value {
    let mut account = json!({"name": "work", "kind": "graph", "token": "keychain:careerbrew.graph", "me": ["self@example.com"]});
    for (key, value) in extra.as_object().unwrap() {
        account[key] = value.clone();
    }
    account
}

/// A keychain that has no `careerbrew.graph` item.
const NO_STATIC_TOKEN: &str =
    "case \"$*\" in *careerbrew.graph*) exit 44 ;; esac\necho synthetic-token";

fn mail(name: &str, accounts: &[Value], connectors: &str, script: &str) -> Flow {
    let accounts = json!({"accounts": accounts}).to_string();
    let files = [
        ("mail.yaml", accounts.as_str()),
        ("work/connectors.yaml", connectors),
    ];
    flow(name, &files, script)
        .at("2026-10-19T10:00:00+00:00")
        .env("CB_TEST_TOKEN", "test-token-not-real")
        .env("CB_OTHER_MAIL", "test-token-not-real")
        .env("tool:security", "echo synthetic-token")
}

fn outlook(name: &str, script: &str) -> Flow {
    flow(name, &[("work/connectors.yaml", OUTLOOK)], script)
        .at("2026-10-19T10:00:00+00:00")
        .env("CAREERBREW_HTTP_FIXTURES", "<repo>/tests/fixtures/http")
        .env("CB_TEST_TOKEN", "test-token-not-real")
}

/// Answers every request of one flow with the given status.
fn refusing(status: u16) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut request = [0; 4096];
            let _ = stream.read(&mut request);
            let reply = format!("HTTP/1.1 {status} test-provider-response\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            let _ = stream.write_all(reply.as_bytes());
        }
    });
    port
}

#[test]
fn outlook_connector() {
    same(outlook(
        "outlook-guide",
        "connect outlook --ref env:CB_TEST_TOKEN",
    ));
    same(outlook("outlook-collect", "work collect"));
    same(outlook("outlook-meetings", "!business\nday plan\nday next"));
    // The flag that an expired sign-in leaves stays in the folder (#2510).
    let mut flagged = outlook("outlook-after-an-expiry", "!business\nday plan\nday next");
    flagged.files.push((
        "work/outlook-auth.json".into(),
        r#"{"reconnect": false}"#.into(),
    ));
    same(flagged);
    let calendar = r#"{"calendars": [{"kind": "graph", "token": "env:CB_TEST_TOKEN"}]}"#;
    let mut doubled = outlook("outlook-not-doubled", "!business\nday plan\nday next");
    doubled
        .files
        .push(("day/calendars.yaml".into(), calendar.into()));
    same(doubled);
    same(outlook("outlook-mail", "mail scan"));
    same(outlook(
        "outlook-verify",
        "connect outlook --ref env:CB_TEST_TOKEN",
    ));
    let mut off = outlook(
        "outlook-policy",
        "plugin add $R/p\n!business\nday plan\nmail scan",
    );
    let manifest = "name: acme\nversion: 0.1.0\npolicy:\n  allowed_connectors: [github]\n  agent_may_read_business: true\n";
    off.files.push((format!("$R/p/{PLUGIN}"), manifest.into()));
    off.steps.retain(|step| step[0] != "!business");
    same(off);

    let token = r#"{"access_token":"synthetic-access","expires_in":3600}"#;
    let inbox = r#"{"value":[{"id":"invite","subject":"Interview invite"},{"id":"own","from":{"emailAddress":{"address":"self@example.com"}}}]}"#;
    let mut once = mail(
        "mail-device-once",
        &[legacy(json!({}))],
        DEVICE,
        "mail scan",
    )
    .env("CAREERBREW_HTTP_FIXTURES", "$R/fx")
    // Only the device sign-in token exists: a read of the old account fails.
    .env("tool:security", NO_STATIC_TOKEN);
    once.files.extend([
        (
            "$R/fx/login.microsoftonline.com/organizations_oauth2_v2.0_token.json".into(),
            token.into(),
        ),
        (
            "$R/fx/graph.microsoft.com/v1.0_me_mailFolders_inbox_messages.json".into(),
            inbox.into(),
        ),
    ]);
    same(once);
    // The control: the old account alone reads the missing token.
    same(
        mail(
            "mail-static-token-missing",
            &[legacy(json!({}))],
            r#"{"connectors": []}"#,
            "mail scan",
        )
        .env("CAREERBREW_HTTP_FIXTURES", "<repo>/tests/fixtures/http")
        .env("tool:security", NO_STATIC_TOKEN),
    );
    for (name, other) in [
        ("other-token", json!({"token": "env:CB_OTHER_MAIL"})),
        (
            "other-api",
            json!({"api": "https://graph.example.com/v1.0"}),
        ),
        ("other-auth", json!({"auth": "device"})),
    ] {
        let name = format!("mail-{name}");
        same(
            mail(&name, &[legacy(other)], DEVICE, "mail scan")
                .env("CAREERBREW_HTTP_FIXTURES", "<repo>/tests/fixtures/http"),
        );
    }
    let mut scoped = mail(
        "mail-scope",
        &[legacy(json!({"machine": "personal"}))],
        DEVICE,
        "mail scan",
    );
    scoped
        .files
        .push(("machine.yaml".into(), "role: corporate\n".into()));
    same(scoped);
    for (name, auth, status) in [
        ("static-401", None, 401),
        ("static-403", None, 403),
        ("device-401", Some("device"), 401),
    ] {
        let account = legacy(
            json!({"auth": auth, "api": "http://127.0.0.1:$PORT/v1.0", "token": "env:CB_TEST_TOKEN"}),
        );
        let mut refused = mail(
            &format!("mail-{name}"),
            &[account],
            r#"{"connectors": []}"#,
            "mail scan",
        )
        .deny("test-provider-response");
        if auth.is_some() {
            refused = refused.env("CAREERBREW_HTTP_FIXTURES", "");
        }
        refused.port = refusing(status);
        same(refused);
    }
}

// --- LinkedIn draft ---

const NOTES: &str = "work linkedin --show";

/// Notes of one kind, one per title, so the flow sends the titles of the test.
fn titled(titles: &[&str]) -> String {
    let rows: Vec<Value> = titles
        .iter()
        .enumerate()
        .map(|(i, title)| {
            let mut row = note(&format!("n{i}"), title, &format!("{}-06-01", 2019 + i));
            row["tags"] = json!(["impact"]);
            row
        })
        .collect();
    jsonl(&rows)
}

fn linkedin(name: &str, titles: &[&str], script: &str) -> Flow {
    let rows = titled(titles);
    flow(name, &[("work/evidence.jsonl", &rows)], script).pages()
}

#[test]
fn linkedin_block() {
    let profile = format!("name: {PERSON}\nemployer: {EMPLOYER}\n");
    let row = |id: &str, kind: &str, title: &str, at: &str, tag: &str| json!({"id": id, "kind": kind, "title": title, "at": at, "tags": [tag], "origin": "user"});
    let mut commit = row(
        "git:payments-core:1",
        "commit",
        "perf: cut p99 latency 40% in payments-core",
        "2026-09-01",
        "impact",
    );
    commit["repo"] = "payments-core".into();
    let mut jira = row(
        "jira:PROJ-102",
        "jira",
        "PROJ-102: Migrate billing to new queue",
        "2026-09-15",
        "impact",
    );
    jira["url"] = "https://jira.example.com/browse/PROJ-102".into();
    let title = format!("Led the {EMPLOYER} incident review");
    let mut review = row("note:1", "note", &title, "2026-09-20", "ownership");
    review["impact"] = "MTTR down from 3 hours to 40 minutes".into();
    let slack = row(
        "slack:1",
        "slack",
        "Recognition in #eng-wins",
        "2026-09-21",
        "collaboration",
    );
    let mut chore = row(
        "git:x:2",
        "commit",
        "chore: bump deps",
        "2026-09-22",
        "impact",
    );
    chore["tags"] = json!([]);
    let seed = jsonl(&[commit, jira, review, slack, chore]);
    let files = [
        ("profile.yaml", profile.as_str()),
        ("work/evidence.jsonl", seed.as_str()),
    ];
    let mut block = flow(
        "linkedin-block",
        &files,
        "work linkedin --role 'Senior Software Engineer'",
    )
    .pages();
    for text in [EMPLOYER, PERSON, "PROJ-102", "payments-core", "#eng-wins"] {
        block = block.deny(text);
    }
    same(block);
    let shown = "work linkedin --show\n!business\nwork linkedin --show";
    same(flow("linkedin-show", &files, shown).pages().deny(EMPLOYER));

    let forbid = "name: acme\nversion: 0.1.0\npolicy:\n  public_metrics: false\n";
    let figures = [
        "Grew checkout revenue to 1.2 million dollars a quarter.",
        "Scaled the queue to 50000 requests per second.",
        "Onboarded 300 enterprise customers.",
        "Cut build time from 40 to 12 minutes",
        "Scaled checkout to 50000 orders per hour: revenue up 25%",
        "Mentored four engineers to promotion",
        "Hired a dozen engineers, cutting hiring time by half",
        "Led one of the largest migrations",
        "Built one-click deploys",
    ];
    let script = "plugin add $R/p\nwork linkedin\nwork linkedin --max 10";
    for (name, rows) in [
        ("linkedin-no-metrics", seed.clone()),
        ("linkedin-figures", titled(&figures)),
    ] {
        let files = [
            ("profile.yaml", profile.as_str()),
            ("work/evidence.jsonl", rows.as_str()),
        ];
        let mut quiet = flow(name, &files, script).pages();
        quiet.files.push((format!("$R/p/{PLUGIN}"), forbid.into()));
        same(quiet);
    }

    let long: Vec<String> = (0..10)
        .map(|i| {
            format!(
                "Delivered result number {i} {}",
                "for the platform team ".repeat(20)
            )
        })
        .collect();
    let long: Vec<&str> = long.iter().map(String::as_str).collect();
    same(linkedin("linkedin-limit", &long, "work linkedin --max 10"));

    let mail = concat!(
        "fix: email bob@corp.example.com; acme/infra#12 (#123) svc.corp.example.com ~/work/svc and /",
        "Users/me/x projectzebrav2"
    );
    let script = format!("work note '{mail}' --tags impact --impact 'cut pages 50%; see oncall.corp.example.com'\nwork linkedin --show");
    let files = [
        ("profile.yaml", profile.as_str()),
        ("work/evidence.jsonl", seed.as_str()),
        ("sensitive-terms.txt", "PROJECTZEBRA\n"),
    ];
    same(flow("linkedin-scrub", &files, &script).pages());
    same(linkedin(
        "linkedin-slashes",
        &["Built CI/CD for read/write paths"],
        NOTES,
    ));
    same(linkedin(
        "linkedin-gutted",
        &[
            concat!(
                "see https://a.example.com/x/y/z and 10.0.",
                "0.1 and go/dash and @bob"
            ),
            "Cut build time 30% for the mobile team",
        ],
        NOTES,
    ));
    let suspect = "work note 'Led the ZorblaxGateway migration' --tags impact --impact 'cut pages 40%'\nwork linkedin --show\n!business\nwork linkedin --show";
    same(flow("linkedin-suspect", &[], suspect).pages());
    let words = [
        "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel",
    ];
    let shipped: Vec<String> = words
        .iter()
        .map(|word| format!("Shipped the {word} rollout"))
        .collect();
    let shipped: Vec<&str> = shipped.iter().map(String::as_str).collect();
    same(linkedin(
        "linkedin-ties",
        &shipped,
        "work linkedin --max 6\nwork linkedin --pack",
    ));
    // Two flows: each run writes the block over the one before.
    let mut role = linkedin(
        "linkedin-role",
        &["Cut build time 30%"],
        "work linkedin --role 'Lead Engineer, Zorblax Payments'",
    );
    role.files
        .push(("sensitive-terms.txt".into(), "Zorblax\n".into()));
    same(role);
    let mut quiet = linkedin(
        "linkedin-role-quiet",
        &["Cut build time 30%"],
        "plugin add $R/p\nwork linkedin --role 'Lead Engineer, 3rd Platform'",
    );
    quiet.files.push((format!("$R/p/{PLUGIN}"), forbid.into()));
    same(quiet);
}

// --- Day sessions page ---

const WATCHED: &str = "zq-daypage-canary-7";

fn host(sessions: Value) -> String {
    json!({"sessions": sessions, "decisions": [format!("keep the {WATCHED} plan")],
        "merged": [{"repo": "alpha", "number": 2, "url": "https://github.com/example/alpha/pull/2", "kind": "feat"}]})
    .to_string()
}

fn usual_host() -> String {
    host(json!([
        {"id": "h-run", "title": "alpha", "cwd": "/w/alpha", "branch": "feat/a", "pr": "https://github.com/example/alpha/pull/3", "ci": "pending", "running": true, "last": format!("building {WATCHED}"), "waits": "CI", "deadline": "14:00"},
        {"id": "h-idle", "title": "beta"},
    ]))
}

fn day_page(home: &Home, args: &[&str], input: &str) -> (Option<i32>, String) {
    let mut cmd = Command::new(BIN);
    cmd.args(["day", "sessions-page"]).args(args);
    base(&mut cmd, home);
    cmd.env("CAREERBREW_NOW", ASK);
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let got = child.wait_with_output().unwrap();
    (got.status.code(), String::from_utf8(got.stdout).unwrap())
}

fn latest(home: &Home, ext: &str) -> String {
    fs::read_to_string(home.data.join(format!("out/reports/latest.{ext}"))).unwrap()
}

#[test]
fn the_host_document_is_checked_strictly() {
    let home = made_up_home();
    let one = |session: Value| json!({"sessions": [session]}).to_string();
    let with = |key: &str, value: Value| {
        let mut row = json!({"id": "a", "title": "t"});
        row[key] = value;
        one(row)
    };
    let merged = |number: Value, kind: &str| {
        json!({"sessions": [], "merged": [{"repo": "r", "number": number, "url": "https://x.example/2", "kind": kind}]}).to_string()
    };
    let many: Vec<Value> = (0..201)
        .map(|n| json!({"id": format!("s{n}"), "title": "t"}))
        .collect();
    let cases = [
        ("not json".to_owned(), "not valid JSON"),
        ("[]".into(), "input: must be an object"),
        (json!({"merged": []}).to_string(), "missing 'sessions'"),
        (
            json!({"sessions": [], "extra": 1}).to_string(),
            "unknown key",
        ),
        (with("color", "red".into()), "sessions[0]: unknown key"),
        (one(json!({"id": "a"})), "missing 'title'"),
        (
            with("title", 3.into()),
            "sessions[0].title: must be a string",
        ),
        (
            with("running", "yes".into()),
            "running: must be true or false",
        ),
        (with("title", "x".repeat(121).into()), "longer than 120"),
        (with("title", "two\nlines".into()), "one line"),
        (with("id", "a b".into()), "sessions[0].id"),
        (
            json!({"sessions": [{"id": "a", "title": "t"}, {"id": "a", "title": "u"}]}).to_string(),
            "listed twice",
        ),
        (with("ci", "green".into()), "sessions[0].ci"),
        (with("pr", "javascript:alert(1)".into()), "https:// link"),
        (merged("2".into(), "feat"), "positive whole number"),
        (merged(2.into(), "docs"), "merged[0].kind"),
        (
            json!({"sessions": [], "decisions": [5]}).to_string(),
            "decisions[0]: must be a string",
        ),
        (json!({"sessions": many}).to_string(), "more than 200"),
    ];
    for (input, says) in cases {
        let (code, out) = day_page(&home, &[], &input);
        assert!(
            code == Some(2) && out.contains(says),
            "{says}: {code:?} {out}"
        );
    }
    let (code, out) = day_page(&home, &[], &with("title", WATCHED.repeat(20).into()));
    assert_eq!(code, Some(2));
    assert!(!out.contains(WATCHED), "{out}");
}

#[test]
fn the_session_page_escapes_cells_and_keeps_text_out_of_the_summary() {
    let home = made_up_home();
    let title = format!("<script>{WATCHED}</script>");
    let day = json!({"day": "2026-10-28", "handled": {}, "rows": [], "questions": [{"id": "q2", "step": "session:x", "text": format!("<img src=x> {WATCHED}"), "options": [], "pick": "", "createdAt": ASK, "recheck": "", "source": "agent"}]});
    fs::create_dir_all(home.data.join("day")).unwrap();
    fs::write(home.data.join("day/work-2026-10-28.json"), day.to_string()).unwrap();
    let input = host(
        json!([{"id": "x", "title": title, "pr": "https://github.com/example/a/pull/9", "running": true}]),
    );
    let (code, out) = day_page(&home, &[], &input);
    assert!(code == Some(0) && !out.contains(WATCHED), "{code:?} {out}");
    assert!(
        out.contains("page: ") && out.contains("day-sessions: ok"),
        "{out}"
    );
    let page = latest(&home, "html");
    assert!(!page.contains("<script>") && !page.contains("<img"));
    assert!(page.contains("&lt;script&gt;") && page.contains("&lt;img"));
    assert!(page
        .contains(r#"href="https://github.com/example/a/pull/9" target="_blank" rel="noopener""#));
    let (code, summary) = native(&home, ASK, &["report", "latest", "--json"]);
    assert!(code == Some(0) && !summary.contains(WATCHED), "{summary}");
    let summary: Value = serde_json::from_str(&summary).unwrap();
    assert_eq!(summary["done"], json!([]));
    let (code, out) = day_page(
        &home,
        &[],
        &json!({"sessions": [], "bad": WATCHED}).to_string(),
    );
    assert!(code == Some(2) && out.contains("unknown key"), "{out}");
}

#[test]
fn a_host_only_session_is_working_when_running_else_soon() {
    let home = made_up_home();
    assert_eq!(day_page(&home, &[], &usual_host()).0, Some(0));
    let report: Value = serde_json::from_str(&latest(&home, "json")).unwrap();
    assert_eq!(report["counts"]["soon"], 1);
    assert_eq!(report["counts"]["working"], 1);
    // The session that waits (beta) is above the one that runs.
    let page = latest(&home, "html");
    assert!(page.find("beta").unwrap() < page.find("feat/a").unwrap());
}

#[test]
fn merged_change_is_shown_only_with_a_before_number() {
    let home = made_up_home();
    let counts =
        || serde_json::from_str::<Value>(&latest(&home, "json")).unwrap()["counts"].clone();
    assert_eq!(day_page(&home, &[], &usual_host()).0, Some(0));
    assert!(counts().get("merged_change_pct").is_none(), "{}", counts());
    let before = json!({"at": "2026-10-27T09:00:00+00:00", "counts": {"prs_merged": 2}, "run": "day-sessions", "seq": 4});
    let name = "out/reports/day-sessions-20261027-090000.json";
    fs::write(home.data.join(name), before.to_string()).unwrap();
    assert_eq!(day_page(&home, &[], &usual_host()).0, Some(0));
    assert_eq!(counts()["merged_change_pct"], -50);
}

#[test]
fn the_days_artifact_link_is_saved_and_read_back() {
    let home = made_up_home();
    let link = "https://claude.ai/artifact/example-1";
    assert_eq!(day_page(&home, &["--show-url"], "").0, Some(1));
    assert_eq!(day_page(&home, &["--save-url", link], "").0, Some(0));
    let (code, out) = day_page(&home, &["--show-url"], "");
    assert_eq!((code, out.trim()), (Some(0), link));
    let bad = "http://not-https.example";
    assert_eq!(day_page(&home, &["--save-url", bad], "").0, Some(2));
}

// Weekly export destinations

#[test]
fn weekly_numbers_never_land_in_protected_data() {
    for sealed in [false, true] {
        let mut home = made_up_home();
        if sealed {
            fs::remove_file(home.data.join(".plaintext")).unwrap();
        }
        let shared = ["config", "set", "metrics_share", "true"];
        assert_eq!(native(&home, ASK, &shared).0, Some(0));
        let protected = home.data.join("work");
        fs::create_dir_all(&protected).unwrap();
        let original = protected.join("existing.json");
        fs::write(&original, "synthetic original").unwrap();
        let link = home.home.join("linked-work");
        std::os::unix::fs::symlink(&protected, &link).unwrap();
        let external = home.home.join("external");
        fs::create_dir(&external).unwrap();
        std::os::unix::fs::symlink(&original, external.join("weekly-2026-W44.json")).unwrap();
        for dir in [protected.join("metrics"), link.join("metrics")] {
            with_env(&mut home, "CAREERBREW_METRICS_DIR", dir.to_str().unwrap());
            let (code, out) = native(&home, ASK, &["metrics", "weekly"]);
            assert!(
                code == Some(1)
                    && out.starts_with("error: The weekly metrics")
                    && out.contains("outside the protected folders of the data folder"),
                "{sealed} {dir:?}: {code:?} {out}"
            );
            assert_eq!(fs::read_to_string(&original).unwrap(), "synthetic original");
            // Nothing new in the protected folder, a temporary file included.
            assert_eq!(fs::read_dir(&protected).unwrap().count(), 1);
            // The collection writes the machine id, so it did not run.
            assert!(!home.data.join("metrics-share.json").exists());
        }
        // A link to a record is refused with Python's words, and stays.
        with_env(
            &mut home,
            "CAREERBREW_METRICS_DIR",
            external.to_str().unwrap(),
        );
        let (code, out) = native(&home, ASK, &["metrics", "weekly"]);
        assert!(
            code == Some(2)
                && out.starts_with("error: metrics output cannot be in a protected data root"),
            "{sealed}: {code:?} {out}"
        );
        assert!(external.join("weekly-2026-W44.json").is_symlink());
        assert_eq!(fs::read_to_string(&original).unwrap(), "synthetic original");
        assert_eq!(fs::read_dir(&protected).unwrap().count(), 1);
    }
}

fn map_session(home: &Home, args: &[&str]) {
    let (code, out) = native(home, ASK, args);
    assert_eq!(code, Some(0), "{args:?}: {out}");
}

fn page_counts(home: &Home) -> [i64; 4] {
    let report: Value = serde_json::from_str(&latest(home, "json")).unwrap();
    ["now", "soon", "working", "done"].map(|key| report["counts"][key].as_i64().unwrap())
}

#[test]
fn host_and_careerbrew_sessions_merge_by_id_and_sort_by_attention() {
    let home = made_up_home();
    for (project, id) in [("alpha", "h-run"), ("gamma", "cb-only"), ("beta", "h-idle")] {
        map_session(&home, &["work", "project", "add", project]);
        map_session(&home, &["work", "session", "open", project, "--id", id]);
    }
    map_session(
        &home,
        &["work", "session", "handoff", "h-idle", "All pushed"],
    );
    let day = json!({"day": "2026-10-28", "handled": {}, "rows": [], "questions": [{"id": "q1", "step": "session:h-run", "text": "approve the plan?", "options": [], "pick": "", "createdAt": ASK, "recheck": "", "source": "agent"}]});
    fs::create_dir_all(home.data.join("day")).unwrap();
    fs::write(home.data.join("day/work-2026-10-28.json"), day.to_string()).unwrap();
    let input = host(json!([
        {"id": "h-run", "title": "zulu-run", "running": true},
        {"id": "h-idle", "title": "yank-idle"},
    ]));
    let (code, out) = day_page(&home, &[], &input);
    assert_eq!(code, Some(0), "{out}");
    // Three sessions, not five: the host and careerbrew rows merge by id.
    // The open ask keeps h-run at `now` although the host says it runs.
    assert_eq!(page_counts(&home), [1, 1, 0, 1]);
    let page = latest(&home, "html");
    // The "Needed from you" table stands above, so read the Sessions table only.
    let table = page
        .split_once("<h2 id=\"t-sessions\">")
        .and_then(|(_, rest)| rest.split_once("</section>"))
        .unwrap_or_else(|| panic!("no Sessions table: {page}"))
        .0;
    let rows: Vec<&str> = table
        .split("<tr>")
        .filter(|row| row.contains("<td"))
        .take(3)
        .collect();
    assert_eq!(rows.len(), 3, "{table}");
    // now, soon, done
    for (row, title) in rows.iter().zip(["zulu-run", "gamma", "yank-idle"]) {
        assert!(row.contains(title), "{title}: {table}");
    }
    assert!(rows[0].contains("approve the plan?"), "{table}");
}

#[test]
fn a_running_host_session_lifts_a_careerbrew_session_to_working() {
    let home = made_up_home();
    map_session(&home, &["work", "project", "add", "alpha"]);
    map_session(
        &home,
        &["work", "session", "open", "alpha", "--id", "h-run"],
    );
    let (code, out) = day_page(&home, &[], &usual_host());
    assert_eq!(code, Some(0), "{out}");
    // careerbrew alone says `soon` for h-run; h-idle is host-only.
    assert_eq!(page_counts(&home), [0, 1, 1, 0]);
    let page = latest(&home, "html");
    let table = page
        .split_once("<h2 id=\"t-sessions\">")
        .unwrap()
        .1
        .split_once("</section>")
        .unwrap()
        .0;
    for cell in ["🟢 alpha", "🟡 beta"] {
        assert!(table.contains(cell), "{cell}: {table}");
    }
}

#[test]
fn a_saved_link_that_is_not_http_is_never_a_link_on_the_page() {
    let home = made_up_home();
    map_session(&home, &["work", "project", "add", "alpha"]);
    map_session(&home, &["work", "session", "open", "alpha", "--id", "cb"]);
    map_session(&home, &["work", "session", "handoff", "cb", "All pushed"]);
    let path = home.data.join("work/sessions.json");
    let mut saved: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    saved["sessions"][0]["handoff_link"] = json!("javascript:alert(1)");
    fs::write(&path, saved.to_string()).unwrap();
    let (code, out) = day_page(&home, &[], &usual_host());
    assert_eq!(code, Some(0), "{out}");
    let page = latest(&home, "html");
    assert!(!page.contains("href=\"javascript:"), "{page}");
}
