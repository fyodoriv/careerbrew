//! rust-19 native handlers: parity with the Python CLI in synthetic homes
//! for "jobs.strategy", "jobs.log", "jobs.choose", "jobs.unchoose", "prep.story",
//! "interview", "interview-patterns", "research.stale",
//! "jobs.interview-gaps" and "prep.check".
#[path = "common/before_3344.rs"]
mod before_3344;
#[path = "common/before_784.rs"]
mod before_784;
mod common;
#[path = "common/oracle.rs"]
#[allow(dead_code)]
mod oracle;
#[path = "common/seed.rs"]
mod seed;
fn prepare_setup(setup: &Setup) -> Home {
    // The native configuration writer refuses sealed writes. Restore the
    // pinned timezone setup with the fresh home key before logging a stage.
    let mut h = if matches!(setup.cli, [["config", "set", "timezone", _]]) {
        seed::prepare_setup(setup)
    } else {
        oracle::prepare_setup(setup)
    };
    native_checkout(&mut h);
    h
}

fn job_control(home: &Home, args: &[&str]) -> Observed {
    let key = oracle::next_case();
    let inputs = careerbrew_day::sha256_hex(&serde_json::json!(args).to_string());
    let saved = oracle::answer(&key, oracle::start(home, args), || {
        let value = oracle::job_output(common::observe(home, args, &Side::Python));
        serde_json::json!({"inputs":inputs,"control":oracle::result(&value)})
    });
    assert_eq!(saved["inputs"], inputs);
    oracle::observed(saved["control"].clone())
}

use common::*;

/// One clock for every test in this binary (the variable is process-wide).
const NOW: &str = "2026-11-20T23:30:00-05:00";

fn same(home: &Home, args: &[&str], label: &str) {
    if args.first() == Some(&"interview") {
        shorter(home, args, label, &|got| {
            if got.code == Some(0) {
                before_784::sourced(home, got);
            }
        });
    } else if args.starts_with(&["jobs", "strategy"]) {
        oracle::job_case_undone(home, args, true, label, &[], &|got| {
            got.stdout = before_3344::recorded(&got.stdout, label);
            before_3344::files(home, &mut got.files, label);
            if label == "target" {
                for event in &mut got.events {
                    *event = event.replace("tier\": \"practice\"", "tier\": \"target\"");
                }
            }
        });
    } else {
        oracle::job_case(home, args, true, label);
    }
}

fn refused(home: &Home, args: &[&str], label: &str) {
    oracle::job_case(home, args, false, label);
}

/// The records hold the hint as it was before the importer moved to xtask.
/// The second pair is the same hint after a term hides "research".
const RENAMED_IMPORTER: &[(&str, &str)] = &[
    ("cargo xtask import-research", "scripts/import-research.py"),
    (
        "cargo xtask import-[REDACTED]",
        "scripts/import-[REDACTED].py",
    ),
];

fn stale_same(home: &Home, args: &[&str], label: &str) {
    oracle::job_case_renamed(home, args, true, label, RENAMED_IMPORTER);
}

/// Intentional difference (#784): `undo` takes the shorter loop out of the answer.
fn shorter(home: &Home, args: &[&str], label: &str, undo: &dyn Fn(&mut Observed)) {
    oracle::job_case_undone(home, args, true, label, &[], undo);
}

/// `interview` of a company with no sourced loop.
fn default_guide(home: &Home, args: &[&str], label: &str, terms: &str) {
    let show = args.contains(&"--show");
    shorter(home, args, label, &|got| {
        before_784::guide(home, show, terms, got)
    });
}

/// `prep check` of a company with no sourced loop.
fn default_prep(home: &Home, args: &[&str], label: &str, terms: &str) {
    shorter(home, args, label, &|got| {
        before_784::prep(home, terms, None, got)
    });
}

/// A damaged search file: the native binary refuses it itself.
fn stops(home: &Home, args: &[&str]) {
    let got = observe(home, args, &Side::Native);
    assert_eq!(got.code, Some(2), "{args:?}");
    assert!(got.stdout.is_empty() && got.events.is_empty(), "{args:?}");
}

/// A corporate home. `machine set corporate` refuses while job-hunt data is
/// present, so it holds none.
fn corporate(id: &'static str) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[&["machine", "set", "corporate"]],
        files: &[],
    })
}

#[test]
fn jobs_log_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "log",
        cli: &[],
        files: &[],
    });
    same(
        &home,
        &["jobs", "log", "Synthetic Co", "practice", "applied"],
        "jobs.log first",
    );
    let encrypted = prepare_setup(&Setup {
        id: "log-encrypted",
        cli: &[
            &["machine", "set", "personal"],
            &["data", "encrypt"],
            &["jobs", "log", "Example Org", "target", "screen"],
        ],
        files: &[],
    });
    same(
        &encrypted,
        &["jobs", "log", "Example Org", "target", "onsite"],
        "jobs.log encrypted",
    );
    same(
        &home,
        &["jobs", "log", "Synthetic Co", "practice", "lunch"],
        "jobs.log bad stage",
    );
    // Issue 722: a stage logged late keeps the day it happened (local noon, in UTC).
    same(
        &home,
        &[
            "jobs",
            "log",
            "Synthetic Co",
            "practice",
            "screen",
            "--date",
            "2026-11-16",
        ],
        "jobs.log past date",
    );
    let zoned = prepare_setup(&Setup {
        id: "log-zoned",
        cli: &[&["config", "set", "timezone", "Pacific/Kiritimati"]],
        files: &[],
    });
    same(
        &zoned,
        &[
            "jobs",
            "log",
            "Synthetic Co",
            "practice",
            "screen",
            "--date",
            "2026-11-16",
        ],
        "jobs.log past date in a far zone",
    );
    same(
        &home,
        &[
            "jobs",
            "log",
            "Synthetic Co",
            "practice",
            "onsite",
            "--date",
            "2026-11-20",
        ],
        "jobs.log today's date",
    );
    same(
        &home,
        &[
            "jobs",
            "log",
            "Synthetic Co",
            "practice",
            "offer",
            "--date",
            "2026-11-21",
        ],
        "jobs.log future date",
    );
    same(
        &home,
        &[
            "jobs",
            "log",
            "Synthetic Co",
            "practice",
            "offer",
            "--date",
            "2026-02-30",
        ],
        "jobs.log bad date",
    );
    same(
        &home,
        &[
            "jobs",
            "log",
            "Synthetic Co",
            "practice",
            "offer",
            "--date",
            "2026-W47-3",
        ],
        "jobs.log week date",
    );
    same(
        &home,
        &[
            "jobs",
            "log",
            "Synthetic Co",
            "practice",
            "offer",
            "--date",
            "20261118",
        ],
        "jobs.log compact date",
    );
    same(
        &home,
        &[
            "jobs",
            "log",
            "Synthetic Co",
            "practice",
            "offer",
            "--date",
            "yesterday",
        ],
        "jobs.log a word for a date",
    );
    same(
        &corporate("log-corporate"),
        &["jobs", "log", "Synthetic Co", "practice", "applied"],
        "jobs.log corporate",
    );
}

