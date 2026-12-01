//! rust-28b2 native handlers: parity with the Python CLI in synthetic homes
//! for the five commands that read git or machine state. A fake `git` first
//! on `PATH` (`common::fake_tools`) gives the Python, console and native
//! runs the same fixed output, so their results compare byte for byte.
mod common;

use common::*;

/// The route keys these cases cover ("learn.replay.measure", "peer.status",
/// "day.run", "indie.run", "work.collect"), as `parity.rs` checks.
const NOW: &str = "2026-11-20T09:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
/// The marker that keeps a data folder plaintext (`Store::encryption_enabled`).
const PLAIN: (&str, &str) = (".plaintext", "");

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

/// A fake git whose `log` prints `log` and whose `rev-parse` prints a commit
/// id when `known` (else exits 1, as `--verify --quiet` does).
fn git(log: &str, known: bool) -> String {
    let rev = if known {
        "echo 1111111111111111111111111111111111111111"
    } else {
        "exit 1"
    };
    format!("case \"$3\" in\nlog) printf '{log}' ;;\nrev-parse) {rev} ;;\n*) exit 1 ;;\nesac")
}

#[test]
fn replay_measure_with_no_squash_merged_pr() {
    strict(NOW);
    let mut h = home("rust28b2-replay", &[ZONE, PLAIN]);
    fake_tools(
        &mut h,
        &[(
            "git",
            &git("aaaa\\tchore: tidy\\nbbbb\\tfix: typo\\n", true),
        )],
    );
    let repo = h.home.display().to_string();
    let args = ["learn", "replay", "measure", "--repo", &repo];
    assert_same(&h, &args, true, "replay text");
    let args = [
        "learn", "replay", "measure", "--repo", &repo, "--json", "--limit", "3",
    ];
    assert_same(&h, &args, true, "replay json");
    let empty = ["learn", "replay", "measure", "--repo", &repo];
    let mut h = home("rust28b2-replay-empty", &[ZONE, PLAIN]);
    fake_tools(&mut h, &[("git", &git("", true))]);
    assert_same(&h, &empty, true, "replay empty log");
}

/// A fake git for real squash-merged PRs: five small ones, one too big and
/// one with no PR number. `clone` makes the folder; `checkout -q --detach X`
/// records X in `.at` for the fake test runner.
const PR_GIT: &str = r#"if [ "$1" = clone ]; then mkdir -p "$6"; exit 0; fi
case "$3" in
log) printf 'cccc\tfeat: a (#7)\ndddd\tfix: b (#6)\neeee\tchore: c (#5)\nffff\tfeat: d (#4)\ngggg\tfeat: e  (#3)\nhhhh\tfeat: big (#2)\niiii\tdocs: no pr\n' ;;
rev-parse) echo "parent-of-$4" | tr -d '^' ;;
checkout) if [ "$4" = -q ]; then printf '%s' "$6" > "$2/.at"; fi ;;
show)
  case "$4:$6$7" in
  --numstat:cccc) printf '3\t1\ttests/test_a.py\n2\t0\tsrc/a.py\n' ;;
  --name-status:*cccc) printf 'A\ttests/test_a.py\nM\tsrc/a.py\n' ;;
  --numstat:dddd) printf '1\t1\tREADME.md\n4\t0\ttests/test_b.py\n' ;;
  --numstat:eeee) printf '5\t5\tsrc/c.py\n-\t-\tdocs/c.png\n' ;;
  --numstat:ffff) printf '1\t0\ttests/unit/test_d.py\n1\t0\tsrc/d.py\n1\t0\ttests/conftest.py\n' ;;
  --numstat:gggg) printf '1\t0\te_test.py\n1\t0\tsrc/e.py\n' ;;
  --numstat:hhhh) printf '400\t200\ttests/test_h.py\n' ;;
  esac ;;
*) exit 1 ;;
esac"#;

/// A fake `python -m pytest`: passes on PR `cccc` and on `gggg`'s parent,
/// else fails with trailing spaces after its last line.
const PR_PYTHON: &str = r#"at=$(cat .at)
if [ "$at" = cccc ] || [ "$at" = parent-of-gggg ]; then echo '1 passed'; exit 0; fi
printf 'FAILED tests/x.py::test_x\n1 failed in 0.01s  \n'; exit 1"#;

#[test]
fn replay_measure_runs_real_prs() {
    strict(NOW);
    let mut h = home("rust28b2-replay-prs", &[ZONE, PLAIN]);
    fake_tools(&mut h, &[("git", PR_GIT), ("py", PR_PYTHON)]);
    let repo = h.home.display().to_string();
    let py = h._dir.path().join("fake-bin/py").display().to_string();
    let args = [
        "learn", "replay", "measure", "--repo", &repo, "--python", &py,
    ];
    assert_same(&h, &args, true, "replay prs text");
    let args = [
        "learn", "replay", "measure", "--repo", &repo, "--python", &py, "--json",
    ];
    assert_same(&h, &args, true, "replay prs json");
    let args = [
        "learn", "replay", "measure", "--repo", &repo, "--python", &py, "--limit", "1",
    ];
    assert_same(&h, &args, true, "replay prs limit");
}

#[test]
fn replay_measure_refuses_a_git_failure() {
    strict(NOW);
    let mut h = home("rust28b2-replay-fail", &[ZONE, PLAIN]);
    fake_tools(
        &mut h,
        &[("git", "echo 'fatal: not a git repository' >&2; exit 128")],
    );
    let repo = h.home.display().to_string();
    assert_refused(
        &h,
        &["learn", "replay", "measure", "--repo", &repo],
        "replay fail",
    );
    let gone = format!("{repo}/no-such-folder");
    assert_refused(
        &h,
        &["learn", "replay", "measure", "--repo", &gone],
        "replay gone",
    );
}

