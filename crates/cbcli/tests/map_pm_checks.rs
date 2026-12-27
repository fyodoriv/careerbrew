//! PM checks and the proof pack through the
//! native command: a send off a terminal names the checks and no line, the
//! edit history stays sealed, and the run page labels hold no row text.
mod port_home;

use careerbrew_day::pm_learn;
use port_home::Home;
use serde_json::{json, Value};
use std::fs;

const DAY: &str = "2026-10-30";
const NOW: &str = "2026-10-30T12:00:00+00:00";
const SECRET: &str = "private-canary";

#[test]
fn a_send_off_a_terminal_names_its_checks_and_no_line() {
    let line = format!("{SECRET}: no action needed.");
    let draft = format!("day/pm-{DAY}.md");
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n"), (&draft, &line)]);
    let (_, out, err) = home.run(NOW, &["day", "send"]);
    assert!(
        out.contains("no-action") && !format!("{out}{err}").contains(SECRET),
        "{out}{err}"
    );
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
    let (code, out, err) = home.run(NOW, &["day", "send", "--text", &line]);
    assert_eq!(code, 2, "{out}{err}");
    assert!(
        out.contains("no-action") && !format!("{out}{err}").contains(SECRET),
        "{out}{err}"
    );
}

#[test]
fn each_edit_rule_is_saved_in_the_sealed_history() {
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
    fs::remove_file(home.data.join(".plaintext")).unwrap();
    drop(home.front(NOW));
    let key = home.base.join("backup.key");
    let key = careerbrew_vault::synthetic::key_for_data(&home.data, &key, true).unwrap();
    let shown = format!("{SECRET}: Build dashboard");
    pm_learn::remember(&home.data, DAY, &shown, &shown).unwrap();
    let saved = format!("{shown}. In draft");
    pm_learn::record(&home.data, DAY, &saved, "web").unwrap();
    let raw = fs::read(home.data.join(pm_learn::HISTORY)).unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains(SECRET));
    let plain = careerbrew_vault::open(Some(&key), &raw).unwrap();
    let first = String::from_utf8(plain).unwrap();
    let row: Value = serde_json::from_str(first.lines().next().unwrap()).unwrap();
    assert!(row["edit_rules"][0]["rule"].is_string(), "{row}");
    for (args, expected) in [
        (&["data", "show", pm_learn::HISTORY][..], 3),
        (&["data", "show", pm_learn::HISTORY, "--keys"][..], 0),
    ] {
        let (code, out, err) = home.run(NOW, args);
        assert_eq!(code, expected, "{out}{err}");
        assert!(!format!("{out}{err}").contains(SECRET), "{out}{err}");
    }
}

#[test]
fn the_proof_pack_run_page_labels_hold_no_row_text() {
    let rows = [("example/open-tool", 12), ("corp/billing-core", 9)]
        .iter()
        .map(|(repo, number)| {
            json!({"id": format!("pr:{number}"), "kind": "pr", "repo": repo,
                "title": "Cut p99 latency 40%", "at": "2026-09-01", "origin": "user",
                "url": format!("https://github.com/{repo}/pull/{number}"), "tags": ["impact"]})
            .to_string()
                + "\n"
        })
        .collect::<String>();
    let home = Home::new(&[
        ("profile.yaml", "public_repos: [example/open-tool]\n"),
        ("work/evidence.jsonl", &rows),
    ]);
    home.ok(NOW, &["work", "linkedin", "--pack"]);
    let page: Value = serde_json::from_str(&home.read("out/reports/latest.json")).unwrap();
    assert_eq!(page["counts"]["held_links"], 1, "{page}");
    assert_eq!(page["counts"]["links_kept"], 1, "{page}");
    let mut labels = page["headline"].as_str().unwrap().to_owned();
    for list in ["done", "blockers", "next"] {
        for item in page[list].as_array().unwrap() {
            for field in ["label", "evidence", "why"] {
                labels += item[field].as_str().unwrap_or_default();
            }
        }
    }
    assert!(!labels.contains("Cut p99"), "{labels}");
}