#[test]
fn prep_story_matches_python() {
    strict(NOW);
    let empty = prepare_setup(&Setup {
        id: "story-empty",
        cli: &[],
        files: &[],
    });
    same(
        &empty,
        &[
            "prep",
            "story",
            "Shipped synthetic thing",
            "--competencies",
            " Design,,DESIGN , delivery, ",
        ],
        "prep.story first",
    );
    same(
        &empty,
        &[
            "prep",
            "story",
            "Led a synthetic launch",
            "--situation",
            "A synthetic team",
            "--result",
            "It shipped",
        ],
        "prep.story fields",
    );
    let encrypted = prepare_setup(&Setup {
        id: "story-encrypted",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: &[],
    });
    same(
        &encrypted,
        &["prep", "story", "Synthetic story"],
        "prep.story encrypted",
    );
    for args in [
        &["prep", "story", "Synthetic: with a colon"][..],
        &["prep", "story", ""],
        &[
            "prep",
            "story",
            "Synthetic tri\u{e9} story that is long enough to make the YAML writer fold the line in two places or more",
            "--competencies",
            "Leadership, two words,LEADERSHIP",
            "--situation",
            "first\nsecond",
            "--action",
            "yes",
            "--result",
            "2027",
        ],
    ] {
        same(&empty, args, "prep.story quoted text");
    }
    let banked = prepare_setup(&Setup {
        id: "story-banked",
        cli: &[&["prep", "story", "First: synthetic story"]],
        files: &[],
    });
    same(
        &banked,
        &["prep", "story", "Second synthetic story"],
        "prep.story second story",
    );
    same(
        &corporate("story-corporate"),
        &["prep", "story", "Synthetic story"],
        "prep.story corporate",
    );
}

/// Negative control: logging different stages writes different files, so
/// the comparison sees a planted difference.
#[test]
fn the_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "control",
        cli: &[],
        files: &[],
    });
    let a = observe(
        &home,
        &["jobs", "log", "Synthetic Co", "practice", "applied"],
        &Side::Native,
    );
    let b = job_control(
        &home,
        &["jobs", "log", "Synthetic Co", "practice", "screen"],
    );
    assert_eq!(a.code, Some(0));
    assert!(a.stdout.starts_with("logged practice applied"));
    assert_ne!(oracle::job_output(a), b);
}

/// A plan whose tiers name a sourced company twice (in two cases) and two
/// companies with no sourced loop.
const PLAN: (&str, &str) = (
    "jobs/strategy.json",
    "{\"tiers\": {\"dream\": [{\"company\": \"Stripe\", \"want\": 80.5}], \"target\": [{\"company\": \"Synthetic Co\", \"want\": 72}, {\"company\": \"stripe\"}], \"practice\": [{\"company\": \"Example Org\", \"want\": 61.0}]}}",
);

/// A plan naming a company Python casefolds differently from ASCII.
const ODD_PLAN: (&str, &str) = (
    "jobs/strategy.json",
    "{\"tiers\": {\"dream\": [{\"company\": \"Synth\\u00e9tique\", \"want\": 70}]}}",
);

#[test]
fn corporate_interview_flags_keep_the_personal_machine_refusal() {
    strict(NOW);
    let home = corporate("interview-switches");
    let run = |flags: &[&str]| {
        native_command(&home, &["interview", "sample"])
            .args(flags)
            .output()
            .unwrap()
    };
    let plain = run(&[]);
    assert_eq!(plain.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&plain.stdout).contains("personal machine"));
    for flags in [
        &["--show"][..],
        &["--no-sources"],
        &["--show", "--no-sources"],
    ] {
        assert_eq!(run(flags), plain, "{flags:?}");
    }
}

#[test]
fn interview_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "interview",
        cli: &[],
        files: &[],
    });
    same(&home, &["interview", "Stripe"], "interview known");
    same(
        &home,
        &["interview", "gitlab", "--show"],
        "interview known show",
    );
    same(
        &home,
        &["interview", "Stripe", "--show", "--no-sources"],
        "interview known no sources",
    );
    default_guide(&home, &["interview", "Acme Co!"], "interview unknown", "");
    default_guide(
        &home,
        &["interview", "Synthetic Co", "--level", "2", "--show"],
        "interview unknown junior",
        "",
    );
    let encrypted = prepare_setup(&Setup {
        id: "interview-encrypted",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: &[],
    });
    same(&encrypted, &["interview", "Datadog"], "interview encrypted");
    same(&home, &["interview", ""], "interview empty name");
    default_guide(
        &home,
        &["interview", "Caf\u{e9}"],
        "interview non-ASCII name",
        "",
    );
    // Python casefolds the file name: a sharp s becomes "ss".
    default_guide(
        &home,
        &["interview", " Z\u{fc}rich Stra\u{df}e GmbH ", "--show"],
        "interview casefolded name",
        "",
    );
    same(
        &corporate("interview-corporate"),
        &["interview", "Stripe"],
        "interview corporate",
    );
}

#[test]
fn interview_patterns_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "patterns",
        cli: &[],
        files: &[],
    });
    let args = ["interview-patterns"];
    shorter(&home, &args, "interview-patterns text", &|got| {
        before_784::patterns(false, got)
    });
    let args = ["interview-patterns", "--json"];
    shorter(&home, &args, "interview-patterns json", &|got| {
        before_784::patterns(true, got)
    });
    same(
        &corporate("patterns-corporate"),
        &["interview-patterns"],
        "interview-patterns corporate",
    );
}

#[test]
fn research_stale_matches_python() {
    strict(NOW);
    let empty = prepare_setup(&Setup {
        id: "stale",
        cli: &[],
        files: &[],
    });
    stale_same(&empty, &["research", "stale"], "research.stale none due");
    stale_same(
        &empty,
        &["research", "stale", "--days", "10", "--top", "3"],
        "research.stale due",
    );
    let text = native(&empty, &["research", "stale", "--days", "10", "--top", "3"]);
    assert!(
        text.ends_with("skill, then rerun cargo xtask import-research\n"),
        "{text}"
    );
    stale_same(
        &empty,
        &["research", "stale", "--days", "10", "--top", "0"],
        "research.stale top 0",
    );
    let planned = prepare_setup(&Setup {
        id: "stale-plan",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: &[PLAN],
    });
    stale_same(
        &planned,
        &["research", "stale", "--days", "30"],
        "research.stale pipeline first",
    );
    let odd = prepare_setup(&Setup {
        id: "stale-odd",
        cli: &[],
        files: &[ODD_PLAN],
    });
    stale_same(
        &odd,
        &["research", "stale", "--days", "10"],
        "research.stale non-ASCII pipeline",
    );
}

