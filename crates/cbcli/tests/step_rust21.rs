//! Parity cases for the `rust-21` native handlers (`src/steps/rust21.rs`):
//! Compare fresh homes with the recorded answers. Keep explicit refusal
//! controls for cases whose Python observations vary at each invocation.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
// Only `fixture_command` is used here.
#[allow(dead_code)]
#[path = "common/seed.rs"]
mod seed;
use common::{assert_refused, strict, Setup};
use oracle::{assert_same, prepare_setup};

const NOW: &str = "2026-11-20T09:00:00";

#[test]
fn retry_keeps_the_first_drill_schedule() {
    strict(NOW);
    for file in ["attempts.jsonl", "readiness.jsonl"] {
        let home = prepare_setup(&Setup {
            id: "drill-retry",
            cli: &[],
            files: &[(".plaintext", "")],
        });
        let tutor = home.data.join("tutor");
        let lock = tutor.join(format!(".{file}.lock"));
        std::fs::create_dir_all(&lock).unwrap();
        let answer = || {
            common::native_command(
                &home,
                &[
                    "drill",
                    "answer",
                    "arrays-two-pointers-1",
                    "--seconds",
                    "30",
                ],
            )
            .output()
            .unwrap()
        };
        let failed = answer();
        assert_eq!(failed.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&failed.stdout).contains(file));
        std::fs::remove_dir(lock).unwrap();
        if file == "readiness.jsonl" {
            let attempt: serde_json::Value =
                serde_json::from_slice(&std::fs::read(tutor.join("attempts.jsonl")).unwrap())
                    .unwrap();
            let other = serde_json::json!({"at": attempt["at"], "readiness": 0.999});
            let path = tutor.join(file);
            std::fs::write(&path, format!("{other}\n")).unwrap();
            let conflict = answer();
            assert_eq!(conflict.status.code(), Some(1));
            assert!(String::from_utf8_lossy(&conflict.stdout).contains(file));
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                format!("{other}\n")
            );
            std::fs::remove_file(path).unwrap();
        }
        assert!(answer().status.success());
        let schedule: serde_json::Value =
            serde_json::from_slice(&std::fs::read(tutor.join("cards.json")).unwrap()).unwrap();
        assert_eq!(schedule["arrays-two-pointers-1"]["stability"], 0.212);
        for log in ["attempts.jsonl", "readiness.jsonl"] {
            assert_eq!(
                std::fs::read_to_string(tutor.join(log))
                    .unwrap()
                    .lines()
                    .count(),
                1
            );
        }
    }
}

#[test]
fn browser_audio_only_suggests_missing_ffmpeg_after_speech_fails() {
    strict(NOW);
    for (suffix, speech, converter, expected) in [
        ("webm", "exit 2", false, "brew install ffmpeg"),
        ("ogg", "printf '[noise]'", false, "brew install ffmpeg"),
        (
            "m4a",
            "printf 'The situation was synthetic'",
            false,
            "Transcript: The situation",
        ),
        ("WAV", "exit 2", false, "speech-to-text failed"),
        ("wav", "exit 0", false, "transcript is empty"),
        ("webm", "exit 2", true, "speech-to-text failed"),
    ] {
        let mut home = prepare_setup(&Setup {
            id: "browser-speech",
            cli: &[],
            files: &[
                PLAIN,
                ("settings.yaml", "stt_command: fake-speech {audio}\n"),
            ],
        });
        home.path = "/nonexistent".into();
        common::fake_tools(&mut home, &[("fake-speech", speech)]);
        if converter {
            common::fake_tools(&mut home, &[("ffmpeg", "exit 1")]);
        }
        let audio = home._dir.path().join(format!("answer.{suffix}"));
        std::fs::write(&audio, b"synthetic").unwrap();
        let result = common::observe(
            &home,
            &[
                "drill",
                "speak",
                "beh-impact-1",
                "--audio",
                audio.to_str().unwrap(),
            ],
            &common::Side::Native,
        );
        assert!(
            result.stdout.contains(expected),
            "{suffix}: {}",
            result.stdout
        );
        assert_eq!(
            result.stdout.contains("ffmpeg"),
            expected.contains("ffmpeg")
        );
        if expected.contains("ffmpeg") {
            let (reason, _) = result.stdout.split_once("brew install ffmpeg").unwrap();
            let original = if suffix == "webm" {
                "speech-to-text failed (exit 2); run the stt_command by hand to see why"
            } else {
                "the transcript is empty; speak closer to the microphone, or type your answer"
            };
            assert!(reason.contains(original), "{suffix}: {reason}");
        }
    }
}
const CORPORATE: (&str, &str) = ("machine.yaml", "role: corporate\n");
/// A non-map profile stops Python's `say`. Preserve that result if served.
const TERMS: (&str, &str) = ("profile.yaml", "- one\n- two\n");
/// Terms these commands print. `first why` matches across the line break of
/// the one `teach next` text; `press enter` is in a raw `input()` prompt.
const SAY_TERMS: (&str, &str) = (
    "sensitive-terms.txt",
    "staff engineer\ngraphs\ngoals\nproposal\nimprovement\nquestion\nsession done\nrecorded\nunknown item\nlesson\npress enter\nfirst why\n",
);
const SEED: &[&[&str]] = &[&["teach", "feedback", "first synthetic note"]];

fn may_refuse(setup: &Setup, args: &[&str], label: &str) {
    let home = prepare_setup(setup);
    assert_same(&home, args, false, label);
}

/// Require refusal without asking Python to rewrite a malformed card or
/// generate an answer that depends on the wall clock.
fn refuses_natively(setup: &Setup, args: &[&str], label: &str) {
    let home = prepare_setup(setup);
    assert_refused(&home, args, label);
}

#[test]
fn teach_feedback_matches_python() {
    strict(NOW);
    // Route key: "teach.feedback".
    let home = prepare_setup(&Setup {
        id: "feedback",
        cli: SEED,
        files: &[],
    });
    assert_same(
        &home,
        &["teach", "feedback", "  slower   lessons\tplease \n"],
        true,
        "teach.feedback spaces",
    );
    assert_same(
        &home,
        &[
            "teach",
            "feedback",
            "more examples",
            "--step",
            "a-very-long-step-kind-name-over-thirty",
        ],
        true,
        "teach.feedback step",
    );
    let fresh = prepare_setup(&Setup {
        id: "feedback-fresh",
        cli: &[],
        files: &[],
    });
    assert_same(
        &fresh,
        &["teach", "feedback", "first ever"],
        true,
        "teach.feedback fresh",
    );
    let odd = Setup {
        id: "feedback-odd",
        cli: SEED,
        files: &[],
    };
    may_refuse(
        &odd,
        &["teach", "feedback", "odd\u{1c}space"],
        "teach.feedback separator",
    );
    let terms = Setup {
        id: "feedback-terms",
        cli: &[],
        files: &[TERMS],
    };
    may_refuse(
        &terms,
        &["teach", "feedback", "a note"],
        "teach.feedback redaction",
    );
}

