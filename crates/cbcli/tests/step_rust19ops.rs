//! Personal job commands use synthetic checkouts and no live services.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use careerbrew_vault::canon::Canon;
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
    // A live lookup with no token is answered natively (`step_jobs_levels`).
    let mut live_home = setup(&[]);
    // No machine secret store and no real server.
    fake_tools(&mut live_home, &[("security", "exit 44")]);
    with_env(
        &mut live_home,
        "CAREERBREW_LEVELS_URL",
        "http://127.0.0.1:9/",
    );
    let live = observe(&live_home, &["jobs", "levels", "demo"], &Side::Native);
    assert_eq!(live.code, Some(1), "{}", live.stdout);
    assert!(live.stdout.contains("careerbrew secret set levels-fyi"));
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

// Intentional difference: npm progress stays outside the JSON reply.
#[test]
fn install_json_separates_progress() {
    let pin = include_str!("../../../config/career-ops.yaml")
        .lines()
        .find_map(|s| s.strip_prefix("commit: "))
        .unwrap();
    let mut h = setup(&[
        ("checkout/package.json", "{}"),
        ("checkout/.git/HEAD", "ref: refs/heads/main"),
        ("sensitive-terms.txt", "PROJECTZEBRA\n"),
    ]);
    fake_tools(
        &mut h,
        &[
            ("git", &format!("echo {pin}")),
            ("npm", "echo 'up to date in 1s PROJECTZEBRA'"),
        ],
    );
    let result = native_command(&h, &["ops", "install", "--json"])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    let value: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(value["installed"], true);
    let progress = String::from_utf8(result.stderr).unwrap();
    assert!(progress.contains("up to date in 1s [REDACTED]"));
    assert!(!progress.contains("PROJECTZEBRA"));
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

/// A web install shows what `git` and `npm` print, without the sensitive
/// terms, as `test_web_install_shows_child_output_on_failure` does.
#[test]
fn a_web_install_redacts_what_git_and_npm_print() {
    for (fetch, failed, said) in [
        (
            "echo 'upstream unavailable' >&2; exit 1",
            "git fetch",
            "upstream unavailable",
        ),
        ("exit 0", "npm install", "unsupported engine"),
    ] {
        let mut h = setup(&[("sensitive-terms.txt", "PROJECTZEBRA\n")]);
        with_env(&mut h, "CAREERBREW_NATIVE_VIA", "ui");
        let pin = include_str!("../../../config/career-ops.yaml")
            .lines()
            .find_map(|s| s.strip_prefix("commit: "))
            .unwrap();
        let git = format!(
            r#"case "$3" in
            init) echo "starting checkout PROJECTZEBRA" ;;
            fetch) {fetch} ;;
            rev-parse) echo {pin} ;;
            esac"#
        );
        let npm = "echo 'installing PROJECTZEBRA'; echo 'unsupported engine' >&2; exit 1";
        fake_tools(&mut h, &[("git", &git), ("npm", npm)]);
        let result = observe(&h, &["ops", "install"], &Side::Native);
        let out = &result.stdout;
        assert_eq!(result.code, Some(2), "{out}");
        assert!(
            out.contains(&format!("{failed} failed with exit 1")),
            "{out}"
        );
        assert_eq!(out.matches(said).count(), 1, "{out}");
        assert!(out.contains("starting checkout [REDACTED]"), "{out}");
        assert!(!out.contains("PROJECTZEBRA"), "{out}");
        assert_eq!(out.contains("installing"), failed == "npm install", "{out}");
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
        if id == "ops-zone-name" {
            assert_refused_unwritten(&home, &["ops", "status"], id);
            continue;
        }
        restore(&home);
        assert_damage(&home,&["ops","status"],"error: settings.yaml, line 1: timezone must be an IANA time zone such as Europe/Berlin (fix: careerbrew config set timezone Europe/Berlin). Nothing was changed.");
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

/// The made-up home with one saved report that the web tests use.
fn filled_home() -> Home {
    filled_home_with(&[])
}

