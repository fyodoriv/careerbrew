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
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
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

fn hex_id(word: &str) -> bool {
    word.len() >= 8
        && word.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && word.bytes().any(|b| b.is_ascii_digit())
        && word.bytes().any(|b| b.is_ascii_alphabetic())
}

/// Folder names become marks, and random ids become `<idN>` in order.
fn mask(text: &str, home: &Home, seen: &mut Vec<String>) -> String {
    let root = home._dir.path().to_str().unwrap();
    let text = text
        .replace(home.home.to_str().unwrap(), "<home>")
        .replace(root, "<root>")
        .replace(common::repo().to_str().unwrap(), "<repo>");
    let mut out = String::new();
    for part in text.split_inclusive(|ch: char| !ch.is_ascii_alphanumeric()) {
        let end = part
            .find(|ch: char| !ch.is_ascii_alphanumeric())
            .unwrap_or(part.len());
        let (word, rest) = part.split_at(end);
        if hex_id(word) {
            let found = seen.iter().position(|id| id == word).unwrap_or_else(|| {
                seen.push(word.into());
                seen.len() - 1
            });
            out += &format!("<id{found}>");
        } else {
            out += word;
        }
        out += rest;
    }
    out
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

fn saved(home: &Home, flow: &Flow, seen: &mut Vec<String>) -> BTreeMap<String, String> {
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
        let skipped = name.starts_with("logs/")
            || name.starts_with("plugins/")
            || name.ends_with(".lock")
            || (name.contains("/.git/") && !name.ends_with(".git/HEAD"))
            || (page && !(flow.pages && (name.ends_with(".html") || name.ends_with(".json"))));
        if skipped {
            continue;
        }
        let raw = fs::read(&path).unwrap();
        let text = if raw.starts_with(careerbrew_vault::MAGIC) {
            "<sealed>".to_owned()
        } else {
            String::from_utf8_lossy(&raw).into_owned()
        };
        if flow.files.iter().any(|(n, t)| *n == name && *t == text) {
            continue;
        }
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

fn play(flow: &Flow, side: &Side) -> Value {
    let mut home = oracle::prepare_setup(&Setup {
        id: "map-b",
        cli: &[],
        files: &[],
    });
    if flow.steps.iter().any(|step| step[0] == "checkup") {
        synthetic_index(&mut home);
        fake_tools(&mut home, &[("sysctl", "echo 0")]);
        with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    }
    let data = home.data.to_str().unwrap().to_owned();
    let root = home.data.parent().unwrap().to_str().unwrap().to_owned();
    let repo = common::repo().display().to_string();
    let fill = |text: &str| {
        text.replace("$D", &data)
            .replace("$R", &root)
            .replace("<repo>", &repo)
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
    let (mut said, mut seen, mut last) = (Vec::new(), Vec::new(), String::new());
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
            Side::Native => {
                let mut cmd = Command::new(BIN);
                cmd.args(&args);
                base(&mut cmd, &home);
                cmd
            }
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
        let out = String::from_utf8_lossy(&got.stdout).into_owned();
        let err = String::from_utf8_lossy(&got.stderr).into_owned();
        if matches!(side, Side::Native) {
            assert_ne!(got.status.code(), Some(64), "{} handed over", flow.name);
            for text in &flow.deny {
                assert!(
                    !out.contains(text) && !err.contains(text),
                    "{}: {text}",
                    flow.name
                );
            }
        }
        if let Some(id) = out
            .split(|ch: char| !ch.is_ascii_alphanumeric())
            .find(|word| hex_id(word))
        {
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
    let files = saved(&home, flow, &mut seen);
    json!({"said": said, "files": files, "events": events})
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
    let want = oracle::answer(&key, inputs, || play(&flow, &Side::Python));
    let got = play(&flow, &Side::Native);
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

// --- test_proof_pack.py ---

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

// --- test_issue_261.py ---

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

// --- test_issue_423_plugin_source.py ---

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

// --- test_issue_271.py ---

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

// --- test_metrics_share.py ---

fn metrics(name: &str, files: &[(&str, &str)], script: &str) -> Flow {
    let mut flow = flow(name, files, script)
        .env("CAREERBREW_METRICS_DIR", "$R/metrics")
        .env("TZ", "Etc/GMT+4");
    flow.beside = vec!["metrics"];
    flow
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

/// The two web paths of the owner: the standup view and the rules actions.
/// One test, because the web front reads the environment of this process.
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
    let cli = |args: &[&str]| {
        let (code, out) = native(&home, STANDUP, args);
        assert_eq!(code, Some(0), "{args:?}: {out}");
    };
    for (flag, file) in [("--rows", "rows.json"), ("--proof", "proof.json")] {
        cli(&["work", "standup", flag, root.join(file).to_str().unwrap()]);
    }
    for (key, value) in [
        ("HOME", home.home.clone()),
        ("CAREERBREW_HOME", data.clone()),
        ("CAREERBREW_KEY_FILE", PathBuf::from(&home.key)),
        ("CAREERBREW_NATIVE_BIN", PathBuf::from(BIN)),
        ("CAREERBREW_NATIVE_REPO", repo()),
    ] {
        std::env::set_var(key, value);
    }
    std::env::set_var("CAREERBREW_NOW", STANDUP);
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("TZ", "Etc/GMT+4");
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