#[test]
fn teach_improvements_matches_python() {
    strict(NOW);
    // Route key: "teach.improvements".
    let home = prepare_setup(&Setup {
        id: "improvements",
        cli: &[],
        files: &[],
    });
    assert_same(
        &home,
        &["teach", "improvements"],
        true,
        "teach.improvements empty",
    );
    let written = Setup {
        id: "improvements-written",
        cli: SEED,
        files: &[],
    };
    assert_same(
        &prepare_setup(&written),
        &["teach", "improvements"],
        true,
        "teach.improvements with feedback",
    );
    let history = prepare_setup(&Setup {
        id: "improvements-history",
        cli: SEED,
        files: &[
            UTC,
            ("teach/steps.jsonl", HISTORY),
            ("tutor/exercise-attempts.jsonl", ATTEMPTS),
            ("tutor/mistakes.jsonl", MISTAKES),
        ],
    });
    assert_same(
        &history,
        &["teach", "improvements"],
        true,
        "ordered proposals",
    );
    may_refuse(
        &Setup {
            id: "improvements-string",
            cli: &[],
            files: &[(
                "teach/steps.jsonl",
                r#"{"kind":"lesson","seconds":"10","outcome":"pass","ref":"a"}"#,
            )],
        },
        &["teach", "improvements"],
        "noncanonical seconds",
    );
    let corporate = Setup {
        id: "improvements-corp",
        cli: &[],
        files: &[CORPORATE],
    };
    may_refuse(
        &corporate,
        &["teach", "improvements"],
        "teach.improvements corporate",
    );
}

#[test]
fn goals_add_long_term_matches_python() {
    strict(NOW);
    // Route key: "goals.add-long-term". The tests run with no terminal, so
    // this is the agent's refusal.
    let home = prepare_setup(&Setup {
        id: "goals",
        cli: &[],
        files: &[],
    });
    assert_same(
        &home,
        &["goals", "add-long-term", "Lead a team"],
        true,
        "goals.add-long-term",
    );
    assert_same(
        &home,
        &["goals", "add-long-term", "Ship it", "--by", "2027-06-01"],
        true,
        "goals.add-long-term by",
    );
    let terms = Setup {
        id: "goals-terms",
        cli: &[],
        files: &[TERMS],
    };
    may_refuse(
        &terms,
        &["goals", "add-long-term", "Lead a team"],
        "goals.add-long-term redaction",
    );
    let corporate = Setup {
        id: "goals-corp",
        cli: &[],
        files: &[CORPORATE],
    };
    may_refuse(
        &corporate,
        &["goals", "add-long-term", "Lead a team"],
        "goals.add-long-term corporate",
    );
}

const QUEUE: &str = "long_term:
- id: staff
  text: Reach staff engineer
  by: '2027-06-01'
- id: talk
  text: Give a talk
  by: null
queue:
- id: old
  kind: learn
  title: Old goal
  date: '2026-11-01'
  topics: [graphs]
  minutes_per_day: 60
- id: big
  kind: promotion
  title: Promo case
  date: '2026-12-15'
  minutes_per_day: 45
- id: near
  kind: learn
  title: Learn graphs
  date: '2026-11-25'
  topics: [graphs, dp]
  minutes_per_day: 90
- id: open
  kind: custom
  title: Undated thing
  minutes_per_day: 30
";
const LEGACY: &str = "upcoming:
  id: iv
  kind: interview
  title: Interview prep
  date: '2026-11-20'
  company: null
  minutes_per_day: 120
";
const UNDATED: &str = "queue:
- id: js
  kind: job-search
  title: Find a job \u{2713}
  minutes_per_day: 20
- id: past
  kind: custom
  title: Other
  date: '2026-10-01'
  minutes_per_day: 20
";
const COMPANY: &str = "queue:
- id: iv
  kind: interview
  title: Interview at Synthco
  company: Synthco
  minutes_per_day: 120
";
const KNOWN_COMPANY: &str = "queue:
- id: iv
  kind: interview
  title: Interview at Stripe
  company: Stripe
  minutes_per_day: 60
";
const BARE_DATE: &str = "queue:
- id: a
  kind: learn
  title: A
  date: 2026-12-01
  minutes_per_day: 20
";
const WEEK_DATE: &str = "queue:
- id: a
  kind: learn
  title: A
  date: '2026-W48-1'
  minutes_per_day: 20
";
const BAD_ZONE: (&str, &str) = ("settings.yaml", "timezone: Nowhere/Synthetic\n");

#[test]
fn goals_show_matches_python() {
    strict(NOW);
    // Route key: "goals.show".
    let empty = prepare_setup(&Setup {
        id: "show-empty",
        cli: &[],
        files: &[],
    });
    assert_same(&empty, &["goals", "show"], true, "goals.show empty");
    let served: [(&str, &'static [(&str, &str)]); 3] = [
        ("show-queue", &[("goals.yaml", QUEUE)]),
        ("show-legacy", &[("goals.yaml", LEGACY)]),
        ("show-undated", &[("goals.yaml", UNDATED)]),
    ];
    for (id, files) in served {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert_same(&home, &["goals", "show"], true, id);
    }
    // Python reads no machine role for `goals`: a corporate home is served.
    let corporate = prepare_setup(&Setup {
        id: "show-corp",
        cli: &[],
        files: &[CORPORATE, ("goals.yaml", UNDATED)],
    });
    assert_same(&corporate, &["goals", "show"], true, "goals.show corporate");
    let encrypted = prepare_setup(&Setup {
        id: "show-encrypted",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: &[("goals.yaml", QUEUE)],
    });
    assert_same(&encrypted, &["goals", "show"], true, "goals.show encrypted");
    let zone = prepare_setup(&Setup {
        id: "show-zone",
        cli: &[],
        files: &[
            ("settings.yaml", "timezone: Asia/Tokyo\n"),
            ("goals.yaml", QUEUE),
        ],
    });
    assert_same(&zone, &["goals", "show"], true, "goals.show zone");
    // A company with no researched loop, then a researched one.
    for (id, file) in [("show-company", COMPANY), ("show-known", KNOWN_COMPANY)] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: match file {
                COMPANY => &[("goals.yaml", COMPANY)],
                _ => &[("goals.yaml", KNOWN_COMPANY)],
            },
        });
        assert_same(&home, &["goals", "show"], true, id);
    }
    let refused: [(&str, &'static [(&str, &str)]); 4] = [
        ("show-bare-date", &[("goals.yaml", BARE_DATE)]),
        ("show-week-date", &[("goals.yaml", WEEK_DATE)]),
        ("show-list", &[("goals.yaml", "- a\n- b\n")]),
        ("show-terms", &[TERMS, ("goals.yaml", QUEUE)]),
    ];
    for (id, files) in refused {
        may_refuse(
            &Setup {
                id,
                cli: &[],
                files,
            },
            &["goals", "show"],
            id,
        );
    }
}

/// Negative control: the comparison sees the goal file, and the current
/// goal follows the pinned date.
#[test]
fn goals_show_output_follows_the_goal_file() {
    strict(NOW);
    let queue = prepare_setup(&Setup {
        id: "control-queue",
        cli: &[],
        files: &[("goals.yaml", QUEUE)],
    });
    let legacy = prepare_setup(&Setup {
        id: "control-legacy",
        cli: &[],
        files: &[("goals.yaml", LEGACY)],
    });
    let a = common::observe(&queue, &["goals", "show"], &common::Side::Native);
    let b = common::observe(&legacy, &["goals", "show"], &common::Side::Native);
    assert_ne!(a, b);
    assert!(a
        .stdout
        .contains("upcoming: Learn graphs [learn] \u{b7} 5 day(s) left \u{b7} 90 min/day\n"));
    assert!(b.stdout.contains("focus: the interview loop\n"));
}

