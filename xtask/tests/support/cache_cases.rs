//! Cache reuse and invalidation with local stand-ins for all suite runners.
use super::*;
use std::fs::FileTimes;

fn repo() -> Repo {
    Repo::fixture(&[], None)
}

fn all_fresh(events: &HashMap<String, bool>) {
    assert!(
        !events.is_empty() && !events.values().any(|v| *v),
        "{events:?}"
    );
}

fn reused(events: &HashMap<String, bool>) {
    assert!(!events["leaks"]);
    for (name, cached) in events {
        if !matches!(
            name.as_str(),
            "leaks" | "merges" | "python-growth" | "handover-ledger" | "unit-test-map"
        ) {
            assert!(*cached, "{events:?}");
        }
    }
}

fn content_cached(events: &HashMap<String, bool>) {
    for key in ["docs", "sources", "stories"] {
        assert!(events[key], "{events:?}");
    }
}

#[test]
fn fast_reuses_only_safe_steps_after_either_mode() {
    let r = repo();
    let initial = r.events_for(true, |_| {});
    assert!(initial.contains_key("e2e"));
    all_fresh(&initial);
    reused(&r.events());
    reused(&r.events());
}

#[test]
fn runtime_steps_rerun_and_do_not_save_success() {
    for (manifest, steps) in [
        ("pyproject.toml", ["format", "lint", "unit"]),
        ("package.json", ["types", "lint", "unit"]),
    ] {
        let r = repo();
        r.write(
            manifest,
            if manifest == "package.json" {
                "{}\n"
            } else {
                "# synthetic\n"
            },
        );
        r.events();
        let events = r.events();
        for step in steps {
            assert!(!events[step], "{events:?}");
        }
        assert!(!r.cache("unit").exists());
        if manifest == "pyproject.toml" {
            assert!(!r.cache("lint").exists());
        }
    }
}

#[test]
fn changed_external_terms_require_a_fresh_scan() {
    let r = repo();
    stub(
        &r.root().join("scripts/leak-check.sh"),
        "test ! -f .metrics/synthetic-term-present",
    );
    r.git(&["commit", "-qam", "scanner"]);
    r.events();
    r.write(".metrics/synthetic-term-present", "synthetic");
    failed(r.fast(), "leaks");

    let r = repo();
    let terms = r.home().join("synthetic/sensitive-terms.txt");
    fs::write(&terms, "").unwrap();
    r.write("notes.txt", "SyntheticGateCanary\n");
    std::os::unix::fs::symlink(
        env!("CARGO_BIN_EXE_careerbrew-xtask"),
        r.home().join("bin/scanner"),
    )
    .unwrap();
    stub(
        &r.root().join("scripts/leak-check.sh"),
        r#"exec scanner leak-check --repo "$PWD" --terms-file "$HOME/synthetic/sensitive-terms.txt""#,
    );
    r.git(&["commit", "-qam", "native scanner"]);
    r.events();
    fs::write(terms, "SyntheticGateCanary\n").unwrap();
    let out = r.fast();
    for bytes in [&out.stdout, &out.stderr] {
        assert!(!String::from_utf8_lossy(bytes).contains("SyntheticGateCanary"));
    }
    failed(out, "leaks");
}

#[test]
fn committing_the_same_bytes_retains_content_cache_but_rechecks_tracking() {
    for name in ["notes.txt", "new.txt"] {
        let r = repo();
        r.write(name, "two\n");
        all_fresh(&r.events_for(true, |_| {}));
        r.git(&["add", name]);
        r.git(&["commit", "-qm", "new bytes"]);
        let events = r.events();
        content_cached(&events);
        assert!(!events["leaks"]);
    }
}

#[test]
fn newly_tracked_leak_is_caught() {
    let r = repo();
    stub(
        &r.root().join("scripts/leak-check.sh"),
        "! git ls-files -z -- . ':!:scripts/' | xargs -0 grep -l SYNTHETIC-LEAK",
    );
    r.git(&["commit", "-qam", "tracked scan"]);
    r.write("new.txt", "SYNTHETIC-LEAK\n");
    r.events_for(true, |_| {});
    r.git(&["add", "new.txt"]);
    r.git(&["commit", "-qm", "add"]);
    failed(r.fast(), "leaks");
}

