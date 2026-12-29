//! Part C of the unit test map (#2088): one test for each Python file. A flow
//! is a made-up data folder and a script. Python's answers to the whole flow
//! are recorded; a normal run compares the Rust program with them. Random ids
//! become `<idN>` in the order in which they show.
//!
//! A script has one command on each line, with `$D` for the data folder and
//! `$ID` for the last id shown. `@10-29` sets the clock to that day of 2026.
//! `!write <file> <text>` writes a file.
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
use std::{collections::BTreeMap, fs, path::Path};

const NOW: &str = "2026-10-20T09:00:00+00:00";

type Step = Vec<String>;

struct Flow {
    name: String,
    files: Vec<(String, String)>,
    steps: Vec<Step>,
    env: Vec<(&'static str, String)>,
    /// Saved data is encrypted, as in a real home.
    sealed: bool,
    /// Compare only the saved files under this folder.
    keep: &'static str,
}

/// The words of one line. Quotes hold a word that has spaces.
fn words(line: &str) -> Step {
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
    let owned = |(a, b): &(&str, &str)| (a.to_string(), b.to_string());
    let lines = script.lines().map(str::trim);
    Flow {
        name: name.into(),
        files: files.iter().map(owned).collect(),
        steps: lines.filter(|line| !line.is_empty()).map(words).collect(),
        env: Vec::new(),
        sealed: false,
        keep: "",
    }
}

fn mask(text: &str, home: &Home, seen: &mut map_ids::Ids) -> String {
    let root = home._dir.path().to_str().unwrap();
    let text = text
        .replace(root, "<root>")
        .replace(common::repo().to_str().unwrap(), "<repo>");
    seen.mask(&text)
}

/// A saved cycle holds the file time of its input and the age from it.
fn without_file_times(text: &str) -> String {
    let key = "\"acquired_at\": \"";
    let mut parts = text.split(key);
    let mut out = parts.next().unwrap().to_owned();
    for part in parts {
        out = out + key + &part[part.find('"').unwrap()..];
    }
    let float = |word: &str| word.contains('.') && word.parse::<f64>().is_ok();
    out.split_inclusive([' ', ',', '\n'])
        .map(|part| {
            let word = part.trim_end_matches([' ', ',', '\n']);
            if float(word) {
                part.replacen(word, "<f>", 1)
            } else {
                part.to_owned()
            }
        })
        .collect()
}

fn saved(
    dir: &Path,
    home: &Home,
    flow: &Flow,
    seen: &mut map_ids::Ids,
) -> BTreeMap<String, String> {
    let mut paths = Vec::new();
    let mut open = vec![dir.to_path_buf()];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else {
                paths.push(path);
            }
        }
    }
    paths.sort();
    let mut out = BTreeMap::new();
    for path in paths {
        let name = path.strip_prefix(dir).unwrap().to_str().unwrap().to_owned();
        // Rust also indexes verified saves (#58, session_ask_complete).
        if name.starts_with("drafts/waiting/") && name.ends_with(".json") {
            continue;
        }
        // Reports and logs hold facts about the machine.
        let skipped = name.starts_with("logs/") || name.starts_with("out/");
        if skipped || name.ends_with(".lock") || !name.starts_with(flow.keep) {
            continue;
        }
        let raw = fs::read(&path).unwrap();
        let text = if raw.starts_with(careerbrew_vault::MAGIC) {
            "<sealed>".to_owned()
        } else {
            String::from_utf8_lossy(&raw).into_owned()
        };
        // Intentional difference (#1): the saved work day says its schema
        // version and when it was written.
        let text = if name.starts_with("day/work-2") {
            common::before_schema(&text)
        } else {
            text
        };
        if flow.files.iter().any(|(n, t)| *n == name && *t == text) {
            continue;
        }
        let text = if name.ends_with("cycles.jsonl") {
            without_file_times(&text)
        } else {
            text
        };
        out.insert(mask(&name, home, seen), mask(&text, home, seen));
    }
    out
}

/// `checkup` also checks this machine, so its exit code and other rows differ
/// from one machine to the next. Keep its row about project sources.
fn project_rows(data: &Path) -> Value {
    let Ok(text) = fs::read(data.join("out/reports/latest.json")) else {
        return json!("no report");
    };
    let report: Value = serde_json::from_slice(&text).unwrap();
    let mut rows = Vec::new();
    for key in ["blockers", "done"] {
        for row in report[key].as_array().unwrap() {
            let label = row["label"].as_str().unwrap();
            if label.contains("project sources") {
                rows.push(json!([key, label]));
            }
        }
    }
    json!(rows)
}

