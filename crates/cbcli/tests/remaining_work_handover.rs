//! Live comparisons for new work inputs. Recorded suites do not start Python.
mod common;

use common::{observe, strict, Setup, Side};
use std::fs;

const NOW: &str = "2026-11-20T09:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const PLAIN: (&str, &str) = (".plaintext", "");
const CLAIM: &str = r#"{"claim":"Built a test suite!", "project":"Sample","date":"2026-11-19","status":"merged","role":"led","verdict":"pass","round":2}"#;
const LINK: &str = r#"{"claim":"Published a demo","url":"https://EXAMPLE.com/demo/#demo","fetched_at":"2026-11-20T08:45:01Z"}"#;

const SAVED_PM: (&str, &str) = ("day/pm-sent-2026-11-19.md", "Today\n- Ship the sample\n");
const RECEIPT: (&str, &str) = (
    "day/pm-sent-receipt-2026-11-19.json",
    r#"{"id":"slack:D291:123.456"}"#,
);
const BINDING: (&str, &str) = (
    "day/pm-sent-outcome-2026-11-19.json",
    r#"{"digest":"cc035c30bd53b844e0a737f8","revision":"0123456789abcdef0123456789abcdef"}"#,
);

#[test]
fn draft_fit_reads_a_home_relative_thread_with_a_fractional_timestamp() {
    strict(NOW);
    let home = common::prepare_step(
        &Setup {
            id: "draft-home-thread",
            cli: &[],
            files: &[(".plaintext", "")],
        },
        tempfile::tempdir().unwrap(),
        |home, _| {
            std::fs::write(
                home.home.join("thread.json"),
                r#"[{"ts":1234.25,"text":"Thanks for the synthetic review."}]"#,
            )
            .unwrap();
        },
    );
    let (seen, _) = common::compare_live(
        &home,
        &["draft", "fit", "--thread", "~/thread.json", "--json"],
        true,
        "home-relative thread with decimal timestamp",
    );
    assert_eq!(seen.code, Some(0));
    assert!(seen.stdout.contains("1234.25"));
}

#[test]
fn a_plugin_grant_shows_a_saved_draft_through_a_pipe() {
    strict(NOW);
    let home = common::prepare_step(
        &Setup {
            id: "draft-plugin-business-grant",
            cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
            files: &[(".plaintext", "")],
        },
        tempfile::tempdir().unwrap(),
        |home, setup| {
            common::python_setup(home, setup);
            std::fs::write(home.home.join("reply.txt"), "Synthetic draft reply.\n").unwrap();
            let done = common::python(
                home,
                &["draft", "replace", "chat:sample", "--file", "~/reply.txt"],
            )
            .env("CAREERBREW_NATIVE", "off")
            .output()
            .unwrap();
            assert!(done.status.success(), "{done:?}");
        },
    );
    let (seen, _) = common::compare_live(
        &home,
        &["draft", "show", "chat:sample"],
        true,
        "plugin grants saved draft access",
    );
    assert!(seen.stdout.contains("Synthetic draft reply."));
}
#[test]
fn proof_yaml_and_home_cache_merge_with_the_existing_store() {
    strict("2026-11-20T09:00:00+00:00");
    let home = common::prepare_step(
        &Setup {
            id: "proof-yaml-cache",
            cli: &[],
            files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
        },
        tempfile::tempdir().unwrap(),
        |home, _| {
            let cache = home.home.join("cache");
            fs::create_dir(&cache).unwrap();
            fs::write(home.home.join("seed.json"), format!("[{CLAIM}]")).unwrap();
            let seed = common::python(home, &["work", "proofs", "save", "--file", "~/seed.json"])
                .env("CAREERBREW_NATIVE", "off")
                .output()
                .unwrap();
            assert!(seed.status.success(), "{seed:?}");
            fs::write(
                home.home.join("proofs.yaml"),
                "claims:\n- claim: Built a test suite!\n  project: Sample\n  date: '2026-11-19'\n  status: merged\n  role: led\n  verdict: pass\n  round: 2\n",
            )
            .unwrap();
            fs::write(cache.join("index.yaml"), format!("items: [{LINK}]\n")).unwrap();
            fs::write(cache.join("next.jsonl"), format!("{CLAIM}\n")).unwrap();
        },
    );
    common::assert_same(
        &home,
        &[
            "work",
            "proofs",
            "save",
            "--file",
            "~/proofs.yaml",
            "--json",
        ],
        true,
        "save YAML against existing proof",
    );
    common::assert_same(
        &home,
        &["work", "proofs", "import", "~/cache", "--json"],
        true,
        "import from a home-relative indexed cache",
    );
}
#[test]
fn project_import_updates_a_record_from_a_unicode_filename() {
    strict(NOW);
    let home = common::prepare_step(
        &Setup {
            id: "unicode-project-import-path",
            cli: &[&["work", "project", "add", "alpha"]],
            files: &[ZONE, PLAIN],
        },
        tempfile::tempdir().unwrap(),
        |home, setup| {
            common::python_setup(home, setup);
            std::fs::write(
                home.home.join("Projet résumé.csv"),
                "name,title,trackers\nalpha,Synthetic project,DEMO-1\n",
            )
            .unwrap();
        },
    );
    common::assert_same(
        &home,
        &["work", "project", "import", "~/Projet résumé.csv"],
        true,
        "update from a Unicode CSV filename",
    );
}

