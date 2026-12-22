//! rust-19 native handlers: parity with the Python CLI in synthetic homes
//! for "jobs.strategy", "jobs.log", "jobs.choose", "jobs.unchoose", "prep.story",
//! "interview", "interview-patterns", "research.stale",
//! "jobs.interview-gaps" and "prep.check".
mod common;

use common::*;

/// One clock for every test in this binary (the variable is process-wide).
const NOW: &str = "2026-11-20T23:30:00-05:00";

fn same(home: &Home, args: &[&str], label: &str) {
    assert_same(home, args, true, label);
}

fn refused(home: &Home, args: &[&str], label: &str) {
    assert!(!assert_same(home, args, false, label), "{label}: served");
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
    refused(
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
    refused(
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
    refused(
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
    refused(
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
    refused(
        &empty,
        &["prep", "story", "Synthetic: with a colon"],
        "prep.story quoted title",
    );
    let banked = prepare_setup(&Setup {
        id: "story-banked",
        cli: &[&["prep", "story", "First synthetic story"]],
        files: &[],
    });
    refused(
        &banked,
        &["prep", "story", "Second synthetic story"],
        "prep.story second story",
    );
    refused(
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
    let b = observe(
        &home,
        &["jobs", "log", "Synthetic Co", "practice", "screen"],
        &Side::Python,
    );
    assert_eq!(a.code, Some(0));
    assert_ne!(a, b);
    assert!(a.stdout.starts_with("logged practice applied"));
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
    same(&home, &["interview", "Acme Co!"], "interview unknown");
    same(
        &home,
        &["interview", "Synthetic Co", "--level", "2", "--show"],
        "interview unknown junior",
    );
    let encrypted = prepare_setup(&Setup {
        id: "interview-encrypted",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: &[],
    });
    same(&encrypted, &["interview", "Datadog"], "interview encrypted");
    refused(&home, &["interview", ""], "interview empty name");
    refused(
        &home,
        &["interview", "Caf\u{e9}"],
        "interview non-ASCII name",
    );
    refused(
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
    same(&home, &["interview-patterns"], "interview-patterns text");
    same(
        &home,
        &["interview-patterns", "--json"],
        "interview-patterns json",
    );
    refused(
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
    same(&empty, &["research", "stale"], "research.stale none due");
    same(
        &empty,
        &["research", "stale", "--days", "10", "--top", "3"],
        "research.stale due",
    );
    same(
        &empty,
        &["research", "stale", "--days", "10", "--top", "0"],
        "research.stale top 0",
    );
    let planned = prepare_setup(&Setup {
        id: "stale-plan",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: &[PLAN],
    });
    same(
        &planned,
        &["research", "stale", "--days", "30"],
        "research.stale pipeline first",
    );
    let odd = prepare_setup(&Setup {
        id: "stale-odd",
        cli: &[],
        files: &[ODD_PLAN],
    });
    refused(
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
    refused(
        &empty,
        &["jobs", "interview-gaps"],
        "jobs.interview-gaps scored fallback",
    );
    let odd = prepare_setup(&Setup {
        id: "gaps-odd",
        cli: &[],
        files: &[ODD_PLAN],
    });
    refused(
        &odd,
        &["jobs", "interview-gaps"],
        "jobs.interview-gaps non-ASCII company",
    );
    refused(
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
    let b = observe(&home, &["interview", "Google", "--show"], &Side::Python);
    assert_eq!(a.code, Some(0));
    assert_ne!(a, b);
    assert!(a.stdout.starts_with("# Interview loop: Stripe\n"));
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

const ANSWERS: (&str, &str) = (
    "answers.json",
    "{\"logistics\": true, \"environment\": 1, \"questions\": false}",
);

const TUTOR: (&str, &str) = ("tutor/attempts.jsonl", "");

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
    same(
        &home,
        &["prep", "check", "Acme Co!", "--top", "3"],
        "prep.check unknown",
    );
    same(
        &home,
        &["prep", "check", "Acme Co!", "--level", "5", "--json"],
        "prep.check unknown senior",
    );
    refused(
        &home,
        &[
            "prep",
            "check",
            "UnknownCo",
            "--yes",
            "logistic,behavioral:readiness",
        ],
        "invalid answers need the Python diagnostic",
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
    refused(
        &tutor,
        &["prep", "check", "Stripe"],
        "prep.check tutor file",
    );
    let sealed = prepare_setup(&Setup {
        id: "prep-check-sealed",
        cli: &[],
        files: &[],
    });
    refused(
        &sealed,
        &["prep", "check", "Stripe"],
        "prep.check encrypted",
    );
    refused(
        &home,
        &["prep", "check", "Stripe", "--answers", "missing.json"],
        "prep.check missing answers",
    );
    refused(&home, &["prep", "check", " "], "prep.check empty name");
    refused(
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
    let b = observe(
        &home,
        &["prep", "check", "Stripe", "--yes", "questions"],
        &Side::Python,
    );
    assert_eq!(a.code, Some(0));
    assert_ne!(a, b);
    assert!(a.stdout.starts_with("prep for Stripe: "));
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
    refused(&home, &["jobs", "choose", "7'", "dream"], "choose quote");
    let crlf = prepare_setup(&Setup {
        id: "choose-crlf",
        cli: &[],
        files: &[(
            "career-ops/reports/007-synthetic-co.md",
            "# Synthetic Co — Staff Engineer\r\n",
        )],
    });
    refused(
        &crlf,
        &["jobs", "choose", "7", "dream"],
        "choose crlf report",
    );
    refused(
        &corporate("choose-corporate"),
        &["jobs", "choose", "7", "dream"],
        "choose corporate",
    );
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
    refused(&odd, &["jobs", "unchoose", "7"], "unchoose list file");
    refused(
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
    let b = observe(&home, &["jobs", "choose", "7", "target"], &Side::Python);
    assert_eq!(a.code, Some(0));
    assert_ne!(a, b);
    assert!(a.stdout.starts_with("chosen: 7 as dream (1 job(s) chosen)"));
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
    refused(&corporate("season-corp"), &args, "jobs.strategy corporate");
    const CASES: &[&[(&str, &str)]] = &[
        &[("career-ops/reports/1-a.md", "# Société — Engineer\n**Score:** 4/5\n")],
        &[("career-ops/data/liveness-checks.tsv", "https://example.org/1\t2026-09-01\tactive\nhttps://example.org/1\t2026-09-02\texpired\n")],
        &[("settings.yaml", "target_level: staff\n"), ("jobs/strategy.json", "{}"), ("out/strategy.md", "existing")],
        &[("jobs/chosen.json", r#"{"two words":"dream"}"#)],
    ];
    for files in CASES {
        let home = prepare_setup(&Setup {
            id: "season-refuse",
            cli: &[],
            files,
        });
        let mut before = Vec::new();
        walk(&home.data, &home.data, &mut before);
        before.sort();
        let direct = observe(&home, &args, &Side::Native);
        assert_eq!(direct.code, Some(64));
        assert_eq!(direct.files, before);
        refused(&home, &args, files[0].0);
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
        assert!(observe(&home, &args, &Side::Native)
            .stdout
            .starts_with(&format!("phase: {phase}  readiness: 80%")));
    }
}
