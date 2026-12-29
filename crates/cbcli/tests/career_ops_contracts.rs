//! Native contracts for career-ops input, storage and dry-run instructions.
use careerbrew_cli::{args, registry::Registry};
use careerbrew_setup::value::yaml_read;

#[test]
fn reconcile_keeps_the_refilter_flags_in_order() {
    let manifest = yaml_read(include_str!("../../../config/career-ops.yaml")).unwrap();
    assert_eq!(
        manifest["commit"],
        "1c5d53d727254b30249f61c469dd9456414bb451"
    );
    assert_eq!(manifest["features"]["script:reconcile"]["via"], "run");
    let argv = ["reconcile", "--refilter", "--dry-run"].map(String::from);
    let parsed = args::parse(&Registry::load().unwrap(), "ops.run", &argv)
        .expect("parse reconcile and both script flags");
    assert_eq!(parsed.text("script"), Some("reconcile"));
    assert_eq!(parsed.list("args"), &argv[1..]);
}

#[test]
fn both_guides_start_with_a_dry_run() {
    let doc = include_str!("../../../docs/career-ops.md");
    let skill = include_str!("../../../skills/careerbrew-career-ops/SKILL.md");
    for text in [doc, skill] {
        assert!(text.contains("careerbrew ops run reconcile --refilter --dry-run"));
    }
    assert!(!doc.contains("does not re-filter"));
}

#[test]
fn guides_and_manifest_keep_the_career_ops_promises() {
    let manifest_text = include_str!("../../../config/career-ops.yaml");
    let manifest = yaml_read(manifest_text).unwrap();
    let doc = include_str!("../../../docs/career-ops.md");
    let skill = include_str!("../../../skills/careerbrew-career-ops/SKILL.md");
    let shortlist = include_str!("../../../skills/careerbrew-company-shortlist/SKILL.md");
    let strategy = include_str!("../../../skills/careerbrew-switch-strategy/SKILL.md");
    let stories = include_str!("../../../docs/user-stories.md");
    let privacy = include_str!("../../../docs/privacy.md");

    // The first run names the onboarding mode, between intake and the scan.
    let at = |step: &str| doc.find(step).unwrap_or_else(|| panic!("{step}"));
    assert!(at("ops mode intake") < at("ops mode onboarding"));
    assert!(at("ops mode onboarding") < at("ops run scan`, then"));
    let quickstart = include_str!("../../../README.md")
        .split_once("## Quickstart")
        .unwrap()
        .1;
    let mut rest = quickstart;
    for step in [
        "ops install",
        "ops mode onboarding",
        "portals.yml",
        "onboardingNeeded",
        "ops run scan",
        "ops mode pipeline",
        "reports",
        "jobs strategy",
    ] {
        rest = rest.split_once(step).unwrap_or_else(|| panic!("{step}")).1;
    }
    for text in [doc, skill] {
        assert!(text.contains("careerbrew ops mode onboarding"));
        assert!(text.contains("<data root>/career-ops"));
    }

    // Both skills re-check postings, from a list inside the data root.
    assert_eq!(manifest["features"]["script:liveness"]["via"], "run");
    for text in [shortlist, strategy] {
        assert!(text.contains("careerbrew ops run liveness"));
    }
    for (index, text) in [shortlist, strategy, doc, stories, privacy]
        .into_iter()
        .enumerate()
    {
        let list = "<data root>/career-ops/liveness-urls.txt";
        assert!(text.contains(list), "guide {index}");
        assert!(!text.contains("--file urls.txt"), "guide {index}");
        assert!(
            !text.contains("`urls.txt` in your current folder"),
            "guide {index}"
        );
        assert!(
            index > 2 || text.to_lowercase().contains("delete"),
            "guide {index}"
        );
    }

    // Features that post or change the checkout are never run.
    for name in [
        "script:star",
        "script:manifesto",
        "script:update",
        "mode:update",
    ] {
        let feature = &manifest["features"][name];
        assert_eq!(feature["via"], "skip", "{name}");
        assert!(!feature["why"].as_str().unwrap().is_empty(), "{name}");
    }

    // No guide claims a pay floor check that no code does.
    for text in [doc, skill, manifest_text] {
        assert!(!text.contains("pay check reads it"));
        assert!(text.contains("no code check"));
    }
    let extra = manifest["features"]["mode:oferta"]["extra"]
        .as_str()
        .unwrap();
    assert!(extra.contains("agent") && extra.contains("no code check"));
}

#[test]
fn drift_checks_the_pin_until_a_new_release_appears() {
    let workflow = include_str!("../../../.github/workflows/career-ops-drift.yml");
    for part in [
        "schedule:",
        "releases/latest",
        "ops coverage",
        "--label tasks.md",
    ] {
        assert!(workflow.contains(part), "{part}");
    }
    let manifest = yaml_read(include_str!("../../../config/career-ops.yaml")).unwrap();
    let parsed = yaml_read(workflow).unwrap();
    let script = parsed["jobs"]["drift"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|step| step["run"].as_str())
        .find(|run| run.contains("releases/latest"))
        .expect("the compare step");
    let (compare, _) = script.split_once("export CAREERBREW_HOME").unwrap();
    // Stub tools: `gh` names the newest release, `git` prints its arguments.
    let fake = format!("gh() {{ echo \"$LATEST\"; }}\ngit() {{ echo \"$*\"; }}\n{compare}");
    let tag = manifest["tag"].as_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    for (latest, want) in [
        (tag, manifest["commit"].as_str().unwrap().to_owned()),
        ("v99.0.0", "refs/tags/v99.0.0".to_owned()),
    ] {
        let done = Command::new("bash")
            .args(["-euo", "pipefail", "-c", &fake])
            .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
            .env("RUNNER_TEMP", dir.path())
            .env("LATEST", latest)
            .output()
            .unwrap();
        assert!(done.status.success(), "{latest}: {done:?}");
        let out = String::from_utf8(done.stdout).unwrap();
        let calls: Vec<&str> = out.lines().collect();
        let [.., fetch, checkout] = calls.as_slice() else {
            panic!("{out}");
        };
        assert!(fetch.contains(" fetch ") && fetch.ends_with(&want), "{out}");
        assert!(checkout.contains(" checkout ") && checkout.ends_with(" FETCH_HEAD"));
    }
}