#[test]
fn jobs_interview_gaps_matches_python() {
    strict(NOW);
    let planned = prepare_setup(&Setup {
        id: "gaps",
        cli: &[],
        files: &[PLAN],
    });
    same(
        &planned,
        &["jobs", "interview-gaps"],
        "jobs.interview-gaps plan",
    );
    let encrypted = prepare_setup(&Setup {
        id: "gaps-encrypted",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: &[PLAN],
    });
    same(
        &encrypted,
        &["jobs", "interview-gaps", "--top", "1"],
        "jobs.interview-gaps encrypted",
    );
    let empty = prepare_setup(&Setup {
        id: "gaps-empty",
        cli: &[],
        files: &[],
    });
    same(
        &empty,
        &["jobs", "interview-gaps"],
        "jobs.interview-gaps nothing scored",
    );
    // An empty plan names the best scored career-ops reports.
    let scored = prepare_setup(&Setup {
        id: "gaps-scored",
        cli: &[],
        files: &[
            (
                "career-ops/reports/2-synthetic.md",
                "# Evaluation: Synthetic Co \u{2014} Engineer\n\n**Score:** 3.6/5\n",
            ),
            (
                "career-ops/reports/10-example.md",
                "# Evaluation: Example Org \u{2014} Engineer\n\n**Score:** 4.5/5\n",
            ),
            (
                "career-ops/reports/11-unscored.md",
                "# Evaluation: Unscored Co \u{2014} Engineer\n",
            ),
            (
                "career-ops/reports/1-stripe.md",
                "# Evaluation: Stripe \u{2014} Engineer\n\n**Score:** 3.6/5\n",
            ),
        ],
    });
    same(
        &scored,
        &["jobs", "interview-gaps"],
        "jobs.interview-gaps scored",
    );
    same(
        &scored,
        &["jobs", "interview-gaps", "--top", "1"],
        "jobs.interview-gaps top scored",
    );
    same(
        &scored,
        &["jobs", "interview-gaps", "--top=-1"],
        "jobs.interview-gaps negative top, joined",
    );
    // The only scored company already has a sourced loop.
    let sourced = prepare_setup(&Setup {
        id: "gaps-scored-sourced",
        cli: &[],
        files: &[(
            "career-ops/reports/1-stripe.md",
            "# Evaluation: Stripe \u{2014} Engineer\n\n**Score:** 3.6/5\n",
        )],
    });
    same(
        &sourced,
        &["jobs", "interview-gaps"],
        "jobs.interview-gaps scored and sourced",
    );
    same(
        &scored,
        &["jobs", "interview-gaps", "--top", "-1"],
        "jobs.interview-gaps negative top",
    );
    let odd = prepare_setup(&Setup {
        id: "gaps-odd",
        cli: &[],
        files: &[ODD_PLAN],
    });
    same(
        &odd,
        &["jobs", "interview-gaps"],
        "jobs.interview-gaps non-ASCII company",
    );
    same(
        &corporate("gaps-corporate"),
        &["jobs", "interview-gaps"],
        "jobs.interview-gaps corporate",
    );
}

/// Negative control: two companies print different guides, so the
/// comparison sees a planted difference.
#[test]
fn the_interview_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "interview-control",
        cli: &[],
        files: &[],
    });
    let a = observe(&home, &["interview", "Stripe", "--show"], &Side::Native);
    let b = job_control(&home, &["interview", "Google", "--show"]);
    assert_eq!(a.code, Some(0));
    assert!(a.stdout.starts_with("# Interview loop: Stripe\n"));
    assert_ne!(oracle::job_output(a), b);
}

const PLAINTEXT: (&str, &str) = (".plaintext", "");

const STORIES: (&str, &str) = (
    "prep/stories.yaml",
    "stories:\n- id: s01\n  title: Synthetic launch\n  competencies: [impact, ' Impact ', ownership, ' ']\n  situation: A synthetic launch\n  action: Led the launch\n  result: It shipped\n- id: s02\n  title: Synthetic conflict\n  competencies: [conflict]\n",
);

const STALE: (&str, &str) = (
    "prep/stale.json",
    "{\"stripe\": {\"company\": \"Stripe\", \"reason\": \"loop changed\", \"at\": \"2026-11-01\"}}",
);

#[test]
fn prep_reuses_saved_answers_after_the_reread_is_confirmed() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "prep-reread-replay",
        cli: &[],
        files: &[
            PLAINTEXT,
            (
                "prep/stale.json",
                r#"{"synthetic":{"company":"Synthetic","reason":"loop changed","at":"2026-11-01"}}"#,
            ),
        ],
    });
    let run = |args: &[&str]| {
        let got = observe_current(&home, args, &Side::Native);
        assert_eq!(got.code, Some(0), "{got:?}");
        serde_json::from_str::<serde_json::Value>(&got.stdout).unwrap()
    };
    let present = |report: &serde_json::Value, id: &str| {
        report["gaps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|gap| gap["id"] == id)
    };
    let base = ["prep", "check", "Synthetic", "--json"];
    let first = run(&base);
    assert!(present(&first, "company:changed"), "{first}");
    assert!(present(&first, "logistics"), "{first}");
    run(&[&base[..], &["--yes", "company:changed,logistics"]].concat());
    let replay = run(&base);
    for id in ["company:changed", "logistics"] {
        assert!(!present(&replay, id), "{replay}");
    }
}

const ANSWERS: (&str, &str) = (
    "answers.json",
    "{\"logistics\": true, \"environment\": 1, \"questions\": false}",
);

const TUTOR: (&str, &str) = ("tutor/attempts.jsonl", "");
const DRILLED: (&str, &str) = (
    "tutor/attempts.jsonl",
    "{\"item\": \"beh-conflict-1\", \"score\": 0.9, \"at\": \"2026-09-01T09:00:00+00:00\"}\n",
);
const DRILL_CARDS: (&str, &str) = (
    "tutor/cards.json",
    "{\"beh-conflict-1\": {\"card_id\": 1, \"state\": 2, \"step\": null, \"stability\": 30.0, \"difficulty\": 5.0, \"due\": \"2026-12-01T09:00:00+00:00\", \"last_review\": \"2026-09-01T09:00:00+00:00\"}}",
);