const APPROVALS: &str = r#"[{"id": "a0", "title": "Old synthetic ask", "detail": "", "by": "agent", "at": "2026-11-19T08:00:00+00:00", "status": "approved", "note": "", "decided_at": "2026-11-19T09:00:00+00:00"}, {"id": "a1", "title": "Merge synthetic change ✓", "detail": "", "by": "agent", "at": "2026-11-20T08:00:00+00:00", "status": "pending", "note": ""}, {"id": "a2", "title": "Second ask", "detail": "", "by": "agent", "at": "2026-11-20T08:30:00+00:00", "status": "pending", "note": ""}]"#;
const BAD_APPROVALS: &str = r#"[{"id": "a1", "title": "No stamp", "status": "pending"}]"#;
const MISTAKES: &str = r#"{"at":"2026-11-19T08:00:00+00:00","kind":"off-by-one","pattern":"trees","repeat":true}
{"at":"2026-11-19T09:00:00+00:00","kind":"off-by-one","pattern":"trees","repeat":true}
{"at":"2026-11-19T10:00:00+00:00","kind":"lost-node","pattern":"graphs","repeat":true}
{"at":"2026-11-19T11:00:00+00:00","kind":"other","pattern":"graphs","repeat":false}
"#;
const HISTORY: &str = r#"{"kind":"lesson","seconds":60,"outcome":"ok","ref":"a"}
{"kind":"lesson","seconds":60,"outcome":"ok","ref":"b"}
{"kind":"lesson","seconds":60,"outcome":"skipped","ref":"c"}
{"kind":"lesson","seconds":60,"outcome":"skipped","ref":"d"}
{"kind":"lesson","seconds":240,"outcome":"not-yet","ref":"trees"}
"#;
const ATTEMPTS: &str = r#"{"exercise":"a","correct":false}
{"exercise":"a","correct":true}
{"exercise":"b","correct":false}
{"exercise":"b","correct":false}
{"exercise":"b","correct":false}
"#;
const SHORT_GOAL: &str = "queue:
- id: g
  kind: learn
  title: Learn graphs
  topics: [graphs]
  minutes_per_day: 10
";
const COMPANY_FREE: &str = "queue:
- id: iv
  kind: interview
  title: Interview prep
  company: null
  minutes_per_day: 120
