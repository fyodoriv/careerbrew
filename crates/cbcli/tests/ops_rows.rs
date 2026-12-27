//! `careerbrew ops` contracts (#2088), run
//! on the native program over fake `node`, `git` and `npm`. Synthetic data only.
mod common;

use std::path::PathBuf;
use std::process::Command;

use careerbrew_setup::value::yaml_read;
use common::*;
use serde_json::{json, Value};

const MANIFEST: &str = include_str!("../../../config/career-ops.yaml");
const MONDAY: &str = "2026-12-28T09:05:00+00:00";

fn pin() -> &'static str {
    MANIFEST
        .lines()
        .find_map(|line| line.strip_prefix("commit:"))
        .unwrap()
        .trim()
        .trim_matches('"')
}

struct Ops {
    home: Home,
    checkout: PathBuf,
}

impl Ops {
    /// A home whose career-ops checkout is `checkout/` in the data folder.
    fn new(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Ops {
        let mut home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        let checkout = home.data.join("checkout");
        with_env(
            &mut home,
            "CAREERBREW_CAREER_OPS_DIR",
            checkout.to_str().unwrap(),
        );
        with_env(&mut home, "CAREERBREW_NOW", MONDAY);
        let mut ops = Ops { home, checkout };
        ops.tools("v22.13.0", pin(), "echo npm >> \"$HOME/npm-ran\"");
        ops
    }

    fn tools(&mut self, node: &str, head: &str, npm: &str) {
        fake_tools(
            &mut self.home,
            &[
                ("node", &format!("echo {node}")),
                ("git", &format!("echo {head}")),
                ("npm", npm),
            ],
        );
    }

    fn put(&self, rel: &str, text: &str) {
        let path = self.home.data.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(BIN);
        command.args(args);
        base(&mut command, &self.home);
        command
    }

    /// (exit code, stdout and stderr).
    fn run(&self, args: &[&str]) -> (i32, String) {
        said(self.command(args))
    }

    fn json(&self, args: &[&str]) -> Value {
        let (_, text) = self.run(args);
        serde_json::from_str(&text).unwrap_or_else(|error| panic!("{error}: {text}"))
    }

    fn npm_ran(&self) -> bool {
        self.home.home.join("npm-ran").exists()
    }

    fn marker(&self) -> Option<String> {
        std::fs::read_to_string(self.checkout.join(".career-ops-data")).ok()
    }

    fn data_root(&self) -> String {
        self.home.data.join("career-ops").display().to_string()
    }
}

fn said(mut command: Command) -> (i32, String) {
    let done = command.output().unwrap();
    let text = [done.stdout, done.stderr].concat();
    (
        done.status.code().unwrap(),
        String::from_utf8(text).unwrap(),
    )
}

const INSTALLED: &[(&str, &str)] = &[
    (".plaintext", ""),
    ("checkout/package.json", "{}"),
    ("checkout/.git/HEAD", "ref: refs/heads/main"),
];

#[test]
fn status_exits_0_only_for_the_pinned_commit_on_a_new_enough_node() {
    let zeros = "0000000000000000000000000000000000000000";
    for (files, head, node, installed, matches, node_ok, code) in [
        (&[][..], pin(), "v22.13.0", false, false, true, 1),
        (INSTALLED, zeros, "v22.13.0", true, false, true, 1),
        (INSTALLED, pin(), "v22.12.0", true, true, false, 1),
        (INSTALLED, pin(), "none", true, true, false, 1),
        (INSTALLED, pin(), "v22.13.0", true, true, true, 0),
    ] {
        let mut ops = Ops::new("ops-status", files);
        ops.tools(node, head, "exit 0");
        assert_eq!(ops.run(&["ops", "status"]).0, code, "{head} {node}");
        assert_eq!(ops.run(&["ops", "status", "--json"]).0, code);
        let state = ops.json(&["ops", "status", "--json"]);
        assert_eq!(state["installed"], installed, "{state}");
        assert_eq!(state["head_matches"], matches, "{state}");
        assert_eq!(state["node_ok"], node_ok, "{state}");
        let tag = state["tag"].as_str().unwrap();
        assert!(tag.starts_with("career-ops-v"), "{tag}");
        let commit = state["commit"].as_str().unwrap();
        assert!(commit.len() == 40 && commit.bytes().all(|c| c.is_ascii_hexdigit()));
    }
}

#[test]
fn a_script_gets_the_data_root_and_its_exit_code_comes_back() {
    let mut ops = Ops::new("ops-run", INSTALLED);
    ops.tools(
        "v22.13.0",
        pin(),
        "echo \"$*\"; echo \"$CAREER_OPS_ROOT\"; pwd -P; exit 3",
    );
    let (code, text) = ops.run(&["ops", "run", "scan", "--dry-run"]);
    assert_eq!(code, 3, "{text}");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "run --silent scan -- --dry-run");
    assert_eq!(lines[1], ops.data_root());
    let checkout = ops.checkout.canonicalize().unwrap();
    assert_eq!(lines[2], checkout.to_str().unwrap());
}

