//! Personal job commands use synthetic checkouts and no live services.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::*;
use oracle::{assert_same, prepare_setup};

fn setup(files: &'static [(&'static str, &'static str)]) -> Home {
    strict("2026-11-20T09:00:00+00:00");
    let mut home = prepare_setup(&Setup {
        id: "ops",
        cli: &[],
        files,
    });
    native_checkout(&mut home);
    let checkout = home.data.join("checkout");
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

#[test]
fn route302_cached_bands() {
    let h = setup(&[(
        "jobs/pay-bands.json",
        r#"{"other":false,"demo":{"location":"here","family":"engineering","levels":[{"level":"2","name":"senior","median":123456.5},{"level":"1","median":98765}]}}"#,
    )]);
    for args in [&["jobs", "levels"][..], &["jobs", "levels", "--json"]] {
        oracle::job_case(&h, args, true, "jobs.levels");
    }
    assert_refused(&h, &["jobs", "levels", "demo"], "live lookup");
    let corp = setup(&[("machine.yaml", "role: corporate\n")]);
    for args in [
        &["jobs", "levels"][..],
        &["ops", "coverage"],
        &["ops", "status"],
        &["ops", "install"],
        &["ops", "mode", "oferta"],
        &["ops", "run", "scan"],
    ] {
        let result = observe(&corp, args, &Side::Native);
        assert_eq!(result.code, Some(2), "{args:?}");
        assert!(
            result.stdout.contains("`jobs` is personal-only"),
            "{args:?}"
        );
        assert_eq!(result.events.len(), 1);
        assert!(result.events[0].contains("roleerror"));
    }
}

#[test]
fn profile_terms_apply_to_say_only() {
    let h = setup(&[
        (
            "profile.yaml",
            "sensitive: [checkout, installed, mapped, demo]\n",
        ),
        ("jobs/pay-bands.json", r#"{"demo":{"levels":[]}}"#),
        ("checkout/package.json", "{}"),
        ("checkout/modes/_onboarding.md", "demo"),
    ]);
    for args in [
        &["ops", "coverage"][..],
        &["ops", "coverage", "--json"],
        &["ops", "mode", "onboarding"],
        &["jobs", "levels", "--json"],
    ] {
        assert_same(&h, args, true, "ops with profile");
    }
}

#[test]
fn levels_redacts_each_python_say_call() {
    // "bandsdemo" spans two calls. The break inside the family is in one call.
    let h = setup(&[
        ("profile.yaml", "sensitive: [bandsdemo, engineering]\n"),
        (
            "jobs/pay-bands.json",
            r#"{"demo":{"location":"here","family":"engi\nneering","levels":[]}}"#,
        ),
    ]);
    let args = &["jobs", "levels"];
    oracle::job_case(&h, args, true, "levels text");
    let text = common::observe(&h, args, &common::Side::Native);
    assert_eq!(
        text.stdout,
        "1 company with levels.fyi pay bands\ndemo (here, [REDACTED])\n"
    );
}

#[test]
fn route302_pinned_ops() {
    let h = setup(&[]);
    for args in [
        &["ops", "coverage"][..],
        &["ops", "coverage", "--json"],
        &["ops", "coverage", "--write-lock"],
    ] {
        assert_same(&h, args, true, "ops.coverage");
    }
    for args in [&["ops", "status"][..], &["ops", "status", "--json"]] {
        assert_same(&h, args, true, "ops.status");
    }
    for script in ["scan", "lint", "unknown"] {
        assert_same(&h, &["ops", "run", script], true, "ops.run");
    }
    for mode in ["oferta", "update", "unknown"] {
        assert_same(&h, &["ops", "mode", mode], true, "ops.mode");
    }
    // The fake git checks nothing out, so both report the wrong commit.
    assert_same(&h, &["ops", "install"], true, "ops.install");
    let installed = setup(&[
        ("checkout/package.json", "{}"),
        ("checkout/.git/HEAD", "ref: refs/heads/main"),
        ("checkout/modes/_onboarding.md", "demo"),
        ("checkout/modes/regional/oferta.md", "demo"),
    ]);
    assert_same(&installed, &["ops", "install"], true, "ops.install");
    assert_same(&installed, &["ops", "status", "--json"], true, "ops.status");
    for mode in ["oferta", "onboarding"] {
        assert_same(&installed, &["ops", "mode", mode], true, "ops.mode");
    }
}

#[test]
fn route302_install_at_pin() {
    let pin = include_str!("../../../config/career-ops.yaml")
        .lines()
        .find_map(|s| s.strip_prefix("commit: "))
        .unwrap();
    let mut h = setup(&[
        ("checkout/package.json", "{}"),
        ("checkout/.git/HEAD", "ref: refs/heads/main"),
    ]);
    for code in [0, 64] {
        let npm = format!(
            r#"
            test "$CAREER_OPS_ROOT" = "$CAREERBREW_HOME/career-ops" || exit 11
            test "$(cat .career-ops-data)" = "$CAREER_OPS_ROOT" || exit 12
            test "$*" = "install --no-audit --no-fund --loglevel=error" || exit 13
            echo npm >> launches
            exit {code}
        "#
        );
        fake_tools(&mut h, &[("git", &format!("echo {pin}")), ("npm", &npm)]);
        for args in [&["ops", "install"][..], &["ops", "install", "--json"]] {
            assert_same(&h, args, true, "pinned npm");
            assert_eq!(
                std::fs::read_to_string(h.data.join("checkout/launches")).unwrap(),
                "npm\n"
            );
            assert_eq!(
                h.data.join("career-ops/data/.community-asks/off").is_file(),
                code == 0
            );
        }
    }
}

/// `ops status` reads the pinned tool version of this checkout.
fn checkout_setup(setup: &Setup) -> Home {
    let mut home = prepare_setup(setup);
    native_checkout(&mut home);
    home
}

#[test]
fn ops_status_matches_python_in_an_initialized_home() {
    strict("2026-11-20T09:00:00+00:00");
    let home = checkout_setup(&Setup {
        id: "ops-init",
        cli: &[&["init"]],
        files: &[(".plaintext", "")],
    });
    assert!(assert_same(&home, &["ops", "status"], true, "after init"));
    let all: &[&[&str]] = &[&["ops", "status"]];
    assert_parity_after_init_with(
        checkout_setup,
        assert_same,
        ["ops-terms", "ops-sealed"],
        all,
        all,
    );
    let daily = checkout_setup(&Setup {
        id: "ops-daily",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "jobs_scan_daily: true\n"),
        ],
    });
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
    // Python stops on a zone it does not know.
    let zones: [(&'static str, &'static [(&'static str, &'static str)]); 2] = [
        (
            "ops-zone-name",
            &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: Not/AZone\n"),
            ],
        ),
        (
            "ops-zone-number",
            &[(".plaintext", ""), ("settings.yaml", "timezone: 5\n")],
        ),
    ];
    for (id, files) in zones {
        let home = checkout_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert_refused_unwritten(&home, &["ops", "status"], id);
    }
}

/// A scenario id, its files, and whether native serves it.
type ZoneCase = (&'static str, &'static [(&'static str, &'static str)], bool);

/// A pin without a zone makes Python read the `timezone` setting.
#[test]
fn ops_status_reads_the_zone_as_python_does() {
    strict("2026-11-20T09:00:00+00:00");
    let cases: [ZoneCase; 2] = [
        (
            "ops-naive-zone",
            &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: Europe/Paris\n"),
            ],
            true,
        ),
        (
            "ops-naive-bad-zone",
            &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: Not/AZone\n"),
            ],
            false,
        ),
    ];
    for (id, files, served) in cases {
        let mut home = checkout_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T09:00:00");
        assert_eq!(assert_same(&home, &["ops", "status"], served, id), served);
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
        assert_same(&h, args, true, "ops.run");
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