fn play(flow: &Flow, side: &Side, mut seen: map_ids::Ids) -> Value {
    let mut home = oracle::prepare_setup(&Setup {
        id: "map-c",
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
    // `checkup` reads this machine. Give it the made-up one of the checkup tests.
    if flow.steps.iter().any(|step| step[0] == "checkup") {
        synthetic_index(&mut home);
        fake_tools(&mut home, &[("sysctl", "echo 0")]);
        with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    }
    let data = home.data.to_str().unwrap().to_owned();
    let repo = common::repo().display().to_string();
    fs::create_dir_all(&home.data).unwrap();
    for (name, text) in &flow.files {
        let path = home.data.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text.replace("$D", &data)).unwrap();
    }
    if !flow.sealed {
        fs::write(home.data.join(".plaintext"), "").unwrap();
    }
    let (mut now, mut last) = (NOW.to_owned(), String::new());
    let (mut said, mut events) = (Vec::new(), Vec::new());
    for step in &flow.steps {
        if let Some(day) = step[0].strip_prefix('@') {
            let time = if day.contains('T') { "" } else { "T09:00" };
            now = format!("2026-{day}{time}:00+00:00");
            continue;
        }
        if step[0] == "!write" {
            let path = home.data.join(&step[1]);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, step[2].replace("$D", &data)).unwrap();
            continue;
        }
        let args: Vec<String> = step
            .iter()
            .map(|arg| arg.replace("$D", &data).replace("$ID", &last))
            .collect();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let got = observe_configured(&home, &args, side, |cmd| {
            cmd.env("CAREERBREW_NOW", &now);
            for (name, value) in &flow.env {
                cmd.env(name, value.replace("<repo>", &repo).replace("$D", &data));
            }
        });
        if let Some(id) = map_ids::first(&got.stdout) {
            last = id.into();
        }
        said.push(if args[0] == "checkup" {
            project_rows(&home.data)
        } else if args.starts_with(&["day", "start"]) {
            let out: Value = serde_json::from_str(&got.stdout).unwrap();
            json!({"code": got.code, "sessions": out["sessions"]})
        } else {
            let mut out = got.stdout.clone();
            // Other settings differ from the Python of the recording.
            if args == ["config", "show"] {
                out = common::before_command_labels(&out)
                    .lines()
                    .filter(|line| line.starts_with("work_session_cap"))
                    .collect();
            }
            json!({"code": got.code, "out": mask(&out, &home, &mut seen)})
        });
        events = got.events;
    }
    let handed = events
        .iter()
        .any(|line| line.contains("cli.native_fallback"));
    assert!(!handed, "{} handed over to Python", flow.name);
    // Which events `day start` and `checkup` log depends on the machine.
    let machine = |step: &Step| step[0] == "checkup" || step.starts_with(&words("day start"));
    let events: Vec<String> = if flow.steps.iter().any(machine) {
        Vec::new()
    } else {
        events
            .iter()
            .map(|line| mask(line, &home, &mut seen))
            .collect()
    };
    let files = saved(&home.data, &home, flow, &mut seen);
    json!({"said": said, "files": files, "events": events})
}

// Intentional difference (#55): the listen event also counts manual asks.
// Both counts are zero here; any other value stays in the comparison.
fn without_manual_asks(got: &mut Value) {
    for row in got["events"].as_array_mut().unwrap() {
        let text = row.as_str().unwrap();
        if text.contains("event\": \"work.live.listen\";") {
            let asks = ["already_tracked_asks\": 0;", "operator_pointed_asks\": 0;"];
            assert!(asks.iter().all(|ask| text.contains(ask)), "{text}");
            *row = json!(text.replace(asks[0], "").replace(asks[1], ""));
        }
    }
}

// Intentional difference (#3242): the native state also records the history
// files it last read. step_rust14 checks that record.
fn without_history_record(got: &mut Value) {
    use careerbrew_vault::{canon::Canon, json_yaml};
    let Some(file) = got["files"].get_mut("work/live/state.json") else {
        return;
    };
    let Ok(Canon::Map(mut state)) = json_yaml::json_read(file.as_str().unwrap()) else {
        return;
    };
    let before = state.len();
    state.retain(|(name, _)| *name != Canon::Str("history".into()));
    if state.len() < before {
        *file = json!(json_yaml::json_write(&Canon::Map(state)).unwrap());
    }
}