fn filled_home_with(extra: &[(&'static str, &'static str)]) -> Home {
    let text = include_str!("../../web/tests/fixtures/profession.json");
    let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
    let mut files: Vec<(&'static str, &'static str)> = fixture["homes"]["filled"]["files"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(name, body)| {
            (
                &*name.clone().leak(),
                &*body.as_str().unwrap().to_owned().leak(),
            )
        })
        .collect();
    files.extend_from_slice(extra);
    setup(files.leak())
}

#[test]
fn profession_reads_and_labels_like_python() {
    let home = filled_home();
    for args in [
        &["jobs", "profession"][..],
        &["jobs", "profession", "--json"],
        &["jobs", "profession", "label"],
        &["jobs", "profession", "label", "--rule", "education"],
        &["jobs", "profession", "label", "--rule", "pay"],
        &["jobs", "profession", "--report", "canary"],
        &[
            "jobs",
            "profession",
            "label",
            "--rule",
            "canary",
            "--labels",
            "r",
        ],
        &[
            "jobs",
            "profession",
            "label",
            "--rule",
            "education",
            "--labels",
            "x",
        ],
    ] {
        oracle::job_case(&home, args, true, "jobs.profession");
    }
}

// Intentional difference: JSON confirms saved keys without echoing values.
#[test]
fn profession_set_json_confirms_keys() {
    let home = setup(&[(".plaintext", "")]);
    let result = observe(
        &home,
        &[
            "jobs",
            "profession",
            "set",
            "--set",
            "currency=CAD",
            "--json",
        ],
        &Side::Native,
    );
    assert_eq!(result.code, Some(0));
    let value: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(value, serde_json::json!({"saved":["currency"]}));
    assert!(
        std::fs::read_to_string(home.data.join("jobs/profession.yaml"))
            .unwrap()
            .contains("CAD")
    );
}

#[test]
fn profession_sets_your_inputs_like_python() {
    let home = setup(&[
        (".plaintext", ""),
        ("jobs/profession.yaml", "weeks: 20.0\n"),
    ]);
    for args in [
        &["jobs", "profession"][..],
        &["jobs", "profession", "set"],
        &["jobs", "profession", "set", "--set", "education=Master"],
        &["jobs", "profession", "set", "--set", "weeks= 1_0 "],
        &[
            "jobs",
            "profession",
            "set",
            "--set",
            "currency=cad",
            "--set",
            "weeks=",
        ],
        &[
            "jobs",
            "profession",
            "set",
            "--set",
            "country=us",
            "--set",
            "color=1",
        ],
        &["jobs", "profession", "set", "--set", "weeks=canary"],
        &["jobs", "profession", "set", "--set", "weeks=nan"],
        &["jobs", "profession", "set", "--set", "place=moon"],
        &["jobs", "profession", "set", "--set", "currency=dollar"],
        &[
            "jobs",
            "profession",
            "check",
            "--from",
            "a",
            "--to",
            "b",
            "--country",
            "XX",
        ],
        &["jobs", "profession", "check", "--to", "b"],
    ] {
        oracle::job_case(&home, args, true, "jobs.profession");
    }
}

/// The run page links each company, as `report._cell` does.
#[test]
fn profession_page_links_companies() {
    let home = filled_home();
    let result = observe(&home, &["jobs", "profession"], &Side::Native);
    assert_eq!(result.code, Some(0), "{}", result.stdout);
    let page = std::fs::read_to_string(home.data.join("out/reports/latest.html")).unwrap();
    assert!(
        page.contains("target=\"_blank\" rel=\"noopener\">"),
        "{page}"
    );
    assert!(page.contains("Sample for education:"), "{page}");
}

/// The native writers lock these files, and Python's do not. An empty lock is
/// part of the home, so both sides list it.
const LOCKS: [(&str, &str); 2] = [
    ("jobs/.profession.yaml.lock", ""),
    ("jobs/profession/.reports.lock", ""),
];

