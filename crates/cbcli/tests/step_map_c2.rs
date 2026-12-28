//! More of Part C of the unit test map (#2088): one test for each Python file.
//! A flow is made-up files and a script. Python's answers to the whole flow are
//! recorded; a normal run compares the Rust program with them. Random ids
//! become `<idN>` in the order in which they show.
//!
//! A script has one command on each line. `$D` is the data folder and `$ID` is
//! the last id shown. `$R` is the folder that holds the data folder. A file
//! name may start with `$D/..`, beside the data folder. `@10-21` sets the clock to that day of 2026, `!rm <name>`
//! removes a file, `!stdin <text>` is the input of the next command, and `\n`
//! in a word is a line break.
mod common;
#[path = "common/map_ids.rs"]
mod map_ids;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs};

const NOW: &str = "2026-10-20T09:00:00+00:00";

struct Flow {
    name: String,
    files: Vec<(String, String)>,
    script: String,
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
    let owned = |(a, b): &(&str, &str)| (a.to_string(), b.to_string());
    Flow {
        name: name.into(),
        files: files.iter().map(owned).collect(),
        script: script.into(),
    }
}

fn mask(text: &str, home: &Home, seen: &mut map_ids::Ids) -> String {
    let root = home._dir.path().to_str().unwrap();
    // The secret scan reads a made-up keychain name as a secret.
    let text = text
        .replace(root, "<root>")
        .replace(common::repo().to_str().unwrap(), "<repo>")
        .replace("keychain:careerbrew.", "<chain>careerbrew.");
    seen.mask(&text)
}

/// The files that a flow wrote: the data folder and the folders beside it.
/// Logs and reports hold facts about the machine. `work/projects.yaml` of a
/// memory sync keeps another key order (see the map row of #172).
fn saved(flow: &Flow, home: &Home, seen: &mut map_ids::Ids) -> BTreeMap<String, String> {
    let live = home.data.parent().unwrap();
    let (mut paths, mut open) = (Vec::new(), vec![live.to_path_buf()]);
    let mut repos = BTreeMap::new();
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(next).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap();
            if name == ".git" {
                let git = path.strip_prefix(live).unwrap().to_str().unwrap();
                repos.insert(git.to_owned(), "<git>".to_owned());
                continue;
            }
            // One flow reads a table that only the report page shows.
            let report = name == "out" && flow.name != "526-page";
            let mark = name.ends_with(".careerbrew-test-owner");
            if report || mark || ["home", "logs"].contains(&name) || name.ends_with(".lock") {
                continue;
            }
            if path.is_dir() {
                open.push(path);
            } else {
                paths.push(path);
            }
        }
    }
    paths.sort();
    let mut out = repos;
    let named = |file: &str| {
        file.strip_prefix("../")
            .map_or_else(|| format!("data/{file}"), str::to_owned)
    };
    for (file, _) in &flow.files {
        if !live.join(named(file)).exists() {
            out.insert(named(file), "<deleted>".to_owned());
        }
    }
    for path in paths {
        let name = path.strip_prefix(live).unwrap().to_str().unwrap();
        let raw = fs::read(&path).unwrap();
        let text = String::from_utf8_lossy(&raw).into_owned();
        // Intentional difference (#1): the saved work day says its schema
        // version and when it was written.
        let text = if name.starts_with("data/day/work-2") {
            common::before_schema(&text)
        } else {
            text
        };
        let unchanged = |(file, made): &(String, String)| named(file) == name && *made == text;
        let reordered = flow.name == "172-sync" && name == "data/work/projects.yaml";
        if reordered || flow.files.iter().any(unchanged) {
            continue;
        }
        out.insert(mask(name, home, seen), mask(&text, home, seen));
    }
    out
}

/// The parts of an answer that do not depend on the machine or the checkout.
fn answer(args: &[String], out: &str) -> String {
    let lines = |start: &str| {
        out.split_inclusive('\n')
            .filter(|line| line.starts_with(start))
            .collect()
    };
    match args.join(" ").as_str() {
        "config show" => lines("work_steps"),
        "day run" => lines("stages:"),
        "day run --json" => {
            let Ok(plan) = serde_json::from_str::<Value>(out) else {
                return out.to_owned();
            };
            let keys = [
                "step",
                "stage",
                "why",
                "from",
                "after",
                "scope",
                "uses",
                "source_error",
            ];
            let steps: Vec<Value> = plan["steps"]
                .as_array()
                .unwrap()
                .iter()
                .map(|step| {
                    let mut row: Vec<Value> = keys.iter().map(|key| step[*key].clone()).collect();
                    if step["from"] != "careerbrew" {
                        row.push(step["path"].clone());
                    }
                    Value::Array(row)
                })
                .collect();
            json!([steps, plan["stages"], plan["handled"], plan["flow"]]).to_string()
        }
        _ => out.to_owned(),
    }
}