use careerbrew_career::career_ops::{report_files, tracker_rows};
use careerbrew_vault::{
    backup::{self, Role},
    bulk,
    store::Store,
    synthetic::key_for_data,
    MAGIC,
};
use std::{fs, process::Command};

fn heading(value: &str) -> String {
    format!("# Evaluation: Synthetic — Staff Engineer\n\n**Score:** {value}\n")
}

#[test]
fn report_and_tracker_read_the_same_score_out_of_five() {
    let home = tempfile::tempdir().unwrap();
    let reports = home.path().join("career-ops/reports");
    fs::create_dir_all(&reports).unwrap();
    for (value, want) in [
        ("6/5", None),
        ("4.2/50", None),
        ("-1/5", None),
        ("pending — compare with 3/5 baseline", None),
        ("5.5/5", None),
        ("about 4/5", None),
        ("4.2/5", Some(4.2)),
        ("4,2/5", Some(4.2)),
        ("**4.6/5**", Some(4.6)),
        ("0/5", Some(0.0)),
        ("5/5", Some(5.0)),
        ("4.2/5 (strong fit)", Some(4.2)),
        ("4.2/5.", Some(4.2)),
        ("４．２/5", Some(4.2)),
        ("3,9 / 5", Some(3.9)),
        ("2,5/5", Some(2.5)),
        ("**4,6/5**", Some(4.6)),
        ("4/5", Some(4.0)),
        ("N/A", None),
    ] {
        fs::write(reports.join("004-x.md"), heading(value)).unwrap();
        let files = report_files(home.path()).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].score(), Some(want), "report {value}");
        let table =
            format!("| # | Company | Score |\n|---|---|---|\n| 4 | Synthetic | {value} |\n");
        let rows = tracker_rows(&table).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].score(), Some(want), "tracker {value}");
    }
}

#[test]
fn ops_files_stay_readable_but_travel_inside_the_encrypted_backup() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let root = base.join("records");
    let key = base.join("keys/backup.key");
    let keys = |create| key_for_data(&root, &key, create);
    let store = Store::new(&root, true, &keys);
    let ops = root.join("career-ops");
    let note = root.join("work/note.md");
    fs::create_dir_all(ops.join("reports")).unwrap();
    fs::create_dir_all(note.parent().unwrap()).unwrap();
    let files = [
        ("reports/001-synthetic.md", heading("4.2/5")),
        (
            "portals.yml",
            String::from("tracked_companies:\n  - name: Synthetic\n"),
        ),
    ];
    for (path, text) in &files {
        fs::write(ops.join(path), text).unwrap();
    }
    fs::write(&note, "synthetic record\n").unwrap();
    let tracker = ops.join("data/applications.md");
    store.write_text(&tracker, "| # | Company |\n").unwrap();
    assert_eq!(fs::read(&tracker).unwrap(), b"| # | Company |\n");
    assert_eq!(bulk::files(&store).unwrap(), std::slice::from_ref(&note));
    assert_eq!(bulk::encrypt_all(&store).unwrap(), 1);
    assert!(fs::read(&note).unwrap().starts_with(MAGIC));
    for (path, text) in &files {
        assert_eq!(fs::read(ops.join(path)).unwrap(), text.as_bytes());
    }
    let rows = report_files(&root).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, "1");
    assert_eq!(rows[0].company, "Synthetic");
    assert_eq!(rows[0].score(), Some(Some(4.2)));
    let status = bulk::status(&store).unwrap();
    assert_eq!((status.files, status.sealed), (1, 1));
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .env_clear()
        .env("HOME", &base)
        .env("PATH", base.join("empty-bin"))
        .env("CAREERBREW_HOME", &root)
        .env("CAREERBREW_KEY_FILE", &key)
        .env("CAREERBREW_ENCRYPT", "on")
        .env("CAREERBREW_EVENTS", "off")
        .env("DO_NOT_TRACK", "1")
        .args(["data", "status"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(!String::from_utf8(out.stdout)
        .unwrap()
        .contains("still plaintext"));
    let archives = careerbrew_vault::synthetic_transfer::write_legacy_fixture(
        &root,
        &key,
        &[base.join("backups")],
        "20261207-090000",
    )
    .unwrap();
    assert_eq!(archives.len(), 1);
    let bytes = fs::read(&archives[0]).unwrap();
    assert!(!bytes.windows(b"Synthetic".len()).any(|s| s == b"Synthetic"));
    let restored = base.join("restored");
    backup::restore(&archives[0], &restored, &key, &root, Role::Personal).unwrap();
    for (path, text) in &files {
        assert_eq!(
            fs::read(restored.join("career-ops").join(path)).unwrap(),
            text.as_bytes()
        );
    }
}