#[test]
fn promise_accept_creates_missing_lock_files_under_the_same_lock_order() {
    strict(NOW);
    const FILE: (&str, &str) = (
        "work/projects.yaml",
        "projects:
  sample:
    kind: promise
    promise:
      due: '2026-11-19'
      pm_observation:
        day: '2026-11-19'
        revision: 0123456789abcdef0123456789abcdef
        state: done
        due: ''
  next:
    kind: promise
    promise:
      due: '2026-11-19'
      pm_observation:
        day: '2026-11-19'
        revision: 0123456789abcdef0123456789abcdef
        state: moved
        due: '2026-11-20'
",
    );
    let without_locks = common::prepare_setup(&Setup {
        id: "confirmed-outcome-without-lock-files",
        cli: &[],
        files: &[(".plaintext", ""), FILE, SAVED_PM, RECEIPT, BINDING],
    });
    let listed = observe(
        &without_locks,
        &["work", "promise", "outcomes", "--json"],
        &Side::Python,
    );
    let outcomes: serde_json::Value = serde_json::from_str(&listed.stdout).unwrap();
    let proposal = outcomes["outcomes"][0]["id"].as_str().unwrap();
    let args = ["work", "promise", "accept", proposal, "--yes"];
    let want = common::observe_tty(&without_locks, &args, &Side::Python);
    assert_eq!(want.code, Some(0), "{want:?}");
    assert_eq!(
        common::observe_tty(&without_locks, &args, &Side::Native),
        want
    );
    assert_eq!(
        common::observe_tty(&without_locks, &args, &Side::Console),
        want
    );
}

#[test]
fn proof_save_accepts_a_yaml_list_on_standard_input() {
    strict(NOW);
    let home = common::prepare_setup(&Setup {
        id: "proof-from-stdin",
        cli: &[],
        files: &[PLAIN, ZONE],
    });
    let input = home.home.parent().unwrap().join("proof-input.yaml");
    fs::write(&input, "- claim: Reviewed a synthetic document\n").unwrap();
    // The input sits beside the data root. Restore the home before each child.
    let outside = home._dir.path().join("proof-input.yaml");
    fs::copy(input, &outside).unwrap();
    let args = ["work", "proofs", "save", "--file", "-", "--json"];
    let read = |side| {
        common::restore(&home);
        common::observe_configured(&home, &args, side, |cmd| {
            cmd.stdin(fs::File::open(&outside).unwrap());
        })
    };
    let expected = read(&Side::Python);
    assert_eq!(expected.code, Some(0), "{expected:?}");
    assert_eq!(read(&Side::Native), expected);
    assert_eq!(read(&Side::Console), expected);
}

#[test]
fn proof_import_accepts_an_index_with_a_separate_text_snapshot() {
    strict(NOW);
    let home = common::prepare_step(
        &Setup {
            id: "proof-index-attachment",
            cli: &[],
            files: &[PLAIN, ZONE],
        },
        tempfile::tempdir().unwrap(),
        |home, _| {
            let cache = home.home.join("cache");
            fs::create_dir(&cache).unwrap();
            fs::write(cache.join("source.txt"), "Matched synthetic source.\n").unwrap();
            fs::write(cache.join("index.yaml"),
                "proofs:\n- claim: Saved one synthetic proof\n  url: https://example.com/demo\n  files: [{file: source.txt, fetched_at: '2026-11-20T08:45:01+00:00'}]\n").unwrap();
        },
    );
    let (seen, _) = common::compare_live(
        &home,
        &["work", "proofs", "import", "~/cache", "--json"],
        true,
        "save a snapshot from a proof index",
    );
    assert_eq!(seen.code, Some(0));
    assert!(seen
        .files
        .iter()
        .any(|file| file.starts_with("work/proofs/snapshots/")));
}