";
const STEPS: &str = "{\"at\": \"2026-11-19T08:00:00+00:00\", \"kind\": \"card\"}
{\"at\": \"2026-11-20T08:00:00+00:00\", \"kind\": \"card\", \"outcome\": \"good\", \"ref\": \"c1\", \"rules\": \"x\", \"seconds\": 400}
{\"at\": \"2026-11-20T08:30:00+00:00\", \"kind\": \"exercise\", \"outcome\": \"pass\", \"ref\": \"e1\", \"rules\": \"x\", \"seconds\": 230}
";
const TOKYO_STEPS: &str =
    "{\"at\": \"2026-11-19T20:00:00+00:00\", \"kind\": \"card\", \"seconds\": 650}
{\"at\": \"2026-11-19T14:00:00+00:00\", \"kind\": \"card\", \"seconds\": 5000}
";
const UTC: (&str, &str) = ("settings.yaml", "timezone: UTC\n");
const BAD_MINUTES: &str = "queue:
- id: g
  kind: learn
  title: Learn graphs
  minutes_per_day: '10'
";

#[test]
fn teach_next_matches_python() {
    strict(NOW);
    // Route key: "teach.next".
    let served: [(&str, &'static [(&str, &str)]); 11] = [
        ("next-lesson", &[UTC, ("goals.yaml", SHORT_GOAL)]),
        (
            "next-confirmed",
            &[
                UTC,
                ("goals.yaml", SHORT_GOAL),
                ("teach/state.json", r#"{"confirmed_patterns":["graphs"]}"#),
            ],
        ),
        (
            "next-repeated",
            &[
                UTC,
                ("goals.yaml", SHORT_GOAL),
                ("teach/steps.jsonl", STEPS),
                ("tutor/mistakes.jsonl", MISTAKES),
            ],
        ),
        (
            "next-acknowledged",
            &[
                UTC,
                ("goals.yaml", SHORT_GOAL),
                ("teach/steps.jsonl", STEPS),
                ("tutor/mistakes.jsonl", MISTAKES),
                (
                    "teach/state.json",
                    r#"{"last_alarm":"2026-11-19T10:00:00+00:00"}"#,
                ),
            ],
        ),
        (
            "next-no-mistakes",
            &[
                UTC,
                ("goals.yaml", SHORT_GOAL),
                ("teach/steps.jsonl", STEPS),
                ("tutor/mistakes.jsonl", ""),
            ],
        ),
        ("next-empty", &[]),
        ("next-approval", &[("approvals.json", APPROVALS)]),
        (
            "next-approval-goal",
            &[("approvals.json", APPROVALS), ("goals.yaml", COMPANY_FREE)],
        ),
        ("next-none-pending", &[("approvals.json", "[]")]),
        (
            "next-done",
            &[
                UTC,
                ("goals.yaml", SHORT_GOAL),
                ("teach/steps.jsonl", STEPS),
            ],
        ),
        (
            "next-done-tokyo",
            &[
                ("settings.yaml", "timezone: Asia/Tokyo\n"),
                ("goals.yaml", SHORT_GOAL),
                ("teach/steps.jsonl", TOKYO_STEPS),
            ],
        ),
    ];
    for (id, files) in served {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert_same(&home, &["teach", "next"], true, id);
    }
    let encrypted = prepare_setup(&Setup {
        id: "next-encrypted",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: &[("approvals.json", APPROVALS)],
    });
    assert_same(&encrypted, &["teach", "next"], true, "next-encrypted");
    let json = Setup {
        id: "next-json",
        cli: &[],
        files: &[],
    };
    // Python's JSON holds the wall clock (`started`), so two Python runs may
    // differ: check only that Rust serves it, with the step's id.
    let json = prepare_setup(&json);
    let native = common::observe(&json, &["teach", "next", "--json"], &common::Side::Native);
    assert_eq!(native.code, Some(0), "teach.next --json");
    assert!(
        native.stdout.contains("\n \"id\": \"goal:"),
        "{}",
        native.stdout
    );
    let refused: [(&str, &'static [(&str, &str)]); 9] = [
        ("next-corp", &[CORPORATE]),
        ("next-terms", &[TERMS, ("approvals.json", APPROVALS)]),
        ("next-bad-approvals", &[("approvals.json", BAD_APPROVALS)]),
        ("next-company", &[("goals.yaml", COMPANY)]),
        ("next-bad-minutes", &[("goals.yaml", BAD_MINUTES)]),
        (
            "next-retry",
            &[
                UTC,
                ("goals.yaml", SHORT_GOAL),
                ("teach/state.json", r#"{"retry_later":["syn-001"]}"#),
            ],
        ),
        (
            "next-mistakes",
            &[
                UTC,
                ("goals.yaml", SHORT_GOAL),
                ("teach/steps.jsonl", STEPS),
                ("tutor/mistakes.jsonl", r#"{"repeat":0}"#),
            ],
        ),
        (
            "next-naive-step",
            &[
                UTC,
                ("goals.yaml", SHORT_GOAL),
                (
                    "teach/steps.jsonl",
                    "{\"at\": \"2026-11-20T08:00:00\", \"kind\": \"card\", \"seconds\": 900}\n",
                ),
            ],
        ),
        ("next-bad-zone", &[BAD_ZONE, ("goals.yaml", SHORT_GOAL)]),
    ];
    for (id, files) in refused {
        may_refuse(
            &Setup {
                id,
                cli: &[],
                files,
            },
            &["teach", "next"],
            id,
        );
    }
}

/// A lesson comes first: no new cards today.
const LESSON_FIRST: &[(&str, &str)] = &[
    ("settings.yaml", "timezone: UTC\ncards_new_per_day: 0\n"),
    ("goals.yaml", SHORT_GOAL),
];

/// Check the exit codes, output and writes of teach complete.
#[test]
fn teach_complete_answers_like_python() {
    strict(NOW);
    // Route key: "teach.complete". The text answer holds no wall clock.
    const AGAIN: &str = "next: Lesson: graphs\nid: lesson:graphs#1\n";
    let confirmed = "Confirmed. Now try it on a real problem.\nnext: Count the land masses\nid: exercise:number-of-islands\n";
    let later = "That is fine. Read it once more, then explain it in your own words; it will come back tomorrow.\n";
    let not_yet = format!("{later}{AGAIN}");
    // A skipped lesson waits a day, so the next pattern's lesson comes first.
    let skipped =
        "Skipped for now.\nnext: Lesson: arrays and hashing\nid: lesson:arrays-and-hashing\n";
    let cases: [(&str, &[&str], i32, &str); 6] = [
        (
            "complete-lesson",
            &["teach", "complete", "lesson:graphs", "--confirm", "yes", "--seconds", "60"],
            0,
            confirmed,
        ),
        (
            "complete-not-yet",
            &["teach", "complete", "lesson:graphs", "--confirm", "not-yet", "--seconds", "60"],
            0,
            &not_yet,
        ),
        (
            "complete-skip",
            &["teach", "complete", "lesson:graphs", "--skip", "--seconds", "5"],
            0,
            skipped,
        ),
        (
            "complete-stale",
            &["teach", "complete", "lesson:graphs#3", "--confirm", "yes", "--seconds", "60"],
            2,
            "error: lesson:graphs#3 is not the current step; it is lesson:graphs. Run `careerbrew teach next --json`.\n",
        ),
        (
            "complete-wrong-flag",
            &["teach", "complete", "lesson:graphs", "--rating", "good", "--seconds", "60"],
            2,
            "error: a lesson step takes --confirm and --explain-file, not --rating\n",
        ),
        (
            "complete-bad-seconds",
            &["teach", "complete", "lesson:graphs", "--confirm", "yes", "--seconds", "86401"],
            2,
            "error: --seconds must be from 0 to 86400\n",
        ),
    ];
    for (id, args, code, stdout) in cases {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: LESSON_FIRST,
        });

        let seen = common::observe(&home, args, &common::Side::Native);
        assert_eq!(seen.code, Some(code), "{id}");
        assert_eq!(seen.stdout, stdout, "{id}");
        let wrote = seen
            .files
            .iter()
            .any(|f| f.starts_with("teach/steps.jsonl "));
        assert_eq!(wrote, code == 0, "{id}: {:?}", seen.files);
    }
}

/// Indexing a const is allowed here, not inside a test: the files must be `'static`.
const WORK_CARD: &[(&str, &str)] = &[
    LESSON_FIRST[0],
    LESSON_FIRST[1],
    CORPORATE,
    (
        "tutor/card-state.json",
        r#"{"kb-182800cfcc4c": {"card_id": 1, "difficulty": 6.4133, "due": "2026-11-19T09:00:00+00:00", "last_review": "2026-11-19T08:59:00+00:00", "stability": 0.212, "state": 1, "step": 0}}"#,
    ),
];

/// At work a due card outside the AI areas is not served. The text form is
/// Python there, so ask for the step itself.
#[test]
fn teach_next_at_work_skips_an_interview_card() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "next-work-cards",
        cli: &[],
        files: WORK_CARD,
    });

    let seen = common::observe(&home, &["teach", "next", "--json"], &common::Side::Native);

    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert!(
        seen.stdout.contains(r#""kind": "lesson""#),
        "{}",
        seen.stdout
    );
}

const DUE: &str = r#"{"kb-182800cfcc4c": {"card_id": 1, "difficulty": 6.4133, "due": "2026-11-20T06:30:00+00:00", "last_review": "2026-11-20T06:29:00+00:00", "stability": 0.212, "state": 1, "step": 0}}"#;
const SKIPPED: &str = "{\"at\": \"2026-11-19T23:00:00+00:00\", \"kind\": \"lesson\", \"outcome\": \"skipped\", \"seconds\": 0, \"ref\": \"graphs\", \"rules\": \"x\"}\n";
const SPENT: &str = "{\"at\": \"2026-11-20T08:00:00+00:00\", \"kind\": \"card\", \"outcome\": \"good\", \"seconds\": 600, \"ref\": \"x\", \"rules\": \"x\"}\n";
const LONG_CARD: &[(&str, &str)] = &[
    LESSON_FIRST[0],
    LESSON_FIRST[1],
    ("tutor/card-state.json", DUE),
];
const LONG_MIDNIGHT: &[(&str, &str)] = &[
    LESSON_FIRST[0],
    LESSON_FIRST[1],
    ("teach/steps.jsonl", SKIPPED),
];
const LONG_SPENT: &[(&str, &str)] = &[
    LESSON_FIRST[0],
    LESSON_FIRST[1],
    ("teach/steps.jsonl", SPENT),
];

/// A card falling due or a lesson returning at midnight leaves the open
/// lesson valid. Unlike Python, spending the budget on a different item
/// limits credit but does not discard the open answer (#1454).
#[test]
fn teach_complete_recognises_a_long_step() {
    strict(NOW);
    let cases = [
        (
            "long-card",
            "2026-11-20T09:00:00",
            LONG_CARD,
            "lesson:graphs",
            "10800",
            0,
        ),
        (
            "long-midnight",
            "2026-11-20T00:02:00",
            LONG_MIDNIGHT,
            "lesson:arrays-and-hashing",
            "480",
            0,
        ),
        (
            "long-spent",
            "2026-11-20T09:00:00",
            LONG_SPENT,
            "lesson:graphs",
            "86400",
            0,
        ),
    ];
    for (id, now, files, step, seconds, code) in cases {
        let mut home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        common::with_env(&mut home, "CAREERBREW_NOW", now);

        let args = [
            "teach",
            "complete",
            step,
            "--confirm",
            "yes",
            "--seconds",
            seconds,
        ];
        let seen = common::observe(&home, &args, &common::Side::Native);

        assert_eq!(common::pinned_now().as_deref(), Some(NOW), "{id}");
        assert_eq!(seen.code, Some(code), "{id}: {}", seen.stdout);
    }
}

/// Negative control: the comparison sees the approvals and step files.
#[test]
fn teach_next_output_follows_the_data() {
    strict(NOW);
    let empty = prepare_setup(&Setup {
        id: "next-control-empty",
        cli: &[],
        files: &[],
    });
    let asked = prepare_setup(&Setup {
        id: "next-control-asked",
        cli: &[],
        files: &[("approvals.json", APPROVALS)],
    });
    let done = prepare_setup(&Setup {
        id: "next-control-done",
        cli: &[],
        files: &[
            UTC,
            ("goals.yaml", SHORT_GOAL),
            ("teach/steps.jsonl", STEPS),
        ],
    });
    let a = common::observe(&empty, &["teach", "next"], &common::Side::Native);
    let b = common::observe(&asked, &["teach", "next"], &common::Side::Native);
    let c = common::observe(&done, &["teach", "next"], &common::Side::Native);
    assert_eq!(
        a.stdout,
        "next: Set a goal first\nwhy: Lessons and exercises follow your upcoming goal, and none is set yet.\n"
    );
    assert!(b
        .stdout
        .starts_with("next: Approve or reject: Merge synthetic change \u{2713}\n"));
    assert_eq!(
        c.stdout,
        "next: That is today's study time. Well done.\nwhy: You used your 10 minutes for Learn graphs.\n"
    );
}

const PLAIN: (&str, &str) = (".plaintext", "");
const GAP: (&str, &str) = (
    "tutor/gap-items.yaml",
    "items:\n- id: gap-synthetic-skill-1\n  topic: synthetic skill\n  round: skill\n  rubric: skill\n  prompt: Explain the synthetic skill.\n",
);

#[test]
fn owner_date_error_leaves_the_current_goal_alone() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "owner-date-error",
        cli: &[],
        files: &[
            PLAIN,
            (
                "goals.yaml",
                "upcoming: {title: Review, kind: learn, id: review}\n",
            ),
        ],
    });
    common::mark_test_owner(&home.data);
    common::keep(&home);
    home.oracle_inputs
        .push(home._dir.path().join("snap/.data.careerbrew-test-owner"));
    common::with_env(&mut home, "CAREERBREW_TEST_OWNER", "1");
    let (got, _) = oracle::compare_live(
        &home,
        &["goals", "set", "x", "--kind", "learn", "--date", "tomorrow"],
        true,
        "US-47 invalid owner date",
    );
    assert_eq!(got.code, Some(1));
    assert_eq!(got.stdout, "date must be a date like 2026-11-05\n");
}

#[test]
fn past_date_preserves_the_current_goal() {
    strict(NOW);
    // Intentional Python difference (#1928): reject the edit before archiving the current goal.
    let mut home = prepare_setup(&Setup {
        id: "owner-past-date",
        cli: &[],
        files: &[PLAIN, ("goals.yaml", QUEUE)],
    });
    common::mark_test_owner(&home.data);
    common::keep(&home);
    common::with_env(&mut home, "CAREERBREW_TEST_OWNER", "1");
    let before = common::observe(&home, &["goals", "show"], &common::Side::Native);
    assert_eq!(before.code, Some(0));
    assert!(before.stdout.contains("upcoming: Learn graphs [learn]"));
    let got = common::observe(
        &home,
        &[
            "goals",
            "set",
            "Expired",
            "--kind",
            "grow",
            "--date",
            "2020-01-01",
        ],
        &common::Side::Native,
    );
    assert_eq!(got.code, Some(1));
    assert!(got.stdout.contains("2020-01-01") && got.stdout.contains("today"));
    let kept = common::observe_current(&home, &["goals", "show"], &common::Side::Native);
    assert_eq!(kept.code, Some(0));
    assert_eq!(kept.stdout, before.stdout);
}

#[test]
fn goals_set_matches_python() {
    strict(NOW);
    // Route key: "goals.set". With no terminal this is the agent's refusal.
    let home = prepare_setup(&Setup {
        id: "goals-set",
        cli: &[],
        files: &[PLAIN],
    });
    assert_same(&home, &["goals", "set", "Mock loop"], true, "goals.set");
    // Route key: "goals.remove". The owner cases are in `ai_track.rs`.
    assert_same(
        &home,
        &["goals", "remove", "Mock loop"],
        true,
        "goals.remove",
    );
    assert_same(
        &home,
        &[
            "goals",
            "set",
            "Learn graphs",
            "--kind",
            "learn",
            "--date",
            "2026-12-24",
            "--minutes",
            "30",
        ],
        true,
        "goals.set options",
    );
    may_refuse(
        &Setup {
            id: "goals-set-terms",
            cli: &[],
            files: &[PLAIN, TERMS],
        },
        &["goals", "set", "Mock loop"],
        "goals.set redaction",
    );
}

/// One run with these lines on stdin: what it printed, its exit code and the
/// attempts it saved.
fn typed(
    home: &common::Home,
    args: &[&str],
    input: &str,
    side: &common::Side,
) -> (common::Observed, usize) {
    let path = home._dir.path().join("typed-input");
    let probe = || {
        common::restore(home);
        std::fs::write(&path, input).unwrap();
        let file = std::fs::File::open(&path).unwrap();
        let mut seen = if matches!(side, common::Side::Python) {
            let mut command = seed::fixture_command(home, args, 0);
            command.stdin(file);
            common::observation(home, command.output().unwrap())
        } else {
            common::observe_configured(home, args, side, |command| {
                command.stdin(file);
            })
        };
        let attempts = std::fs::read_to_string(home.data.join("tutor/attempts.jsonl"))
            .unwrap_or_default()
            .lines()
            .count();
        // A new card's id is the clock, so the files differ between two runs.
        seen.files.clear();
        serde_json::json!({"input":input,"observed":oracle::result(&seen),"attempts":attempts})
    };
    let value = if matches!(side, common::Side::Python) {
        oracle::answer(
            &format!("typed/{}", oracle::next_case()),
            oracle::start(home, args),
            probe,
        )
    } else {
        probe()
    };
    assert_eq!(value["input"], serde_json::json!(input));
    let seen = oracle::observed(value["observed"].clone());
    (seen, value["attempts"].as_u64().unwrap() as usize)
}

#[test]
fn drill_session_grades_typed_answers_as_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "drill-session-typed",
        cli: &[],
        files: &[PLAIN],
    });
    // Criteria lines past the rubric are never read: the count is one. Nothing
    // met is "again", whose interval has no random fuzz.
    let full = format!("\n{}", "n\n".repeat(20));
    for (input, saved) in [
        (full.as_str(), 1),
        ("q\n", 0),
        ("\nn\nQ\n", 0),
        ("\ny\n", 0),
    ] {
        let args = ["drill", "session", "--count", "1"];
        let python = typed(&home, &args, input, &common::Side::Python);
        let native = typed(&home, &args, input, &common::Side::Native);
        assert_eq!(native.1, saved, "{input:?}");
        assert_eq!(python, native, "{input:?}");
    }
}