#[test]
fn same_size_edit_at_the_index_timestamp_is_seen() {
    let r = repo();
    stub(
        &r.root().join("scripts/leak-check.sh"),
        "! grep -q BAD notes.txt",
    );
    r.git(&["config", "core.trustctime", "false"]);
    r.git(&["commit", "-qam", "scanner"]);
    let stamp = |name: &str| {
        let time = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        fs::OpenOptions::new()
            .write(true)
            .open(r.root().join(name))
            .unwrap()
            .set_times(FileTimes::new().set_accessed(time).set_modified(time))
            .unwrap();
    };
    r.write("notes.txt", "GOOD\n");
    stamp("notes.txt");
    r.git(&["add", "notes.txt"]);
    stamp(".git/index");
    r.events();
    r.write("notes.txt", "BAD\n\n");
    stamp("notes.txt");
    failed(r.fast(), "leaks");
}

#[test]
fn message_only_commit_reruns_the_history_scan() {
    let r = repo();
    r.events();
    r.git(&["commit", "-q", "--allow-empty", "-m", "message only"]);
    let events = r.events();
    assert!(!events["secrets"]);
    content_cached(&events);
}

#[test]
fn unit_parallelism_honors_an_explicit_zero() {
    for jobs in ["auto", "0"] {
        let r = repo();
        r.tool("uv", r#"echo "$*" >> "$HOME/uv-args""#);
        r.write("pyproject.toml", "[project]\nname='stub'\n");
        let events = r.events_for(false, |cmd| {
            if jobs == "auto" {
                cmd.env_remove("UNIT_JOBS");
            }
        });
        assert!(events.contains_key("unit"));
        let calls = fs::read_to_string(r.home().join("uv-args")).unwrap();
        assert!(
            calls
                .lines()
                .any(|l| l == format!("run pytest -q -n {jobs}")),
            "{calls}"
        );
    }
}

#[test]
fn working_tree_changes_invalidate_every_step() {
    for change in ["edit", "untracked", "delete", "stage-then-edit"] {
        let r = repo();
        r.events();
        match change {
            "edit" => r.write("notes.txt", "changed\n"),
            "untracked" => r.write("extra.txt", "extra\n"),
            "delete" => fs::remove_file(r.root().join("notes.txt")).unwrap(),
            _ => {
                r.write("notes.txt", "staged\n");
                r.git(&["add", "notes.txt"]);
                r.events();
                r.write("notes.txt", "edited after staging\n");
            }
        }
        all_fresh(&r.events());
    }
}

#[test]
fn note_edits_rerun_all_unqualified_steps_and_code_edits_rerun_everything() {
    for (folder, filename) in [("", "RECURRING.md"), ("docs/learnings", "2026-10-28-x.md")] {
        let r = repo();
        r.write("pyproject.toml", "[project]\nname='stub'\n");
        r.write("Cargo.toml", "[workspace]\n");
        let directory = r.root().join(folder);
        fs::create_dir_all(&directory).unwrap();
        let note = directory.join(filename);
        fs::write(&note, "one\n").unwrap();
        r.git(&["add", note.to_str().unwrap()]);
        let run = || {
            r.events_for(true, |cmd| {
                cmd.env("CHECK_OFFLINE", "1");
            })
        };
        all_fresh(&run());
        fs::write(&note, "two\n").unwrap();
        let after = run();
        for step in [
            "exercises",
            "e2e",
            "format",
            "lint",
            "docs",
            "learnings",
            "leaks",
            "unit",
        ] {
            assert!(!after[step], "{after:?}");
        }
    }
    let r = repo();
    for name in ["stub", "stub2"] {
        r.write("pyproject.toml", &format!("[project]\nname='{name}'\n"));
        all_fresh(&r.events_for(true, |_| {}));
    }
}

#[test]
fn startup_files_cannot_replace_fixture_tools() {
    const CHILD: &str = "CACHE_FIXTURE_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let r = repo();
        r.write("pyproject.toml", "[project]\nname='stub'\n");
        assert!(r.events().contains_key("unit"));
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let startup = temp.path().join("startup");
    stub(&temp.path().join("uv"), r#"touch "$POISON/ran"; exit 91"#);
    fs::write(&startup, "export PATH=\"$POISON:$PATH\"\n").unwrap();
    let out = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "cache_cases::startup_files_cannot_replace_fixture_tools",
        ])
        .env(CHILD, "1")
        .env("POISON", temp.path())
        .env("BASH_ENV", startup)
        .output()
        .unwrap();
    assert!(
        out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"),
        "{out:?}"
    );
    assert!(!temp.path().join("ran").exists());
}