#[test]
fn prep_check_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "prep-check",
        cli: &[],
        files: &[PLAINTEXT, STORIES, ANSWERS],
    });
    same(
        &home,
        &["prep", "check", "Stripe", "--yes", "logistics, questions,,"],
        "prep.check known yes",
    );
    same(
        &home,
        &["prep", "check", "Stripe", "--json"],
        "prep.check json",
    );
    default_prep(
        &home,
        &["prep", "check", "Acme Co!", "--top", "3"],
        "prep.check unknown",
        "",
    );
    let args = [
        "prep",
        "check",
        "Soci\u{e9}t\u{e9} G\u{e9}n\u{e9}rale",
        "--yes",
        "logistics",
    ];
    // One done item of a shorter list scores a little more.
    shorter(&home, &args, "prep.check non-ASCII name", &|got| {
        before_784::prep(&home, "", Some(("0.048", "0.043")), got)
    });
    same(
        &home,
        &[
            "prep",
            "check",
            "Stripe",
            "--yes",
            "zz,logistics,\u{e9}t\u{e9}",
        ],
        "prep.check unknown answers",
    );
    same(
        &home,
        &["prep", "check", "Stripe", "--answers", "./no//such.json"],
        "prep.check missing answers file",
    );
    default_prep(
        &home,
        &["prep", "check", "Acme Co!", "--level", "5", "--json"],
        "prep.check unknown senior",
        "",
    );
    let args = [
        "prep",
        "check",
        "UnknownCo",
        "--yes",
        "logistic,behavioral:readiness",
    ];
    shorter(
        &home,
        &args,
        "prep.check unknown answer",
        &before_784::prep_answers,
    );
    let answers = home.data.join("answers.json");
    same(
        &home,
        &[
            "prep",
            "check",
            "gitlab",
            "--answers",
            answers.to_str().unwrap(),
        ],
        "prep.check answers file",
    );
    let again = prepare_setup(&Setup {
        id: "prep-check-again",
        cli: &[&["prep", "check", "Stripe", "--yes", "logistics"]],
        files: &[PLAINTEXT],
    });
    same(
        &again,
        &["prep", "check", "Stripe", "--yes", "why-company"],
        "prep.check second run",
    );
    same(
        &again,
        &["prep", "check", "Stripe", "--json"],
        "prep.check trend json",
    );
    let stale = prepare_setup(&Setup {
        id: "prep-check-stale",
        cli: &[],
        files: &[PLAINTEXT, STALE],
    });
    same(
        &stale,
        &["prep", "check", "Stripe"],
        "prep.check stale mark",
    );
    same(
        &stale,
        &[
            "prep",
            "check",
            "Stripe",
            "--yes",
            "company:changed",
            "--json",
        ],
        "prep.check stale confirmed",
    );
    let tutor = prepare_setup(&Setup {
        id: "prep-check-tutor",
        cli: &[],
        files: &[PLAINTEXT, TUTOR],
    });
    same(
        &tutor,
        &["prep", "check", "Stripe"],
        "prep.check empty drill history",
    );
    let drilled = prepare_setup(&Setup {
        id: "prep-check-drilled",
        cli: &[],
        files: &[PLAINTEXT, DRILLED, DRILL_CARDS],
    });
    same(
        &drilled,
        &["prep", "check", "Stripe", "--json"],
        "prep.check drill history",
    );
    let linked = prepare_setup(&Setup {
        id: "interview-pro-link",
        cli: &[],
        files: &[
            PLAINTEXT,
            (
                "settings.yaml",
                "pro_data_url: https://example.com/waitlist\n",
            ),
        ],
    });
    same(
        &linked,
        &["interview", "Stripe", "--show"],
        "interview with the Pro data link",
    );
    let sealed = prepare_setup(&Setup {
        id: "prep-check-sealed",
        cli: &[],
        files: &[],
    });
    same(
        &sealed,
        &["prep", "check", "Stripe"],
        "prep.check encrypted",
    );
    same(
        &home,
        &["prep", "check", "Stripe", "--answers", "missing.json"],
        "prep.check missing answers",
    );
    same(&home, &["prep", "check", " "], "prep.check empty name");
    same(
        &corporate("prep-check-corporate"),
        &["prep", "check", "Stripe"],
        "prep.check corporate",
    );
}

#[test]
fn the_prep_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "prep-control",
        cli: &[],
        files: &[PLAINTEXT],
    });
    let a = observe(
        &home,
        &["prep", "check", "Stripe", "--yes", "logistics"],
        &Side::Native,
    );
    let b = job_control(&home, &["prep", "check", "Stripe", "--yes", "questions"]);
    assert_eq!(a.code, Some(0));
    assert!(a.stdout.starts_with("prep for Stripe: "));
    assert_ne!(oracle::job_output(a), b);
}

/// Synthetic career-ops reports: two with a company heading (the second
/// with the ` -- ` separator of the fr template), one without, and a file
/// with no report number.
const REPORTS: &[(&str, &str)] = &[
    (
        "career-ops/reports/007-synthetic-co.md",
        "# Evaluation: Synthetic Co — Staff Engineer\n\n**Score:** 4.2/5\n**URL:** https://jobs.example.com/7\n",
    ),
    (
        "career-ops/reports/012-example-org.md",
        "# Évaluation : Example Org -- Platform Lead\n\n**Score:** 3.5/5\n",
    ),
    ("career-ops/reports/013-blank.md", "No heading here.\n"),
    ("career-ops/reports/notes.md", "# Notes — not a report\n"),
];

#[test]
fn jobs_choose_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "choose",
        cli: &[],
        files: REPORTS,
    });
    same(&home, &["jobs", "choose", "7", "dream"], "choose first");
    same(
        &home,
        &["jobs", "choose", "0012", "target"],
        "choose padded",
    );
    same(
        &home,
        &["jobs", "choose", "13", "dream"],
        "choose no heading",
    );
    same(
        &home,
        &["jobs", "choose", "99", "practice"],
        "choose unknown",
    );
    same(
        &home,
        &["jobs", "choose", "#", "practice"],
        "choose empty id",
    );
    let none = prepare_setup(&Setup {
        id: "choose-none",
        cli: &[],
        files: &[],
    });
    same(
        &none,
        &["jobs", "choose", "7", "dream"],
        "choose no reports",
    );
    let picked = prepare_setup(&Setup {
        id: "choose-picked",
        cli: &[
            &["jobs", "choose", "12", "practice"],
            &["jobs", "choose", "7", "target"],
        ],
        files: REPORTS,
    });
    same(&picked, &["jobs", "choose", "012", "dream"], "choose again");
    let encrypted = prepare_setup(&Setup {
        id: "choose-encrypted",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: REPORTS,
    });
    same(
        &encrypted,
        &["jobs", "choose", "7", "dream"],
        "choose encrypted",
    );
    same(&home, &["jobs", "choose", "7'", "dream"], "choose quote");
    let crlf = prepare_setup(&Setup {
        id: "choose-crlf",
        cli: &[],
        files: &[(
            "career-ops/reports/007-synthetic-co.md",
            "# Synthetic Co — Staff Engineer\r\n",
        )],
    });
    same(
        &crlf,
        &["jobs", "choose", "7", "dream"],
        "choose crlf report",
    );
    // Names in any script, in a report, its file name, the tracker and the log.
    let scripts = prepare_setup(&Setup {
        id: "choose-scripts",
        cli: &[&["jobs", "log", "Société Générale Inc.", "practice", "screen"]],
        files: &[
            PLAINTEXT,
            (
                "career-ops/reports/001-société.md",
                "# Société Générale — Lead\n**Score:** 4/5\n",
            ),
            (
                "career-ops/reports/002-a.md",
                "# Zürich Robotics — Ingénieur\n**Score:** 4/5\n",
            ),
            (
                "career-ops/reports/003-a.md",
                "# Alias — Lead\n**Score:** 4/5\n",
            ),
            (
                "career-ops/data/applications.md",
                concat!(
                    "| # | Status | Company | Report | Date |\n",
                    "|---|---|---|---|---|\n",
                    "| 1 | Interview | Страна | [#003] | 2026-11-01 |\n",
                ),
            ),
        ],
    });
    for id in ["1", "2", "3"] {
        same(&scripts, &["jobs", "choose", id, "target"], "choose script");
    }
    stops(
        &prepare_setup(&Setup {
            id: "choose-damaged",
            cli: &[],
            files: &[
                PLAINTEXT,
                ("jobs/applications.jsonl", "not a record\n"),
                (
                    "career-ops/reports/007-a.md",
                    "# Synthetic Co — Lead\n**Score:** 4/5\n",
                ),
            ],
        }),
        &["jobs", "choose", "7", "dream"],
    );
    same(
        &corporate("choose-corporate"),
        &["jobs", "choose", "7", "dream"],
        "choose corporate",
    );
}