fn play(flow: &Flow, side: &Side, mut seen: map_ids::Ids) -> Value {
    let mut home = oracle::prepare_setup(&Setup {
        id: "map-c2",
        cli: &[],
        files: &[],
    });
    // A recheck runs `true` or `test`. A replay has a short tool path.
    if flow.name.starts_with("526-") {
        home.path = "/usr/bin:/bin".to_owned();
    }
    let data = home.data.to_str().unwrap().to_owned();
    // A plugin folder must be a plain path: the native wizard refuses `..`.
    let live = home.data.parent().unwrap().to_str().unwrap().to_owned();
    let put = |name: &str, text: &str| {
        let path = home.data.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text.replace("$D", &data)).unwrap();
    };
    fs::create_dir_all(&home.data).unwrap();
    for (name, text) in &flow.files {
        put(name, text);
    }
    put(".plaintext", "");
    let (mut now, mut last) = (NOW.to_owned(), String::new());
    let input = home.home.join("stdin");
    let mut typed = false;
    let (mut said, mut events) = (Vec::new(), Vec::new());
    for line in flow.script.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let step = words(line);
        if let Some(day) = step[0].strip_prefix('@') {
            // A clock is `10-21`, or `10-20T09:15:01` to the second.
            let time = match day.matches(':').count() {
                2 => "",
                1 => ":00",
                _ => "T09:00:00",
            };
            now = format!("2026-{day}{time}+00:00");
            continue;
        }
        if step[0] == "!stdin" {
            fs::write(&input, &step[1]).unwrap();
            typed = true;
            continue;
        }
        if step[0] == "!rm" {
            fs::remove_file(home.data.join(&step[1])).unwrap();
            continue;
        }
        let args: Vec<String> = step
            .iter()
            .map(|arg| {
                arg.replace("$D", &data)
                    .replace("$R", &live)
                    .replace("$ID", &last)
                    .replace("\\n", "\n")
            })
            .collect();
        let argv: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut got = observe_configured(&home, &argv, side, |cmd| {
            cmd.env("CAREERBREW_NOW", &now);
            if std::mem::take(&mut typed) {
                cmd.stdin(fs::File::open(&input).unwrap());
            }
        });
        if matches!(side, Side::Native) && got.code == Some(0) {
            common::recorded_flow_rows(&argv, &mut got.stdout);
        }
        if flow.name == "355-owner"
            && argv == ["day", "run", "--json"]
            && matches!(side, Side::Native)
        {
            let plan: Value = serde_json::from_str(&got.stdout).unwrap();
            let steps = plan["steps"].as_array().unwrap();
            let mut rows = [
                json!({"step":"/careerbrew","status":"done"}),
                json!({"step":"/refresh","status":"waiting"}),
                json!({"step":"/external-checkup","status":"waiting"}),
            ];
            let ready = careerbrew_workday::stages::ready;
            assert_eq!(ready(steps, &rows), ["/refresh"]);
            rows[1]["status"] = json!("done");
            assert_eq!(ready(steps, &rows), ["/external-checkup"]);
        }
        if let Some(id) = map_ids::first(&got.stdout) {
            last = id.into();
        }
        let out = mask(&answer(&step, &got.stdout), &home, &mut seen);
        said.push(json!({"code": got.code, "out": out}));
        events = got.events;
    }
    let handed = events
        .iter()
        .any(|line| line.contains("cli.native_fallback"));
    assert!(!handed, "{} handed over to Python", flow.name);
    let events: Vec<String> = events
        .iter()
        .map(|line| mask(line, &home, &mut seen))
        .collect();
    let files = saved(flow, &home, &mut seen);
    if flow.name == "wizard-scaffold" && matches!(side, Side::Native) {
        assert_plugin_summary(&home);
    }
    json!({"said": said, "files": files, "events": events})
}