/// Compares the whole flow with Python and returns the native answer.
fn same(flow: Flow) -> Value {
    let inputs = json!([
        flow.files,
        flow.steps,
        flow.env,
        flow.sealed,
        flow.keep,
        NOW
    ]);
    let key = format!("flow/{}", flow.name);
    let want = oracle::answer(&key, inputs, || {
        play(&flow, &Side::Python, map_ids::Ids::default())
    });
    let mut got = play(&flow, &Side::Native, map_ids::Ids::recorded(&want));
    if matches!(&*flow.name, "313-cycle" | "269-claimed") {
        without_manual_asks(&mut got);
    }
    without_history_record(&mut got);
    flow_before_session_contract(&mut got);
    assert_eq!(got, want, "{}", flow.name);
    got
}

fn run(name: &str, files: &[(&str, &str)], script: &str) {
    same(flow(name, files, script));
}

/// An installed made-up plugin. `tree` is the digest of its one file.
fn with(mut flow: Flow, policy: &str, tree: &str) -> Flow {
    let at = "2026-10-01T09:00:00+00:00";
    let lock = json!({"plugins": {"acme": {"commands": [], "exec_allowed": false, "extends": null,
        "first_installed_at": at, "installed_at": at, "local_path": "/synthetic/p", "name": "acme",
        "origin": "plugin:acme", "source": "local-folder", "tree_sha256": tree, "version": "0.1.0"}}});
    let manifest = format!("name: acme\nversion: 0.1.0\n{policy}");
    let path = "plugins/acme/careerbrew-plugin.yaml";
    flow.files.push((path.into(), manifest));
    flow.files
        .push(("plugins.lock.json".into(), lock.to_string()));
    flow
}

const HOSTS: &str = "policy:\n  allowed_hosts: [jira.example.com]\n";

fn business(flow: Flow) -> Flow {
    let policy = "policy:\n  agent_may_read_business: true\n";
    let tree = "11ac8f1c619944e0103f18ddf3b0dbd4aa7050f4505205f77cc2d1ccd64de659";
    with(flow, policy, tree)
}

/// Made-up connectors and the synthetic HTTP answers of `tests/fixtures`.
fn online(mut flow: Flow) -> Flow {
    let conn = "connectors:\n\
        - {kind: jira, token: 'env:CB_T', base_url: 'https://jira.example.com', email: me@example.com}\n\
        - {kind: github, token: 'env:CB_T', user: me}\n\
        - {kind: gdocs, token: 'env:CB_T'}\n\
        - {kind: slack, token: 'env:CB_T'}\n";
    flow.files
        .push(("work/connectors.yaml".into(), conn.into()));
    flow.env = vec![
        (
            "CAREERBREW_HTTP_FIXTURES",
            "<repo>/tests/fixtures/http".into(),
        ),
        ("CB_T", "synthetic".into()),
    ];
    flow
}

#[test]
fn a_link_outside_the_allowed_hosts_is_a_reference() {
    let sso = "https://portal.sso.example.com/app/board/7";
    let allowed = "https://jira.example.com/wiki/spaces/BILL/overview";
    let script = |url: &str, rest: &str| {
        format!(
            "@10-01
             work project add billing
             work project source billing url {url}
             @10-20
             work project show billing
             {rest}"
        )
    };
    let files = [("settings.yaml", "timezone: Etc/UTC\n")];
    let mine = "5eeb1db2ef147d8520d3ad6568e8449baf56b5f7bf06a1aebf2c39ccf8bf59f8";
    let case = |name: &str, script: &str, reads: &str, tree: &str| {
        let policy = format!("agent_reads: [{reads}]\n{HOSTS}");
        same(with(flow(name, &files, script), &policy, tree));
    };
    let off = format!(
        "work project reference billing {sso} --off
         work project show billing"
    );
    case("101-mine", &script(sso, &off), "slack, gdocs", mine);
    case("101-allowed", &script(allowed, ""), "slack, gdocs", mine);
    run("101-no-policy", &files, &script(sso, ""));
}