/// What the watcher collects from `gh` reaches the PM
/// check, and the check follows the pull request out of draft.
#[test]
fn a_collected_draft_pull_request_reaches_the_pm_check() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new(&[
        ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
        ("work/sources.yaml", "sources:\n- kind: gh\n  author: synthetic\n"),
        (
            "work/tasks.yaml",
            "tasks:\n- id: t1\n  title: Sample task\n  status: open\n  impact: 4\n  est: 2\n  source: user\n",
        ),
    ]);
    fs::create_dir_all(home.data.join("day")).unwrap();
    home.write("day/watch.json", r#"{"state":"on","version":2}"#);
    let bin = home.base.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let path = format!("{}:/usr/bin:/bin", bin.display());
    // The checkout this test was built from: a turn reads its step files.
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let repo = repo.canonicalize().unwrap().display().to_string();
    let envs = [
        ("PATH", path.as_str()),
        ("CAREERBREW_NATIVE_REPO", repo.as_str()),
    ];
    for (draft, state, note) in [
        (true, "open", " In draft"),
        (false, "open", " Open PR"),
        (false, "closed", " Closed PR; merge not confirmed"),
        (false, "merged", ""),
    ] {
        let found = json!([{"number": 41, "title": "Build sample dashboard",
            "url": "https://github.com/example/shop/pull/41",
            "createdAt": "2026-10-30T09:00:00Z", "isDraft": draft, "state": state,
            "repository": {"nameWithOwner": "example/shop"}}]);
        let gh = bin.join("gh");
        // The stub answers only a request that asks for the draft state.
        let stub = format!(
            "#!/bin/sh\ncase \"$*\" in *--json*isDraft*) echo '{found}';; *) exit 4;; esac\n"
        );
        fs::write(&gh, stub).unwrap();
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o700)).unwrap();
        let turn = ["__day-watch", "--interval=1", "--turns=1"];
        let (code, out, err) = home.run_with(NOW, &envs, &turn);
        assert_eq!(code, 0, "{state}: {out}{err}");
        let rows = home.read(&format!("day/{DAY}.jsonl"));
        let parsed: Vec<Value> = rows
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let matches: Vec<_> = parsed
            .iter()
            .filter(|row| row["id"] == "pr:example/shop#41")
            .collect();
        assert_eq!(matches.len(), 1, "{rows}");
        assert_eq!(matches[0]["draft"], draft);
        assert_eq!(matches[0]["state"], state);
        let line = ["day", "send", "--text", "shop: Build sample dashboard."];
        let (code, out, err) = home.run_with(NOW, &envs, &line);
        assert_eq!(code, 2, "{state}: {out}{err}");
        assert_eq!(out.contains("draft-state"), draft, "{state}: {out}{err}");
        // The generated update of the day follows the pull request.
        let shown: Value =
            serde_json::from_str(&home.read(&format!("day/pm-shown-{DAY}.json"))).unwrap();
        let line = shown["shown"].as_str().unwrap().lines().next().unwrap();
        assert_eq!(
            line,
            format!("shop: build sample dashboard (1 PR).{note}"),
            "{state}"
        );
    }
}

#[test]
fn a_closed_api_pull_request_needs_merge_evidence_in_the_pm_update() {
    let home=Home::new(&[
        ("settings.yaml","timezone: Etc/UTC\nrun_pages: false\n"),
        ("work/connectors.yaml","connectors: [{kind: github, user: synthetic, token: 'env:CB_SYNTH_ITEM'}]\n"),
        ("work/tasks.yaml","tasks: [{id: t1, title: Sample task, status: open, impact: 4, est: 2, source: user}]\n"),
        ("day/watch.json",r#"{"state":"on","version":2}"#)
    ]);
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let http = home.base.join("http");
    let api = http.join("api.github.com");
    fs::create_dir_all(&api).unwrap();
    for (draft, state, merged) in [
        (true, "open", false),
        (false, "closed", false),
        (false, "closed", true),
    ] {
        let stamp = merged.then_some("2026-10-30T11:00:00Z");
        let row = json!({"id":41,"number":41,"title":"Build sample dashboard","html_url":"https://github.com/example/shop/pull/41","created_at":"2026-10-30T09:00:00Z","draft":draft,"state":state,"pull_request":{"merged_at":stamp}});
        fs::write(
            api.join("search_issues.json"),
            json!({"items":[row.clone()]}).to_string(),
        )
        .unwrap();
        let envs = [
            ("CAREERBREW_NATIVE_REPO", repo.to_str().unwrap()),
            ("CAREERBREW_HTTP_FIXTURES", http.to_str().unwrap()),
            ("CB_SYNTH_ITEM", "synthetic"),
        ];
        let (code, out, err) =
            home.run_with(NOW, &envs, &["__day-watch", "--interval=1", "--turns=1"]);
        assert_eq!(code, 0, "{out}{err}");
        let line = ["day", "send", "--text", "shop: Build sample dashboard."];
        let (code, out, err) = home.run_with(NOW, &envs, &line);
        assert_eq!(code, 2, "{state}: {out}{err}");
        let shown: Value =
            serde_json::from_str(&home.read(&format!("day/pm-shown-{DAY}.json"))).unwrap();
        let lines: Vec<_> = shown["shown"]
            .as_str()
            .unwrap()
            .lines()
            .filter(|line| line.to_lowercase().contains("build sample dashboard"))
            .collect();
        assert_eq!(lines.len(), 1, "{shown}");
        assert_eq!(lines[0].contains("In draft"), draft);
        assert_eq!(lines[0].contains("merge not confirmed"), !draft && !merged);
        let mut read = |_: &str| Ok(json!({"items":[row]}));
        let items = careerbrew_sources::connectors::github(
            &json!({"user":"synthetic","token":"env:PATH"}),
            "user",
            &mut read,
        )
        .unwrap();
        assert_eq!(
            items[0]["tags"]
                .as_array()
                .unwrap()
                .contains(&json!("delivery")),
            merged
        );
    }
}