fn assert_plugin_summary(home: &Home) {
    let got = observe_configured(
        home,
        &["report", "latest", "--run", "plugin-new", "--json"],
        &Side::Native,
        |cmd| {
            cmd.env("CAREERBREW_NOW", NOW);
        },
    );
    assert_eq!(got.code, Some(0));
    let summary: Value = serde_json::from_str(&got.stdout).unwrap();
    assert_eq!(summary["run"], "plugin-new");
    let text = summary.to_string().to_lowercase();
    assert!(!text.contains("globex corp") && !text.contains("globex-corp"));
    assert!(text.contains("plugin [redacted]"));
    let blocker = &summary["blockers"][0];
    assert_eq!(blocker["id"], "jira-email");
    assert_eq!(
        blocker["command"],
        "careerbrew data edit work/connectors.yaml"
    );
    let next = summary["next"].as_array().unwrap();
    let tokens: Vec<_> = next
        .iter()
        .filter(|item| item["id"].as_str().unwrap().starts_with("token-"))
        .collect();
    assert_eq!(tokens.len(), 2);
    for (item, tool) in tokens.iter().zip(["jira", "github"]) {
        assert_eq!(item["id"], format!("token-{tool}"));
        assert_eq!(
            item["command"],
            format!("careerbrew secret set careerbrew.p-c0627b.{tool}")
        );
        assert!(item["label"]
            .as_str()
            .unwrap()
            .contains("create it at https://"));
    }
    for command in ["careerbrew plugin refresh", "careerbrew machine ready"] {
        assert!(next.iter().any(|item| item["command"] == command));
    }
}