#[test]
fn a_sign_in_link_never_goes_stale() {
    let sheet = "https://docs.google.com/spreadsheets/d/sheet-goals-1/edit#gid=0";
    let mail = "https://outlook.office.com/mail/inbox/id/AAQkSYNTH";
    let chat = "https://example.slack.com/archives/C0SYNTH/p1697000000000100";
    let rows: String = (1..13)
        .map(|i| format!("goal-{i},PROJ-{i} {sheet}{i} {mail}{i} {chat}{i}\n"))
        .collect();
    let goals = format!("name,trackers\n{rows}");
    let import = "@10-01
        work project import $D/goals.csv
        @10-20
        work project list
        checkup
        work project show goal-1";
    run("70-import", &[("goals.csv", &goals)], import);
    let start = "@10-01
        work project add billing
        work project source billing tracker PROJ-1";
    let show = format!(
        "{start}
         work project source billing url {sheet}
         work project source billing url {mail}
         work project source billing url {chat}
         work project source billing url https://example.com/post
         @10-20
         work project show billing
         work project list
         day log"
    );
    run("70-show", &[], &show);
    let mark = format!(
        "{start}
         work project source billing url {mail}
         @10-20
         work project reference billing PROJ-1
         work project show billing
         work project reference billing {mail} --off
         work project show billing
         work project reference billing PROJ-1 --off
         work project show billing
         work project reference billing nope"
    );
    run("70-mark", &[], &mark);
    let absorb = format!(
        "@10-01
         work project add billing
         work project absorb billing {mail}
         work project show billing
         @10-20
         checkup
         work project reference billing {mail} --off
         checkup
         work project show billing"
    );
    run("70-absorb", &[], &absorb);
}

#[test]
fn source_references_are_saved_in_one_form() {
    let cases = [
        (
            "tracker",
            "https://jira.example.com/browse/PROJ-7",
            "PROJ-7",
        ),
        (
            "repo",
            "https://github.com/acme/billing/tree/main/src",
            "acme/billing",
        ),
        ("chat", "'#C0123'", "C0123"),
        ("chat", "'#billing-eng'", "'#billing-eng'"),
    ];
    for (i, (kind, raw, saved_as)) in cases.into_iter().enumerate() {
        let script = format!(
            "work project add billing
             work project source billing {kind} {raw}
             work project source billing {kind} {saved_as}
             work project show billing"
        );
        run(&format!("309-add-{i}"), &[], &script);
    }
    let pull = "work project add billing
        work project source billing repo https://github.com/acme/billing/pull/41
        work project show billing";
    run("309-pull", &[], pull);
    let absorb = "work project add billing
        work project absorb billing '#C0123'
        work project show billing";
    run("309-absorb", &[], absorb);
    let promise = "work promise add 'Send update' --link https://jira.example.com/browse/PROJ-7
        work promise list --json";
    run("309-promise", &[], promise);
}

#[test]
fn project_item_selectors_keep_their_exact_scope() {
    run(
        "338-exact",
        &[],
        "work project add billing
         work project source billing url https://github.com/acme/billing/pull/41#discussion_r1
         work project reference billing https://github.com/acme/billing/pull/41#discussion_r1
         work project reference billing https://github.com/acme/billing/pull/41#discussion_r2 --off
         work project source billing url https://docs.google.com/document/d/doc-a/edit
         work project reference billing https://docs.google.com/document/d/doc-a/edit
         work project source billing doc doc-a
         work project check billing https://docs.google.com/document/d/doc-a/edit --status Reviewed
         work project show billing",
    );
    run(
        "338-match",
        &[],
        "work project add invoices
         work project source invoices repo acme/billing
         work project absorb https://github.com/acme/billing/pull/41
         work project show invoices",
    );
    run(
        "338-items",
        &[],
        "work project add billing
         work project absorb billing https://github.com/acme/billing/pull/41
         work project absorb billing https://github.com/acme/billing/issues/42
         work project absorb billing https://github.example.com/acme/billing/pull/41
         work project absorb billing https://github.example.com/acme/billing/issues/42
         work project show billing",
    );
}

#[test]
fn proposal_ids_survive_group_expansion_and_acceptance() {
    for (done, proposed) in [(0, 0), (157, 2), (59, 100)] {
        let mut tasks = String::from("tasks:\n");
        for n in 1..=done + proposed {
            let state = if n <= done { "done" } else { "proposed" };
            tasks += &format!(
                "- {{id: t{n:03}, title: 'SYN inbox title {n}', status: {state}, source: agent, why: 'Shared synthetic reason', due: '2026-11-03'}}\n"
            );
        }
        if done == 0 {
            tasks = "tasks: []\n".into();
        }
        let cmd = "work task 'SYN new inbox title' --source agent --why 'Shared synthetic reason' --due 2026-11-03";
        // Keep the first ID (the receipt when there is one item, or the
        // group ID when the output is aggregated) for the next command.
        let tail = if proposed == 0 {
            "day accept agent-task-$ID\n day inbox"
        } else {
            "day inbox\n day inbox --group grp-$ID"
        };
        run(
            &format!("371-{proposed}"),
            &[("work/tasks.yaml", &tasks)],
            &format!("{cmd}\n {tail}"),
        );
    }
}

