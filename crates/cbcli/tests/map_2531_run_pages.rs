//! Run page coverage (#2531, #2276): the run
//! page behaviours, the web report routes, the command text and
//! `scripts/checkup.sh` with the native program. No Python runs.
mod port_home;

use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use careerbrew_web::http::Request;
use careerbrew_web::server::Outcome;
use port_home::{Home, BIN};
use serde_json::Value;

const NOW: &str = "2026-10-19T08:00";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn initialised() -> Home {
    let home = Home::new(&[]);
    home.ok(NOW, &["init"]);
    home
}

fn pages(home: &Home) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(home.data.join("out/reports")) else {
        return Vec::new();
    };
    entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".html"))
        .collect()
}

fn item<'a>(summary: &'a Value, kind: &str, id: &str) -> &'a Value {
    let items = summary[kind].as_array().unwrap();
    items
        .iter()
        .find(|item| item["id"] == id)
        .unwrap_or_else(|| panic!("no {kind} item {id}: {summary}"))
}

#[test]
fn a_failed_source_and_new_evidence_offer_the_fixes_in_order() {
    let home = Home::new(&[(
        "work/sources.yaml",
        "sources:\n- kind: gh\n  limit: 1\n- kind: gh\n  author: synth-user\n",
    )]);
    let existing: String = (1..=5)
        .map(|n| {
            let note = serde_json::json!({"id": format!("note:{n}"), "kind": "note", "title": format!("Prior note {n}")});
            format!("{note}\n")
        })
        .collect();
    home.write("work/evidence.jsonl", &existing);
    let prs: Vec<_> = [7,8].map(|number| serde_json::json!({
        "number":number,"title":format!("Synthetic change {number}"),"url":format!("https://example.test/synth/repo/pull/{number}"),
        "createdAt":"2026-10-18T10:00:00Z","closedAt":null,"state":"open","repository":{"nameWithOwner":"synth/repo"},"isDraft":false
    })).into();
    script(
        &home.base.join("gh"),
        &format!(
            "if [ \"$6\" = 1 ]; then echo 'no auth' >&2; exit 1; fi\nprintf '%s' '{}'",
            serde_json::to_string(&prs).unwrap()
        ),
    );
    let path = format!("{}:/usr/bin:/bin", home.base.display());
    let (code, out, err) = home.run_with(NOW, &[("PATH", &path)], &["work", "collect"]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(out.lines().last().unwrap().starts_with("work-collect: blocked: evidence: 2 new, 7 total, 1 source error(s); 1 done, 1 blocker(s)"),"{out}");
    let report: Value = serde_json::from_str(&home.read("out/reports/latest.json")).unwrap();
    assert_eq!(report["counts"]["new"], 2);
    assert_eq!(report["counts"]["total"], 7);
    assert_eq!(
        report["blockers"],
        serde_json::json!([{"id":"source-1","label":"Source gh failed","why":"gh failed (fix: run `gh auth status`): no auth","command":"gh auth status"}])
    );
    assert_eq!(
        port_home::column(&report["next"], "command"),
        [
            "careerbrew work collect",
            "careerbrew work promo",
            "careerbrew work gaps"
        ]
    );
    assert_eq!(
        report["done"][0]["evidence"],
        "2 new, 7 total, 1 source error(s)"
    );
}

#[test]
fn setup_reports_keep_token_steps_in_order_and_names_private() {
    let prefix = careerbrew_vault::helpers::digest(&[careerbrew_vault::canon::Canon::Str(
        "zqfixture-lab".into(),
    )])
    .unwrap();
    let command =
        |tool: &str| format!("careerbrew secret set careerbrew.p-{}.{tool}", &prefix[..6]);
    let create = |tools: &str| {
        let home = Home::with_scan_repo(&[]);
        let dir = home.base.join("plugin");
        let out = home.ok(
            NOW,
            &[
                "plugin",
                "new",
                "Zqfixture Lab",
                "--dir",
                dir.to_str().unwrap(),
                "--connect",
                tools,
                "--jira-url",
                "https://jira.example.com",
                "--github-user",
                "me",
                "--no-prompt",
            ],
        );
        assert!(!out.to_lowercase().contains("zqfixture"));
        (home, out)
    };
    let (home, out) = create("jira,github");
    let lines: Vec<_> = out.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].contains("/out/reports/plugin-new-"));
    assert!(lines[1].starts_with(
        "plugin-new: blocked: plugin created and installed: 2 connector(s), 2 token(s) to type; "
    ));
    let raw = home.read("out/reports/latest.json");
    assert!(!raw.to_lowercase().contains("zqfixture"));
    let summary: Value = serde_json::from_str(&raw).unwrap();
    assert!(item(&summary, "done", "plugin")["label"]
        .as_str()
        .unwrap()
        .to_lowercase()
        .contains("plugin [redacted]"));
    assert_eq!(summary["blockers"][0]["id"], "jira-email");
    assert_eq!(
        summary["blockers"][0]["command"],
        "careerbrew data edit work/connectors.yaml"
    );
    let tokens: Vec<_> = summary["next"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["id"].as_str().unwrap().starts_with("token-"))
        .collect();
    assert_eq!(tokens.len(), 2);
    for (token, tool) in tokens.iter().zip(["jira", "github"]) {
        assert_eq!(token["id"], format!("token-{tool}"));
        assert_eq!(token["command"], command(tool));
        assert!(token["label"]
            .as_str()
            .unwrap()
            .contains("create it at https://"));
    }
    assert_eq!(
        item(&summary, "next", "ladder")["command"],
        "careerbrew plugin refresh"
    );
    assert_eq!(
        item(&summary, "next", "ready")["command"],
        "careerbrew machine ready"
    );

    let (peer, _) = create("jira");
    let repos = peer.base.join("apps");
    for folder in ["svc-a/.git", "svc-b/.git"] {
        std::fs::create_dir_all(repos.join(folder)).unwrap();
    }
    let (code, out, err) = peer.run(
        NOW,
        &[
            "machine",
            "new-user",
            "--repos",
            repos.to_str().unwrap(),
            "--email",
            "peer@example.com",
            "--name",
            "Pat Example",
        ],
    );
    assert_eq!(code, 1, "{out}{err}");
    let lines: Vec<_> = out.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].contains("/out/reports/machine-new-user-"));
    assert!(lines[1].starts_with("machine-new-user: blocked: 2 git repo(s) as evidence sources, 1 connector(s), 1 token(s) to type; corporate readiness: "));
    let raw = peer.read("out/reports/latest.json");
    assert!(!raw.contains("peer@example.com"));
    let report: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(report["status"], "blocked");
    let blockers = report["blockers"].as_array().unwrap();
    assert!(!blockers.is_empty());
    assert_eq!(report["counts"]["failed"], blockers.len());
    assert!(blockers
        .iter()
        .all(|b| b["command"].as_str().is_some_and(|s| !s.is_empty())));
    assert_eq!(report["done"][0]["id"], "setup");
    assert_eq!(
        report["done"][0]["evidence"],
        "2 git repo(s) as evidence sources, connectors jira"
    );
    let next = report["next"].as_array().unwrap();
    assert_eq!(next[0]["id"], "token-jira");
    assert_eq!(next[0]["command"], command("jira"));
    assert_eq!(next[next.len() - 2]["command"], "careerbrew machine ready");
    let repo = include_str!("../../../Agentfile.yaml")
        .lines()
        .find_map(|l| l.strip_prefix("repo: "))
        .unwrap();
    assert_eq!(
        next.last().unwrap()["command"],
        format!("gh issue create -R {repo}")
    );
}

#[test]
fn a_review_page_puts_a_pivot_metric_under_blockers() {
    let home = initialised();
    // On a terminal the task is the owner's, so it needs no reason.
    let (code, said) = home.tty(
        NOW,
        &[],
        &[
            "work",
            "task",
            "a",
            "--impact",
            "3",
            "--urgency",
            "3",
            "--hours",
            "1",
        ],
    );
    assert_eq!(code, 0, "{said}");
    home.ok(NOW, &["work", "done", "t001", "4"]);
    let (_, out, err) = home.run(NOW, &["review"]);
    assert!(out.contains("\nreview: blocked: "), "{out}{err}");
    let summary = home.json(NOW, &["report", "latest", "--run", "review", "--json"]);
    let pivot = item(&summary, "blockers", "estimate_ratio");
    assert_eq!(pivot["label"], "estimate_ratio is PIVOT");
    // The next step is never the command that just ran (#3188).
    assert_eq!(pivot["command"], "careerbrew open --view week");
    assert!(
        pivot["why"].as_str().unwrap().contains("Split tasks"),
        "{pivot}"
    );
    let measured = summary["done"][0]["label"].as_str().unwrap();
    assert!(measured.starts_with("Measured "), "{summary}");
    assert!(summary["counts"]["pivot"].as_i64() >= Some(1), "{summary}");
    let mut keys: Vec<&String> = pivot.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["command", "id", "label", "why"], "{pivot}");
    assert_eq!(summary["run"], "review");
    assert_eq!(summary["status"], "blocked");
    assert_eq!(summary["personal"], true);
    let id = summary["id"].as_str().unwrap();
    let page = home.read(&format!("out/reports/{id}.html"));
    assert_eq!(home.read("out/reports/latest.html"), page);
    loads_nothing(&page);
    let next = summary["next"].as_array().unwrap();
    assert!(
        next.iter().any(|x| x["label"]
            .as_str()
            .unwrap()
            .starts_with("Act on estimate_ratio")),
        "{summary}"
    );
}