#[test]
fn exercise_runner_failure_is_visible_with_or_without_cache() {
    let r = repo();
    r.write("Cargo.toml", "[workspace]\n");
    r.tool("cargo",r#"if [ "$*" = "run --locked --quiet --bin exercise-reference-runner -- --check" ]; then test ! -e "$HOME/exercise-fails"; fi"#);
    assert!(!r.events()["exercises"]);
    fs::write(r.home().join("exercise-fails"), "").unwrap();
    for fresh in [false, true] {
        failed(r.run(fresh, false), "exercises");
    }
}

fn conflict(r: &Repo, branch: &str) {
    let out = r
        .command("git")
        .args(["merge", "--no-edit", branch])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
}

#[test]
fn detect_discarded_incoming_changes_in_both_merge_directions() {
    let gap: String = (0..12).map(|i| format!("line {i}\n")).collect();
    for hosted in [false, true] {
        for whole in [true, false] {
            let r = repo();
            let notes =
                |head: &str, end: &str| r.write("notes.txt", &format!("{head}\n{gap}{end}\n"));
            notes("base", "old");
            r.git(&["commit", "-qam", "base"]);
            r.git(&["branch", "topic"]);
            notes("main", "incoming");
            r.git(&["commit", "-qam", "incoming changes"]);
            r.git(&["update-ref", "refs/remotes/origin/main", "main"]);
            r.git(&["switch", "topic"]);
            notes("topic", "old");
            r.git(&["commit", "-qam", "topic change"]);
            if hosted {
                r.git(&["switch", "main"]);
                conflict(&r, "topic");
            } else {
                conflict(&r, "main");
            }
            notes("topic", if whole { "old" } else { "incoming" });
            r.git(&["add", "notes.txt"]);
            r.git(&["commit", "-qm", "resolve"]);
            let out = r.fast();
            assert_eq!(out.status.code(), Some(i32::from(whole)), "{out:?}");
            if whole {
                assert!(String::from_utf8_lossy(&[out.stdout, out.stderr].concat())
                    .contains("notes.txt"));
            } else if hosted {
                assert!(!r.events()["merges"]);
                assert!(!r.events()["merges"]);
            }
        }
    }
}

#[test]
fn allow_pure_conflicts_and_kept_deletions() {
    let r = repo();
    r.write("notes.txt", "base\n");
    r.write("gone.txt", "base\n");
    r.git(&["add", "notes.txt", "gone.txt"]);
    r.git(&["commit", "-qm", "base"]);
    r.git(&["branch", "topic"]);
    r.write("notes.txt", "main\n");
    r.write("gone.txt", "main changed\n");
    r.git(&["commit", "-qam", "main changes"]);
    r.git(&["update-ref", "refs/remotes/origin/main", "main"]);
    r.git(&["switch", "topic"]);
    r.write("notes.txt", "topic\n");
    fs::remove_file(r.root().join("gone.txt")).unwrap();
    r.git(&["commit", "-qam", "topic changes"]);
    conflict(&r, "main");
    r.write("notes.txt", "topic\n");
    r.git(&["add", "notes.txt"]);
    r.git(&["rm", "-q", "gone.txt"]);
    r.git(&["commit", "-qm", "resolve"]);
    success(r.fast());
}