#[test]
fn a_liveness_file_is_read_from_the_callers_folder() {
    let mut ops = Ops::new("ops-liveness", INSTALLED);
    ops.tools("v22.13.0", pin(), "printf '%s\\n' \"$@\"; exit 1");
    let caller = ops.home.home.canonicalize().unwrap();
    std::fs::write(caller.join("posting urls.txt"), "x\n").unwrap();
    let full = caller.join("posting urls.txt").display().to_string();
    for (args, want) in [
        (&["--file", "posting urls.txt"][..], vec!["--file", &*full]),
        (&["--file=posting urls.txt"], vec![]),
    ] {
        let mut command = ops.command(&["ops", "run", "liveness", "--no-record"]);
        command.args(args).current_dir(&caller);
        let (code, text) = said(command);
        assert_eq!(code, 1, "{text}");
        let joined = format!("--file={full}");
        let want = if want.is_empty() {
            vec![&*joined]
        } else {
            want
        };
        let mut head = vec!["run", "--silent", "liveness", "--", "--no-record"];
        head.extend(want);
        assert_eq!(text.lines().collect::<Vec<_>>(), head);
    }
}

#[test]
fn an_unknown_or_skipped_script_never_reaches_npm() {
    let ops = Ops::new("ops-refused", INSTALLED);
    let (code, text) = ops.run(&["ops", "run", "no-such-script"]);
    assert_eq!(code, 2, "{text}");
    assert!(text.contains("is not a career-ops script"), "{text}");
    let (code, text) = ops.run(&["ops", "run", "star"]);
    assert_eq!(code, 2, "{text}");
    assert!(text.contains("careerbrew never posts for you"), "{text}");
    assert!(!ops.npm_ran());
}

#[test]
fn a_run_without_an_install_says_how_to_install() {
    let ops = Ops::new("ops-absent", &[]);
    let (code, text) = ops.run(&["ops", "run", "scan"]);
    assert_eq!(code, 2, "{text}");
    assert!(text.contains("careerbrew ops install"), "{text}");
    assert!(!ops.npm_ran());
}

#[test]
fn install_refuses_another_commit_and_an_old_node_before_npm() {
    let mut ops = Ops::new("ops-wrong", INSTALLED);
    let zeros = "0000000000000000000000000000000000000000";
    for (node, head, want) in [
        ("v24.1.0", zeros, "not the pinned"),
        ("v20.11.0", pin(), "Node 22.13"),
    ] {
        ops.tools(node, head, "echo npm >> \"$HOME/npm-ran\"");
        let (code, text) = ops.run(&["ops", "install"]);
        assert_eq!(code, 2, "{text}");
        assert!(text.contains(want), "{text}");
        assert!(!ops.npm_ran(), "{want}");
    }
}

#[test]
fn install_names_a_missing_tool_before_it_makes_a_checkout() {
    for (there, missing, package) in [("npm", "git", "git"), ("git", "npm", "node")] {
        let mut ops = Ops::new("ops-tool", &[]);
        let bin = ops.home._dir.path().join("only");
        std::fs::create_dir_all(&bin).unwrap();
        for name in ["node", there] {
            std::fs::copy(
                ops.home._dir.path().join("fake-bin").join(name),
                bin.join(name),
            )
            .unwrap();
        }
        ops.home.path = bin.display().to_string();
        let (code, text) = ops.run(&["ops", "install"]);
        assert_eq!(code, 2, "{text}");
        let want = format!("needs {missing}. Run `brew install {package}`");
        assert!(text.contains(&want), "{text}");
        assert!(!ops.checkout.exists());
    }
}