/// A reviewed card with a fixed id.
const SAVED_CARD: &str = r#"{"arrays-two-pointers-1": {"card_id": 1700000000000, "state": 2, "step": null, "stability": 0.212, "difficulty": 6.4133, "due": "2026-11-21T09:00:00+00:00", "last_review": "2026-11-20T09:00:00+00:00"}}"#;

#[test]
fn a_repeat_grade_and_an_ai_goal_match_python() {
    strict(NOW);
    let graded = prepare_setup(&Setup {
        id: "drill-answer-again",
        cli: &[],
        files: &[PLAIN, ("tutor/cards.json", SAVED_CARD)],
    });
    // Nothing met is "again": its interval has no random fuzz.
    assert_same(
        &graded,
        &["drill", "answer", "arrays-two-pointers-1", "--seconds", "0"],
        true,
        "drill.answer second grade",
    );
    let ai = prepare_setup(&Setup {
        id: "drill-answer-ai",
        cli: &[],
        // A saved card keeps its id; a new card's id is the clock.
        files: &[
            PLAIN,
            ("goals.yaml", AI_DRILL_GOAL),
            ("tutor/cards.json", SAVED_CARD),
        ],
    });
    assert_same(
        &ai,
        &["drill", "answer", "arrays-two-pointers-1", "--seconds", "0"],
        true,
        "drill.answer with an AI goal",
    );
}