#[test]
fn jobs_choose_rejects_unusable_reports_like_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "choose-refusals",
        cli: &[&["jobs", "log", "Synthetic Six", "practice", "screen"]],
        files: &[
            PLAINTEXT,
            ("sensitive-terms.txt", "careerbrew\n"),
            ("jobs/chosen.json", "{\"9\": \"target\"}\n"),
            (
                "career-ops/reports/004-a.md",
                "# Synthetic Four — Lead\n**Score:** N/A\n",
            ),
            ("career-ops/reports/005-a.md", "# Synthetic Five — Lead\n"),
            (
                "career-ops/reports/5-b.md",
                "# Synthetic Other — Lead\n**Score:** 4/5\n",
            ),
            (
                "career-ops/reports/006-a.md",
                "# Synthetic Six — Lead\n**Score:** 4/5\n",
            ),
            (
                "career-ops/reports/007-a.md",
                "# Synthetic Seven — Lead\n**Score:** 6/5\n",
            ),
            (
                "career-ops/reports/008-a.md",
                "# Synthetic Eight — Lead\n**Score:** 0/5\n",
            ),
            (
                "career-ops/reports/010-a.md",
                "# Synthetic Ten — Lead\n**Score:** 5/5\n",
            ),
            (
                "career-ops/data/applications.md",
                concat!(
                    "| # | Status | Company | Report | Date |\n",
                    "|---|---|---|---|---|\n",
                    "| 21 | Interview | Alias | [#008] | 2025-11-20 |\n",
                    "| 22 | Interview | Alias | [#010] | 2025-11-21 |\n",
                ),
            ),
        ],
    });
    let chose = |row: &String| row.contains(r#"event": "jobs.choose""#);
    for (id, reason) in [
        ("004", "report 4 has no score yet"),
        ("5", "005-a.md, 5-b.md share number 5"),
        ("6", "used its interview loop this season"),
        ("7", "report 7 has no score yet"),
        ("10", "used its interview loop this season"),
    ] {
        let args = ["jobs", "choose", id, "dream"];
        same(&home, &args, reason);
        let result = observe(&home, &args, &Side::Native);
        assert_eq!(result.code, Some(1));
        assert!(result.stdout.contains(reason));
        assert!(!result.events.iter().any(chose));
        assert_eq!(
            std::fs::read_to_string(home.data.join("jobs/chosen.json")).unwrap(),
            "{\"9\": \"target\"}\n"
        );
    }
    let allowed = ["jobs", "choose", "8", "target"];
    same(&home, &allowed, "zero score and expired cooldown");
    let result = observe(&home, &allowed, &Side::Native);
    assert_eq!(result.code, Some(0));
    assert!(result.events.iter().any(chose));
}

#[test]
fn jobs_unchoose_matches_python() {
    strict(NOW);
    let picked = prepare_setup(&Setup {
        id: "unchoose",
        cli: &[
            &["jobs", "choose", "12", "practice"],
            &["jobs", "choose", "7", "target"],
        ],
        files: REPORTS,
    });
    same(&picked, &["jobs", "unchoose", "007"], "unchoose padded");
    same(&picked, &["jobs", "unchoose", "5"], "unchoose absent");
    let empty = prepare_setup(&Setup {
        id: "unchoose-empty",
        cli: &[],
        files: &[],
    });
    same(
        &empty,
        &["jobs", "unchoose", "7"],
        "unchoose nothing chosen",
    );
    let falsy = prepare_setup(&Setup {
        id: "unchoose-falsy",
        cli: &[],
        files: &[("jobs/chosen.json", "[]")],
    });
    same(&falsy, &["jobs", "unchoose", "7"], "unchoose empty list");
    let odd = prepare_setup(&Setup {
        id: "unchoose-odd",
        cli: &[],
        files: &[("jobs/chosen.json", "[\"7\"]")],
    });
    stops(&odd, &["jobs", "unchoose", "7"]);
    same(
        &corporate("unchoose-corporate"),
        &["jobs", "unchoose", "7"],
        "unchoose corporate",
    );
}

/// Negative control: choosing two different tiers writes different files,
/// so the comparison sees a planted difference.
#[test]
fn the_choose_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "choose-control",
        cli: &[],
        files: REPORTS,
    });
    let a = observe(&home, &["jobs", "choose", "7", "dream"], &Side::Native);
    let b = job_control(&home, &["jobs", "choose", "7", "target"]);
    assert_eq!(a.code, Some(0));
    assert!(a.stdout.starts_with("chosen: 7 as dream (1 job(s) chosen)"));
    assert_ne!(oracle::job_output(a), b);
}

#[test]
fn jobs_strategy_matches_python() {
    strict(NOW);
    let empty = prepare_setup(&Setup {
        id: "season",
        cli: &[],
        files: &[],
    });
    same(&empty, &["jobs", "strategy"], "jobs.strategy empty");
    same(
        &empty,
        &["jobs", "strategy", "--json"],
        "jobs.strategy empty JSON",
    );
}

#[test]
fn jobs_strategy_reports_and_history() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "season-tracker",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("career-ops/reports/001-a.md", "# Evaluation: Example Tools Inc. — Developer\n**Score:** 4,2 / 5\n"),
            ("career-ops/reports/2-b.md", "# Example Tools -- Lead\n**Score:** **４．７/５**\n"),
            ("career-ops/reports/3-c.md", "# Demo Labs - Analyst\n**Score:** 5/5\n"),
            ("career-ops/reports/4-d.md", "# Closed - Manager\n**URL:** https://example.org/jobs/4\n**Score:** 4.25/5\n"),
            ("career-ops/reports/5-e.md", "# Next - Engineer\n**Score:** 3.75/5\n"),
            ("career-ops/reports/05-f.md", "# Pending - Engineer\n**Score:** 4/50\n"),
            ("career-ops/reports/10-g.md", "# Another - Engineer\n**Score:** 3.75/5\n"),
            ("career-ops/data/liveness-checks.tsv", "http://EXAMPLE.org/jobs/4/\t2026-10-01\texpired\n"),
            ("jobs/chosen.json", r#"{"4":"practice","1":"practice","3":"target","8":"dream","2":"dream"}"#),
            ("career-ops/data/applications.md", "| # | Status | Company | Report | Date |\n|---|---|---|---|---|\n| 11 | Rejected | Alias | [#003] | 2026-10-05 |\n| 12 | Evaluated | Next | [5] | 2026-10-07 |\n"),
            ("career-ops/data/status-log.tsv", "011\t2026-10-01\tApplied\tInterview\n"),
            ("jobs/applications.jsonl", concat!(
                "{\"company\":\"Other\",\"tier\":\"history\",\"origin\":\"notion\",\"stage\":\"rejected\",\"at\":\"2026-09-01\"}\n",
                "{\"company\":\"Other LLC\",\"tier\":\"practice\",\"stage\":\"screen\",\"at\":\"2025-10-01\"}\n",
                "{\"company\":\"Next\",\"tier\":\"practice\",\"stage\":\"offer\",\"at\":\"2024-11-01\"}\n")),
        ]
    });
    same(
        &home,
        &["jobs", "strategy"],
        "jobs.strategy tracker and stale choices",
    );
    same(
        &home,
        &["jobs", "strategy", "--json"],
        "jobs.strategy scores, tiers and rates",
    );
}