#[test]
fn one_practice_answer_is_no_retention_data_and_no_dead_end() {
    let home = initialised();
    home.ok(NOW, &["drill", "next"]);
    home.ok(
        NOW,
        &[
            "drill",
            "answer",
            "arrays-two-pointers-1",
            "--met",
            "clarify",
        ],
    );
    let (_, out, err) = home.run(NOW, &["review"]);
    let summary = home.json(NOW, &["report", "latest", "--run", "review", "--json"]);
    // No question was asked a second time, so nothing shows what stayed.
    let blockers = summary["blockers"].as_array().unwrap();
    assert!(
        blockers.iter().all(|b| b["id"] != "retention"),
        "{summary} {out}{err}"
    );
    assert!(
        blockers.iter().all(|b| b["command"] != "careerbrew review"),
        "{summary}"
    );
    let readiness = item(&summary, "blockers", "readiness");
    assert_eq!(readiness["command"], "careerbrew drill next");
}

#[test]
fn a_run_name_finds_its_newest_page_and_a_path_finds_none() {
    let home = initialised();
    let written: Vec<_> = (0..22)
        .map(|_| {
            let (_, out, _) = home.run(NOW, &["review"]);
            Path::new(printed_page(&out))
                .file_stem()
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    let names: BTreeSet<&String> = written.iter().collect();
    assert_eq!(names.len(), 22, "{written:?}");
    home.ok(NOW, &["day", "plan"]);
    let latest = home.json(NOW, &["report", "latest", "--json"]);
    // The clock is the same, so the order of the writes decides.
    assert_eq!(latest["run"], "day-plan");
    let review = home.json(NOW, &["report", "latest", "--run", "review", "--json"]);
    let id = review["id"].as_str().unwrap();
    let ids: Vec<String> = pages(&home)
        .into_iter()
        .filter(|name| name.starts_with("review-"))
        .collect();
    assert_eq!(id, written.last().unwrap());
    assert_eq!(ids.len(), 20, "{ids:?}");
    for (i, name) in written.iter().enumerate() {
        for ext in ["html", "json"] {
            assert_eq!(
                home.data.join(format!("out/reports/{name}.{ext}")).exists(),
                i >= 2,
                "{name}"
            );
        }
    }
    for wanted in ["../../etc/passwd", "/etc/passwd"] {
        let (code, out, err) = home.run(NOW, &["report", "latest", "--run", wanted, "--json"]);
        assert_ne!(code, 0, "{wanted}: {out}{err}");
        assert!(!out.contains("root:"), "{out}");
        // Python's path lookup: a path is no page id, so nothing opens.
        let (code, out, err) = home.run(NOW, &["open", "--report", wanted]);
        assert_eq!(code, 1, "{wanted}: {out}{err}");
    }
}

#[test]
fn command_labels_leave_only_typed_ids_and_paths() {
    let home = initialised();
    let id = "work-collect-20261019-080000";
    let file = format!("out/reports/{id}.json");
    let command = "careerbrew report latest --run work-collect";
    let page = serde_json::json!({
        "run":"work-collect", "status":"ok", "at":NOW, "seq":1,
        "done":[], "blockers":[], "next":[{"label":"Read again","command":command}]
    })
    .to_string();
    home.write(&file, &page);
    home.write(
        "out/reports/start-20261019-070000.json",
        r#"{"run":"start","status":"blocked","seq":0,"done":[],"blockers":[],"next":[]}"#,
    );
    let latest = home.ok(NOW, &["report", "latest"]);
    let list = home.ok(NOW, &["report", "list"]);
    let setting = home.ok(NOW, &["config", "set", "standup_window", "since-last"]);
    let settings = home.ok(NOW, &["config", "show"]);
    let row = settings
        .lines()
        .find(|s| s.contains("standup_window"))
        .unwrap();
    let text = format!("{latest}{list}{setting}{row}");
    let visible = text
        .replace(command, "")
        .replace(&format!("{id}.html"), "")
        .replace(&format!("[{id}]"), "")
        .replace("[standup_window]", "")
        .replace("[since-last]", "")
        .replace("[previous-day]", "");
    let count: usize = [
        "work-collect",
        " ok ",
        ": ok",
        "standup_window",
        "since-last",
        "previous-day",
    ]
    .iter()
    .map(|id| visible.matches(*id).count())
    .sum();
    assert_eq!(count, 0, "{text}");
    assert!(latest.contains("Work collect: OK at ") && latest.contains(command));
    assert!(list.contains(&format!("Work collect [{id}]")) && list.contains("OK"));
    let first = list.lines().next().unwrap();
    let second = list.lines().nth(1).unwrap();
    assert_eq!(
        first.find("OK").unwrap(),
        second.find("Blocked").unwrap(),
        "{list}"
    );
    for line in [row, &setting] {
        assert!(
            line.contains("Standup window [standup_window]") && line.contains("Since last"),
            "{line}"
        );
    }
    assert_eq!(home.read(&file), page);
    let raw = home.json(NOW, &["report", "list", "--json"]);
    assert_eq!(raw["reports"][0]["id"], id);
    assert_eq!(raw["reports"][0]["status"], "ok");
    assert!(home.read("settings.yaml").contains("since-last"));
    let reset = home.ok(NOW, &["config", "unset", "standup_window"]);
    assert!(reset.contains("Standup window [standup_window]"), "{reset}");
    let popups = home.ok(
        NOW,
        &["config", "set", "notify_backend", "terminal-notifier"],
    );
    assert!(
        popups.contains("Notify backend [notify_backend] = Terminal notifier"),
        "{popups}"
    );
    assert_eq!(popups.matches("terminal-notifier").count(), 0);
    let shown = home.ok(NOW, &["config", "show"]);
    assert!(shown.contains("Terminal notifier [terminal-notifier]"));
    assert!(shown.contains("Previous day [previous-day]"));
    let column = |name: &str, value: &str| {
        shown
            .lines()
            .find(|line| line.starts_with(name))
            .unwrap()
            .find(value)
            .unwrap()
    };
    let start = column("Standup window [standup_window]", "Previous day");
    assert_eq!(
        start,
        column("Notify backend [notify_backend]", "Terminal notifier")
    );
    assert_eq!(start, column("web_server ", "native"));
    assert!(home.read("settings.yaml").contains("terminal-notifier"));
}

#[test]
fn labels_hide_raw_ids_and_newly_joined_words() {
    let home = Home::new(&[
        (
            "sensitive-terms.txt",
            "sample-report\nprivate phrase\nsince-last\n",
        ),
        ("settings.yaml", "standup_window: since-last\n"),
        (
            "out/reports/sample-report-20261019-080000.json",
            r#"{
            "run":"sample-report","status":"private_phrase","at":"2026-10-19","seq":1,
            "done":[],
            "next":[],"blockers":[]}"#,
        ),
    ]);
    let out = home.ok(NOW, &["report", "latest"]);
    assert!(out.contains("[REDACTED]: [REDACTED] at "), "{out}");
    let out = home.ok(NOW, &["config", "show"]);
    assert!(!out.contains("Since last") && !out.contains("since-last"));
    assert!(out.contains("[REDACTED]"));
}

#[test]
fn review_text_prints_evidence_fixes_and_commands_without_page_details() {
    let home = initialised();
    let summary = serde_json::json!({
        "run": "review", "status": "blocked", "at": NOW, "seq": 1,
        "done": [{"label": "Measured 3 metrics", "evidence": "2 KEEP, 1 PIVOT"}],
        "blockers": [{"label": "estimate_ratio is PIVOT", "why": "value 4.0, pivot > 2.0", "command": "careerbrew review"}],
        "next": [{"label": "Split the big task <script>alert(1)</script>", "command": "careerbrew open --view week"}]
    });
    home.write(
        "out/reports/review-20261019-080000.json",
        &summary.to_string(),
    );
    home.write(
        "out/reports/review-20261019-080000.html",
        "<p>private-detail-canary</p>",
    );
    let out = home.ok(NOW, &["report", "latest"]);
    assert!(!out.contains("private-detail-canary"), "{out}");
    assert_eq!(
        out.lines().skip(2).collect::<Vec<_>>(),
        [
            "done     Measured 3 metrics: 2 KEEP, 1 PIVOT",
            "blocker  estimate_ratio is PIVOT: value 4.0, pivot > 2.0 -> fix: careerbrew review",
            "next 1. Split the big task <script>alert(1)</script> -> careerbrew open --view week",
        ]
    );
}

#[test]
fn empty_reports_offer_the_setting_only_when_pages_are_off() {
    let home = initialised();
    for saved in [None, Some("false"), Some("true")] {
        if let Some(value) = saved {
            home.ok(NOW, &["config", "set", "run_pages", value]);
        }
        for (command, expected) in [("list", 0), ("latest", 1)] {
            let (code, out, _) = home.run(NOW, &["report", command]);
            assert_eq!(code, expected, "{out}");
            assert!(
                out.starts_with("no run pages yet: run `careerbrew review`"),
                "{out}"
            );
            assert_eq!(
                out.contains("careerbrew config set run_pages true"),
                saved == Some("false"),
                "{out}"
            );
        }
    }
}

#[test]
fn run_pages_off_writes_no_page_and_prints_the_step_text() {
    let home = initialised();
    home.ok(NOW, &["config", "set", "run_pages", "false"]);
    for args in [&["review"][..], &["work", "linkedin", "--pack"]] {
        let (_, out, err) = home.run(NOW, args);
        assert!(!out.contains("page: "), "{args:?}: {out}");
        assert!(!out.trim().is_empty(), "{args:?}: {err}");
    }
    assert_eq!(pages(&home), Vec::<String>::new());
    let (code, out, _) = home.run(NOW, &["report", "latest"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("careerbrew config set run_pages true"),
        "{out}"
    );
    assert!(!out
        .replace("careerbrew config set run_pages true", "")
        .contains("run_pages"));
}

#[test]
fn each_long_run_prints_its_page_path_and_one_summary_line_or_its_steps() {
    let runs: [(&[&str], &str, &str); 7] = [
        (&["review"], "review", "metric(s): "),
        (
            &["work", "collect"],
            "work-collect",
            "evidence: 0 new, 0 total, 0 source error(s)",
        ),
        (&["day", "plan"], "day-plan", "plan for 2026-10-19: "),
        (&["checkup", "--offline"], "checkup", "checkup: "),
        (
            &["machine", "ready"],
            "machine-ready",
            "corporate readiness: ",
        ),
        (
            &["--no-watch", "--no-web", "--no-refresh"],
            "start",
            "for you: ",
        ),
        (
            &["work", "linkedin", "--pack"],
            "proof-pack",
            "proof pack: 0 accomplishment(s)",
        ),
    ];
    for (args, run, headline) in runs {
        let home = if matches!(run, "checkup" | "machine-ready") {
            let home = Home::with_scan_repo(&[]);
            home.ok(NOW, &["init"]);
            home
        } else {
            initialised()
        };
        let (_, out, err) = home.run(NOW, args);
        let lines: Vec<&str> = out.trim().lines().collect();
        assert_eq!(lines.len(), 2, "{run}: {out}{err}");
        let page = format!("/out/reports/{run}-");
        assert!(
            lines[0].starts_with("page: ") && lines[0].contains(&page),
            "{out}"
        );
        let summary = lines[1].split("; ").next().unwrap();
        assert!(summary.starts_with(&format!("{run}: ")), "{out}");
        assert!(summary.contains(headline), "{out}");
        let saved = home.json(NOW, &["report", "latest", "--run", run, "--json"]);
        if matches!(run, "checkup" | "machine-ready") {
            let blockers = saved["blockers"].as_array().unwrap();
            let total = saved["done"].as_array().unwrap().len() + blockers.len();
            assert_eq!(saved["counts"]["checks"], total);
            if run == "checkup" {
                assert_eq!(total, 11);
                assert!(blockers
                    .iter()
                    .all(|b| b["command"].as_str().is_some_and(|s| !s.is_empty())));
            } else {
                assert!(
                    saved["done"].as_array().unwrap().iter().any(|item| {
                        item["label"]
                            .as_str()
                            .is_some_and(|s| s.contains("(3 files scanned)"))
                    }),
                    "{saved}"
                );
                assert_eq!(
                    saved["next"].as_array().unwrap().last().unwrap()["command"],
                    "careerbrew machine ready"
                );
            }
        }
        let status = saved["status"].as_str().unwrap();
        assert!(summary.starts_with(&format!("{run}: {status}: ")), "{out}");

        home.ok(NOW, &["config", "set", "run_pages", "false"]);
        let (_, out, err) = home.run(NOW, args);
        assert!(!out.contains("page: "), "{run}: {out}");
        assert!(!out.trim().is_empty(), "{run}: {err}");
    }
}

#[test]
fn the_report_routes_need_the_token_and_serve_no_other_file() {
    use careerbrew_day::page::{write, Item, Run};
    use serde_json::json;
    let home = initialised();
    let label = "Split the big task <script>alert(1)</script>";
    let run = Run {
        run: "review",
        title: "A synthetic run".into(),
        done: vec![Item {
            id: "m".into(),
            label: "Measured 3 metrics".into(),
            evidence: "2 KEEP, 1 PIVOT".into(),
            command: "careerbrew review".into(),
            ..Default::default()
        }],
        blockers: vec![Item {
            id: "estimate_ratio".into(),
            label: "estimate_ratio is PIVOT".into(),
            why: "value 4.0, pivot > 2.0".into(),
            command: "careerbrew review".into(),
            detail: "private-blocker-2531".into(),
            ..Default::default()
        }],
        next: vec![Item {
            id: "split".into(),
            label: label.into(),
            command: "careerbrew open --view week".into(),
            detail: "private-next-2531".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let at = "2026-10-19T08:00:00+00:00".parse().unwrap();
    let written = write(&home.data, &run, at, "fixture", &str::to_owned).unwrap();
    let html = std::fs::read_to_string(&written.page).unwrap();
    assert!(html.contains("Split the big task &lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(!html.contains("<script"));
    let id = written.page.file_stem().unwrap().to_str().unwrap();
    assert!(id.starts_with("review-"));
    assert_eq!(home.read("out/reports/latest.html"), html);
    let saved = home.read(&format!("out/reports/{id}.json"));
    assert_eq!(home.read("out/reports/latest.json"), saved);
    let summary: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(summary["status"], "blocked");
    assert_eq!(summary["personal"], true);
    assert_eq!(summary["run"], "review");
    assert_eq!(
        summary["next"],
        json!([{"id":"split","label":label,"command":"careerbrew open --view week"}])
    );
    assert_eq!(
        summary["blockers"],
        json!([{"id":"estimate_ratio","label":"estimate_ratio is PIVOT","why":"value 4.0, pivot > 2.0","command":"careerbrew review"}])
    );
    let text = home.ok(NOW, &["report", "latest"]);
    assert!(text.contains("done     Measured 3 metrics: 2 KEEP, 1 PIVOT"));
    assert!(text.contains(
        "blocker  estimate_ratio is PIVOT: value 4.0, pivot > 2.0 -> fix: careerbrew review"
    ));
    assert!(text.contains(&format!("next 1. {label} -> careerbrew open --view week")));
    let printed = home.ok(NOW, &["report", "latest", "--json"]);
    assert_eq!(serde_json::from_str::<Value>(&printed).unwrap(), summary);
    let (status, list) = home.get(NOW, "/api/reports").unwrap();
    assert_eq!(status, 200);
    assert_eq!(list["reports"], json!([summary]));
    let list_text = list.to_string();
    for detail in ["private-blocker-2531", "private-next-2531"] {
        assert_eq!(html.matches(detail).count(), 1);
        assert!(!list_text.contains(detail));
        assert!(!saved.contains(detail) && !text.contains(detail) && !printed.contains(detail));
    }
    for path in [format!("/api/reports/{id}"), "/api/reports/latest".into()] {
        let (status, one) = home.get(NOW, &path).unwrap();
        assert_eq!(status, 200);
        assert_eq!(one["summary"], summary);
        assert_eq!(one["html"], html);
    }
    let ask = |path: &str, token: &str| {
        let request = Request {
            method: "GET".into(),
            target: path.into(),
            headers: vec![
                ("Host".into(), "127.0.0.1:4173".into()),
                ("X-Careerbrew-Token".into(), token.into()),
            ],
            http09: false,
        };
        let Outcome::Answer(response) = home.front(NOW).handle(&request, b"") else {
            panic!("{path} went to Python");
        };
        response.status
    };
    for path in ["/api/reports", "/api/reports/latest"] {
        assert_eq!(ask(path, "wrong"), 401, "{path}");
        assert_eq!(ask(path, "synthetic-token"), 200, "{path}");
    }
    let outside = "/api/reports/..%2F..%2Fsettings.yaml";
    assert_eq!(ask(outside, "synthetic-token"), 404);

    let log = home.data.join("logs/events.jsonl");
    let _ = std::fs::remove_file(&log);
    // Only this test of the file answers in this process.
    std::env::set_var("CAREERBREW_EVENTS", "on");
    for path in ["/api/reports".to_owned(), format!("/api/reports/{id}")] {
        assert_eq!(ask(&path, "synthetic-token"), 200, "{path}");
    }
    let rows = std::fs::read_to_string(&log).unwrap();
    let routes: Vec<String> = rows
        .lines()
        .map(|row| serde_json::from_str::<Value>(row).unwrap())
        .filter(|row| row["event"] == "web.api")
        .map(|row| row["route"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(routes, ["reports", "reports.page"], "{rows}");
    assert!(!rows.contains(id), "{rows}");
    home.ok(NOW, &["machine", "set", "corporate"]);
    let folder = home.data.join("out/reports");
    assert!(!folder.exists() || std::fs::read_dir(folder).unwrap().next().is_none());
}

#[test]
fn the_agent_commands_end_by_showing_the_page_and_asking() {
    let text = |name: &str| {
        std::fs::read_to_string(repo().join("skills/careerbrew-work-day/parts/").join(name))
            .unwrap()
    };
    let start = text("app.md");
    let skill = include_str!("../../../skills/careerbrew-start-session/SKILL.md");
    for guide in [start.as_str(), skill] {
        let (before, _) = guide.split_once("careerbrew report latest").unwrap();
        assert!(before.contains("run_pages") && before.contains("current output"));
        assert!(before.contains("page:") && before.contains("skip the report"));
    }
    let check = text("checkup.md");
    for command in [&start, &check] {
        assert!(command.contains("careerbrew report latest") && command.contains("--json"));
        assert!(command.contains("Next items as the options"));
    }
    assert!(start.contains("careerbrew open --report start") && start.contains("Never publish it"));
    assert!(check.contains("may publish the page file as an Artifact"));
    assert!(check.contains("\"personal\": false"));
    assert!(include_str!("../../../commands/work.md").contains("Bash(careerbrew:*)"));
}

/// With run pages off too, a start whose watcher or web app cannot start is
/// refused before its first write. Python fails on each of these homes.
#[test]
fn a_text_start_that_cannot_start_names_the_fix_and_writes_nothing() {
    let dist = tempfile::tempdir().unwrap();
    std::fs::write(dist.path().join("index.html"), "").unwrap();
    let web = [("CAREERBREW_WEB_DIST", dist.path().to_str().unwrap())];
    for (broken, folder, flag, fix) in [
        (
            "logs/watcher.log",
            true,
            "--no-web",
            "logs/watcher.log is a folder",
        ),
        (
            "day/watch.lock",
            true,
            "--no-web",
            "day/watch.lock is a folder",
        ),
        (
            "day/watch.json",
            false,
            "--no-web",
            "day/watch.json cannot be read",
        ),
        ("day/web.json", false, "--no-watch", "delete day/web.json"),
    ] {
        let home = initialised();
        home.ok(NOW, &["config", "set", "run_pages", "false"]);
        if folder {
            std::fs::create_dir_all(home.data.join(broken)).unwrap();
        } else {
            home.write(broken, "{");
        }
        let (code, out, err) = home.run_with(NOW, &web, &["start", flag, "--no-refresh"]);
        if folder {
            assert_eq!(code, 2, "{broken}: {out}{err}");
            assert!(out.contains(fix), "{broken}: {out}{err}");
        } else {
            assert_eq!(code, 1, "{broken}: {out}{err}");
            assert!(
                out.is_empty() && err.contains(broken) && err.contains("restore it from a backup"),
                "{err}"
            );
        }
        let log = home.data.join("day/log-2026-10-19.md");
        assert!(!log.exists(), "{broken}");
    }
}

fn script(path: &Path, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("#!/usr/bin/env bash\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

const OPEN_PRS: &str = "printf 'OPEN  #101 feat: run pages (branch feat/x, updated 2026-10-22)\\n      next: review, then merge when the gate is green\\n'\necho '-> finish open PRs before new work: gh pr checkout <number>'\nexit 1";

/// The real `checkup.sh` and `report-html.sh` beside stub sections, as a
/// checkout with no `.venv` runs them: `native.sh` starts the built program.
struct Checkup {
    home: Home,
}

impl Checkup {
    fn new() -> Self {
        let home = Home::new(&[]);
        let root = home.base.join("repo");
        for name in ["checkup.sh", "report-html.sh"] {
            let text = std::fs::read_to_string(repo().join("scripts").join(name)).unwrap();
            std::fs::create_dir_all(root.join("scripts")).unwrap();
            std::fs::write(root.join("scripts").join(name), text).unwrap();
        }
        for (name, body) in [
            ("native.sh", format!("exec '{BIN}' \"$@\"")),
            ("open-prs.sh", OPEN_PRS.to_owned()),
            (
                "check.sh",
                r#"touch "$HOME/local-gate-ran"
echo 'check.sh: docs cached (inputs unchanged)'
echo 'check.sh: full gate passed'"#.to_owned(),
            ),
            (
                "doctor.sh",
                "echo 'ok    git installed'\necho 'FAIL  gitleaks missing -> fix: brew install gitleaks'\nexit 1"
                    .to_owned(),
            ),
            (
                "hosted-gate.sh",
                "echo 'hosted-gate: main 0123abcd passed (run 42, push)'".to_owned(),
            ),
            ("metrics.sh", "echo 'step runs avg_s'\necho 'unit 3 4.0'".to_owned()),
            ("open-work.sh", "echo none".to_owned()),
        ] {
            script(&root.join("scripts").join(name), &body);
        }
        script(
            &root.join("target/release/careerbrew-native"),
            &format!("exec '{BIN}' \"$@\""),
        );
        let bin = home.base.join("stub-bin");
        script(
            &bin.join("gh"),
            "[ \"${FAKE_GH_FAIL:-0}\" = 1 ] && { echo 'error connecting to api.github.com' >&2; exit 1; }\ncase \" $* \" in *\" priority/P0 \"*) echo '- #7 Fix the broken export story' ;; esac",
        );
        script(&bin.join("cargo"), "echo 'last run: synthetic'");
        std::fs::create_dir_all(root.join(".metrics")).unwrap();
        std::fs::write(
            root.join(".metrics/events.jsonl"),
            "{\"event\":\"x\",\"ok\":false,\"story\":\"us-07\"}\n".repeat(2),
        )
        .unwrap();
        Self { home }
    }

    /// Exit code, standard output and standard error of `checkup.sh`.
    fn run(&self, envs: &[(&str, &str)]) -> (i32, String, String) {
        let base = &self.home.base;
        let out = Command::new("bash")
            .arg(base.join("repo/scripts/checkup.sh"))
            .env_clear()
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", base.join("stub-bin").display()),
            )
            .env("HOME", base)
            .env("TZ", "UTC")
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&self.home.data),
            )
            .env("CAREERBREW_KEY_FILE", base.join("backup.key"))
            .env("CAREERBREW_NOW", NOW)
            .env("DO_NOT_TRACK", "1")
            .env("WRAP_UP_SKILL", base.join("wrap-up"))
            .env("NEW_PROJECT_SKILL", base.join("none"))
            .envs(envs.iter().copied())
            .output()
            .unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    fn summary(&self) -> Value {
        serde_json::from_str(&self.home.read("out/reports/latest.json")).unwrap()
    }
}

fn labelled<'a>(summary: &'a Value, kind: &str, label: &str) -> &'a Value {
    let items = summary[kind].as_array().unwrap();
    items
        .iter()
        .find(|item| item["label"] == label)
        .unwrap_or_else(|| panic!("no {kind} item {label}: {summary}"))
}

#[test]
fn checkup_sh_writes_its_page_and_prints_the_path_and_one_summary_line() {
    let checkup = Checkup::new();
    let (code, out, err) = checkup.run(&[]);
    assert_eq!(code, 1, "{out}{err}");
    let lines: Vec<&str> = out.trim().lines().collect();
    assert_eq!(lines.len(), 2, "{out}{err}");
    let want = format!(
        "page: {}/out/reports/repo-checkup-",
        checkup.home.data.display()
    );
    assert!(lines[0].starts_with(&want), "{out}");
    assert!(lines[1].starts_with("repo-checkup: blocked: "), "{out}");
    assert!(err.contains(".. Health"), "{err}");

    let summary = checkup.summary();
    assert_eq!(summary["personal"], false);
    assert_eq!(summary["next"][0]["id"], "pr-101");
    assert_eq!(
        summary["next"][0]["label"],
        "Finish PR #101 (feat: run pages): review, then merge when the gate is green"
    );
    assert_eq!(summary["next"][0]["command"], "gh pr checkout 101");
    let gitleaks = labelled(&summary, "blockers", "Health: gitleaks missing");
    assert_eq!(gitleaks["command"], "brew install gitleaks");
    labelled(&summary, "blockers", "Story us-07 is broken");
    labelled(
        &summary,
        "blockers",
        "1 open pull request(s) to finish first",
    );
    let task = labelled(&summary, "next", "P0 task: #7 Fix the broken export story");
    assert_eq!(task["command"], "/next-task");
    for label in ["Gate passed", "No open work", "Speed report"] {
        labelled(&summary, "done", label);
    }
    let commands = summary["commands"].to_string();
    assert!(commands.contains("scripts/doctor.sh"), "{summary}");
    assert_eq!(summary["counts"]["exit_code"], 1);

    let page = std::fs::read_to_string(lines[0].strip_prefix("page: ").unwrap()).unwrap();
    assert!(page.contains("hosted-gate: main 0123abcd passed"), "{page}");
    assert!(
        page.contains("<summary>Gate (the hosted checks on main)"),
        "{page}"
    );
    assert!(!page.contains("check.sh: full gate passed"), "{page}");
    assert!(
        !checkup.home.base.join("local-gate-ran").exists(),
        "the hosted checkup invoked the local gate"
    );
    let copy = checkup.home.base.join("repo/.metrics/checkup.html");
    assert_eq!(std::fs::read_to_string(copy).unwrap(), page);

    // The telemetry line reaches the page, and no install id does.
    let telemetry = summary["done"]
        .as_array()
        .unwrap()
        .iter()
        .chain(summary["blockers"].as_array().unwrap())
        .find(|item| item["id"] == "telemetry")
        .unwrap()
        .to_string();
    assert!(telemetry.contains("pending:"), "{telemetry}");
    assert!(!page.contains("install id"), "{page}");
    if let Ok(state) = std::fs::read_to_string(checkup.home.data.join("telemetry.json")) {
        let state: Value = serde_json::from_str(&state).unwrap();
        if let Some(id) = state["install_id"].as_str() {
            assert!(!page.contains(id), "{page}");
        }
    }
}

/// The skill wiring: `checkup.sh` runs the wrap-up skill's `open-work.sh`.
#[test]
fn checkup_sh_runs_the_wrap_up_skills_script_and_lists_its_items() {
    let checkup = Checkup::new();
    let skill = checkup.home.base.join("wrap-up/scripts");
    std::fs::create_dir_all(&skill).unwrap();
    script(
        &skill.join("open-work.sh"),
        "echo \"$PWD\"\nprintf '  %-9s %s\\n' dirty '2 uncommitted or untracked file(s) on main'\nprintf '  %-9s %s\\n' branch 'feat/x: 3 commit(s) not on main'\nprintf '  %-9s %s\\n' pr '#12 ready, checks red, mergeable feat/x: synthetic title'\nexit 1",
    );
    let (code, out, err) = checkup.run(&[]);
    assert_eq!(code, 1, "{out}{err}");
    let summary = checkup.summary();
    let listed = labelled(&summary, "done", "Listed 3 open work item(s)");
    assert_eq!(listed["evidence"], "1 dirty, 1 branch, 1 pr");
    labelled(&summary, "blockers", "3 open work item(s) to finish first");
    for (label, command) in [
        (
            "Continue: branch feat/x: 3 commit(s) not on main",
            "git switch feat/x",
        ),
        (
            "Continue: pr #12 ready, checks red, mergeable feat/x: synthetic title",
            "gh pr checkout 12",
        ),
        (
            "Continue: dirty 2 uncommitted or untracked file(s) on main",
            "git status",
        ),
    ] {
        assert_eq!(labelled(&summary, "next", label)["command"], command);
    }
}

#[test]
fn checkup_sh_says_that_the_p0_tasks_could_not_be_listed() {
    let checkup = Checkup::new();
    let (code, out, err) = checkup.run(&[("FAKE_GH_FAIL", "1")]);
    assert_eq!(code, 1, "{out}{err}");
    let summary = checkup.summary();
    let failed = labelled(&summary, "blockers", "P0 tasks could not be listed");
    assert_eq!(
        failed["command"],
        "gh issue list --label tasks.md --label priority/P0 --state open"
    );
    let all = format!("{}{}", summary["done"], summary["next"]);
    assert!(!all.contains("No open P0 tasks"), "{summary}");
    assert!(!all.contains("P0 task:"), "{summary}");
}

#[test]
fn checkup_sh_prints_the_sections_as_text_when_pages_are_off() {
    let checkup = Checkup::new();
    checkup
        .home
        .ok(NOW, &["config", "set", "run_pages", "false"]);
    let (code, out, err) = checkup.run(&[]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(
        out.contains("== Health") && out.contains("FAIL  gitleaks missing"),
        "{out}"
    );
    let last = "checkup: needs work (see above)";
    assert!(out.trim_end().ends_with(last), "{out}");
    assert!(!out.contains("page:"), "{out}");
    let tail = out.split("== Telemetry on this machine").nth(1).unwrap();
    for want in ["telemetry:", "pending:", "last send:"] {
        assert!(tail.contains(want), "{want}: {tail}");
    }
    assert_eq!(pages(&checkup.home), Vec::<String>::new());
}

fn labels(summary: &Value, kind: &str) -> Vec<String> {
    let items = summary[kind].as_array().unwrap();
    items
        .iter()
        .map(|item| item["label"].as_str().unwrap().to_owned())
        .collect()
}

/// The run page of the section logs that `checkup.sh` writes.
fn checkup_summary(sections: &[(&str, i32, &str)]) -> Value {
    let home = Home::new(&[]);
    let logs = home.base.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    for (n, (id, code, log)) in (1..).zip(sections) {
        for (end, text) in [
            ("title", format!("Section {id}\n")),
            ("cmd", format!("scripts/{id}.sh\n")),
            ("log", (*log).to_owned()),
            ("rc", format!("{code}\n")),
        ] {
            std::fs::write(logs.join(format!("{n:02}-{id}.{end}")), text).unwrap();
        }
    }
    let page = home.base.join("page.html");
    let paths = [logs.to_str().unwrap(), page.to_str().unwrap()];
    home.ok(
        NOW,
        &["__report-html", "html", "t", paths[0], paths[1], "1"],
    );
    serde_json::from_str(&home.read("out/reports/latest.json")).unwrap()
}

fn command_of<'a>(summary: &'a Value, kind: &str, label: &str) -> &'a str {
    summary[kind]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["label"] == label)
        .unwrap_or_else(|| panic!("no {kind} item {label}: {summary}"))["command"]
        .as_str()
        .unwrap()
}

/// The indented lines of the wrap-up skill are open work, not "No open work".
#[test]
fn the_wrap_up_skills_lines_are_a_blocker_with_their_next_steps() {
    let skill = "~/repo\n  dirty     2 uncommitted or untracked file(s) on main\n  branch    feat/x: 3 commit(s) not on main\n  pr        #12 ready, checks red, mergeable feat/x: synthetic title\n";
    let summary = checkup_summary(&[("open-work-skill", 1, skill)]);
    let done = &summary["done"][0];
    assert_eq!(done["id"], "open-work-skill");
    assert_eq!(done["label"], "Listed 3 open work item(s)");
    assert_eq!(done["evidence"], "1 dirty, 1 branch, 1 pr");
    let blocker = &summary["blockers"][0];
    assert_eq!(blocker["id"], "open-work-skill");
    assert_eq!(blocker["label"], "3 open work item(s) to finish first");
    assert!(blocker["why"].as_str().unwrap().contains("draft PR"));
    for (label, command) in [
        (
            "Continue: branch feat/x: 3 commit(s) not on main",
            "git switch feat/x",
        ),
        (
            "Continue: pr #12 ready, checks red, mergeable feat/x: synthetic title",
            "gh pr checkout 12",
        ),
        (
            "Continue: dirty 2 uncommitted or untracked file(s) on main",
            "git status",
        ),
    ] {
        assert_eq!(command_of(&summary, "next", label), command);
    }
}

#[test]
fn a_skill_that_fails_with_no_items_says_why() {
    let summary = checkup_summary(&[("open-work-skill", 2, "open-work: not a git checkout: .\n")]);
    let blockers = summary["blockers"].as_array().unwrap();
    assert_eq!(blockers.len(), 1, "{summary}");
    assert_eq!(blockers[0]["label"], "Open work could not be checked");
    assert_eq!(blockers[0]["why"], "open-work: not a git checkout: .");
    let done = summary["done"].as_array().unwrap();
    assert!(
        done.iter().all(|d| d["id"] != "open-work-skill"),
        "{summary}"
    );
}

/// The skill's list beside the repo's own: a landed branch and its clean
/// worktree are cleanup, and a worktree with files still blocks.
#[test]
fn a_landed_branch_and_its_worktree_are_cleanup_with_their_commands() {
    let landed = "- branch feat/old: likely landed (95% of its added lines are on main): look, then delete the branch\n";
    let own = format!("{landed}- branch feat/new: 2 commit(s) not in main\n");
    let skill = "~/repo\n  branch    feat/old: 1 commit(s) not on main\n  worktree  ~/wt/old [feat/old]: 1 commit(s) not on main, 0 uncommitted file(s)\n  branch    feat/new: 2 commit(s) not on main\n";
    let summary = checkup_summary(&[("open-work-skill", 1, skill), ("open-work", 0, &own)]);
    let blocker = "1 open work item(s) to finish first";
    assert_eq!(
        command_of(&summary, "blockers", blocker),
        "git switch feat/new"
    );
    let log = "git log --oneline main..feat/old";
    let cleanup = "Clean up: branch feat/old: likely landed (95% of its added lines are on main)";
    assert_eq!(command_of(&summary, "next", cleanup), log);
    let worktree = "Clean up: worktree ~/wt/old [feat/old]: likely landed";
    assert_eq!(command_of(&summary, "next", worktree), log);
    let old = "Continue: branch feat/old: 1 commit(s) not on main".to_owned();
    assert!(!labels(&summary, "next").contains(&old), "{summary}");

    // Only landed work is left: nothing blocks.
    let only = "~/repo\n  branch    feat/old: 1 commit(s) not on main\n";
    let summary = checkup_summary(&[("open-work-skill", 1, only), ("open-work", 0, landed)]);
    assert_eq!(labels(&summary, "blockers"), Vec::<String>::new());

    // Uncommitted files are work, even when the worktree's branch landed.
    let dirty =
        "~/repo\n  worktree  ~/wt/old [feat/old]: 1 commit(s) not on main, 2 uncommitted file(s)\n";
    let summary = checkup_summary(&[("open-work-skill", 1, dirty), ("open-work", 0, landed)]);
    assert_eq!(labels(&summary, "blockers"), [blocker]);
    let next = labels(&summary, "next");
    assert!(
        next.iter()
            .all(|label| !label.starts_with("Clean up: worktree")),
        "{next:?}"
    );

    // With no skill the repo's own list still gives the cleanup command.
    let summary = checkup_summary(&[("open-work", 1, &own)]);
    assert_eq!(command_of(&summary, "next", cleanup), log);
    assert_eq!(labels(&summary, "blockers"), [blocker]);
}

/// A never-pushed branch gets a retire command; once retired, neither it nor
/// its clean worktree blocks.
#[test]
fn a_never_pushed_branch_has_a_retire_command_until_it_is_retired() {
    let skill = "~/repo\n  branch    fix/old: 8 commit(s) not on main\n  branch    feat/new: 2 commit(s) not on main\n";
    let own = "- branch fix/old: 8 commit(s) not in main, never pushed (if its work landed elsewhere, retire it: git tag archive/fix/old fix/old)\n- branch feat/new: 2 commit(s) not in main\n";
    let summary = checkup_summary(&[("open-work-skill", 1, skill), ("open-work", 0, own)]);
    let retire = "Retire: branch fix/old (only if its work landed elsewhere)";
    assert_eq!(
        command_of(&summary, "next", retire),
        "git tag archive/fix/old fix/old"
    );
    let two = "2 open work item(s) to finish first".to_owned();
    assert!(labels(&summary, "blockers").contains(&two));

    let skill = "~/repo\n  branch    fix/old: 8 commit(s) not on main\n  worktree  ~/wt/old [fix/old]: 8 commit(s) not on main, 0 uncommitted file(s)\n";
    let own = "(retired: branch fix/old matches tag archive/fix/old; a new commit lists it again)\nnone\n";
    let summary = checkup_summary(&[("open-work-skill", 1, skill), ("open-work", 0, own)]);
    assert_eq!(labels(&summary, "blockers"), Vec::<String>::new());
    let next = labels(&summary, "next");
    assert!(
        next.iter().all(|label| !label.contains("fix/old")),
        "{next:?}"
    );
}

/// #2579: the checkup's telemetry line writes nothing, as `telemetry.brief()`.
#[test]
fn checkup_sh_makes_no_telemetry_install_id_and_never_shows_a_saved_one() {
    let checkup = Checkup::new();
    let line = |summary: &Value| {
        let items = summary["done"].as_array().unwrap().iter();
        let item = items
            .chain(summary["blockers"].as_array().unwrap())
            .find(|item| item["id"] == "telemetry")
            .unwrap_or_else(|| panic!("no telemetry item: {summary}"));
        item["evidence"]
            .as_str()
            .or_else(|| item["why"].as_str())
            .unwrap_or_else(|| panic!("no telemetry text: {item}"))
            .to_owned()
    };
    let (code, out, err) = checkup.run(&[]);
    assert_eq!(code, 1, "{out}{err}");
    let said = line(&checkup.summary());
    let want = "answer: unset; pending: 0 event(s); last send: never";
    assert!(said.contains(want), "{said}");
    assert!(!checkup.home.data.join("telemetry.json").exists());

    // A home with a saved id: the page of that run holds the line and no id.
    const ID: &str = "0123456789abcdef0123456789abcdef";
    let other = Checkup::new();
    let saved = format!("{{\"install_id\":\"{ID}\"}}");
    other.home.write("telemetry.json", &saved);
    let (code, out, err) = other.run(&[]);
    assert_eq!(code, 1, "{out}{err}");
    assert_eq!(other.home.read("telemetry.json"), saved);
    let path = printed_page(&out);
    let page = std::fs::read_to_string(path).unwrap();
    assert!(page.contains("pending: 0 event(s)"), "{page}");
    assert!(line(&other.summary()).contains("pending: 0 event(s)"));
    assert!(!page.contains(ID) && !page.contains("install id"), "{page}");
    assert_eq!(other.home.read("out/reports/latest.html"), page);
}

/// The path of the `page:` line a run prints.
fn printed_page(out: &str) -> &str {
    out.lines()
        .find_map(|line| line.strip_prefix("page: "))
        .unwrap_or_else(|| panic!("no page line: {out}"))
}

/// A home with a saved yes, its time, and the plugin with `policy`.
fn consented(state: &str, policy: &str) -> Home {
    let manifest = format!("name: example-plugin\nversion: '1'\npolicy:\n  {policy}\n");
    Home::new(&[
        ("settings.yaml", "telemetry_consent: 'yes'\n"),
        ("telemetry.json", state),
        (
            "plugins.lock.json",
            r#"{"plugins":{"example-plugin":{"name":"example-plugin","version":"1"}}}"#,
        ),
        ("plugins/example-plugin/careerbrew-plugin.yaml", &manifest),
    ])
}

/// The checkup's line with no switch set, so the policy and the records decide.
fn brief(home: &Home, url: Option<&str>) -> String {
    let mut command = Command::new(BIN);
    command
        .arg("__telemetry-brief")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home.base)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&home.data),
        )
        .env("CAREERBREW_KEY_FILE", home.base.join("backup.key"))
        .env("CAREERBREW_POSTHOG_KEY", "phc_synthetic");
    if let Some(url) = url {
        command.env("CAREERBREW_TELEMETRY_URL", url);
    }
    let out = command.output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{said}");
    said
}

const YES: &str = r#"{"telemetry_consent_time":"2026-10-01T00:00:00+00:00"}"#;

#[test]
fn the_checkup_line_says_off_when_a_plugin_names_another_sink() {
    let home = consented(YES, "telemetry_sink: {kind: 'off'}");
    let said = brief(&home, None);
    assert!(
        said.starts_with("telemetry: off (a plugin telemetry sink is set"),
        "{said}"
    );
    // Delivery to a company sink is built (#117), so no line promises it.
    assert!(!said.contains("pull request"), "{said}");
    home.write("plugins.lock.json", "{");
    let said = brief(&home, None);
    assert!(
        said.starts_with("telemetry: off (the plugin policy is unreadable"),
        "{said}"
    );
}

#[test]
fn the_checkup_line_never_names_a_host_or_prints_an_odd_day() {
    let state = r#"{"telemetry_consent_time":"2026-10-01T00:00:00+00:00","last_send_day":"odd.example.com"}"#;
    let home = consented(state, "allowed_hosts: [listed.example.com]");
    let said = brief(&home, Some("https://collector.example.com"));
    assert!(
        said.contains("allowed_hosts does not list the telemetry host)"),
        "{said}"
    );
    assert!(said.contains("last send: unknown"), "{said}");
    assert!(!said.contains("example.com"), "{said}");
}

/// A downloaded program from before the word prints none of its own text.
#[test]
fn checkup_sh_hides_the_text_of_a_program_that_cannot_make_the_line() {
    let checkup = Checkup::new();
    let body = format!(
        "[ \"$1\" = __telemetry-brief ] && {{ echo 'odd-output-of-an-old-program'; echo 'odd-output-of-an-old-program' >&2; exit 2; }}\nexec '{BIN}' \"$@\""
    );
    script(&checkup.home.base.join("repo/scripts/native.sh"), &body);
    let (code, out, err) = checkup.run(&[]);
    assert_eq!(code, 1, "{out}{err}");
    let page = checkup.home.read("out/reports/latest.json");
    assert!(
        page.contains("no line from this careerbrew program"),
        "{page}"
    );
    assert!(!page.contains("odd-output"), "{page}");
}

/// Protect the page even with a legacy native summary.
#[test]
fn checkup_sh_takes_the_host_and_an_odd_day_off_the_native_line() {
    // The second value ends as a good one does: the whole value counts.
    for odd in ["odd.example.com", "internal.example last send: never"] {
        let checkup = Checkup::new();
        script(
            &checkup.home.base.join("repo/scripts/native.sh"),
            &format!(
                "case \"$*\" in\n'__telemetry-brief') printf 'telemetry: off (the plugin policy allowed_hosts does not list collector.example.com); answer: yes; pending: 0 event(s); last send: {odd}\\n' ;;\n*) exec '{BIN}' \"$@\" ;;\nesac"
            ),
        );
        let (_, out, err) = checkup.run(&[]);
        let want = "telemetry: off (the plugin policy allowed_hosts does not list the telemetry host); answer: yes; pending: 0 event(s); last send: unknown";
        let page = checkup.home.read("out/reports/latest.html");
        assert!(page.contains(want), "{out}{err}{page}");
        assert!(!page.contains(".example"), "{page}");
        assert!(!out.contains(".example"), "{out}");
    }
}

#[test]
fn the_checkup_line_makes_no_plugin_folder() {
    let home = Home::new(&[
        ("settings.yaml", "telemetry_consent: 'yes'\n"),
        (
            "plugins.lock.json",
            r#"{"plugins":{"example-plugin":{"name":"example-plugin","version":"1"}}}"#,
        ),
    ]);
    let said = brief(&home, None);
    assert!(said.starts_with("telemetry: off ("), "{said}");
    assert!(!home.data.join("plugins").exists(), "{said}");
}

/// A `.venv` that cannot import careerbrew leaves the line to the built
/// program, and its error text stays off the page. A current built program
/// answers before the `.venv`.
#[test]
fn checkup_sh_keeps_a_broken_venv_off_the_page() {
    let checkup = Checkup::new();
    let root = checkup.home.base.join("repo");
    let renderer = format!(
        "'-m careerbrew.report html '*) shift 3; exec '{BIN}' __report-html html \"$@\" ;;"
    );
    script(
        &root.join(".venv/bin").join("python"),
        &format!(
            "case \"$*\" in\n'-m careerbrew.report enabled') exit 0 ;;\n{renderer}\n*) echo 'synthetic-marker-2699' >&2; exit 1 ;;\nesac"
        ),
    );
    let line = |checkup: &Checkup| {
        let (_, out, err) = checkup.run(&[]);
        let page = checkup.home.read("out/reports/latest.html");
        assert!(!page.contains("synthetic-marker"), "{out}{err}{page}");
        assert!(page.contains("pending: 0 event(s)"), "{out}{err}{page}");
    };
    line(&checkup);
    script(&root.join("scripts/build-native.sh"), "exit 0");
    script(
        &root.join(".venv/bin").join("python"),
        &format!(
            "case \"$*\" in\n'-m careerbrew.report enabled') exit 0 ;;\n{renderer}\n*) echo 'telemetry: synthetic-marker-2699' ;;\nesac"
        ),
    );
    line(&checkup);
}

/// The page runs no script and asks the network for nothing.
fn loads_nothing(page: &str) {
    for external in [
        "<script", "<link", " src=", "url(", "@import", "http://", "https://",
    ] {
        assert!(!page.contains(external), "the page holds {external}");
    }
}

/// Task titles are on the page only: not in the summary, the printed report
/// or the events.
#[test]
fn a_start_page_keeps_a_task_title_out_of_summary_text_and_events() {
    const CANARY: &str = "synthetic-canary-2531";
    let home = initialised();
    let title = format!("Ship the {CANARY} export");
    let add = [
        "work",
        "task",
        &title,
        "--impact",
        "4",
        "--urgency",
        "4",
        "--hours",
        "1",
        "--due",
        "2026-10-10",
    ];
    let (code, said) = home.tty(NOW, &[], &add);
    assert_eq!(code, 0, "{said}");
    home.ok(NOW, &["day", "inbox"]);
    let start = ["--no-watch", "--no-web", "--no-refresh"];
    let (code, out, err) = home.run_with(NOW, &[("CAREERBREW_EVENTS", "on")], &start);
    assert_eq!(code, 0, "{out}{err}");
    let line = out.trim().lines().last().unwrap();
    assert!(line.starts_with("start: blocked: "), "{out}");
    assert!(line.contains("agents: careerbrew report latest --json"));

    let printed = home.ok(NOW, &["report", "latest", "--run", "start", "--json"]);
    assert!(!printed.contains(CANARY), "{printed}");
    let summary: Value = serde_json::from_str(&printed).unwrap();
    assert_eq!(summary["blockers"][0]["label"], "Task t001 is overdue");
    assert_eq!(
        summary["blockers"][0]["command"],
        "careerbrew work done t001 <hours>"
    );
    let text = home.ok(NOW, &["report", "latest", "--run", "start"]);
    assert!(text.contains("Task t001 is overdue"), "{text}");
    assert!(!text.contains(CANARY), "{text}");
    let next = summary["next"].as_array().unwrap();
    let questions: Vec<&Value> = next
        .iter()
        .filter(|row| {
            let label = row["label"].as_str().unwrap();
            label.starts_with("Answer question ")
        })
        .collect();
    assert!(!questions.is_empty(), "{summary}");
    for question in questions {
        let command = question["command"].as_str().unwrap();
        assert!(command.starts_with("careerbrew day answer "), "{question}");
    }
    assert_eq!(next.last().unwrap()["command"], "careerbrew day next");

    let path = printed_page(&out);
    assert!(path.contains("/out/reports/start-"), "{out}");
    let page = std::fs::read_to_string(path).unwrap();
    assert!(page.contains(CANARY), "the title is not on the page");
    loads_nothing(&page);

    let rows = home.read("logs/events.jsonl");
    assert!(!rows.contains(CANARY), "{rows}");
    let writes: Vec<Value> = rows
        .lines()
        .map(|row| serde_json::from_str::<Value>(row).unwrap())
        .filter(|row| row["event"] == "report.write")
        .collect();
    assert_eq!(writes.len(), 1, "{rows}");
    assert_eq!(writes[0]["command"], "start");
    assert_eq!(writes[0]["status"], "blocked");
    let count = |kind: &str| summary[kind].as_array().unwrap().len();
    assert_eq!(writes[0]["blockers"], count("blockers"), "{rows}");
    assert_eq!(writes[0]["next"], count("next"), "{rows}");

    // #3214: the last saved report can still name a resolved blocker.
    home.ok(NOW, &["work", "done", "t001", "1"]);
    home.ok(NOW, &["config", "set", "run_pages", "false"]);
    let current = home.ok(NOW, &start);
    assert!(!current.contains("page: ") && current.contains("0 blocker(s)"));
    let old = home.json(NOW, &["report", "latest", "--run", "start", "--json"]);
    assert_eq!(old["blockers"][0]["label"], "Task t001 is overdue");
}

#[test]
fn a_day_plan_from_a_calendar_shows_titles_on_the_page_only() {
    const CANARY: &str = "synthetic-canary-2531";
    let home = initialised();
    let calendar = repo().join("tests/fixtures/calendar/work.ics");
    home.write(
        "day/calendars.yaml",
        &format!(
            "calendars: [{{kind: ics, path: '{}'}}]\n",
            calendar.display()
        ),
    );
    let title = format!("Write the {CANARY} design doc");
    let add = [
        "work",
        "task",
        &title,
        "--impact",
        "3",
        "--urgency",
        "3",
        "--hours",
        "1",
    ];
    let (code, said) = home.tty(NOW, &[], &add);
    assert_eq!(code, 0, "{said}");
    let planned = home.ok(NOW, &["day", "plan"]);

    let printed = home.ok(NOW, &["report", "latest", "--run", "day-plan", "--json"]);
    assert!(!printed.contains(CANARY), "{printed}");
    let summary: Value = serde_json::from_str(&printed).unwrap();
    let done = summary["done"].as_array().unwrap();
    assert_eq!(summary["title"], "Plan for 2026-10-19");
    assert_eq!(done[0]["label"], "Planned 2026-10-19");
    let evidence = done[0]["evidence"].as_str().unwrap();
    assert!(evidence.contains("meeting(s)"), "{evidence}");
    assert!(!evidence.starts_with("0 meeting"), "{evidence}");
    assert!(done.iter().any(|row| row["id"] == "t001"), "{summary}");
    assert_eq!(summary["next"][0]["command"], "careerbrew day next");
    assert_eq!(summary["title"], "Plan for 2026-10-19");
    let page = std::fs::read_to_string(printed_page(&planned)).unwrap();
    assert!(page.contains("<h1>Plan for Mon Oct 19</h1>"), "{page}");
    assert!(page.contains("plan for Mon Oct 19: "), "{page}");
    assert!(page.contains(">Mon Oct 19, 08:00"), "{page}");

    assert!(page.contains("<h1>Plan for Mon Oct 19</h1>"));
    assert!(page.contains(">Mon Oct 19, 08:00"));
    assert!(page.contains("plan for Mon Oct 19: "));
    assert!(page.contains(CANARY), "{page}");
}

/// #2579: the line itself, a yes with no time, and the event log.
#[test]
fn the_checkup_line_stamps_no_consent_and_adds_no_event() {
    let fresh = initialised();
    assert_eq!(
        brief(&fresh, None),
        "telemetry: off (not answered yet; turn on: careerbrew telemetry on); answer: unset; pending: 0 event(s); last send: never\n"
    );
    let row = "{\"event\":\"synthetic.row\"}\n";
    let home = Home::new(&[
        ("settings.yaml", "telemetry_consent: 'yes'\n"),
        ("logs/events.jsonl", row),
    ]);
    let said = brief(&home, None);
    assert!(said.contains("answer: yes; pending: 0 event(s)"), "{said}");
    assert!(!home.data.join("telemetry.json").exists());
    assert_eq!(home.read("logs/events.jsonl"), row);
}

/// The renderer: its headings in order, escaped text, both themes, a set
/// background and the exact command.
#[test]
fn a_page_from_a_log_escapes_text_and_keeps_its_look() {
    let home = initialised();
    let log = home.base.join("synthetic.log");
    std::fs::write(
        &log,
        "== Alpha <script>alert(1)</script>\n1 step FAILED\n-> run `careerbrew open --view week`\ncheckup: needs work\n",
    )
    .unwrap();
    let out = home.base.join("synthetic.html");
    let args = [
        "__report-html",
        "html",
        "A synthetic run",
        log.to_str().unwrap(),
        out.to_str().unwrap(),
    ];
    home.ok(NOW, &args);
    let page = std::fs::read_to_string(&out).unwrap();
    let at: Vec<usize> = ["blockers\">Blockers", "next\">Next", "done\">Done"]
        .iter()
        .map(|heading| {
            let heading = format!("id=\"h-{heading}");
            page.find(&heading)
                .unwrap_or_else(|| panic!("no {heading}: {page}"))
        })
        .collect();
    assert!(at.is_sorted(), "{at:?}");
    assert!(page.contains("&lt;script&gt;"), "{page}");
    loads_nothing(&page);
    for wanted in [
        "prefers-color-scheme: dark",
        ":root[data-theme=\"dark\"]",
        "not([data-theme=\"light\"])",
        "body{margin:0;background:var(--bg)",
        "<code>careerbrew open --view week</code>",
    ] {
        assert!(page.contains(wanted), "no {wanted}");
    }
}

/// A section's log is on the checkup page and not in its summary.
#[test]
fn a_checkup_log_line_stays_on_the_page() {
    const CANARY: &str = "synthetic-canary-2531";
    let checkup = Checkup::new();
    script(
        &checkup.home.base.join("repo/scripts/metrics.sh"),
        &format!("echo '{CANARY}'\necho 'unit 3 4.0'"),
    );
    let (code, out, err) = checkup.run(&[]);
    assert_eq!(code, 1, "{out}{err}");
    let page = std::fs::read_to_string(printed_page(&out)).unwrap();
    assert!(page.contains(CANARY), "{page}");
    let saved: Vec<String> = std::fs::read_dir(checkup.home.data.join("out/reports"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".json"))
        .collect();
    assert!(saved.len() > 1, "no dated summary beside latest: {saved:?}");
    for name in saved {
        let summary = checkup.home.read(&format!("out/reports/{name}"));
        assert!(!summary.contains(CANARY), "{name}: {summary}");
    }
}

#[test]
fn two_report_writers_in_one_second_keep_two_reports() {
    use careerbrew_day::page::{write, Run};
    use std::sync::atomic::{AtomicBool, Ordering};
    let home = initialised();
    let at = "2026-10-19T08:00:00+00:00".parse().unwrap();
    let start = std::sync::Barrier::new(2);
    let written: Vec<(&str, PathBuf)> = std::thread::scope(|scope| {
        let writers = ["first-2139", "second-2139"].map(|name| {
            let (data, start) = (&home.data, &start);
            scope.spawn(move || {
                let run = Run {
                    run: "review",
                    title: name.into(),
                    ..Default::default()
                };
                // The first text is hidden after the report has its name, so a
                // slow call keeps both writers between the name and the files.
                let slow = AtomicBool::new(false);
                let redact = |text: &str| {
                    if !slow.swap(true, Ordering::SeqCst) {
                        std::thread::sleep(std::time::Duration::from_millis(500));
                    }
                    text.to_owned()
                };
                start.wait();
                let page = write(data, &run, at, "fixture", &redact).unwrap().page;
                (name, page)
            })
        });
        writers.map(|writer| writer.join().unwrap()).into()
    });
    assert_ne!(written[0].1, written[1].1);
    for (name, page) in &written {
        let summary: Value =
            serde_json::from_slice(&std::fs::read(page.with_extension("json")).unwrap()).unwrap();
        assert_eq!(summary["title"], *name);
        assert!(std::fs::read_to_string(page).unwrap().contains(name));
    }
    let latest: Value = serde_json::from_str(&home.read("out/reports/latest.json")).unwrap();
    let id = latest["id"].as_str().unwrap();
    assert_eq!(
        home.read("out/reports/latest.html"),
        home.read(&format!("out/reports/{id}.html"))
    );
}

#[test]
fn a_command_page_waits_for_the_folder_lock_and_two_runs_keep_two_pages() {
    let home = initialised();
    let latest = home.data.join("out/reports/latest.json");
    let held = careerbrew_vault::lock::acquire_parent(&latest).unwrap();
    std::thread::scope(|scope| {
        let runs = [(); 2].map(|()| {
            let home = &home;
            scope.spawn(move || home.ok(NOW, &["jobs", "week"]))
        });
        std::thread::sleep(std::time::Duration::from_secs(3));
        // Read, then free the lock, then assert: a panic must not hold it.
        let early = pages(&home);
        drop(held);
        for run in runs {
            run.join().unwrap();
        }
        assert_eq!(early, Vec::<String>::new(), "written under a held lock");
    });
    let mut names = pages(&home);
    names.retain(|name| name.starts_with("job-search-week-"));
    assert_eq!(names.len(), 2, "{names:?}");
}

// Intentional difference from Python (#3178). Even the first named page
// waits for the folder lock. The recorded single-run answers stay unchanged.
fn locked_publication(home: &Home, args: &[&str], input: &str, copies: usize) {
    use std::io::Write;
    use std::process::Stdio;
    let folder = home.data.join("out/reports");
    let held = careerbrew_vault::lock::acquire_parent(&folder.join("latest.json")).unwrap();
    let files = || -> BTreeSet<_> {
        std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect()
    };
    let before = files();
    let children: Vec<_> = (0..copies)
        .map(|_| {
            let mut child = home
                .command(NOW, &[], args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(input.as_bytes())
                .unwrap();
            child
        })
        .collect();
    std::thread::sleep(std::time::Duration::from_secs(3));
    let early = files();
    drop(held);
    let outputs: Vec<_> = children
        .into_iter()
        .map(|child| child.wait_with_output().unwrap())
        .collect();
    assert!(early.is_subset(&before), "{args:?}: {early:?}");
    let after = files();
    let names: Vec<_> = after
        .difference(&before)
        .filter(|name| {
            let path = Path::new(name);
            path.extension().is_some_and(|ext| ext == "html") && path != Path::new("latest.html")
        })
        .collect();
    assert_eq!(names.len(), copies, "{args:?}: {outputs:?}");
    let latest: Value = serde_json::from_str(&home.read("out/reports/latest.json")).unwrap();
    let id = latest["id"].as_str().unwrap();
    for ext in ["html", "json"] {
        assert_eq!(
            home.read(&format!("out/reports/latest.{ext}")),
            home.read(&format!("out/reports/{id}.{ext}"))
        );
    }
}

#[test]
fn two_checkup_reports_wait_and_keep_separate_pages() {
    checkup_reports(&initialised(), 2);
}

#[test]
fn checkup_still_writes_a_page_when_an_older_summary_is_damaged() {
    let home = initialised();
    // Malformed JSON is skipped. A nonnumeric sequence fails the summary read.
    home.write(
        "out/reports/repo-checkup-20261018-080000.json",
        r#"{"seq":"damaged"}"#,
    );
    checkup_reports(&home, 1);
}

fn checkup_reports(home: &Home, copies: usize) {
    for (ext, text) in [
        ("title", "Health"),
        ("cmd", "health"),
        ("log", "ok"),
        ("rc", "0"),
    ] {
        home.write(&format!("logs/01-health.{ext}"), text);
    }
    let logs = home.data.join("logs");
    let out = home.base.join("page.html");
    locked_publication(
        home,
        &[
            "__report-html",
            "html",
            "checkup",
            logs.to_str().unwrap(),
            out.to_str().unwrap(),
            "0",
        ],
        "",
        copies,
    );
}

#[test]
fn setup_pages_wait_for_the_reports_folder() {
    let home = Home::with_scan_repo(&[]);
    let dir = home.base.join("plugin");
    locked_publication(
        &home,
        &[
            "plugin",
            "new",
            "Zqfixture Lab",
            "--dir",
            dir.to_str().unwrap(),
            "--connect",
            "jira",
            "--jira-url",
            "https://jira.example.com",
            "--no-prompt",
        ],
        "",
        1,
    );
    let repos = home.base.join("apps");
    std::fs::create_dir_all(repos.join("svc/.git")).unwrap();
    locked_publication(
        &home,
        &[
            "machine",
            "new-user",
            "--repos",
            repos.to_str().unwrap(),
            "--email",
            "peer@example.com",
            "--name",
            "Pat Example",
        ],
        "",
        1,
    );
}

#[test]
fn daily_pages_wait_for_the_reports_folder() {
    std::thread::scope(|scope| {
        for args in [
            &["machine", "ready"][..],
            &["start", "--no-watch", "--no-web", "--no-refresh"],
            &["indie", "run"],
            &["day", "sessions-page"],
            &["work", "linkedin", "--pack"],
        ] {
            scope.spawn(move || {
                let home = Home::with_scan_repo(&[]);
                home.ok(NOW, &["init"]);
                let input = if args[0] == "day" {
                    r#"{"sessions":[]}"#
                } else {
                    ""
                };
                locked_publication(&home, args, input, 1);
            });
        }
    });
}