const AI_DRILL_GOAL: &str = "queue:\n- id: ai\n  kind: interview\n  title: AI loop\n  date: '2026-11-30'\n  topics:\n  - ai engineering\n  minutes_per_day: 30\n";

#[test]
fn drill_answer_matches_python() {
    strict(NOW);
    // Route key: "drill.answer": only the errors raised before any write.
    let home = prepare_setup(&Setup {
        id: "drill-answer",
        cli: &[],
        files: &[PLAIN, GAP],
    });
    assert_same(
        &home,
        &["drill", "answer", "no-such-item"],
        true,
        "drill.answer unknown item",
    );
    assert_same(
        &home,
        &["drill", "answer", "it's-missing", "--met", "a"],
        true,
        "drill.answer unknown item with a quote",
    );
    assert_same(
        &home,
        &[
            "drill",
            "answer",
            "arrays-two-pointers-1",
            "--met",
            "zz, clarify, aa,zz",
        ],
        true,
        "drill.answer unknown criteria",
    );
    assert_same(
        &home,
        &["drill", "answer", "gap-synthetic-skill-1", "--met", "nope"],
        true,
        "drill.answer unknown criteria on a gap item",
    );
    // An unreadable card must never be replaced with a new schedule.
    refuses_natively(
        &Setup {
            id: "drill-answer-grade",
            cli: &[],
            files: &[PLAIN, ("tutor/cards.json", r#"{"old":{}}"#)],
        },
        &[
            "drill",
            "answer",
            "arrays-two-pointers-1",
            "--met",
            "clarify",
        ],
        "drill.answer malformed card",
    );
    may_refuse(
        &Setup {
            id: "drill-answer-corp",
            cli: &[],
            files: &[PLAIN, CORPORATE],
        },
        &["drill", "answer", "no-such-item"],
        "drill.answer corporate",
    );
}

#[test]
fn drill_speak_matches_python() {
    strict(NOW);
    // Route key: "drill.speak": proposals and worked lessons record no attempt.
    let home = prepare_setup(&Setup {
        id: "drill-speak",
        cli: &[],
        files: &[PLAIN],
    });
    assert_same(
        &home,
        &["drill", "speak", "sd-staff-feed-1-worked"],
        true,
        "drill.speak worked lesson",
    );
    assert_same(
        &home,
        &["drill", "speak", "no-such-item"],
        true,
        "drill.speak unknown item",
    );
    assert_same(
        &home,
        &["drill", "speak", "arrays-two-pointers-1"],
        true,
        "drill.speak no answer",
    );
    assert_same(
        &home,
        &["drill", "speak", "arrays-two-pointers-1", "--text", " \t "],
        true,
        "drill.speak blank answer",
    );
    assert_same(
        &home,
        &[
            "drill",
            "speak",
            "arrays-two-pointers-1",
            "--audio",
            "answer.wav",
        ],
        true,
        "drill.speak audio with no engine",
    );
    for answer in [
        "Clarify edge cases. Brute-force is O(n^2), two pointers is O(n).",
        "No clarify, no example. I don't know.",
    ] {
        assert_same(
            &home,
            &[
                "drill",
                "speak",
                "arrays-two-pointers-1",
                "--text",
                answer,
                "--seconds",
                "0",
            ],
            true,
            "drill.speak typed proposal",
        );
    }
    for files in [&[PLAIN, CORPORATE], &[PLAIN, TERMS]] {
        refuses_natively(
            &Setup {
                id: "drill-speak-guard",
                cli: &[],
                files,
            },
            &["drill", "speak", "beh-impact-1", "--text", "zebrafruit"],
            "drill.speak guard",
        );
    }
    // `--aloud` is served here (#299): the question line, then `say` when
    // it is on PATH, then the answer. A worked lesson asked aloud skips
    // the lesson view, as in Python. A silent fake `say` keeps macOS
    // runners quiet and puts `say` on PATH on Linux.
    let mut aloud = prepare_setup(&Setup {
        id: "drill-speak-aloud",
        cli: &[],
        files: &[PLAIN],
    });
    common::fake_tools(&mut aloud, &[("say", "exit 0")]);
    for item in ["arrays-two-pointers-1", "sd-staff-feed-1-worked"] {
        assert_same(
            &aloud,
            &["drill", "speak", item, "--aloud"],
            true,
            "drill.speak aloud",
        );
    }
    assert_same(
        &aloud,
        &[
            "drill",
            "speak",
            "arrays-two-pointers-1",
            "--aloud",
            "--text",
            "Clarify edge cases first.",
        ],
        true,
        "drill.speak aloud typed proposal",
    );
    let engine = prepare_setup(&Setup {
        id: "drill-speak-engine",
        cli: &[],
        files: &[
            PLAIN,
            (
                "settings.yaml",
                "stt_command: tests/fixtures/voice/fake-stt.sh {audio}\n",
            ),
        ],
    });
    for audio in ["answer.wav", "tests/fixtures/voice/behavioral-answer.wav"] {
        assert_same(
            &engine,
            &[
                "drill",
                "speak",
                "beh-impact-1",
                "--audio",
                audio,
                "--text",
                "ignored",
                "--seconds",
                "42",
            ],
            true,
            "drill.speak audio takes precedence",
        );
    }
}

#[test]
fn drill_speak_converts_and_discards_audio() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "drill-speak-whisper",
        cli: &[],
        files: &[
            PLAIN,
            ("settings.yaml", "stt_model: '~/model with spaces'\n"),
        ],
    });
    std::fs::write(
        home._dir
            .path()
            .join("snap")
            .join("home")
            .join("model with spaces"),
        b"synthetic",
    )
    .unwrap();
    common::fake_tools(
        &mut home,
        &[
            (
                "ffmpeg",
                r#"[ "$6 $7 $8 $9" = "-ar 16000 -ac 1" ] || exit 2
printf synthetic > "${10}""#,
            ),
            (
                "whisper-cli",
                r#"[ "$1 $2 $3" = "-nt -np -m" ] && [ "$4" = "$HOME/model with spaces" ] && [ "$5" = "-f" ] && [ "$(cat "$6")" = synthetic ] || exit 3
printf '[00:01] The situation was ephemeralcanary\n'"#,
            ),
        ],
    );
    let tmp = home._dir.path().join("scratch");
    std::fs::create_dir(&tmp).unwrap();
    common::with_env(&mut home, "TMPDIR", tmp.to_str().unwrap());
    let args = [
        "drill",
        "speak",
        "beh-impact-1",
        "--audio",
        "tests/fixtures/voice/behavioral-answer.txt",
    ];
    assert_same(&home, &args, true, "drill.speak converted audio");
    let result = common::observe(&home, &args, &common::Side::Native);
    assert_eq!(result.code, Some(0));
    assert!(result
        .stdout
        .contains("Transcript: The situation was ephemeralcanary"));
    assert!(tmp.read_dir().unwrap().next().is_none());
    assert!(!result
        .events
        .iter()
        .any(|row| row.contains("ephemeralcanary")));
    assert!(!home.data.join("tutor/attempts.jsonl").exists());
}