#[test]
fn jobs_strategy_core_readiness() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "season-tutor",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "tutor/cards.json",
                r#"{"arrays-two-pointers-1":{"card_id":1,"state":2,"step":null,"stability":6.5,"difficulty":4.2,"due":"2026-11-20T10:00:00+00:00", "last_review":"2026-11-10T10:00:00+00:00"}}"#,
            ),
            (
                "tutor/attempts.jsonl",
                "{\"item\":\"arrays-two-pointers-1\",\"score\":0.8}\n",
            ),
            (
                "career-ops/reports/1-job.md",
                "# Example — Engineer\n**Score:** 4.125/5\n",
            ),
            ("jobs/chosen.json", r#"{"1":"target"}"#),
        ],
    });
    same(
        &home,
        &["jobs", "strategy", "--json"],
        "jobs.strategy nonzero readiness",
    );
}

#[test]
fn jobs_strategy_refuses_before_writing() {
    strict(NOW);
    let args = ["jobs", "strategy"];
    same(&corporate("season-corp"), &args, "jobs.strategy corporate");
}

/// Names in any script, links with a port or a query, a staff target and a
/// saved choice a shell must quote.
#[test]
fn jobs_strategy_ordinary_inputs() {
    strict(NOW);
    const CASES: &[(&str, &[(&str, &str)])] = &[
        (
            "names",
            &[
                (".plaintext", ""),
                ("career-ops/reports/1-a.md", "# Soci\u{e9}t\u{e9} G\u{e9}n\u{e9}rale \u{2014} Engineer\n**Score:** 4/5\n"),
                ("career-ops/reports/2-b.md", "# SOCI\u{c9}T\u{c9} G\u{c9}N\u{c9}RALE Inc. \u{2014} Lead\n**Score:** 5/5\n"),
                ("jobs/applications.jsonl", "{\"company\":\"Z\u{fc}rich AG\",\"tier\":\"practice\",\"stage\":\"screen\",\"at\":\"2026-10-01\"}\n"),
            ],
        ),
        (
            "links",
            &[
                (".plaintext", ""),
                ("career-ops/reports/1-a.md", "# Demo \u{2014} Engineer\n**URL:** https://Example.org:8443/jobs/?gh_jid=7&utm_source=x&a=b+c#top\n**Score:** 4/5\n"),
                ("career-ops/reports/2-b.md", "# Labs \u{2014} Engineer\n**URL:** https://example.org/jobs?b=2&a=1\n**Score:** 3/5\n"),
                ("career-ops/data/liveness-checks.tsv", "http://example.org:8443/jobs?a=b%20c&gh_jid=7\t2026-10-01\texpired\nhttps://example.org/jobs/?a=1&b=2&fbclid=z\t2026-10-01\texpired\nmailto:x\t2026-10-01\tactive\n"),
            ],
        ),
        (
            "staff",
            &[
                (".plaintext", ""),
                ("settings.yaml", "target_level: Staff\n"),
                ("tutor/gap-items.yaml", "items: []\n"),
                ("career-ops/reports/1-a.md", "# Demo \u{2014} Engineer\n**Score:** 4/5\n"),
            ],
        ),
        (
            "quoted",
            &[
                (".plaintext", ""),
                ("jobs/chosen.json", "{\"two words\":\"dream\",\"it's\":\"target\"}"),
                ("career-ops/reports/1-a.md", "# Demo \u{2014} Engineer\n**Score:** 4/5\n"),
            ],
        ),
    ];
    for (label, files) in CASES {
        let home = prepare_setup(&Setup {
            id: "season-ordinary",
            cli: &[],
            files,
        });
        same(&home, &["jobs", "strategy"], label);
        same(&home, &["jobs", "strategy", "--json"], label);
    }
}

#[test]
fn jobs_strategy_phase_gates() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "season-gates",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    // Each observation restores this same synthetic snapshot.
    let data = home._dir.path().join("snap/data");
    std::fs::create_dir_all(data.join("tutor")).unwrap();
    std::fs::create_dir_all(data.join("jobs")).unwrap();
    let mut cards = serde_json::json!({});
    let mut attempts = String::new();
    for (i, id) in [
        "arrays-two-pointers-1",
        "hashmap-counting-1",
        "graphs-bfs-1",
        "sd-url-shortener-1",
        "sd-rate-limiter-1",
        "beh-conflict-1",
        "beh-impact-1",
    ]
    .iter()
    .enumerate()
    {
        cards[*id] = serde_json::json!({
            "card_id": i+1, "state": 2, "step": null, "stability": 6.5, "difficulty": 4.2,
            "due": "2026-11-24T00:00:00+00:00", "last_review": "2026-11-21T00:00:00+00:00"
        });
        attempts.push_str(&format!("{{\"item\":\"{id}\",\"score\":0.8}}\n"));
    }
    std::fs::write(data.join("tutor/cards.json"), cards.to_string()).unwrap();
    std::fs::write(data.join("tutor/attempts.jsonl"), attempts).unwrap();
    let mut log = String::new();
    for (phase, rows) in [
        ("practice", &[][..]),
        (
            "target",
            &[
                ("A", "practice", "onsite"),
                ("B", "practice", "offer"),
                ("C", "practice", "screen"),
            ][..],
        ),
        ("dream", &[("D", "target", "offer")][..]),
    ] {
        for (company, tier, stage) in rows {
            log.push_str(&format!(
                "{{\"company\":\"{company}\",\"tier\":\"{tier}\",\"stage\":\"{stage}\"}}\n"
            ));
        }
        std::fs::write(data.join("jobs/applications.jsonl"), &log).unwrap();
        let args = ["jobs", "strategy"];
        same(&home, &args, phase);
        // Intentional difference #3344. The third screen is still pending.
        if phase == "target" {
            // A real third result opens target with two passes in three.
            let completed = format!(
                "{log}{{\"company\":\"C\",\"tier\":\"practice\",\"stage\":\"rejected\"}}\n"
            );
            std::fs::write(data.join("jobs/applications.jsonl"), completed).unwrap();
            assert!(observe(&home, &args, &Side::Native)
                .stdout
                .starts_with("phase: target  readiness: 80%"));
            std::fs::write(data.join("jobs/applications.jsonl"), &log).unwrap();
        }
        let phase = if phase == "target" { "practice" } else { phase };
        assert!(observe(&home, &args, &Side::Native)
            .stdout
            .starts_with(&format!("phase: {phase}  readiness: 80%")));
    }
}