#[test]
fn install_marks_the_data_root_and_a_mode_repairs_a_lost_marker() {
    let mut ops = Ops::new("ops-marker", INSTALLED);
    ops.tools("v22.13.0", pin(), "echo npm >> \"$HOME/npm-ran\"");
    let marked = |ops: &Ops| ops.json(&["ops", "status", "--json"])["data_marker"].clone();
    assert_eq!(marked(&ops), false);
    let (code, text) = ops.run(&["ops", "install"]);
    assert_eq!(code, 0, "{text}");
    assert!(ops.npm_ran());
    assert_eq!(ops.marker().unwrap(), format!("{}\n", ops.data_root()));
    assert_eq!(marked(&ops), true);
    let state = ops.json(&["ops", "status", "--json"]);
    assert_eq!(state["installed"], true);
    assert_eq!(state["head_matches"], true);
    let off = ops.home.data.join("career-ops/data/.community-asks/off");
    assert!(off.is_file());
    ops.put("checkout/.career-ops-data", "/example/elsewhere\n");
    assert_eq!(marked(&ops), false);
    std::fs::remove_file(ops.checkout.join(".career-ops-data")).unwrap();
    ops.put("checkout/modes/oferta.md", "# Mode: oferta\n");
    let (code, text) = ops.run(&["ops", "mode", "oferta"]);
    assert_eq!(code, 0, "{text}");
    assert_eq!(ops.marker().unwrap(), format!("{}\n", ops.data_root()));
}

#[test]
fn each_reachable_mode_opens_its_prompts_and_shared_context_does_not() {
    let ops = Ops::new("ops-modes", INSTALLED);
    let manifest = yaml_read(MANIFEST).unwrap();
    assert_eq!(manifest["features"]["mode:onboarding"]["via"], "mode");
    let mut opened = 0;
    for (key, entry) in manifest["features"].as_object().unwrap() {
        if entry["via"] != "mode" {
            continue;
        }
        let (kind, name) = key.split_once(':').unwrap();
        let files = match (kind, name) {
            ("lang", _) => vec![format!("{name}/angebot.md"), format!("{name}/sub/two.md")],
            (_, "onboarding") => vec!["_onboarding.md".to_owned()],
            _ => vec![format!("{name}.md")],
        };
        for file in &files {
            ops.put(&format!("checkout/modes/{file}"), "x\n");
        }
        let (code, text) = ops.run(&["ops", "mode", name]);
        assert_eq!(code, 0, "{key}: {text}");
        for file in &files {
            let path = ops.checkout.join("modes").join(file);
            assert!(
                text.lines().any(|line| line == path.to_str().unwrap()),
                "{key}: {text}"
            );
        }
        let paths: Vec<_> = text.lines().filter(|line| line.ends_with(".md")).collect();
        assert_eq!(
            paths,
            files
                .iter()
                .map(|path| ops.checkout.join("modes").join(path).display().to_string())
                .collect::<Vec<_>>()
        );
        assert_eq!(ops.marker().unwrap(), format!("{}\n", ops.data_root()));
        opened += 1;
    }
    let coverage = ops.json(&["ops", "coverage", "--json"]);
    let scripts = manifest["features"]
        .as_object()
        .unwrap()
        .values()
        .filter(|entry| entry["via"] == "run")
        .count();
    assert_eq!(coverage["reachable"], opened + scripts, "{coverage}");
    ops.put("checkout/modes/_shared.md", "x\n");
    for name in ["_onboarding", "_shared", "shared"] {
        let (code, text) = ops.run(&["ops", "mode", name]);
        assert_eq!(code, 2, "{name}: {text}");
        assert!(text.contains("is not a career-ops mode"), "{text}");
    }
}

#[test]
fn the_shipped_map_covers_every_feature_of_the_pinned_release() {
    let ops = Ops::new("ops-coverage", &[]);
    assert_eq!(ops.run(&["ops", "coverage"]).0, 0);
    let got = ops.json(&["ops", "coverage", "--json"]);
    for name in ["unmapped", "stale", "invalid"] {
        assert_eq!(got[name], json!([]), "{name}: {got}");
    }
    assert_eq!(got["total"], got["mapped"]);
    let listed = include_str!("../../../config/career-ops-features.txt")
        .lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .count();
    assert_eq!(got["total"], listed);
    assert!(listed > 100, "{listed}");
    let manifest = yaml_read(MANIFEST).unwrap();
    assert_eq!(
        manifest["upstream"],
        "https://github.com/career-ops-hq/career-ops.git"
    );
}