#[test]
fn review_rechecks_follow_the_recorded_github_answers() {
    let cases: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/review-pr-recheck/cases.json"
    ))
    .unwrap();
    for case in cases["cases"].as_array().unwrap() {
        // A concurrent replacement needs a live transport callback.
        if case.get("before_return_replace_recheck").is_some() {
            continue;
        }
        let name = format!("394-{}", case["id"].as_str().unwrap());
        let recheck = format!("careerbrew:review-pr {}", cases["pr_url"].as_str().unwrap());
        let day = json!({"day":"2026-10-20","rows":[],"handled":{},"questions":[{
            "id":"q-review","step":"/careerbrew","text":"Synthetic confidential review",
            "options":[],"pick":"","createdAt":"2026-10-20T08:00:00+00:00","recheck":recheck,
            "source":"agent","closed":"","closedAt":""
        }]})
        .to_string();
        let mut flow = flow(
            &name,
            &[
                ("settings.yaml", "timezone: Etc/UTC\n"),
                ("day/work-2026-10-20.json", &day),
                (
                    "work/connectors.yaml",
                    "connectors: [{kind: github, token: 'env:CB_SYNTH_REVIEW'}]\n",
                ),
            ],
            "day question recheck --json",
        );
        flow.env = vec![
            ("CB_SYNTH_REVIEW", "synthetic".into()),
            ("CAREERBREW_HTTP_FIXTURES", "$D/../replies".into()),
        ];
        for call in case["calls"].as_array().unwrap() {
            let mut name = "repos_example_review-demo_pulls_41".to_owned();
            if call["url"].as_str().unwrap().contains("/reviews?") {
                name.push_str("_reviews");
            }
            let reply = if let Some(error) = call.get("error") {
                json!({"__status": error["status"]})
            } else {
                call["body"].clone()
            };
            flow.files.push((
                format!("../replies/api.github.com/{name}.json"),
                reply.to_string(),
            ));
        }
        same(flow);
    }
}

#[test]
fn projects_absorb_links_and_research() {
    let refs = [
        "t001",
        "'#billing-eng'",
        "PROJ-7",
        "https://tracker.example.com/browse/PROJ-9",
        "https://github.com/acme/billing/pull/41",
        "https://docs.google.com/document/d/doc-prd-1/edit",
        "https://example.com/post",
        "acme/billing",
    ];
    let absorbs: String = refs
        .iter()
        .map(|r| format!("work project absorb billing {r}\n"))
        .collect();
    let kinds = format!(
        "work task 'Ship the export' --why synthetic
         work project add billing
         {absorbs}
         work project show billing"
    );
    run("research-kinds", &[], &kinds);
    let tie = "work project add billing
        work project source billing tracker PROJ-1
        work project add search
        work project source search repo acme/search
        work project absorb PROJ-9
        work project add ledger
        work project source ledger tracker QRS-1
        work project add audit
        work project source audit tracker QRS-2
        work project absorb QRS-3";
    run("research-tie", &[], tie);
    let start = "@10-07
        work project add billing --memory $D/work/billing-notes.md";
    let notes = format!(
        "{start}
         work project absorb billing https://docs.google.com/document/d/doc-prd-1/edit
         work project show billing"
    );
    same(online(business(flow("research-notes", &[], &notes))));
    // With no permission to read, only the reference and date are saved.
    same(online(flow("research-restricted", &[], &notes)));
}

/// Only the session stores: the rest of `day start` checks the machine.
fn work_only(name: &str, files: &[(&str, &str)], script: &str) {
    let mut flow = flow(name, files, script);
    flow.keep = "work/";
    same(flow);
}