// ---------- redaction: the lines Python prints through `say` ----------

/// A profile that is not a mapping: Python's `say` cannot read its terms
/// and stops, so the native handler refuses.
const ODD_PROFILE: (&str, &str) = ("profile.yaml", "- one\n- two\n");

/// Terms that match the words these commands print.
const SAY_TERMS: (&str, &str) = (
    "sensitive-terms.txt",
    "careerbrew\nsynthetic\nlogged\nchosen\nphase\nreadiness\ntiers\nsuggestions\nfull plan\nstory\nsourced\nresearch\nprep for\nanswer items\npractice\ncompanies\nbehavioral\nloop\n",
);

/// Three reports, a plan that names one company with no sourced loop, and
/// the terms.
const SAY_JOBS: &[(&str, &str)] = &[
    PLAINTEXT,
    (
        "career-ops/reports/007-synthetic-co.md",
        "# Evaluation: Synthetic Co — Staff Engineer\n\n**Score:** 4.2/5\n**URL:** https://jobs.example.com/7\n",
    ),
    (
        "career-ops/reports/012-example-org.md",
        "# Evaluation: Example Org -- Platform Lead\n\n**Score:** 3.5/5\n",
    ),
    (
        "career-ops/reports/3-c.md",
        "# Demo Labs - Analyst\n**Score:** 5/5\n",
    ),
    (
        "jobs/strategy.json",
        "{\"tiers\": {\"target\": [{\"company\": \"Synthetic Co\", \"want\": 72}]}}",
    ),
    SAY_TERMS,
];

fn native(home: &Home, args: &[&str]) -> String {
    // The assertions below check an absolute path in the final line.
    observe(home, args, &Side::Native)
        .stdout
        .replace("<home>", home.home.to_str().unwrap())
        .replace("<root>", home._dir.path().to_str().unwrap())
}

/// Every line prints through `say`, the `--json` texts too: with terms to
/// redact, the native lines are Python's lines.
#[test]
fn lines_are_redacted_as_say_does() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "say-jobs",
        cli: &[&["jobs", "choose", "12", "target"]],
        files: SAY_JOBS,
    });
    let cases: [(&[&str], &str); 6] = [
        // A note after a write is one `say` text.
        (
            &["jobs", "log", "Synthetic Co", "practice", "applied"],
            "[REDACTED] [REDACTED] applied\n",
        ),
        (
            &["jobs", "choose", "7", "dream"],
            "[REDACTED]: 7 as dream (2 job(s) [REDACTED]). Run `[REDACTED] jobs strategy` to re-plan.\n",
        ),
        // An error line is one `say` text too.
        (
            &["jobs", "choose", "99", "practice"],
            "unknown career-ops report 99 (evaluate the job first: `[REDACTED] ops mode oferta`)\n",
        ),
        (
            &["jobs", "unchoose", "12"],
            "removed 12; 0 job(s) [REDACTED]\n",
        ),
        (
            &[
                "prep",
                "story",
                "Shipped synthetic thing",
                "--competencies",
                "design,,delivery",
            ],
            "[REDACTED] s01 saved (1 in the bank)\n",
        ),
        // A listing: served only when the result cannot depend on how
        // Python groups its lines.
        (
            &["jobs", "interview-gaps"],
            concat!(
                "0/1 pipeline [REDACTED] have a [REDACTED] interview [REDACTED]\n",
                "  [REDACTED] next: [REDACTED] Co (target, Want 72) -> ask your agent: [REDACTED] how [REDACTED] Co interviews (company-[REDACTED] skill)\n",
            ),
        ),
    ];
    for (args, text) in cases {
        same(&home, args, "say-jobs");
        assert_eq!(native(&home, args), text, "{args:?}");
    }
    // `jobs strategy` saves the plan, then prints one `say` text per line.
    // The steps come from the tracked knowledge files and the last line
    // names this home: pin the lines that do not.
    let plan = ["jobs", "strategy"];
    same(&home, &plan, "say-jobs strategy");
    let text = native(&home, &plan);
    assert!(
        text.starts_with("[REDACTED]: learn  [REDACTED]: 0%\n- "),
        "{text}"
    );
    for line in [
        "\n[REDACTED]: dream=0, target=1, [REDACTED]=0\n",
        "\n[REDACTED] (choose with `[REDACTED] jobs choose <report number> <tier>`):\n",
        "\n  dream: 3 (Want 100.0)\n  target: 7 (Want 84.0)\n  [REDACTED]: 12 (Want 70.0)\n[REDACTED]: /",
    ] {
        assert!(text.contains(line), "{line:?} in {text}");
    }
    assert!(text.ends_with("/out/strategy.md\n"), "{text}");
    // The JSON forms are `say` texts here: a term hides a key.
    let json = ["jobs", "strategy", "--json"];
    same(&home, &json, "say-jobs strategy json");
    let text = native(&home, &json);
    assert!(text.contains("\n  \"[REDACTED]\": \"learn\",\n"), "{text}");
    assert!(!text.contains("\"phase\""), "{text}");
    // Intentional difference (#784): the patterns and the default loop are shorter.
    let readers = "say-jobs readers";
    for args in [
        &["interview-patterns"][..],
        &["interview-patterns", "--json"],
    ] {
        let json = args.len() == 2;
        oracle::job_case_undone(&home, args, true, readers, RENAMED_IMPORTER, &|got| {
            before_784::patterns(json, got)
        });
    }
    stale_same(&home, &["research", "stale"], readers);
    stale_same(
        &home,
        &["research", "stale", "--days", "10", "--top", "3"],
        readers,
    );
    default_guide(&home, &["interview", "Acme Co!"], readers, SAY_TERMS.1);
    default_guide(
        &home,
        &["interview", "Acme Co!", "--show"],
        readers,
        SAY_TERMS.1,
    );
    let text = native(&home, &["interview-patterns"]);
    assert!(text.starts_with("shared across "), "{text}");
    assert!(
        text.contains(" [REDACTED] [REDACTED]:\n  how many [REDACTED] use each step: "),
        "{text}"
    );

    // `prep check` saves its history, then prints: a gap is one text of
    // two lines.
    let prep = prepare_setup(&Setup {
        id: "say-prep",
        cli: &[],
        files: &[PLAINTEXT, STORIES, ANSWERS, SAY_TERMS],
    });
    let check = ["prep", "check", "Acme Co!", "--top", "3"];
    default_prep(&prep, &check, "say-prep check", SAY_TERMS.1);
    let text = native(&prep, &check);
    assert!(
        text.starts_with("[REDACTED] Acme Co!: 0% ready (trend 0%); "),
        "{text}"
    );
    assert!(
        text.contains(" (now 0%)\n      → Run `[REDACTED] drill session` focused on "),
        "{text}"
    );
    assert!(
        text.ends_with("\n[REDACTED] non-interactively: [REDACTED] prep check <company> --yes id,id   (ids via --json)\n"),
        "{text}"
    );
    let json = ["prep", "check", "Acme Co!", "--level", "5", "--json"];
    default_prep(&prep, &json, "say-prep check json", SAY_TERMS.1);
    let text = native(&prep, &json);
    assert!(
        text.contains("\n  \"known_[REDACTED]\": false,\n"),
        "{text}"
    );
}