/// A home whose public sources are cached, so a `check` reads nothing from
/// the network. `extra` is added to it.
fn cached_home(extra: &[(&'static str, &'static str)]) -> Home {
    let pin = include_str!("../../../config/career-ops.yaml");
    let commit = pin
        .lines()
        .find_map(|line| line.strip_prefix("commit: "))
        .unwrap();
    let text = |value: &str| Canon::Str(value.to_owned());
    let request = serde_json::json!({"entries": [], "phrases": ["développeur IA"], "hn_months": 1});
    let posting = serde_json::json!({"source": "greenhouse", "company": "Société Exemple",
        "title": "Développeur IA", "url": "https://example.com/1", "location": "New York, NY",
        "text": "Bachelor's degree required. $150,000 - $180,000 per year."});
    let reply = serde_json::json!({"boards": [{"name": "exemple", "provider": "greenhouse",
        "read": 1, "error": ""}], "postings": [posting], "hn": []});
    let empty = serde_json::json!({});
    let caches = [
        (
            vec![
                text("profession-onet"),
                text("https://www.onetcenter.org/dl_files/database/db_31_1_csv/"),
                Canon::Int(1.into()),
            ],
            &empty,
        ),
        (
            vec![
                text("profession-rates"),
                text("https://www.bankofcanada.ca/valet/observations/group/FX_RATES_DAILY/json?recent=1"),
            ],
            &empty,
        ),
        (
            vec![
                text("profession-postings"),
                text(commit),
                careerbrew_setup::value::to_canon(&request),
            ],
            &reply,
        ),
    ];
    let mut files: Vec<(&'static str, &'static str)> = vec![
        (".plaintext", ""),
        ("checkout/package.json", "{}"),
        (
            "checkout/templates/portals.example.yml",
            "tracked_companies: []\n",
        ),
    ];
    for (key, value) in caches {
        let path = careerbrew_vault::helpers::cache_path(std::path::Path::new(""), &key).unwrap();
        // Written far in the future, so no time to live ends it.
        let body = serde_json::json!({"at": 4_102_444_800.0_f64, "value": value}).to_string();
        files.push((&*path.to_str().unwrap().to_owned().leak(), &*body.leak()));
    }
    files.extend_from_slice(&LOCKS);
    files.extend_from_slice(extra);
    setup(files.leak())
}

const CHECK: [&str; 11] = [
    "jobs",
    "profession",
    "check",
    "--from",
    "développeur",
    "--to",
    "AI engineer",
    "--country",
    "US",
    "--meaning",
    "Ingénieur IA=développeur IA",
];

/// A saved report and a saved label have Python's bytes.
#[test]
fn profession_saves_like_python() {
    let mut home = cached_home(&[]);
    // Intentional difference from Python (#1289). Check the new source line
    // separately, then compare the remaining bytes with the recording.
    let source = "You follow no boards. The example list (portals.example.yml) has 0 boards, so counts are a lower bound.";
    home.aliases.push((format!("{source}\n"), ""));
    home.aliases.push((source.into(), "Company job boards"));
    // Intentional difference from Python (#3348). An unchecked sample needs
    // labels first. Restore only that sentence in the three saved copies.
    oracle::job_case_undone(&home, &CHECK, true, "jobs.profession", &[], &|result| {
        let current = "Label the sample rows before choosing openings.";
        let recorded = "Apply to the three newest openings in the sample and log each one.";
        for path in [
            "jobs/profession/2026-11-20-1b51c5ee.json",
            "out/reports/latest.html",
            "out/reports/profession-switch-20261120-090000.html",
        ] {
            let text = std::fs::read_to_string(home.data.join(path)).unwrap();
            assert_eq!(text.matches(current).count(), 1, "{path}");
            let text = portable(text, &home.aliases);
            let observed = file_line(path, text.as_bytes());
            let entry = result
                .files
                .iter_mut()
                .find(|line| **line == observed)
                .unwrap();
            *entry = file_line(path, text.replace(current, recorded).as_bytes());
        }
    });
    let home = filled_home_with(&LOCKS);
    let args = [
        "jobs",
        "profession",
        "label",
        "--rule",
        "pay",
        "--labels",
        "rrrw-",
    ];
    oracle::job_case(&home, &args, true, "jobs.profession");
}

/// Python refuses an empty country and an empty place.
#[test]
fn profession_refuses_an_empty_place_like_python() {
    let home = cached_home(&[]);
    for flag in ["--country", "--place"] {
        let args = [
            "jobs",
            "profession",
            "check",
            "--from",
            "tester",
            "--to",
            "analyst",
            flag,
            "",
        ];
        oracle::job_case(&home, &args, true, "jobs.profession");
    }
}