#[test]
fn drill_session_matches_python() {
    strict(NOW);
    // Route key: "drill.session". The harness gives stdin `/dev/null`, so
    // input ends at the first prompt and nothing is graded.
    let home = prepare_setup(&Setup {
        id: "drill-session",
        cli: &[],
        files: &[PLAIN],
    });
    assert_same(&home, &["drill", "session"], true, "drill.session closed");
    assert_same(
        &home,
        &["drill", "session", "--count", "0"],
        true,
        "drill.session none",
    );
    assert_same(
        &home,
        &["drill", "session", "--count", "3"],
        true,
        "drill.session three",
    );
    let gap = prepare_setup(&Setup {
        id: "drill-session-gap",
        cli: &[],
        files: &[PLAIN, GAP],
    });
    assert_same(&gap, &["drill", "session"], true, "drill.session gap");
    // Negative control: a saved card makes mastery read FSRS state.
    may_refuse(
        &Setup {
            id: "drill-session-cards",
            cli: &[],
            files: &[PLAIN, ("tutor/attempts.jsonl", "")],
        },
        &["drill", "session"],
        "drill.session attempts",
    );
    may_refuse(
        &Setup {
            id: "drill-session-terms",
            cli: &[],
            files: &[PLAIN, TERMS],
        },
        &["drill", "session"],
        "drill.session redaction",
    );
}

/// Every command prints through `say`: with terms to redact, the native
/// lines are Python's lines.
#[test]
fn lines_are_redacted_as_say_does() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "say-terms",
        cli: SEED,
        files: &[PLAIN, SAY_TERMS, ("goals.yaml", QUEUE)],
    });
    let native = |args: &[&str]| common::observe(&home, args, &common::Side::Native).stdout;
    let cases: [(&[&str], &str); 6] = [
        (
            &["goals", "set", "Mock loop"],
            "only you set [REDACTED]: run this in your own terminal, or use [REDACTED] in the web app\n",
        ),
        (
            &["teach", "feedback", "a second note"],
            "thanks: it becomes a [REDACTED] in `careerbrew teach [REDACTED]s`\n",
        ),
        // The `error:` line of `cli.main` is one `say` text too.
        (
            &["drill", "answer", "nosuch", "--met", "a"],
            "error: '[REDACTED] nosuch (see `careerbrew drill list`)'\n",
        ),
        (
            &["drill", "speak", "nosuch"],
            "[REDACTED] nosuch (see `careerbrew drill list`)\n",
        ),
        (
            &["drill", "session", "--count", "0"],
            "[REDACTED]: 0 item(s). Progress: careerbrew drill progress\n",
        ),
        (
            &["goals", "add-long-term", "Lead a team"],
            "only you set [REDACTED]: run this in your own terminal, or use [REDACTED] in the web app\n",
        ),
    ];
    for (args, line) in cases {
        assert!(assert_same(&home, args, true, "say-terms"), "{args:?}");
        assert_eq!(native(args), line, "{args:?}");
    }
    assert!(assert_same(&home, &["goals", "show"], true, "say-terms"));
    let shown = native(&["goals", "show"]);
    assert!(
        shown.starts_with("long-term: Reach [REDACTED] (by 2027-06-01)\n"),
        "{shown}"
    );
    assert!(assert_same(
        &home,
        &["teach", "improvements"],
        true,
        "say-terms"
    ));
    let proposals = native(&["teach", "improvements"]);
    assert!(
        proposals.contains("1 [REDACTED](s) proposed \u{b7} teaching rules "),
        "{proposals}"
    );
    // After the engine runs, `drill speak` cannot refuse: each text is
    // redacted on its own.
    let speak = [
        "drill",
        "speak",
        "arrays-two-pointers-1",
        "--text",
        "use two pointers from both ends",
        "--seconds",
        "0",
    ];
    assert!(assert_same(&home, &speak, true, "say-terms"));
    let proposal = native(&speak);
    assert!(
        proposal.starts_with("[REDACTED]: Given a sorted array")
            && proposal.contains("\nNot [REDACTED]: the keyword grade is a [REDACTED]. Check")
            && proposal.ends_with(
                "\n  careerbrew drill answer arrays-two-pointers-1 --met approach --seconds 0\n"
            ),
        "{proposal}"
    );
    // The `input()` prompt is not a `say` text: it stays as it is.
    assert!(assert_same(&home, &["drill", "session"], true, "say-terms"));
    let session = native(&["drill", "session"]);
    assert!(
        session.ends_with(
            "\nAnswer out loud or on paper, then press Enter to grade... \n[REDACTED]: 0 item(s). Progress: careerbrew drill progress\n"
        ),
        "{session}"
    );

    // `next: ...` and `why: ...` are one text: a term matches across the
    // line break, as in Python.
    let bare = prepare_setup(&Setup {
        id: "say-terms-bare",
        cli: &[],
        files: &[PLAIN, SAY_TERMS],
    });
    assert!(assert_same(&bare, &["teach", "next"], true, "say-terms"));
    assert_eq!(
        common::observe(&bare, &["teach", "next"], &common::Side::Native).stdout,
        "next: Set a goal [REDACTED]: [REDACTED]s and exercises follow your upcoming goal, and none is set yet.\n"
    );

    // A goal text with a line break is one `say` text over two lines: the
    // list goes to Python.
    may_refuse(
        &Setup {
            id: "say-terms-break",
            cli: &[],
            files: &[
                PLAIN,
                SAY_TERMS,
                (
                    "goals.yaml",
                    "long_term:\n- id: staff\n  text: \"Reach staff\\nengineer\"\n  by: null\n",
                ),
            ],
        },
        &["goals", "show"],
        "goals.show line break",
    );
    // Seed the same synthetic plugin files in replay and in the pinned recorder.
    let plugin = prepare_setup(&Setup {
        id: "say-terms-plugin",
        cli: &[],
        files: &[
            PLAIN,
            ("plugins.lock.json", r#"{"plugins":{"demo-drill-rubric":{"name":"demo-drill-rubric","origin":"plugin:demo-drill-rubric","source":"local-folder","version":"1.0.0"}}}"#),
            ("plugins/demo-drill-rubric/careerbrew-plugin.yaml", "name: demo-drill-rubric\nversion: 1.0.0\nprovides: {knowledge: items.yaml, rubrics: rubric.yaml}\nsensitive_terms: terms.txt\n"),
            ("plugins/demo-drill-rubric/items.yaml", include_str!("../../../tests/fixtures/plugin-acme/knowledge/acme-items.yaml")),
            ("plugins/demo-drill-rubric/rubric.yaml", include_str!("../../../tests/fixtures/plugin-1249-rubric/rubric.yaml")),
            ("plugins/demo-drill-rubric/terms.txt", "Synthetic goal\n"),
            ("goals.yaml", "long_term: [{id: demo, text: Synthetic goal, by: null}]\n"),
        ],
    });
    assert_same(&plugin, &["goals", "show"], true, "goals.show plugin");
    assert_same(
        &plugin,
        &[
            "drill",
            "answer",
            "acme-values-1",
            "--met",
            "missing-synthetic-criterion",
        ],
        true,
        "plugin drill criteria error",
    );
}