const INDIE_LESSONS: &str = "# Lessons\n\n- [L-indie-1] keep sessions short\n- [L-work-1] adopted: prove each step\n- [L-work-2] Trial: one change at a time\nPeer source reviewed at: 1111111\n";
const WORK_LESSONS: &str = "- [L-work-1] prove each step\n- [L-work-2] one change at a time\n- [L-work-3] check twice\n- [L-indie-1] declined: not for work\n  Peer source reviewed at: 2222222  \n";

fn peer_home(id: &'static str, indie: &str, work: &str, known: bool) -> Home {
    let mut h = home(id, &[ZONE, PLAIN]);
    let root = h._dir.path().join("peer-root");
    for (skill, text) in [("careerbrew-indie", indie), ("careerbrew-work-day", work)] {
        let dir = root.join("skills").join(skill);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("LESSONS.md"), text).unwrap();
    }
    fake_tools(&mut h, &[("git", &git("abc1234\\ndef5678\\n", known))]);
    let root = root.display().to_string();
    with_env(&mut h, "CAREERBREW_PEER_ROOT", &root);
    h
}

#[test]
fn peer_status_with_known_markers() {
    strict(NOW);
    let h = peer_home("rust28b2-peer", INDIE_LESSONS, WORK_LESSONS, true);
    assert_same(&h, &["peer", "status"], true, "peer text");
    assert_same(&h, &["peer", "status", "--json"], true, "peer json");
    assert_same(&h, &["peer", "status", "--for", "work"], true, "peer work");
    assert_same(
        &h,
        &["peer", "status", "--for", "indie", "--json"],
        true,
        "peer indie json",
    );
    assert_same(
        &h,
        &["peer", "status", "--for", "indie"],
        true,
        "peer indie",
    );
}

#[test]
fn peer_status_refuses_with_no_known_marker() {
    strict(NOW);
    let h = peer_home("rust28b2-peer-unknown", INDIE_LESSONS, WORK_LESSONS, false);
    assert_refused(&h, &["peer", "status"], "peer unknown marker");
    let h = peer_home(
        "rust28b2-peer-nomark",
        "- [L-indie-1] a rule\n",
        WORK_LESSONS,
        true,
    );
    assert_refused(&h, &["peer", "status", "--for", "indie"], "peer no marker");
    // With no peer root the lessons are this checkout's own: Python only.
    let h = home("rust28b2-peer-repo", &[ZONE, PLAIN]);
    assert_refused(&h, &["peer", "status"], "peer repo root");
}

#[test]
fn day_run_with_a_work_steps_setting_that_is_no_list() {
    strict(NOW);
    for (id, files) in [
        (
            "rust28b2-day-int",
            &[
                ("settings.yaml", "timezone: Etc/UTC\nwork_steps: 5\n"),
                PLAIN,
            ][..],
        ),
        (
            "rust28b2-day-str",
            &[
                ("settings.yaml", "timezone: Etc/UTC\nwork_steps: standup\n"),
                PLAIN,
            ][..],
        ),
        (
            "rust28b2-day-map",
            &[
                ("settings.yaml", "timezone: Etc/UTC\nwork_steps:\n  a: 1\n"),
                PLAIN,
            ][..],
        ),
    ] {
        let h = home(id, files);
        assert_same(&h, &["day", "run"], true, "day.run");
        assert_same(&h, &["day", "run", "--json"], true, "day.run json");
    }
    let h = home(
        "rust28b2-day-list",
        &[
            (
                "settings.yaml",
                "timezone: Etc/UTC\nwork_steps: [standup]\n",
            ),
            PLAIN,
        ],
    );
    assert_refused(&h, &["day", "run"], "day.run list");
    let h = home("rust28b2-day-none", &[ZONE, PLAIN]);
    assert_refused(&h, &["day", "run", "--json"], "day.run default");
}

const INDIE_SETTINGS: (&str, &str) = (
    "settings.yaml",
    "timezone: Etc/UTC\nindie_roots: /nonexistent-synthetic-a, ,/nonexistent-synthetic-b\nwork_session_cap: many\n",
);

#[test]
fn indie_run_with_no_repos_and_a_word_for_the_session_cap() {
    strict(NOW);
    let h = home("rust28b2-indie", &[INDIE_SETTINGS, PLAIN]);
    assert_same(&h, &["indie", "run"], true, "indie.run");
    assert_same(&h, &["indie", "run", "--json"], true, "indie.run json");
    let h = home(
        "rust28b2-indie-cap",
        &[
            (
                "settings.yaml",
                "timezone: Etc/UTC\nindie_roots: /nonexistent-synthetic-a\n",
            ),
            PLAIN,
        ],
    );
    assert_refused(&h, &["indie", "run", "--json"], "indie.run default cap");
}

#[test]
fn work_collect_with_a_source_that_has_no_kind() {
    strict(NOW);
    let h = home(
        "rust28b2-collect",
        &[
            ZONE,
            PLAIN,
            (
                "work/sources.yaml",
                "sources:\n- path: /nonexistent-synthetic\n- kind: git\n",
            ),
        ],
    );
    assert_same(&h, &["work", "collect"], true, "work.collect");
    let h = home(
        "rust28b2-collect-git",
        &[
            ZONE,
            PLAIN,
            (
                "work/sources.yaml",
                "sources:\n- kind: git\n  path: /nonexistent-synthetic\n",
            ),
        ],
    );
    assert_refused(&h, &["work", "collect"], "work.collect git");
    let h = home("rust28b2-collect-none", &[ZONE, PLAIN]);
    assert_refused(&h, &["work", "collect"], "work.collect none");
}