/// What Rust cannot finish goes to Python before the first write: a saved
/// report that does not load, and a number with digits of another script.
#[test]
fn profession_hands_over_before_a_write() {
    for extra in [
        ("jobs/profession/2025-01-01-deadbeef.json", "{"),
        (
            "jobs/profession/2025-01-01-deadbeef.json",
            "{\"at\": \"2025-01-01T00:00:00+00:00\"}",
        ),
    ] {
        let home = cached_home(vec![extra].leak());
        oracle::job_case(&home, &CHECK, false, "jobs.profession");
    }
    let home = setup(&[(".plaintext", "")]);
    let args = [
        "jobs",
        "profession",
        "set",
        "--set",
        "weeks=3",
        "--set",
        "weeks=\u{661}\u{662}",
    ];
    oracle::job_case(&home, &args, false, "jobs.profession");
}

/// One home for each thing Python reads in its own way: a `check` hands each
/// to Python and leaves every file as it was.
#[test]
fn profession_hands_over_odd_files() {
    for extra in [
        // An older saved report that only the reader of the pages takes.
        (
            "jobs/profession/2025-01-01-deadbeef.json",
            older_report_without_rates(),
        ),
        // A private input file with another type.
        ("jobs/chosen.json", "[1]"),
        ("profile.yaml", "skills: Python\n"),
        ("jobs/preferences-2027.yaml", "current_pay_cad_year: .nan\n"),
        ("jobs/search.json", "{\"hours_per_week\": \"1_0\"}"),
        ("jobs/profession.yaml", "weeks: \"5\"\n"),
    ] {
        let home = cached_home(vec![extra].leak());
        hands_over(&home, extra.0);
    }
    // A cache entry that no read wrote.
    let key = [
        Canon::Str("profession-rates".into()),
        Canon::Str(
            "https://www.bankofcanada.ca/valet/observations/group/FX_RATES_DAILY/json?recent=1"
                .into(),
        ),
    ];
    let path = careerbrew_vault::helpers::cache_path(std::path::Path::new(""), &key).unwrap();
    let path: &'static str = path.to_str().unwrap().to_owned().leak();
    hands_over(&cached_home(vec![(path, "[]")].leak()), "cache");
}

/// The saved report of the filled home with `"rates": null`, which Python
/// saves over and the reader of the pages does not take.
fn older_report_without_rates() -> &'static str {
    let text = include_str!("../../web/tests/fixtures/profession.json");
    let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
    let files = fixture["homes"]["filled"]["files"].as_object().unwrap();
    let (_, body) = files
        .iter()
        .find(|(name, _)| name.starts_with("jobs/profession/") && name.ends_with(".json"))
        .unwrap();
    let mut report: serde_json::Value = serde_json::from_str(body.as_str().unwrap()).unwrap();
    report["rates"] = serde_json::Value::Null;
    report.to_string().leak()
}

/// The check exits 64, and no report is written.
#[track_caller]
fn hands_over(home: &Home, what: &str) {
    let reports = || {
        std::fs::read_dir(home.data.join("jobs/profession")).map_or(0, |entries| entries.count())
    };
    let before = reports();
    let result = observe(home, &CHECK, &Side::Native);
    assert_eq!(result.code, Some(64), "{what}: {}", result.stdout);
    assert_eq!(reports(), before, "{what}");
}

/// Python names the missing checkout and saves nothing.
#[test]
fn profession_check_names_a_missing_career_ops() {
    let mut home = setup(&[(".plaintext", "")]);
    with_env(&mut home, "CAREERBREW_CAREER_OPS_DIR", "/nonexistent");
    let args = [
        "jobs",
        "profession",
        "check",
        "--from",
        "tester",
        "--to",
        "analyst",
    ];
    let result = observe(&home, &args, &Side::Native);
    assert_eq!(result.code, Some(2), "{}", result.stdout);
    assert!(
        result.stdout.contains("career-ops is not installed"),
        "{}",
        result.stdout
    );
    assert!(!home.data.join("jobs/profession").exists());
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