/// A profile Python cannot read refuses, and so does a listing when a term
/// matches only across two printed lines: Python redacts each text alone.
#[test]
fn redaction_refuses_what_it_cannot_copy() {
    strict(NOW);
    let odd = prepare_setup(&Setup {
        id: "say-odd-profile",
        cli: &[],
        files: &[ODD_PROFILE],
    });
    refused(
        &odd,
        &["jobs", "log", "Synthetic Co", "practice", "applied"],
        "a profile that is not a mapping",
    );
    let across = prepare_setup(&Setup {
        id: "say-across-lines",
        cli: &[],
        files: &[("sensitive-terms.txt", "days re check\n")],
    });
    stale_same(
        &across,
        &["research", "stale", "--days", "10", "--top", "0"],
        "a term across the count line and the hint line",
    );
    // With rows between the two lines, and with one line, it serves.
    stale_same(
        &across,
        &["research", "stale", "--days", "10", "--top", "3"],
        "say-across rows",
    );
    same(&across, &["research", "stale"], "say-across none due");
    same(
        &across,
        &["jobs", "log", "Synthetic Co", "practice", "applied"],
        "say-across log",
    );
}

#[test]
fn installed_plugin_supplies_company_knowledge_and_terms() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "rust19-company-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-company"]],
        files: &[PLAINTEXT],
    });
    for args in [
        &["interview", "Synthetic Grove", "--show"][..],
        &["jobs", "log", "Synthetic Grove", "practice", "applied"],
    ] {
        same(&home, args, "plugin company knowledge and terms");
        let got = observe(&home, args, &Side::Native);
        assert!(got.stdout.contains("[REDACTED]"), "{got:?}");
    }
    let got = observe(&home, &["interview", "Synthetic Grove"], &Side::Native);
    assert_eq!(got.code, Some(0));
    let guide =
        std::fs::read_to_string(home.data.join("out/interview-synthetic-grove.md")).unwrap();
    assert!(guide.contains("Review the rehearsal notes."));
}

#[test]
fn jobs_strategy_reads_installed_tutor_knowledge() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "rust19-strategy-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[
            PLAINTEXT,
            (
                "tutor/cards.json",
                r#"{"acme-values-1":{"card_id":1,"state":2,"step":null,"stability":6.5,"difficulty":4.2,"due":"2026-11-24T00:00:00+00:00","last_review":"2026-11-21T00:00:00+00:00"}}"#,
            ),
            (
                "tutor/attempts.jsonl",
                "{\"item\":\"acme-values-1\",\"score\":0.8}\n",
            ),
        ],
    });
    let args = ["jobs", "strategy", "--json"];
    let inputs = careerbrew_day::sha256_hex(&serde_json::json!(args).to_string());
    let plan = oracle::answer("tutor-readiness", oracle::start(&home, &args), || {
        let python = observe(&home, &args, &Side::Python);
        let plan: serde_json::Value = serde_json::from_str(&python.stdout).unwrap();
        serde_json::json!({"inputs": inputs, "readiness": plan["readiness"]})
    });
    assert_eq!(plan["inputs"], inputs, "stale tutor inputs");
    assert!(plan["readiness"].as_f64().unwrap() > 0.0, "{plan}");
    let direct = observe(&home, &args, &Side::Native);
    let native: serde_json::Value = serde_json::from_str(&direct.stdout).unwrap();
    assert_eq!(
        native["readiness"], plan["readiness"],
        "graded plugin item affects readiness"
    );
    same(&home, &args, "plugin tutor knowledge changes readiness");
}

fn assert_plugin_refusal_in_current_home(home: &Home, args: &[&str], label: &str) {
    let mut before = Vec::new();
    walk(&home.data, &home.data, &mut before);
    before.sort();
    let got = observe_current(home, args, &Side::Native);
    assert_eq!(got.code, Some(64), "{label}: {got:?}");
    assert!(
        got.stdout.is_empty() && got.events.is_empty(),
        "{label}: {got:?}"
    );
    assert_eq!(got.files, before, "{label}");
}

#[test]
fn installed_team_defaults_shape_the_strategy_as_in_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "rust19-strategy-team",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-team"]],
        files: &[PLAINTEXT],
    });
    same(&home, &["jobs", "strategy", "--json"], "team settings");
}

#[test]
fn invalid_plugin_inputs_defer_before_writing() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "rust19-invalid-plugin-input",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[PLAINTEXT],
    });
    for (file, bytes, label) in [
        ("plugins.lock.json", b"{".as_slice(), "broken plugin lock"),
        (
            "plugins/acme/sensitive-terms.txt",
            b"\xff".as_slice(),
            "unreadable plugin terms",
        ),
        (
            "plugins/acme/knowledge/acme-items.yaml",
            b"\xff".as_slice(),
            "unreadable plugin item",
        ),
    ] {
        restore(&home);
        std::fs::write(home.data.join(file), bytes).unwrap();
        assert_plugin_refusal_in_current_home(&home, &["jobs", "strategy", "--json"], label);
    }
}

#[test]
fn malformed_plugin_items_match_python_error_by_refusing() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "rust19-malformed-plugin-item",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[PLAINTEXT],
    });
    let item = home.data.join("plugins/acme/knowledge/acme-items.yaml");
    let args = ["prep", "check", "Stripe", "--json"];
    for (key, body) in [
        ("id", "items: [{topic: behavioral}]\n"),
        ("topic", "items: [{id: demo-item}]\n"),
    ] {
        restore(&home);
        std::fs::write(&item, body).unwrap();
        let inputs = careerbrew_day::sha256_hex(&serde_json::json!([args, body]).to_string());
        let saved = oracle::answer(
            &format!("missing-{key}"),
            serde_json::json!([oracle::start(&home, &args), body]),
            || {
                let python = observe_current(&home, &args, &Side::Python);
                serde_json::json!({"inputs": inputs, "code": python.code, "stdout": python.stdout})
            },
        );
        assert_eq!(saved["inputs"], inputs, "stale plugin inputs");
        assert_eq!(saved["code"], 2);
        assert_eq!(saved["stdout"], format!("error: '{key}'\n"));
        restore(&home);
        std::fs::write(&item, body).unwrap();
        assert_plugin_refusal_in_current_home(&home, &args, key);
        assert_plugin_refusal_in_current_home(&home, &["jobs", "strategy", "--json"], key);
    }
}