/// A career-ops checkout in the data folder with these scripts and these
/// files under `modes/`.
fn checkout(ops: &Ops, scripts: &[&str], modes: &[String]) -> String {
    let scripts: serde_json::Map<String, Value> = scripts
        .iter()
        .map(|name| ((*name).to_owned(), json!("node x.mjs")))
        .collect();
    let package = json!({"scripts": scripts}).to_string();
    ops.put("checkout/package.json", &package);
    std::fs::create_dir_all(ops.checkout.join("modes")).unwrap();
    for file in modes {
        ops.put(&format!("checkout/modes/{file}"), "x\n");
    }
    ops.checkout.display().to_string()
}

#[test]
fn a_checkout_gives_scripts_routable_modes_and_language_sets_not_shared_context() {
    let ops = Ops::new("ops-checkout", &[]);
    let modes = [
        "oferta.md",
        "deep.md",
        "_shared.md",
        "_onboarding.md",
        "README.md",
        "interview/README.md",
        "interview/practice.md",
        "regional/eu-swe.md",
        "de/x.md",
        "pdf/x.md",
        "heuristics/x.md",
        "oferta-signals/x.md",
    ]
    .map(str::to_owned);
    let root = checkout(&ops, &["scan", "tracker"], &modes);
    let got = ops.json(&["ops", "coverage", "--checkout", &root, "--json"]);
    let want = [
        "lang:de",
        "mode:deep",
        "mode:eu-swe",
        "mode:interview/practice",
        "mode:oferta",
        "mode:onboarding",
        "script:scan",
        "script:tracker",
    ];
    // Eight features, all mapped, and the map's other names are stale.
    assert_eq!(got["total"], want.len(), "{got}");
    assert_eq!(got["unmapped"], json!([]), "{got}");
    let stale = got["stale"].as_array().unwrap();
    for name in want {
        assert!(!stale.contains(&json!(name)), "{name}: {got}");
    }
}

#[test]
fn a_new_feature_of_a_checkout_exits_1() {
    let ops = Ops::new("ops-checkout-new", &[]);
    let root = checkout(&ops, &["brand-new-script"], &[]);
    let args = ["ops", "coverage", "--checkout", &root, "--json"];
    assert_eq!(ops.run(&args).0, 1);
    let unmapped = ops.json(&args)["unmapped"].clone();
    let new = json!("script:brand-new-script");
    assert!(unmapped.as_array().unwrap().contains(&new), "{unmapped}");
}

/// A `package.json` of a shape Python reads another way, or stops on, goes to
/// Python before any write.
#[test]
fn a_package_of_another_shape_writes_no_lock() {
    let lock = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let lock = lock.join("config/career-ops-features.txt");
    let before = std::fs::read(&lock).unwrap();
    let ops = Ops::new("ops-odd-package", &[]);
    std::fs::create_dir_all(ops.home.data.join("odd/modes")).unwrap();
    let odd = ops.home.data.join("odd").display().to_string();
    let args = ["ops", "coverage", "--checkout", &odd, "--write-lock"];
    for package in ["[]", r#"{"scripts": []}"#, r#"{"scripts": ["a"]}"#] {
        ops.put("odd/package.json", package);
        assert_eq!(ops.run(&args).0, 64, "{package}");
        assert_eq!(std::fs::read(&lock).unwrap(), before, "{package}");
    }
}

#[test]
fn only_numbered_reports_with_a_company_are_listed() {
    let ops = Ops::new("ops-report-names", &[(".plaintext", "")]);
    ops.put("career-ops/reports/notes.md", "# Evaluation: A — B\n");
    ops.put("career-ops/reports/004-x.md", "**Score:** N/A\n");
    ops.put(
        "career-ops/reports/007-example.md",
        "# Evaluation: Example — Engineer\n",
    );
    let files = careerbrew_career::career_ops::report_files(&ops.home.data).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].id, "7");
    assert_eq!(files[0].company, "Example");
}

#[test]
fn the_tracker_maps_columns_by_their_header_names() {
    let row = |table: &str| {
        careerbrew_career::career_ops::tracker_rows(table)
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row.num.clone(),
                    row.company.to_owned(),
                    row.status.to_owned(),
                    row.score().unwrap(),
                )
            })
            .collect::<Vec<_>>()
    };
    let shipped = row(include_str!(
        "../../../tests/fixtures/career-ops/data/applications.md"
    ));
    let want = |num: &str, company: &str, status: &str, score| {
        (num.to_owned(), company.to_owned(), status.to_owned(), score)
    };
    assert_eq!(
        shipped,
        [
            want("1", "Example Shop", "Applied", Some(4.6)),
            want("2", "Synthetic Labs", "Evaluated", Some(3.8)),
        ]
    );
    let moved = "| Company | # | Status | Score |\n|---|---|---|---|\n| Acme | 3 | Offer | — |\n";
    assert_eq!(row(moved), [want("3", "Acme", "Offer", None)]);
}

