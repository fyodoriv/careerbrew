//! Recorded parity for ops in synthetic checkouts.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use oracle::{assert_same, prepare_setup};

use common::*;

fn setup(files: &'static [(&'static str, &'static str)]) -> Home {
    strict("2026-11-20T09:00:00+00:00");
    let mut home = prepare_setup(&Setup {
        id: "ops",
        cli: &[],
        files,
    });
    native_checkout(&mut home);
    let checkout = home.data.join("checkout");
    home.aliases
        .push((checkout.display().to_string(), "<checkout>"));
    home.aliases
        .push((home.data.display().to_string(), "<data>"));
    with_env(
        &mut home,
        "CAREERBREW_CAREER_OPS_DIR",
        checkout.to_str().unwrap(),
    );
    fake_tools(
        &mut home,
        &[
            ("node", "echo v22.13.2"),
            ("git", "echo 1234567890abcdef"),
            ("npm", "exit 17"),
        ],
    );
    home
}

fn checkout_setup(setup: &Setup) -> Home {
    let mut home = prepare_setup(setup);
    native_checkout(&mut home);
    home
}

/// `ops install` over a `git` that checks nothing out, and `ops status` with
/// the daily scan on.
#[test]
fn a_wrong_checkout_and_the_daily_scan_match_python() {
    let pinned = setup(&[("checkout/package.json", "{}")]);
    assert_same(&pinned, &["ops", "install"], true, "ops.install");
    let daily = setup(&[
        (".plaintext", ""),
        ("settings.yaml", "jobs_scan_daily: true\n"),
    ]);
    for args in [&["ops", "status"][..], &["ops", "status", "--json"]] {
        assert_same(&daily, args, true, "daily scan on, no runs");
    }
    let runs = checkout_setup(&Setup {
        id: "ops-daily-runs",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "jobs/daily-scan.json",
                r#"{"runs": [{"day": "2026-11-01", "at": "2026-11-01T09:00:00+00:00", "result": "ok", "added": 2}, {"day": "2026-11-19", "at": "2026-11-19T09:00:00+00:00", "result": "ok", "added": 3, "exit": 0}, {"day": "2026-11-20", "at": "2026-11-20T08:00:00+00:00", "result": "failed", "error": "timeout"}]}"#,
            ),
            (
                "career-ops/data/scan-history.tsv",
                "url\tfirst_seen\tportal\ttitle\tcompany\tstatus\tlocation\tsalary\tposted_at\n\
                 a\t2026-11-19\tp\tt\tc\tadded\tl\ts\t2026-11-15\n\
                 b\t2026-11-20\tp\tt\tc\t\tl\ts\t2026-11-19\n\
                 c\t2026-11-20\tp\tt\tc\tskipped\tl\ts\t2026-11-01\n\
                 d\t2026-10-01\tp\tt\tc\tadded\tl\ts\t2026-09-01\n\
                 e\t2026-11-20\n",
            ),
        ],
    });
    for args in [&["ops", "status"][..], &["ops", "status", "--json"]] {
        assert_same(&runs, args, true, "daily scan runs and lag");
    }
}

/// `ops mode <language>` lists that folder's prompts.
#[test]
fn a_language_mode_lists_its_prompts_as_python_does() {
    let empty = setup(&[]);
    assert_same(
        &empty,
        &["ops", "mode", "de"],
        true,
        "ops.mode: not installed",
    );
    let installed = setup(&[
        ("checkout/package.json", "{}"),
        ("checkout/modes/de/angebot.md", "demo"),
        ("checkout/modes/de/_shared.md", "demo"),
        ("checkout/modes/de/README.md", "demo"),
        ("checkout/modes/de/angebot/extra.md", "demo"),
        ("checkout/modes/de/angebot-b.md", "demo"),
        ("checkout/modes/de/notes.txt", "demo"),
    ]);
    assert_same(
        &installed,
        &["ops", "mode", "de"],
        true,
        "ops.mode: prompts",
    );
    assert_same(
        &installed,
        &["ops", "mode", "fr"],
        true,
        "ops.mode: no prompts",
    );
    assert_same(
        &installed,
        &["ops", "mode", "oferta"],
        true,
        "ops.mode: no file",
    );
}

#[test]
fn a_script_runs_on_the_data_root_as_python_runs_it() {
    let mut h = setup(&[("checkout/package.json", "{}")]);
    fake_tools(
        &mut h,
        &[
            ("node", "echo v22.13.2"),
            ("npm", "echo \"$*\"; echo \"$CAREER_OPS_ROOT\"; pwd; exit 3"),
        ],
    );
    for args in [
        &["ops", "run", "scan"][..],
        &["ops", "run", "scan", "--dry-run", "--", "-x"],
        &["ops", "run", "scan", "--", "--dry-run"],
        &[
            "ops",
            "run",
            "liveness",
            "--file=./a.txt",
            "--file",
            "b//c.txt",
        ],
    ] {
        // Relative input paths are expanded against the harness checkout.
        let receipt = |mut seen: Observed| {
            seen.stdout = seen.stdout.replace(repo().to_str().unwrap(), "<repo>");
            oracle::result(&seen)
        };
        let key = format!("run/{}", oracle::next_case());
        let saved = oracle::answer(&key, oracle::start(&h, args), || {
            receipt(common::compare_live(&h, args, true, "ops.run").0)
        });
        assert_eq!(receipt(observe(&h, args, &Side::Native)), saved);
    }
}

#[test]
fn a_first_install_fetches_the_pinned_commit_as_python_does() {
    let manifest = include_str!("../../../config/career-ops.yaml");
    let pin = manifest
        .lines()
        .find_map(|line| line.strip_prefix("commit:"))
        .unwrap()
        .trim()
        .trim_matches('"');
    let git = format!(
        "case \"$3\" in init) /bin/mkdir \"$2/.git\";; checkout) echo '{{}}' > \"$2/package.json\";; rev-parse) echo {pin};; esac"
    );
    for npm in ["exit 0", "exit 7"] {
        let mut h = setup(&[]);
        fake_tools(
            &mut h,
            &[("node", "echo v22.13.2"), ("git", &git), ("npm", npm)],
        );
        assert_same(&h, &["ops", "install"], true, "ops.install");
    }
    let mut h = setup(&[
        ("checkout/package.json", "{}"),
        ("checkout/.career-ops-data", "/somewhere/else\n"),
    ]);
    fake_tools(
        &mut h,
        &[("node", "echo v22.13.2"), ("git", &git), ("npm", "exit 0")],
    );
    assert_same(&h, &["ops", "install"], true, "ops.install");
}
