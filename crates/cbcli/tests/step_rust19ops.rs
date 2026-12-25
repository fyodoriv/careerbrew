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

const MARKET: &str = r#"pay:
  - {id: "mine", city: "toronto", role: "ai-engineer", level: "staff", currency: "CAD", company: "canary-corp", low: 1.5, mid: 250000, high: 300000.5, source: "offer letter"}
  - {id: "toronto-ai-engineer-senior", city: "toronto", role: "ai-engineer", level: "senior", currency: "CAD", low: 1, mid: 2, high: 3, basis: "postings", salary_only: true}
hiring:
  - {id: "h", role: "web", fact: "Synthetic fact é.", source: "https://example.com/h", noted: 2026-11-01}
"#;

#[test]
fn market_reads_like_python() {
    let home = setup(&[(".plaintext", ""), ("jobs/market.yaml", MARKET)]);
    for args in [
        &["jobs", "market"][..],
        &["jobs", "market", "--json"],
        &["jobs", "market", "--show"],
        &["jobs", "market", "--role", "AI Engineer", "--city=toronto"],
        &["jobs", "market", "--level", "staff", "--json"],
        &["jobs", "market", "--city", "nowhere"],
    ] {
        oracle::job_case(&home, args, true, "jobs.market");
    }
    let mut owner = setup(&[(".plaintext", ""), ("jobs/market.yaml", MARKET)]);
    with_env(&mut owner, "CAREERBREW_READER", "cashcast");
    oracle::job_case(
        &owner,
        &["jobs", "market", "--json", "--show"],
        true,
        "jobs.market",
    );
}

#[test]
fn market_refuses_a_file_it_cannot_use() {
    for text in [
        "pay: [\n",
        "- 1\n",
        "canary: 1\n",
        "pay: canary\n",
        "pay: [canary]\n",
        "pay: [{id: canary}]\n",
        "postings: [{id: a, city: b, role: c, level: d, currency: e, low: true, high: 2}]\n",
    ] {
        let home = setup(&[(".plaintext", ""), ("jobs/market.yaml", "")]);
        std::fs::write(home.data.join("jobs/market.yaml"), text).unwrap();
        // `observe` restores the empty file that `setup` wrote.
        let result = observe_current(&home, &["jobs", "market"], &Side::Native);
        assert_eq!(result.code, Some(2), "{text}");
        assert!(result.stdout.contains("jobs/market.yaml"), "{text}");
        assert!(!result.stdout.contains("canary"), "{text}");
    }
}

/// A web run is captured: a page server is refused, and both streams keep
/// their order.
#[test]
fn ops_run_from_the_web_refuses_a_page_server() {
    let mut h = setup(&[("checkout/package.json", "{}")]);
    with_env(&mut h, "CAREERBREW_NATIVE_VIA", "ui");
    fake_tools(
        &mut h,
        &[("npm", "echo one; echo two >&2; echo three; exit 3")],
    );
    for script in ["serve:dashboard", "ui", "capture:server"] {
        let result = observe(&h, &["ops", "run", script], &Side::Native);
        assert_eq!(result.code, Some(2), "{}", result.stdout);
        assert!(
            result.stdout.contains("serves a page until you stop it")
                && result
                    .stdout
                    .contains(&format!("careerbrew ops run {script}` in a terminal")),
            "{}",
            result.stdout
        );
        assert!(!result.stdout.contains("one"), "npm started");
    }
    let result = observe(&h, &["ops", "run", "scan"], &Side::Native);
    assert_eq!(result.code, Some(3), "{}", result.stdout);
    assert_eq!(result.stdout, "one\ntwo\nthree\n");
}
