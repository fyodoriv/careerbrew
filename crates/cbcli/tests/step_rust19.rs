//! rust-19 native handlers: parity with the Python CLI in synthetic homes
//! for "jobs.log", "jobs.choose", "jobs.unchoose", "prep.story",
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
            "design,,delivery",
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
    "stories:\n- id: s01\n  title: Synthetic launch\n  competencies: [impact, ownership]\n- id: s02\n  title: Synthetic conflict\n  competencies: [conflict]\n",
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