#[test]
fn the_session_cap_counts_only_live_sessions() {
    let range = "config set work_session_cap 20
        config show
        config set work_session_cap 21
        config set work_session_cap 0";
    run("47-range", &[], range);
    for stored in ["99", "20"] {
        let settings = format!("timezone: Etc/UTC\nwork_session_cap: {stored}\n");
        let files = [("settings.yaml", settings.as_str())];
        run(&format!("47-stored-{stored}"), &files, "config show");
    }
    let add = |n: std::ops::Range<i32>| -> String {
        n.map(|n| format!("work project add proj{n:02}\n"))
            .collect()
    };
    let opened: String = (1..14)
        .map(|n| format!("work session open proj{n:02} --id sess-{n}\n"))
        .collect();
    let thirteen = format!(
        "{}config set work_session_cap 20\n{opened}work session list",
        add(1..14)
    );
    run("47-thirteen", &[], &thirteen);
    let full = format!(
        "{}config set work_session_cap 2
         work session open proj01 --id s1
         work session open proj02 --id s2
         work session handoff s1 'Done; next: review'
         work session open proj03 --id s3
         work session list
         work session end s1
         work session open proj03 --id s3",
        add(1..4)
    );
    run("47-handoff", &[], &full);
    let sweep = format!(
        "{}config set work_session_cap 2
         work session open proj01 --id old-done
         work session open proj02 --id old-open
         work session handoff old-done 'Done; next: review'
         @10-29
         work session open proj03 --id today-1
         day start --json
         work session list
         work session open proj04 --id today-2
         day start --json",
        add(1..5)
    );
    work_only("47-sweep", &[], &sweep);
    let today = "work project add proj01
        work session open proj01 --id s1
        work session handoff s1 'Done; next: review'
        day start --json
        work session list";
    work_only("47-today", &[], today);
    let ids = ["night-run", "quiet-run", "done-run", "idle"];
    let each = |line: fn(usize, &str) -> String| -> String {
        ids.iter()
            .enumerate()
            .map(|(i, id)| line(i + 1, id))
            .collect()
    };
    let running = format!(
        "{}config set work_session_cap 20
         {}{}
         @10-29T06:00
         work agent event agent-x 'quiet by now' --status running --run quiet-run
         work agent event agent-x finished --status done --run done-run
         @10-29
         work agent event agent-x 'still working' --status running --run night-run
         day start --json
         work session list",
        add(1..5),
        each(|n, id| format!("work session open proj0{n} --id {id}\n")),
        each(|_, id| format!("work session handoff {id} 'Done; next: review'\n")),
    );
    work_only("47-running", &[], &running);
    let (inc, record) = ("b".repeat(32), "a".repeat(32));
    let projects = format!(
        "projects:\n  billing:\n    incarnation_id: {inc}\n    created_at: '2026-10-01T09:00:00+00:00'\n    \
         memory: ''\n    stale_after_days: 7\n    sources: []\n    tasks: []\n"
    );
    let sessions = json!({
        "sessions": [{"id": "held", "record_id": record, "project": "billing",
            "project_incarnation": inc, "day": "2026-10-19",
            "started": "2026-10-19T08:00:00+00:00", "ended": "", "handoff": "Done; next: review"}],
        "claims": [{"resource": "slack-draft:C0SYN/1", "session": "held",
            "at": "2026-10-20T08:00:00+00:00", "until": "2026-10-20T12:00:00+00:00"}],
        "quiet_receipts": {},
    })
    .to_string();
    let files = [
        ("work/projects.yaml", projects.as_str()),
        ("work/sessions.json", sessions.as_str()),
    ];
    work_only("47-held", &files, "day start --json\n work session list");
}

#[test]
fn an_agent_task_and_a_plugin_suggestion_show_in_the_inbox() {
    let task = "work task 'Refactor billing' --source agent --why 'PR review asked for it'
        day inbox
        day inbox";
    run("71-task", &[], task);
    let suggest =
        "day suggest --plugin acme --ref doc-7 --what 'Review the synthetic roadmap doc' \
        --why 'the roadmap doc changed and names you as a reviewer' \
        --accept 'Plans time to review it before Friday'";
    let mine = "day suggestions --plugin acme";
    let tree = "8b654de1068407dffa07799831d7aae8b44210f4d16fbc24df01e2df57194a73";
    let case = |name: &str, script: String| {
        same(with(flow(name, &[], &script), "", tree));
    };
    case(
        "71-accept",
        format!(
            "{suggest} --task 'Review the synthetic roadmap doc'
             day inbox
             day accept plugin-$ID
             day inbox"
        ),
    );
    case(
        "71-record",
        format!("{suggest}\n day inbox\n day accept plugin-$ID\n {mine}"),
    );
    case(
        "71-dismiss",
        format!(
            "{suggest}
             {suggest}
             day inbox
             day dismiss plugin-$ID
             {suggest}
             day inbox
             {mine}"
        ),
    );
    run("71-absent", &[], &format!("{suggest}\n day inbox"));
    let purge = "plugin remove acme --purge-data\n day inbox\n day suggestions";
    case("71-purge", format!("{suggest}\n {purge}"));
    case(
        "71-remove",
        format!("{suggest}\n plugin remove acme\n day inbox"),
    );
}