#[test]
fn the_install_confirmation_names_the_browser_and_the_time() {
    let registry: Value = serde_json::from_str(include_str!("../registry/registry.json")).unwrap();
    let row = registry["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "ops.install")
        .unwrap();
    let confirm = row["confirm"].as_str().unwrap();
    assert!(confirm.contains("Chromium") && confirm.contains("a few minutes"));
}

const HISTORY: &str = "u1\t2026-12-28\tgh\tt\tc\tadded\tl\tf\t2026-12-27\n\
                       u2\t2026-12-27\tgh\tt\tc\tadded\tl\tf\t2026-12-27\n\
                       u3\t2026-12-26\tgh\tt\tc\tadded\tl\tf\t2026-12-20\n\
                       u4\t2026-12-28\tgh\tt\tc\tskipped_title\tl\tf\t2026-12-01\n\
                       u5\t2026-12-28\tgh\tt\tc\tadded\tl\tf\t\n\
                       u6\t2026-12-01\tgh\tt\tc\tadded\tl\tf\t2026-11-01\n";

#[test]
fn status_shows_the_scan_switch_and_the_median_posting_lag() {
    let ops = Ops::new("ops-lag", &[(".plaintext", "")]);
    let (code, text) = ops.run(&["ops", "status"]);
    assert_eq!(code, 1);
    let (code, raw) = ops.run(&["ops", "status", "--json"]);
    assert_eq!(code, 1);
    let status: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        status["daily_scan"]["lag"],
        json!({"postings":0,"median_days":null})
    );
    assert!(
        text.contains("daily scan: off (turn on: careerbrew config set jobs_scan_daily true)"),
        "{text}"
    );
    assert!(
        text.contains("last 7 days: 0 ok, 0 failed; no dated postings yet"),
        "{text}"
    );
    let head =
        "url\tfirst_seen\tportal\ttitle\tcompany\tstatus\tlocation\tfingerprint\tposted_at\n";
    for file in [format!("{head}{HISTORY}"), HISTORY.to_owned()] {
        ops.put("career-ops/data/scan-history.tsv", &file);
        let scan = ops.json(&["ops", "status", "--json"])["daily_scan"].clone();
        assert_eq!(scan["on"], false, "{scan}");
        assert_eq!(scan["last"], Value::Null, "{scan}");
        assert_eq!(scan["lag"], json!({"postings": 3, "median_days": 1}));
    }
}

const RECEIPT: &str = r#"{"version":"careerops.scan.receipt@1","scanned":40,"found":900,"filtered":860,"duplicates":37,"added":3,"added_urls":["https://jobs.example.com/role"],"errors":[{"company":"Canary","error":"CANARY text"}],"failed_boards":[{"company":"Canary"}]}"#;
const ALL_FAILED: &str = r#"{"version":"careerops.scan.receipt@1","scanned":2,"added":0,"added_urls":[],"failed_boards":[{"company":"CANARY"},{"reason":"https://jobs.example.com/error"}]}"#;

/// One watcher turn at `at`; returns the daily scan of `ops status`.
fn turn(ops: &mut Ops, at: &str) -> Value {
    ops.home.env.retain(|(key, _)| key != "CAREERBREW_NOW");
    with_env(&mut ops.home, "CAREERBREW_NOW", at);
    let (code, text) = ops.run(&["day", "watch", "once"]);
    assert_eq!(code, 0, "{text}");
    ops.json(&["ops", "status", "--json"])["daily_scan"].clone()
}

fn scanner(ops: &mut Ops, said: &str) {
    let npm = format!(
        "echo \"$*\" >> \"$HOME/npm-ran\"\n{{ pwd -P; echo \"$CAREER_OPS_ROOT\"; }} > \"$HOME/scan-env\"\necho 'log line'\necho '{{not json'\necho '{said}'\nexit 2"
    );
    ops.tools("v22.13.0", pin(), &npm);
}