/// The steps the text form left to Python before: an interview company, the
/// AI track, a plugin, and the suspended cards of the owner's own deck.
#[test]
fn teach_next_and_improvements_read_every_home() {
    strict(NOW);
    let cases: [(&str, &'static [(&str, &str)]); 2] = [
        ("full-company", &[UTC, ("goals.yaml", COMPANY)]),
        (
            "full-ai",
            &[
                UTC,
                (
                    "goals.yaml",
                    "queue:\n- {id: ai, kind: job-search, title: AI role, topics: [ai engineering], minutes_per_day: 60}\n",
                ),
            ],
        ),
    ];
    for (id, files) in cases {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert_same(&home, &["teach", "next"], true, id);
    }
    let plugin = prepare_setup(&Setup {
        id: "full-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[UTC, (".plaintext", ""), ("goals.yaml", SHORT_GOAL)],
    });
    assert_same(
        &plugin,
        &["teach", "next"],
        true,
        "teach.next with a plugin",
    );
    let deck = prepare_setup(&Setup {
        id: "full-deck",
        cli: &[],
        files: &[
            UTC,
            (".plaintext", ""),
            (
                "tutor/decks/mine.yaml",
                "cards:\n- {id: mine-1, question: Q, answer: A, topic: t, tags: []}\n",
            ),
            (
                "tutor/card-meta.json",
                "{\"suspended\": [\"mine-1\", \"unknown-card\"]}",
            ),
        ],
    });
    assert_same(
        &deck,
        &["teach", "improvements"],
        true,
        "teach.improvements own deck",
    );
}

const HAND_EDITED: &str = "long_term:
- id: day
  text: Reach staff engineer
  by: 2027-06-01
- id: moment
  text: Give a talk
  by: 2027-06-01 10:30:00
- id: zoned
  text: Write a book
  by: 2027-06-01T10:30:00Z
- id: year
  text: Run a team
  by: 2028
- id: half
  text: Teach a course
  by: 2028.5
- id: zero
  text: Keep learning
  by: 0
queue:
- id: near
  kind: learn
  title: Learn graphs
  date: '2026-11-25'
  minutes_per_day: '30'
- id: study
  kind: grow
  title: Grow the craft
  minutes_per_day: '25'
";

/// #2900 rows 9 and 10: YAML dates, numbers and quoted minutes, typed by hand.
#[test]
fn goals_read_hand_edited_values_as_python() {
    strict(NOW);
    let shown: [(&str, &'static [(&str, &str)]); 2] = [
        ("show-hand", &[PLAIN, ("goals.yaml", HAND_EDITED)]),
        (
            "show-hand-work",
            &[PLAIN, CORPORATE, ("goals.yaml", HAND_EDITED)],
        ),
    ];
    for (id, files) in shown {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert_same(&home, &["goals", "show"], true, id);
    }
    let mut home = prepare_setup(&Setup {
        id: "set-hand",
        cli: &[],
        files: &[PLAIN, ("goals.yaml", HAND_EDITED)],
    });
    common::mark_test_owner(&home.data);
    common::keep(&home);
    home.oracle_inputs
        .push(home._dir.path().join("snap/.data.careerbrew-test-owner"));
    common::with_env(&mut home, "CAREERBREW_TEST_OWNER", "1");
    let (got, served) = oracle::compare_live(
        &home,
        &[
            "goals",
            "set",
            "Ship the thing",
            "--kind",
            "custom",
            "--minutes",
            "40",
        ],
        true,
        "goals.set hand-edited file",
    );
    assert!(served);
    assert_eq!(got.code, Some(0));
}

/// Let the home's commands pass as the owner's own, on both sides.
fn as_owner(home: &mut common::Home) {
    common::mark_test_owner(&home.data);
    common::keep(home);
    home.oracle_inputs
        .push(home._dir.path().join("snap/.data.careerbrew-test-owner"));
    common::with_env(home, "CAREERBREW_TEST_OWNER", "1");
}

/// #2900 row 11: a time zone that no zone file has.
#[test]
fn goals_answer_an_unknown_zone_as_python() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "unknown-zone",
        cli: &[],
        files: &[PLAIN, BAD_ZONE, ("goals.yaml", QUEUE)],
    });
    // Before the first command: a later snapshot would keep that run's events.
    as_owner(&mut home);
    assert_same(&home, &["goals", "show"], true, "goals.show unknown zone");
    assert_same(
        &home,
        &["goals", "set", "Ship it", "--kind", "custom"],
        true,
        "goals.set unknown zone",
    );
}

/// #2900 row 11: a time zone name in the wrong case. `ZoneInfo` finds it
/// only on a disk that ignores case, so the recorded answer is Linux's.
#[test]
fn goals_show_answers_a_lower_case_zone_as_python() {
    strict(NOW);
    if std::path::Path::new("/usr/share/zoneinfo/europe/berlin").is_file() {
        return;
    }
    let mut home = prepare_setup(&Setup {
        id: "show-lower-zone",
        cli: &[],
        files: &[
            PLAIN,
            ("settings.yaml", "timezone: europe/berlin\n"),
            ("goals.yaml", QUEUE),
        ],
    });
    as_owner(&mut home);
    assert_same(
        &home,
        &["goals", "show"],
        true,
        "goals.show lower-case zone",
    );
    assert_same(
        &home,
        &["goals", "set", "Ship it", "--kind", "custom"],
        true,
        "goals.set lower-case zone",
    );
}

#[cfg(unix)]
#[test]
fn retry_removed_goal_rebuilds_the_day_after_a_denied_write() {
    use std::os::unix::fs::PermissionsExt;
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "retry-goal-plan",
        cli: &[],
        files: &[PLAIN],
    });
    common::mark_test_owner(&home.data);
    common::with_env(&mut home, "CAREERBREW_TEST_OWNER", "1");
    let run = |args: &[&str]| {
        common::native_command(&home, args)
            .output()
            .unwrap()
            .status
            .code()
    };
    assert_eq!(run(&["goals", "set", "Old", "--kind", "learn"]), Some(0));
    let day = home.data.join("day");
    let blocks = || {
        let plan: serde_json::Value =
            serde_json::from_slice(&std::fs::read(day.join("plan-2026-11-20.json")).unwrap())
                .unwrap();
        plan["schedule"].as_array().unwrap().len()
    };
    assert!(blocks() > 0);
    let remove = ["goals", "remove", "Old"];
    let original = day.metadata().unwrap().permissions();
    std::fs::set_permissions(&day, std::fs::Permissions::from_mode(0o500)).unwrap();
    let failed = run(&remove);
    std::fs::set_permissions(&day, original).unwrap();
    assert_eq!(failed, Some(1));
    assert!(std::fs::read_to_string(home.data.join("goals.yaml"))
        .unwrap()
        .contains("queue: []"));
    assert_eq!(run(&remove), Some(0));
    assert_eq!(blocks(), 0);
    assert_eq!(run(&remove), Some(1));

    let dated = [
        "goals",
        "set",
        "New",
        "--kind",
        "learn",
        "--date",
        "2026-11-20",
    ];
    let original = day.metadata().unwrap().permissions();
    std::fs::set_permissions(&day, std::fs::Permissions::from_mode(0o500)).unwrap();
    let failed = run(&dated);
    std::fs::set_permissions(&day, original).unwrap();
    assert_eq!(failed, Some(1));
    let tomorrow = || {
        common::native_command(&home, &dated)
            .env("CAREERBREW_NOW", "2026-11-21T09:00:00")
            .output()
            .unwrap()
            .status
            .code()
    };
    assert_eq!(tomorrow(), Some(0));
    assert!(day.join("plan-2026-11-21.json").is_file());
    assert_eq!(tomorrow(), Some(1));
}