#[test]
fn a_review_asked_of_you_opens_one_review_session() {
    let sources = "sources:\n- {name: chat, kind: chat, required: true, adapter: file, inbox: '$D/inbox/chat.json'}\n";
    let chat = common::repo().join("tests/fixtures/live/listen/chat.json");
    let chat = fs::read_to_string(chat).unwrap();
    let ping = json!({"ok": true, "messages": [{"ts": "1792937999.000999",
        "text": "@owner friendly ping, can you re-review https://github.com/example-shop/api/pull/9",
        "actor": "other", "kind": "mention", "to_me": true, "channel": "team-alpha",
        "thread": "chat:r1", "from": "Bo Chen"}]});
    let script = format!(
        "@10-25T16:00
         work live start --sources $D/sources.yaml
         work live cycle
         !write inbox/chat.json '{ping}'
         work live cycle"
    );
    let files = [
        ("sources.yaml", sources),
        ("inbox/chat.json", chat.as_str()),
    ];
    run("313-cycle", &files, &script);
}

#[test]
fn a_claimed_draft_target_does_not_stop_the_live_cycle() {
    let sources = "sources:\n- {name: chat, kind: chat, required: true, adapter: file, inbox: '$D/inbox/chat.json'}\n";
    let chat = common::repo().join("tests/fixtures/live/listen/chat.json");
    let chat = fs::read_to_string(chat).unwrap();
    let script = "@10-25T16:00
         work project add billing
         work session open billing --id other
         work claim take slack-draft:chat:a1 --session other
         work live start --sources $D/sources.yaml
         work live cycle";
    let files = [
        ("sources.yaml", sources),
        ("inbox/chat.json", chat.as_str()),
    ];
    run("269-claimed", &files, script);
}

#[test]
fn a_review_ask_names_enough_people() {
    let shop = "https://github.com/example/shop/pull/7";
    let tools = "https://github.com/example/tools/pull/3";
    let build = format!(
        "work review-ask {shop}
         work review-ask {tools}
         work review-ask {tools} --reviewer @eli-dev --reviewer example/maintainers
         work review-ask https://github.com/example/shop/issues/7"
    );
    same(online(flow("270-restricted", &[], &build)));
    same(online(business(flow("270-shown", &[], &build))));
    let drafts = [
        "@ana-dev @example/backend @example/everyone",
        "@author-dev @ana-dev",
        "@ana-dev and @ben-dev, please",
        "@Ana-Dev and @ana-dev",
        "@here please review @ana-dev",
        "@channel please review @ana-dev",
        "@everyone please review @ana-dev",
        "@all please review @ana-dev",
        "Please review @ana-dev and @example/backend",
        "- @ana-dev (code owner) - @ben-dev (code owner) @example/backend",
    ];
    let mut check = String::new();
    for (i, draft) in drafts.iter().enumerate() {
        check += &format!("!write in/{i} '{draft}'\nwork review-ask {shop} --check $D/in/{i}\n");
    }
    check += &format!("!write in/one @ana-dev\nwork review-ask {tools} --check $D/in/one");
    same(online(flow("270-check", &[], &check)));
    let ask = format!("work review-ask {shop}");
    run("270-no-connector", &[], &ask);
    // No token is set, so a request would fail before these refusals.
    let github = "connectors:\n- {kind: github, token: 'env:CB_T', user: me}\n";
    let evil = "work review-ask https://evil.example.com/example/shop/pull/7";
    run("270-other-host", &[("work/connectors.yaml", github)], evil);
    let company = "connectors:\n- {kind: github, token: 'env:CB_T', api: 'https://github.example.com/api/v3'}\n";
    run(
        "270-company-host",
        &[("work/connectors.yaml", company)],
        &ask,
    );
}

fn thread(rows: &[(&str, &str, bool)]) -> String {
    let row = |(ts, text, mine): &(&str, &str, bool)| json!({"ts": ts, "text": text, "mine": mine});
    json!({ "messages": rows.iter().map(row).collect::<Vec<_>>() }).to_string()
}

/// `draft fit` of one thread per row, with a draft and extra words. The
/// messages of a row are split at `|`.
fn fits(name: &str, rows: &[(&str, &str, &str)]) {
    let (mut files, mut script) = (Vec::new(), String::new());
    for (i, (texts, draft, extra)) in rows.iter().enumerate() {
        let stamps: Vec<String> = (0..9).map(|n| format!("170000000{n}.000100")).collect();
        let messages: Vec<_> = texts
            .split('|')
            .enumerate()
            .map(|(n, text)| (stamps[n].as_str(), text, false))
            .collect();
        files.push((format!("t{i}"), thread(&messages)));
        files.push((format!("d{i}"), draft.to_string()));
        script += &format!("draft fit --json --thread $D/t{i} --draft $D/d{i} {extra}\n");
    }
    let files: Vec<_> = files
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    run(name, &files, &script);
}