/// Intentional difference (#3072): two asks that share a ticket or a link are
/// one question only when they say the same words. Python answered the second
/// ask of these two flows with the first question. Rust saves its own question
/// (`<id1>`, so each later id moves by one), and the first one stays open.
fn with_second_question(mut want: Value, name: &str) -> Value {
    let (first, second, text, list) = match name {
        "526-sessions" => ("left", "right", "Begin work on EXAMPLE-17?", 7),
        "526-carried" => ("first", "second", "Publish the reply?", 11),
        _ => return want,
    };
    let mut shifted = want.to_string();
    for id in (1..=6).rev() {
        shifted = shifted.replace(&format!("<id{id}>"), &format!("<id{}>", id + 1));
    }
    want = serde_json::from_str(&shifted).unwrap();
    let as_second = |text: &str| {
        text.replace("<id0>", "<id1>")
            .replace(&format!("session:{first}"), &format!("session:{second}"))
    };

    // The saved questions: the second one took the answer.
    let file = "data/day/work-2026-10-20.json";
    let mut saved: Value = serde_json::from_str(want["files"][file].as_str().unwrap()).unwrap();
    let closed = saved["questions"][0].clone();
    let at = closed["closedAt"].as_str().unwrap();
    let day = &at[..10];
    let mut asked: Value = serde_json::from_str(&as_second(&closed.to_string())).unwrap();
    asked["text"] = json!(text);
    asked["createdAt"] = json!(at);
    saved["questions"][0]["closed"] = json!("");
    saved["questions"][0]["closedAt"] = json!("");
    if saved["day"] == day {
        saved["questions"].as_array_mut().unwrap().push(asked);
    } else {
        let other = json!({"day": day, "handled": {}, "questions": [asked], "rows": []});
        want["files"][format!("data/day/work-{day}.json")] =
            json!(serde_json::to_string_pretty(&other).unwrap());
    }
    want["files"][file] = json!(serde_json::to_string_pretty(&saved).unwrap());

    // The second ask and the answers after it name the second question.
    for said in want["said"].as_array_mut().unwrap().iter_mut().skip(6) {
        let out = said["out"].as_str().unwrap();
        if !out.starts_with('{') {
            said["out"] = json!(as_second(out));
        }
    }
    // The list has a row for each. The second one is a day old in `526-carried`.
    let out = want["said"][list]["out"].as_str().unwrap();
    let row = &out[out.find("[{").unwrap() + 1..=out.find('}').unwrap()];
    let answered = format!(r#""closed": "answered", "closedAt": "{at}""#);
    let open = row.replace(&answered, r#""closed": "", "closedAt": """#);
    let added = as_second(row)
        .replace("2026-10-20", day)
        .replace(r#""age": "2 d""#, r#""age": "24 h""#);
    want["said"][list]["out"] = json!(out.replacen(row, &format!("{open}, {added}"), 1));

    // One more question is saved, just before the event of the second ask.
    let events = want["events"].as_array_mut().unwrap();
    let nth = |start: &str, n: usize| {
        let rows = events.iter().enumerate();
        rows.filter(|(_, row)| row.as_str().unwrap().starts_with(start))
            .nth(n)
            .unwrap()
            .0
    };
    let save = nth(r#"action": "add";event": "workday.question""#, 0);
    let ask = nth(r#"action": "ask";event": "work.session""#, 1);
    let save = events[save].clone();
    events.insert(ask, save);
    want
}

/// Compares the whole flow with Python.
fn same(flow: Flow) {
    let inputs = json!([flow.files, flow.script, NOW]);
    let key = format!("flow/{}", flow.name);
    let want = oracle::answer(&key, inputs, || {
        play(&flow, &Side::Python, map_ids::Ids::default())
    });
    let ids = map_ids::Ids::recorded(&want);
    let want = with_second_question(want, &flow.name);
    let mut got = play(&flow, &Side::Native, ids);
    flow_before_session_contract(&mut got);
    assert_eq!(got, want, "{}", flow.name);
}

fn run(name: &str, files: &[(&str, &str)], script: &str) {
    same(flow(name, files, script));
}

/// The lock file of one installed made-up plugin.
fn lock(name: &str, tree: &str) -> String {
    let at = "2026-10-01T09:00:00+00:00";
    json!({"plugins": {name: {"commands": [], "exec_allowed": false, "extends": null,
        "first_installed_at": at, "installed_at": at, "local_path": "/synthetic/p", "name": name,
        "origin": format!("plugin:{name}"), "source": "local-folder", "tree_sha256": tree,
        "version": "0.1.0"}}})
    .to_string()
}

/// The flow with a plugin that lets the agent read business data.
fn business(mut flow: Flow) -> Flow {
    let manifest = "name: acme\nversion: 0.1.0\npolicy:\n  agent_may_read_business: true\n";
    let tree = "11ac8f1c619944e0103f18ddf3b0dbd4aa7050f4505205f77cc2d1ccd64de659";
    let path = "plugins/acme/careerbrew-plugin.yaml";
    flow.files.push((path.into(), manifest.into()));
    flow.files
        .push(("plugins.lock.json".into(), lock("acme", tree)));
    flow
}

#[test]
fn imported_projects_ask_for_notes_once_for_each_root() {
    let sheet = include_str!("../../../tests/fixtures/projects/team-goals.csv");
    let kickoff = "# Kickoff\nDecision: freeze the schema on 2026-10-20\n";
    let files = [("goals.csv", sheet), ("kickoff.md", kickoff)];
    let root = "work project import $D/goals.csv
        day inbox
        day dismiss goal-$ID
        day inbox
        day answer memory-$ID work/payments-notes.md
        day inbox
        work project absorb invoices $D/kickoff.md";
    same(business(flow("import-root", &files, root)));
    let child = "work project import $D/goals.csv
        work project memory billing work/billing-notes.md
        day inbox
        work project absorb invoices $D/kickoff.md
        work project absorb ledger $D/kickoff.md";
    same(business(flow("import-child", &files, child)));
    let record = |name: &str, parent: &str| {
        format!(
            "  {name}: {{parent: {parent}, sources: [], memory: '', title: '', group: '', \
             links: [], trackers: [], owner: '', tasks: []}}\n"
        )
    };
    let circle = format!(
        "projects:\n{}{}{}",
        record("alpha", "beta"),
        record("beta", "alpha"),
        record("gamma", "alpha")
    );
    run(
        "import-loop",
        &[("work/projects.yaml", &circle)],
        "day inbox",
    );
}

#[test]
fn a_finished_question_is_not_asked_again() {
    run(
        "526-add",
        &[],
        r#"init
        day question add /careerbrew "Complete the synthetic action?"
        day question list
        day question add /careerbrew "Complete the synthetic action?" --recheck false
        day question list --json
        day question add /careerbrew "Complete the synthetic action?" --recheck true
        day question list --json"#,
    );
    let two = "init
        work project add alpha
        work project add beta";
    run(
        "526-sessions",
        &[],
        &format!(
            r#"{two}
        work session open alpha --id session:left
        work session open beta --id session:right
        work session ask session:left "Start the synthetic ticket EXAMPLE-17?" --recheck true
        work session ask session:right "Begin work on EXAMPLE-17?" --recheck true
        day question list --json
        day question check-text "Begin work on EXAMPLE-17?"
        day question close q-$ID
        work session ask session:right "Begin work on EXAMPLE-17?" --recheck true
        day question check-text "Begin work on EXAMPLE-17?""#
        ),
    );
    run(
        "526-hook",
        &[],
        r#"init
        day question add /careerbrew 'Check "synthetic draft"?' --recheck https://example.com/drafts/1
        day question check-text 'Review "synthetic draft" now?'
        day question stamp q-$ID --evidence https://example.com/evidence/1
        day question check-text 'Review "synthetic draft" now?'
        @10-20T09:15:01
        day question check-text 'Review "synthetic draft" now?'
        day question close q-$ID --already-done
        day question list --all --json
        day question check-text "Unrecorded question?""#,
    );
    run(
        "526-live",
        &[("../pending", "")],
        r#"init
        day question add /careerbrew "Approve the synthetic release?" --recheck "test -e $D/../pending"
        day question check-text "Approve the synthetic release?"
        !rm ../pending
        day question check-text "Approve the synthetic release?""#,
    );
    run(
        "526-carried",
        &[],
        &format!(
            r#"{two}
        work session open alpha --id session:first
        work session ask session:first "Ship the draft?" --recheck https://example.com/draft/1
        @10-21
        work session open beta --id session:second
        work session ask session:second "Publish the reply?" --recheck https://example.com/draft/1
        day question close q-$ID
        work session ask session:second "Publish the reply?" --recheck https://example.com/draft/1
        @10-22
        work session open beta --id session:third
        work session ask session:third "Publish the reply?" --recheck https://example.com/draft/1
        day question list --all --json"#
        ),
    );
    let message =
        r#"{"sessions": [], "messages": [{"from": "sess-a", "to": "sess-b", "sent": "09:00"}]}"#;
    run(
        "526-page",
        &[],
        &format!("!stdin '{message}'\nday sessions-page"),
    );
    run(
        "526-match",
        &[],
        r#"init
        day question add /careerbrew "Please approve synthetic rollout today" --recheck true
        day question add /careerbrew "Approve synthetic rollout today" --recheck true
        day question add /careerbrew "Approve EXAMPLE-21 rollout" --recheck true
        day question add /careerbrew "Approve EXAMPLE-22 rollout" --recheck true
        day question add /careerbrew "Look at https://example.com/view?id=1" --recheck true
        day question add /careerbrew "Look at https://example.com/view?id=2" --recheck true
        day question list --json"#,
    );
}

#[test]
fn a_new_plugin_is_installed_with_the_hosts_of_its_machine() {
    let jira = "--jira-url https://jira.globex.example.com --no-prompt";
    let new = r#"plugin new "Globex Corp" --dir $R/globex"#;
    run(
        "wizard-scaffold",
        &[],
        &format!(
            "{new} --connect jira,github --github-user me {jira}
             report latest --run plugin-new
             plugin list
             ladder list"
        ),
    );
    run(
        "wizard-personal",
        &[],
        &format!("{new} --connect jira {jira}"),
    );
    let api = "--github-api https://github.globex.example.com/api/v3";
    run(
        "wizard-corporate",
        &[],
        &format!(
            "machine set corporate
             {new} --connect jira,github {api} {jira}"
        ),
    );
    run(
        "wizard-corporate-plain",
        &[],
        "machine set corporate
         plugin new Initech --dir $R/corp --no-prompt",
    );
    run(
        "wizard-unknown-tool",
        &[],
        "plugin new Initech --dir $R/y --connect myspace --no-prompt
         secret set careerbrew.x",
    );
    run(
        "wizard-not-empty",
        &[("../x/f", "x")],
        "plugin new Initech --dir $R/x --no-prompt",
    );
}

#[test]
fn the_owner_maps_and_orders_work_steps() {
    let host = concat!("../home", "/.codex/prompts/external-checkup.md");
    let prompt = "---\ndescription: Inspect the synthetic checkout.\n---\n";
    let manifest = "plugins/fixture/careerbrew-plugin.yaml";
    let tree = "0".repeat(64);
    let installed = lock("fixture", &tree);
    let steps = "name: fixture\nversion: 0.1.0\nprovides:\n  commands: commands\nwork_steps:\n\
                 \x20 - {step: /refresh, scope: [refresh-inputs]}\n\
                 \x20 - {step: /external-checkup, scope: [plugin-shadow]}\n";
    let refresh = "---\ndescription: Refresh synthetic sources.\n---\n";
    let mapped = r#"[{"step":"/external-checkup","scope":["external-work"],"uses":["file:external-result"],"after":["/refresh"]}]"#;
    run(
        "355-owner",
        &[
            (host, prompt),
            (manifest, steps),
            ("plugins/fixture/commands/refresh.md", refresh),
            ("plugins.lock.json", &installed),
        ],
        &format!(
            "config set work_steps '{mapped}'
             day run --json
             day update /refresh --status done
             day run --json"
        ),
    );
    let bare = "name: fixture\nversion: 0.1.0\nprovides: {}\nwork_steps:\n\
                \x20 - {step: /external-checkup, scope: [plugin]}\n";
    run(
        "355-plugin",
        &[
            (host, prompt),
            (manifest, bare),
            ("plugins.lock.json", &installed),
        ],
        "day run --json",
    );
    run(
        "355-comma",
        &[],
        r#"init
        config set work_steps "standup, /review-prs"
        config show
        day run --json"#,
    );
    run(
        "355-invalid",
        &[],
        r#"init
        config set work_steps /standup
        config set work_steps '[{"step":"/x","use":["file:x"]}]'
        config set work_steps '[{"scope":["x"]}]'
        config show"#,
    );
}

/// Python refuses these two values too. The native command has Python's
/// sentence for a missing bracket and its own for a list that nests too deep.
#[test]
fn a_broken_or_deep_step_list_changes_nothing() {
    let home = oracle::prepare_setup(&Setup {
        id: "map-c2-steps",
        cli: &[],
        files: &[],
    });
    fs::create_dir_all(&home.data).unwrap();
    fs::write(home.data.join(".plaintext"), "").unwrap();
    let path = home.data.join("settings.yaml");
    let before = "work_steps:\n- /standup\n";
    fs::write(&path, before).unwrap();
    let deep = "[".repeat(1200) + &"]".repeat(1200);
    for (value, said) in [
        (
            r#"[{"step":"/x"}"#,
            "work_steps: Expecting ',' delimiter: line 1 column 15 (char 14)",
        ),
        (r#"[{"step":"/x","use":["file:x"]}]"#, "work_steps"),
        (r#"[{"scope":["x"]}]"#, "work_steps"),
        (deep.as_str(), "work_steps: the JSON list"),
    ] {
        let args = ["config", "set", "work_steps", value];
        let got = observe_configured(&home, &args, &Side::Native, |_| {});
        assert_eq!(got.code, Some(2), "{value:.20}: {}", got.stdout);
        assert!(got.stdout.contains(said), "{}", got.stdout);
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
    }
}

#[test]
fn a_step_list_that_cannot_be_staged_takes_no_update() {
    // Each invalid declaration must fail before the update.
    for (name, list) in [
        ("loop", "{step: /a, scope: a, after: /b}; {step: /b, scope: b, after: /a}"),
        ("endless-after", "{step: /feed, longRunning: true}; {step: /a, after: /feed}"),
        (
            "endless-shared",
            "{step: /a, long_running: true, uses: 'browser:sso'}; {step: /f, long_running: true, uses: 'browser:sso'}",
        ),
        ("unknown-field", "{step: /a, use: ['browser:sso']}"),
        ("unknown-kind", "{step: /a, uses: ['printer:1']}"),
        ("spaced-use", "{step: /a, uses: ['file:a b']}"),
        ("long-running-text", "{step: /a, longRunning: 'yes'}"),
        ("odd-after", "{step: /a, after: ['/a:..:x']}"),
        ("number-scope", "{step: /a, scope: [1]}"),
    ] {
        let steps: String = list.split("; ").map(|s| format!("- {s}\n")).collect();
        run(
            &format!("258-{name}"),
            &[("settings.yaml", &format!("work_steps:\n{steps}"))],
            "day update /a --status done",
        );
    }
    let manifest = "name: loop-co\nversion: 0.1.0\nwork_steps:\n\
                    \x20 - {step: /x, scope: a, after: /y}\n\
                    \x20 - {step: /y, scope: b, after: /x}\n";
    let installed = lock("loop-co", &"0".repeat(64));
    run(
        "258-loop-plugin",
        &[
            ("plugins/loop-co/careerbrew-plugin.yaml", manifest),
            ("plugins.lock.json", &installed),
        ],
        "day update /careerbrew --status done",
    );
}

#[test]
fn one_step_owns_a_checkout_or_pull_request_each_day() {
    run(
        "258-owners",
        &[("settings.yaml", "work_steps:\n- /a\n- /b\n")],
        "day update /a --status done --handled checkout:~/apps/x --handled pr:org/repo#12
         day update /a --handled checkout:~/apps/x
         day update /b --status done --handled pr:org/repo#12
         day update /b --handled branch:main
         day run --json
         @10-21
         day run --json",
    );
}

#[test]
fn a_project_list_can_be_watched_and_archived() {
    run(
        "172-archive",
        &[],
        "work project add billing
         work project add ledger
         work project list --active --json
         work project archive ledger
         work project list --active --json
         work project list --json
         work project list --all --json
         work project unarchive ledger
         work project list --active --json",
    );
    let sources = r#"work project add billing --stale-after 7d
        work project source billing tracker PROJ-1
        work project source billing chat '#billing-team'
        work project check billing PROJ-1 --status "epic 3 of 5"
        work project list --active --json
        work project source billing doc doc-1
        work project check billing --status "status SYNTHCANARY"
        work project update billing company "reorg SYNTHCANARY"
        work project list --json"#;
    same(business(flow("172-sources", &[], sources)));
    run(
        "172-restricted",
        &[],
        r#"work project add billing --title "Billing revamp SYNTHCANARY"
        work project source billing doc doc-1
        work project check billing --status "status SYNTHCANARY"
        work project update billing company "reorg SYNTHCANARY"
        work project list --json"#,
    );
    let many: String = (0..23)
        .map(|i| format!("work project update billing team \"change {i}\"\n"))
        .collect();
    let updates = format!(
        r#"work project add billing
        {many}work project list --json
        work project update billing gossip x
        work project update billing team "two\nlines"
        work project update billing team "  "
        work project archive nope"#
    );
    same(business(flow("172-updates", &[], &updates)));
    run(
        "172-remove",
        &[("work/billing-notes.md", "# notes\n")],
        "work project add billing
         work project memory billing $D/work/billing-notes.md
         work project remove billing
         work project remove billing --yes
         work project add payments
         work project add card --parent payments
         work project remove payments --yes
         work project list --json",
    );
    run(
        "172-sync",
        &[
            ("work/billing-notes.md", "# notes\nPROJ-1 is linked\n"),
            ("work/old-notes.md", "# notes\nOLD-1 is linked\n"),
        ],
        "work project add billing
         work project memory billing $D/work/billing-notes.md
         work project add old
         work project memory old $D/work/old-notes.md
         work project archive old
         work project sync
         work project list --all --json",
    );
    run(
        "172-inbox",
        &[],
        "work project add old
         work project source old tracker OLD-1
         day inbox
         work project list --json
         work project archive old
         day inbox
         work project list --all --json
         work project absorb OLD-2",
    );
}

#[test]
fn work_steps_get_stages_from_what_they_declare() {
    let check_stages = |name: &str, steps: &Value| {
        // The CLI adds /careerbrew first. Also exercise plugin lists on
        // their own so that an extra initial stage cannot go unnoticed.
        let entries: Vec<_> = steps
            .as_array()
            .unwrap()
            .iter()
            .map(|raw| careerbrew_workday::steps::entry(raw, "plugin:t").unwrap())
            .collect();
        let (rows, groups) =
            careerbrew_workday::stages::build(&entries, &Default::default()).unwrap();
        let check = |step: &str, stage: u64, why: &str| {
            let row = rows.iter().find(|row| row["step"] == step).unwrap();
            assert_eq!(row["stage"], stage, "{row}");
            if !why.is_empty() {
                assert!(row["why"].as_str().unwrap().contains(why), "{row}");
            }
        };
        match name {
            "258-uses" | "258-scope" => {
                check("/a", 1, "");
                check(
                    "/b",
                    2,
                    if name == "258-uses" {
                        "shares browser:sso with /a (stage 1)"
                    } else {
                        "scope repo/web overlaps /a's repo"
                    },
                );
                check("/c", 1, "");
            }
            "258-long" => {
                check("/feed", 1, "long-running");
                check("/b", 2, "");
                assert_eq!(
                    groups[0],
                    json!({"stage":1,"steps":["/feed","/a"],"long_running":false})
                );
            }
            "258-after" => {
                check("/refresh", 1, "");
                check("/report", 2, "after /refresh (stage 1)");
                check("/other", 1, "");
            }
            "258-gone" => check("/a", 1, "after /gone: not in today's plan, ignored"),
            _ => {}
        }
    };
    let stages = |name: &str, steps: Value, script: &str| {
        check_stages(name, &steps);
        let settings = format!("work_steps: {steps}\n");
        run(name, &[("settings.yaml", &settings)], script);
    };
    let plan = "day run --json";
    let step = |name: &str, scope: &str| json!({"step": name, "scope": scope});
    stages(
        "258-uses",
        json!([
            {"step": "/a", "uses": ["browser:sso"]},
            {"step": "/b", "uses": ["browser:sso", "file:notes.md"]},
            {"step": "/c", "uses": "file:other.md"}
        ]),
        plan,
    );
    let mut scopes = json!([
        step("/a", "repo"),
        step("/b", "repo/web"),
        step("/c", "repository")
    ]);
    stages("258-scope", scopes.clone(), plan);
    scopes[1]["scope"] = json!(["repo/web"]);
    check_stages("258-scope", &scopes);
    stages(
        "258-long",
        json!([
            {"step": "/feed", "longRunning": true, "uses": "browser:feed"},
            step("/a", "x"),
            step("/b", "x")
        ]),
        plan,
    );
    stages(
        "258-after",
        json!([
            {"step": "/report", "scope": "r", "after": "/refresh"},
            step("/refresh", "t"),
            step("/other", "o")
        ]),
        plan,
    );
    let mixed = json!([
        "/careerbrew",
        step("/a", "a"),
        step("/b", "b"),
        "/standup",
        step("/c", "c")
    ]);
    stages("258-alone", mixed, plan);
    stages(
        "258-plain",
        json!(["/careerbrew", "/standup", "/review-prs"]),
        plan,
    );
    stages(
        "258-gone",
        json!([{"step": "/a", "scope": "a", "after": "/gone"}]),
        plan,
    );
    let plugin_steps = json!([
        {"step": "/feed", "longRunning": true},
        {"step": "/refresh", "scope": "tooling", "uses": ["checkout:~/apps/tooling"]},
        {"step": "/status-report", "scope": "report", "after": "/refresh"},
        {"step": "/review", "uses": ["browser:sso"]},
        {"step": "/drafts", "uses": ["browser:sso", "slack-draft:team"]}
    ]);
    stages(
        "258-day",
        plugin_steps.clone(),
        "day run --json\n         day run",
    );
    let home = oracle::prepare_setup(&Setup {
        id: "258-plugin-plan",
        cli: &[],
        files: &[],
    });
    let plugin = home.data.join("plugins/fixture");
    fs::create_dir_all(&plugin).unwrap();
    fs::write(home.data.join(".plaintext"), "").unwrap();
    fs::write(
        home.data.join("plugins.lock.json"),
        lock("fixture", &"0".repeat(64)),
    )
    .unwrap();
    fs::write(
        plugin.join("careerbrew-plugin.yaml"),
        format!("name: fixture\nversion: 0.1.0\nprovides: {{}}\nwork_steps: {plugin_steps}\n"),
    )
    .unwrap();
    let result = observe_configured(&home, &["day", "run", "--json"], &Side::Native, |cmd| {
        cmd.env("CAREERBREW_NOW", NOW);
    });
    assert_eq!(result.code, Some(0), "{}", result.stdout);
    let day: Value = serde_json::from_str(&result.stdout).unwrap();
    let groups: Vec<_> = day["stages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| &s["steps"])
        .collect();
    assert_eq!(
        json!(groups),
        json!([
            ["/careerbrew"],
            ["/refresh", "/review"],
            ["/status-report", "/drafts"],
            ["/feed"]
        ])
    );
    let steps = day["steps"].as_array().unwrap();
    let expected = [
        ("/careerbrew", 1),
        ("/feed", 4),
        ("/refresh", 2),
        ("/status-report", 3),
        ("/review", 2),
        ("/drafts", 3),
    ];
    assert_eq!(steps.len(), expected.len());
    for (name, stage) in expected {
        let step = steps
            .iter()
            .find(|s| s["step"] == name)
            .unwrap_or_else(|| panic!("missing {name}"));
        assert_eq!(step["stage"], stage, "{name}");
        assert_eq!(
            step["from"],
            if name == "/careerbrew" {
                "careerbrew"
            } else {
                "plugin:fixture"
            }
        );
        assert!(!step["why"].as_str().unwrap().trim().is_empty(), "{name}");
    }
    assert!(day["flow"].as_str().unwrap().contains("stages"));
    assert_eq!(day["handled"], json!({}));
    let summary = observe_configured(&home, &["day", "run"], &Side::Native, |cmd| {
        cmd.env("CAREERBREW_NOW", NOW);
    });
    assert_eq!(summary.code, Some(0), "{}", summary.stdout);
    assert!(summary.stdout.contains("stages: 4"), "{}", summary.stdout);
    run(
        "258-handled",
        &[],
        "init
         day update /careerbrew --handled checkout:~/apps/x
         day run --json",
    );
    stages(
        "258-owner",
        json!(["/a", "/b"]),
        "day update /a --status done --handled checkout:~/apps/x --handled pr:org/repo#12
         day update /a --handled checkout:~/apps/x
         day update /b --status done --handled pr:org/repo#12
         day check --json
         @10-21
         day update /b --status done --handled pr:org/repo#12",
    );
}

#[test]
fn a_reviewed_event_leaves_the_pending_queue() {
    let events: String = [12, 11, 10]
        .iter()
        .map(|hour| {
            let at = format!("2026-12-01T{hour}:00:00Z");
            let row = json!({"id": format!("sample-{hour}"), "source": "chat", "at": at,
                             "title": "Queue fixture"});
            format!("{row}\n")
        })
        .collect();
    let review = r#"{"summary": "Review the sample", "project": "sample", "needs_user": true}"#;
    let script = format!(
        "@12-01T13:00
         work feed add $D/events.jsonl
         work feed analyze sample-11 --json '{review}'
         work feed analyze sample-10 --json []
         work feed pending"
    );
    same(business(flow(
        "425-queue",
        &[("events.jsonl", &events)],
        &script,
    )));
}