fn scans(ops: &Ops) -> Vec<String> {
    std::fs::read_to_string(ops.home.home.join("npm-ran"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_watcher_scans_once_a_day_and_keeps_counts_only() {
    let mut ops = Ops::new("ops-daily", &[("checkout/package.json", "{}")]);
    assert_eq!(ops.run(&["init"]).0, 0);
    scanner(&mut ops, RECEIPT);
    let off = turn(&mut ops, MONDAY);
    assert_eq!(off["last"], Value::Null, "{off}");
    assert_eq!(scans(&ops), Vec::<String>::new());
    assert!(!ops.home.data.join("jobs/daily-scan.json").exists());

    assert_eq!(ops.run(&["config", "set", "jobs_scan_daily", "true"]).0, 0);
    let first = turn(&mut ops, MONDAY);
    assert_eq!(scans(&ops), ["run --silent scan -- --json"]);
    let ran_in = std::fs::read_to_string(ops.home.home.join("scan-env")).unwrap();
    let checkout = ops.checkout.canonicalize().unwrap();
    assert_eq!(
        ran_in.lines().collect::<Vec<_>>(),
        [checkout.to_str().unwrap(), &ops.data_root()]
    );
    let row = &first["last"];
    assert_eq!(row["result"], "ok", "{row}");
    assert_eq!(row["exit"], 2);
    for (name, count) in [
        ("scanned", 40),
        ("found", 900),
        ("filtered", 860),
        ("duplicates", 37),
        ("added", 3),
        ("errors", 1),
        ("boards_failed", 1),
    ] {
        assert_eq!(row[name], count, "{name}: {row}");
    }
    let kept = first.to_string().to_ascii_lowercase();
    assert!(!kept.contains("canary") && !kept.contains("example.com"));

    turn(&mut ops, "2026-12-28T16:00:00+00:00");
    assert_eq!(scans(&ops).len(), 1, "a second scan on one day");
    scanner(&mut ops, ALL_FAILED);
    let second = turn(&mut ops, "2026-12-29T09:00:00+00:00");
    assert_eq!(scans(&ops).len(), 2);
    assert_eq!(second["last"]["result"], "failed", "{second}");
    assert_eq!(second["last"]["day"], "2026-12-29");
    assert_eq!(
        (&second["ok_days"], &second["failed_days"]),
        (&json!(1), &json!(1))
    );
    let record = std::fs::read(ops.home.data.join("jobs/daily-scan.json")).unwrap();
    assert!(record.starts_with(careerbrew_vault::MAGIC));
    assert!(!record.windows(6).any(|w| w.eq_ignore_ascii_case(b"canary")));
    assert!(!record.windows(5).any(|w| w == b"added"), "not encrypted");
    let key = careerbrew_vault::synthetic::key_for_data(
        &ops.home.data,
        std::path::Path::new(&ops.home.key),
        false,
    )
    .unwrap();
    let plain = careerbrew_vault::open(Some(&key), &record).unwrap();
    let saved: Value = serde_json::from_slice(&plain).unwrap();
    assert_eq!(saved["runs"].as_array().unwrap().len(), 2);
    // Never include the decrypted record in a failure message.
    let text = saved.to_string().to_ascii_lowercase();
    assert!(!text.contains("canary"), "private receipt detail saved");
    assert!(!text.contains("example.com"), "private receipt URL saved");
}

#[test]
fn a_scan_without_an_install_or_a_receipt_is_a_recorded_failure() {
    let mut ops = Ops::new("ops-failed", &[]);
    assert_eq!(ops.run(&["init"]).0, 0);
    assert_eq!(ops.run(&["config", "set", "jobs_scan_daily", "true"]).0, 0);
    let absent = turn(&mut ops, MONDAY);
    assert_eq!(absent["last"]["error"], "not-installed", "{absent}");
    assert_eq!(scans(&ops), Vec::<String>::new());
    ops.put("checkout/package.json", "{}");
    scanner(&mut ops, "nope");
    let silent = turn(&mut ops, "2026-12-29T09:00:00+00:00");
    assert_eq!(silent["last"]["error"], "no-receipt", "{silent}");
    assert_eq!(silent["failed_days"], 2);
    scanner(&mut ops, r#"{"version":"other@1","added":3}"#);
    let other = turn(&mut ops, "2026-12-30T09:00:00+00:00");
    assert_eq!(other["last"]["error"], "no-receipt", "{other}");
    assert_eq!(other["last"]["added"], Value::Null, "{other}");
}