#[test]
fn a_reply_draft_fits_the_newest_state_of_its_thread() {
    let started = "Here is the PR for the new flag.|Deploy started, will update when done.";
    let test = "Can you add a test?";
    let seen = "--seen 1700000000.000100";
    let doc = "Here is the doc you asked for.";
    let major = "--major 'the migration drops the users table'";
    fits(
        "269-release",
        &[
            (started, "Could you rename the flag before we ship?", ""),
            ("Rolling out to production now.", "LGTM, thanks!", ""),
            ("Release kicked off.", "nit: rename it", major),
            ("Deploy started.|Rolled back, the canary was red.", test, ""),
            (
                "Deploy started.|Rolled back.|Deploying again with the fix.",
                test,
                "",
            ),
            (
                "Can you look at the PR?|Never mind, I merged it.|Deploy started.",
                "Please split the PR in two.",
                seen,
            ),
            (
                "Can you look at the PR?|Also the doc.",
                "Looking now.",
                seen,
            ),
            (doc, "thanks!", ""),
            (doc, "thanks for the detailed review of the doc", ""),
        ],
    );
    let planned = [
        "We will deploy tomorrow.",
        "Can we release this?",
        "The release will start after lunch.",
        "We are about to start the deploy.",
        "Did the deploy start?",
        "The fix is not deployed yet.",
        "Hasn't been released.",
    ];
    fits(
        "269-planned",
        &planned.map(|t| (t, "Could you add a test first?", "")),
    );
    let thanks = [
        "thanks", "Thanks!", "ty", "ok", "Done.", "awesome", "+1", ":tada:",
    ];
    let texts = thanks.map(|t| format!("Merged your fix.|{t}"));
    let rows: Vec<_> = texts
        .iter()
        .map(|t| (t.as_str(), "You're welcome, glad it helped!", ""))
        .collect();
    fits("269-thanks", &rows);
    let order = thread(&[
        ("1700000002.0", "Deploy started.", false),
        ("1700000001.0", test, false),
    ]);
    let mine = thread(&[("1", test, false), ("2", "Added it.", true)]);
    let read = "draft fit --json --thread $D/order
        draft fit --json --thread $D/empty
        draft fit --json --thread $D/missing
        draft fit --json --thread $D/mine --draft $D/ok";
    let files = [
        ("order", order.as_str()),
        ("mine", mine.as_str()),
        ("empty", r#"{"messages": []}"#),
        ("ok", "ok"),
    ];
    run("269-order", &files, read);
}

#[test]
fn a_draft_is_saved_safely_and_its_text_stays_private() {
    let files = [
        ("old", "old text"),
        ("new", "Looks good, approved.\r\n"),
        ("blank", "  \n"),
    ];
    let save = format!(
        "draft replace C1/1.0 --file $D/old
         draft replace C1/1.0 --file $D/new
         draft replace C1/5.0 --file $D/old
         draft replace ../etc --file $D/old
         draft replace 'a b' --file $D/old
         draft replace {} --file $D/old
         draft replace '' --file $D/old
         draft replace C1/7.0 --file $D/blank",
        "x".repeat(200)
    );
    run("269-save", &files, &save);
    let one = "draft replace C1/1.0 --file $D/new";
    let mut sealed = flow("269-sealed", &files, one);
    sealed.sealed = true;
    same(sealed);
    let check = "draft check --sent $D/sent --read-back $D/back
        draft check --sent $D/sent --read-back $D/bad";
    let files = [
        ("sent", "Looks good.\n"),
        ("back", "Looks good.  \n\n"),
        ("bad", "Please change the flag."),
    ];
    run("269-check", &files, check);
    let secret = thread(&[
        ("1.0", "ZEBRAONE asked for ZEBRATWO", false),
        ("2.0", "Deploy started.", false),
    ]);
    let private = "draft fit --thread $D/thread --draft $D/reply --seen 1.0 --json
        draft fit --thread $D/thread --draft $D/reply
        draft replace C9/2.0 --file $D/reply";
    let files = [
        ("thread", secret.as_str()),
        ("reply", "Could you change ZEBRATHREE first?"),
    ];
    let got = same(flow("269-private", &files, private));
    let shown = format!("{}{}", got["said"], got["events"]);
    assert!(!shown.contains("ZEBRA"), "{shown}");
}
