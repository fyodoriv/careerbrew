//! Parity cases for the `rust-20` native handlers (`src/steps/rust20.rs`):
//! each served route key runs in fresh synthetic homes on both sides, plus
//! cases the handler must refuse and one negative control per command.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::assert_same;
#[path = "common/seed.rs"]
pub mod seed;
use common::{assert_parity_after_init_with, strict, Setup};
use seed::prepare_setup;

const NOW: &str = "2026-11-20T09:00:00";
const CORPORATE: (&str, &str) = ("machine.yaml", "role: corporate\n");
const TERMS: (&str, &str) = ("sensitive-terms.txt", "zebrafruit\n");
/// A profile that is not a map stops Python's `say`: the native side must
/// refuse, and the console script then gives Python's result.
const ODD_PROFILE: (&str, &str) = ("profile.yaml", "- one\n- two\n");
/// Terms these commands print. `body second` matches across a line break of
/// the one `library show` text; `press enter` is in a raw `input()` prompt.
const SAY_TERMS: (&str, &str) = (
    "sensitive-terms.txt",
    "heap\ncards\nqueued\nreview\nsession done\npress enter\nexplain queue\ntopic\nadded card\nback in the queue\ngraph notes\nbody second\n",
);
const PLAIN: (&str, &str) = (".plaintext", "");
const SEED: &[&[&str]] = &[&["cards", "add", "What is a heap?", "A tree with order"]];
const PUBLIC_ID: &str = "kb-b34d21ae5816";

fn refuses(setup: &Setup, args: &[&str], label: &str) {
    let home = prepare_setup(setup);
    oracle::require_refusal(&home, args, label);
}

fn role_error(setup: &Setup, args: &[&str], label: &str) {
    let home = prepare_setup(setup);
    assert_same(&home, args, true, label);
}

#[test]
fn corporate_home_refuses_study() {
    let mut home = common::prepare_setup(&Setup {
        id: "study-corporate",
        cli: &[],
        files: &[PLAIN, CORPORATE],
    });
    common::restore(&home);
    common::native_checkout(&mut home);
    for (name, args) in [
        ("study.next", &["study", "next", "--json"][..]),
        ("study.stats", &["study", "stats", "--json"]),
        (
            "study.answer",
            &[
                "study",
                "answer",
                "s1",
                "--correct",
                "yes",
                "--confidence",
                "3",
                "--json",
            ],
        ),
    ] {
        let out = common::native_command(&home, args).output().unwrap();
        assert!(!out.status.success(), "{name}");
        assert!(format!("{out:?}").contains("corporate"), "{name}: {out:?}");
    }
    assert!(!home.data.join("tutor/study-log.jsonl").exists());
}

#[test]
fn reveal_one_card_after_recall() {
    strict(NOW);
    // Native extension (#776). Python only reveals answers interactively.
    let h = oracle::prepare_setup(&Setup {
        id: "recall",
        cli: &[],
        files: &[PLAIN, TERMS, ("tutor/decks/mine.yaml",
            "cards:\n- id: recall1\n  topic: cs\n  question: First out?\n  answer: Oldest zebrafruit item\n  explanation: FIFO zebrafruit rule\n- id: numeric\n  topic: cs\n  question: Six times seven?\n  answer: 42\n")],
    });
    let run = |args: &[&str]| common::observe(&h, args, &common::Side::Native);
    let next = run(&["cards", "next", "--json"]);
    let answer: serde_json::Value = serde_json::from_str(&next.stdout).unwrap();
    let rows = answer["cards"].as_array().unwrap();
    assert!(!rows.is_empty());
    assert!(rows.iter().all(|row| row.get("answer").is_none()));
    let json = run(&["cards", "next", "--answer", "recall1", "--json"]);
    let revealed: serde_json::Value = serde_json::from_str(&json.stdout).unwrap();
    assert!(revealed["answer"].as_str().unwrap().starts_with("Oldest"));
    assert!(revealed["explanation"].as_str().unwrap().contains("FIFO"));
    assert!(!json.stdout.contains("zebrafruit"));
    assert!(run(&["cards", "next", "--help"])
        .stdout
        .contains("--answer ID"));
    let answer = run(&["cards", "next", "--answer", "recall1"]);
    assert_eq!(answer.code, Some(0));
    assert!(answer.stdout.contains("Oldest") && !answer.stdout.contains("zebrafruit"));
    let number = run(&["cards", "next", "--answer", "numeric"]);
    assert_eq!(number.code, Some(0));
    assert_eq!(number.stdout, "42\n");
    assert_eq!(run(&["cards", "next", "--answer", "missing"]).code, Some(1));
}

#[test]
fn cards_next_matches_python() {
    strict(NOW);
    // Route key: "cards.next".
    let home = prepare_setup(&Setup {
        id: "next",
        cli: SEED,
        files: &[],
    });
    assert_same(&home, &["cards", "next"], true, "cards.next default");
    assert_same(
        &home,
        &["cards", "next", "--count", "3"],
        true,
        "cards.next count",
    );
    assert_same(
        &home,
        &["cards", "next", "--json", "--count", "2"],
        true,
        "cards.next json",
    );
    assert_same(
        &home,
        &["cards", "next", "--json", "--count", "0"],
        true,
        "cards.next empty json",
    );
    let reviews = Setup {
        id: "next-bad-review",
        cli: SEED,
        files: &[("tutor/card-reviews.jsonl", "{\"card\": 7}\n")],
    };
    refuses(&reviews, &["cards", "next"], "cards.next bad review row");
    let corporate = Setup {
        id: "next-corp",
        cli: &[],
        files: &[CORPORATE],
    };
    role_error(&corporate, &["cards", "next"], "cards.next corporate");
}

#[test]
fn cards_add_matches_python() {
    strict(NOW);
    // Route key: "cards.add".
    let home = prepare_setup(&Setup {
        id: "add",
        cli: SEED,
        files: &[PLAIN],
    });
    assert_same(
        &home,
        &[
            "cards",
            "add",
            "  Why sort first? ",
            "Binary search",
            "--tags",
            "Search,,arrays",
        ],
        true,
        "cards.add tags",
    );
    assert_same(
        &home,
        &["cards", "add", "What is a heap?", "Replaced"],
        true,
        "cards.add replace",
    );
    assert_same(
        &home,
        &[
            "cards",
            "add",
            "Q in a new deck",
            "An answer",
            "--deck",
            "Side Deck!",
        ],
        true,
        "cards.add deck",
    );
    assert_same(
        &home,
        &[
            "cards",
            "add",
            "Qu'est-ce qu'un tas : « heap » ?",
            "A long answer that keeps going past the eighty column fold of the dumper, so the plain scalar wraps onto a second line",
            "--tags",
            "Ärger, spaced ",
        ],
        true,
        "cards.add unicode and folding",
    );
    assert_same(
        &home,
        &["cards", "add", "yes", "12: no #x"],
        true,
        "cards.add quoted scalars",
    );
    let empty = prepare_setup(&Setup {
        id: "add-empty",
        cli: &[],
        files: &[PLAIN],
    });
    assert_same(
        &empty,
        &["cards", "add", "First card", "First answer"],
        true,
        "cards.add first deck",
    );
    let sealed = Setup {
        id: "add-sealed",
        cli: SEED,
        files: &[],
    };
    assert_same(
        &prepare_setup(&sealed),
        &["cards", "add", "A question", "An answer"],
        true,
        "cards.add encrypted folder",
    );
    let blank = Setup {
        id: "add-blank",
        cli: SEED,
        files: &[PLAIN],
    };
    assert_same(
        &prepare_setup(&blank),
        &["cards", "add", "A question", "   "],
        true,
        "cards.add blank answer",
    );
    let odd = Setup {
        id: "add-odd",
        cli: SEED,
        files: &[PLAIN],
    };
    refuses(
        &odd,
        &["cards", "add", "A\u{1f}question", "An answer"],
        "cards.add separator",
    );
    let terms = Setup {
        id: "add-terms",
        // No seed: Python's own setup run would stop at its first `say`.
        cli: &[],
        files: &[PLAIN, ODD_PROFILE],
    };
    refuses(
        &terms,
        &["cards", "add", "A question", "An answer"],
        "cards.add redaction",
    );
    let corporate = Setup {
        id: "add-corp",
        cli: &[],
        files: &[PLAIN, CORPORATE],
    };
    role_error(
        &corporate,
        &["cards", "add", "A question", "An answer"],
        "cards.add corporate",
    );
    // Negative control: a card without an id is a Python KeyError.
    let broken = Setup {
        id: "add-broken",
        cli: &[],
        files: &[
            PLAIN,
            (
                "tutor/decks/mine.yaml",
                "cards:\n- question: q\n  answer: a\n",
            ),
        ],
    };
    refuses(
        &broken,
        &["cards", "add", "A question", "An answer"],
        "cards.add card without id",
    );
}

/// Fourteen topics over two decks, with ties, so the top-12 cut and the
/// stable order of tied topics both show.
const MANY_TOPICS: &str = "cards:
- {id: m-1, question: q1, answer: a, topic: zeta, tags: []}
- {id: m-2, question: q2, answer: a, topic: alpha, tags: []}
- {id: m-3, question: q3, answer: a, topic: alpha, tags: []}
- {id: m-4, question: q4, answer: a, topic: kappa, tags: []}
- {id: m-5, question: q5, answer: a, topic: beta, tags: []}
- {id: m-6, question: q6, answer: a, topic: gamma, tags: []}
- {id: m-7, question: q7, answer: a, topic: delta, tags: []}
- {id: m-8, question: q8, answer: a, topic: epsilon, tags: []}
- {id: m-9, question: q9, answer: a, topic: eta, tags: []}
- {id: m-10, question: q10, answer: a, topic: theta, tags: []}
- {id: m-11, question: q11, answer: a, topic: iota, tags: []}
- {id: m-12, question: q12, answer: a, topic: lambda, tags: []}
- {id: m-13, question: q13, answer: a, topic: mu, tags: []}
- {id: m-14, question: q14, answer: a, topic: a very long topic name over twenty four, tags: []}
";
const SECOND_DECK: &str = "cards:
- {id: m-2, question: q2 again, answer: a, topic: omega, tags: []}
- {id: s-1, question: s1, answer: a, topic: zeta, tags: []}
";
/// Reviews over several days: a streak, an old row outside 30 days, and
/// retention 1 of 8 (0.125, a rounding tie).
const REVIEWS: &str = r#"{"at": "2026-09-01T10:00:00+00:00", "card": "m-1", "rating": "good", "topic": "zeta"}
{"at": "2026-11-17T10:00:00+00:00", "card": "m-1", "rating": "again", "topic": "zeta"}
{"at": "2026-11-18T10:00:00.250000+00:00", "card": "m-2", "rating": "again", "topic": "omega"}
{"at": "2026-11-19T10:00:00+00:00", "card": "m-3", "rating": "again", "topic": "alpha"}
{"at": "2026-11-19T11:00:00+00:00", "card": "m-4", "rating": "again", "topic": "kappa"}
{"at": "2026-11-19T12:00:00+00:00", "card": "gone", "rating": "good", "topic": "kappa"}
{"at": "2026-11-20T08:00:00+00:00", "card": "m-5", "rating": "again", "topic": "beta"}
{"at": "2026-11-20T08:10:00+00:00", "card": "m-6", "rating": "again", "topic": "gamma"}
{"at": "2026-11-20T08:20:00+00:00", "card": "m-7", "rating": "again", "topic": "delta"}
{"at": "2026-11-20T08:30:00+00:00", "card": "m-8", "rating": "good", "topic": "epsilon", "first": true}
"#;
const STATES: &str = r#"{"m-1": {"card_id": 1, "state": 2, "step": null, "stability": 3.5, "difficulty": 5.0, "due": "2026-11-19T10:00:00+00:00", "last_review": "2026-11-17T10:00:00+00:00"},
 "m-2": {"card_id": 2, "state": 1, "step": 0, "stability": 1.0, "difficulty": 6.0, "due": "2026-11-20T20:00:00+00:00", "last_review": "2026-11-18T10:00:00+00:00"},
 "m-3": {"card_id": 3, "state": 2, "step": null, "stability": 9.0, "difficulty": 4.0, "due": "2026-12-20T20:00:00+00:00", "last_review": "2026-11-19T10:00:00+00:00"},
 "m-4": {"card_id": 4, "state": 2, "step": null, "stability": 2.0, "difficulty": 4.0, "due": "2026-11-20T08:59:59.999999+00:00", "last_review": null}}
"#;
const META: &str = r#"{"suspended": ["m-4", "not-a-card"], "lapse_base": {}}"#;

#[test]
fn cards_stats_matches_python() {
    strict(NOW);
    // Route key: "cards.stats".
    let empty = prepare_setup(&Setup {
        id: "stats-empty",
        cli: &[],
        files: &[PLAIN],
    });
    assert_same(&empty, &["cards", "stats"], true, "cards.stats empty home");
    let graded = prepare_setup(&Setup {
        id: "stats-graded",
        cli: &[
            &["cards", "add", "What is a heap?", "A tree with order"],
            &["cards", "grade", PUBLIC_ID, "again"],
        ],
        files: &[PLAIN],
    });
    assert_same(&graded, &["cards", "stats"], true, "cards.stats graded");
    let full = prepare_setup(&Setup {
        id: "stats-full",
        cli: &[],
        files: &[
            PLAIN,
            ("tutor/decks/mine.yaml", MANY_TOPICS),
            ("tutor/decks/side.yaml", SECOND_DECK),
            ("tutor/card-reviews.jsonl", REVIEWS),
            ("tutor/card-state.json", STATES),
            ("tutor/card-meta.json", META),
        ],
    });
    assert_same(&full, &["cards", "stats"], true, "cards.stats many topics");
    let corporate = Setup {
        id: "stats-corp",
        cli: &[],
        files: &[PLAIN, CORPORATE],
    };
    role_error(&corporate, &["cards", "stats"], "cards.stats corporate");
    let terms = Setup {
        id: "stats-terms",
        cli: &[],
        files: &[PLAIN, ODD_PROFILE],
    };
    refuses(&terms, &["cards", "stats"], "cards.stats redaction");
    let naive = Setup {
        id: "stats-naive",
        cli: &[],
        files: &[
            PLAIN,
            ("tutor/decks/mine.yaml", MANY_TOPICS),
            (
                "tutor/card-reviews.jsonl",
                "{\"at\": \"2026-11-19T10:00:00\", \"card\": \"m-1\", \"rating\": \"good\", \"topic\": \"zeta\"}\n",
            ),
        ],
    };
    refuses(
        &naive,
        &["cards", "stats"],
        "cards.stats naive review stamp",
    );
    // Negative control: a recent row with no topic is a Python KeyError.
    let topicless = Setup {
        id: "stats-topicless",
        cli: &[],
        files: &[
            PLAIN,
            ("tutor/decks/mine.yaml", MANY_TOPICS),
            (
                "tutor/card-reviews.jsonl",
                "{\"at\": \"2026-11-19T10:00:00+00:00\", \"card\": \"m-1\", \"rating\": \"good\"}\n",
            ),
        ],
    };
    refuses(
        &topicless,
        &["cards", "stats"],
        "cards.stats recent row without topic",
    );
}

#[test]
fn cards_unsuspend_matches_python() {
    strict(NOW);
    // Route key: "cards.unsuspend".
    let home = prepare_setup(&Setup {
        id: "unsuspend",
        cli: SEED,
        files: &[],
    });
    assert_same(
        &home,
        &["cards", "unsuspend", PUBLIC_ID],
        true,
        "cards.unsuspend public",
    );
    let meta = Setup {
        id: "unsuspend-meta",
        cli: SEED,
        files: &[
            (
                "tutor/card-meta.json",
                "{\"suspended\": [\"kb-b34d21ae5816\", \"zz-other\"], \"lapse_base\": {\"zz-other\": 2}}",
            ),
            (
                "tutor/card-reviews.jsonl",
                "{\"card\": \"kb-b34d21ae5816\", \"lapse\": true}\n{\"card\": \"kb-b34d21ae5816\", \"lapse\": false}\n",
            ),
        ],
    };
    let home = prepare_setup(&meta);
    assert_same(
        &home,
        &["cards", "unsuspend", PUBLIC_ID],
        true,
        "cards.unsuspend meta",
    );
    let unknown = Setup {
        id: "unsuspend-unknown",
        cli: SEED,
        files: &[],
    };
    assert_same(
        &prepare_setup(&unknown),
        &["cards", "unsuspend", "mine-0000000000"],
        true,
        "cards.unsuspend unknown",
    );
    let corporate = Setup {
        id: "unsuspend-corp",
        cli: &[],
        files: &[CORPORATE],
    };
    role_error(
        &corporate,
        &["cards", "unsuspend", PUBLIC_ID],
        "cards.unsuspend corporate",
    );
}

#[test]
fn cards_public_check_matches_python() {
    strict(NOW);
    // Route key: "cards.public-check".
    let home = prepare_setup(&Setup {
        id: "public-check",
        cli: &[],
        files: &[],
    });
    assert_same(
        &home,
        &["cards", "public-check"],
        true,
        "cards.public-check",
    );
    let terms = Setup {
        id: "public-check-terms",
        cli: &[],
        files: &[ODD_PROFILE],
    };
    refuses(
        &terms,
        &["cards", "public-check"],
        "cards.public-check redaction",
    );
}

const INDEX: &str = "[{\"id\": \"a1b2c3d4e5f6\", \"section\": \"guides\", \"title\": \"Graph notes\", \"file\": \"graph.md\"}, {\"id\": \"f0e1d2c3\", \"section\": \"interview\", \"title\": \"Heap tips\", \"file\": \"missing.md\"}]";

#[test]
fn library_matches_python() {
    strict(NOW);
    // Route keys: "library.list" and "library.show".
    let files: &[(&str, &str)] = &[
        ("library/notion/index.json", INDEX),
        ("library/notion/graph.md", "BFS uses a queue.\n"),
    ];
    let home = prepare_setup(&Setup {
        id: "library",
        cli: &[],
        files,
    });
    assert_same(&home, &["library", "list"], true, "library.list");
    assert_same(
        &home,
        &["library", "show", "a1b2c3d4e5f6"],
        true,
        "library.show exact",
    );
    assert_same(
        &home,
        &["library", "show", "f0e1"],
        true,
        "library.show prefix, no file",
    );
    let empty = prepare_setup(&Setup {
        id: "library-empty",
        cli: &[],
        files: &[],
    });
    assert_same(&empty, &["library", "list"], true, "library.list empty");
    let miss = Setup {
        id: "library-miss",
        cli: &[],
        files,
    };
    assert_same(
        &prepare_setup(&miss),
        &["library", "show", "zz"],
        true,
        "library.show unknown",
    );
    let bad = Setup {
        id: "library-bad",
        cli: &[],
        files: &[("library/notion/index.json", "[{\"id\": 3}]")],
    };
    refuses(&bad, &["library", "list"], "library.list bad entry");
    let corporate = Setup {
        id: "library-corp",
        cli: &[],
        files: &[CORPORATE],
    };
    role_error(&corporate, &["library", "list"], "library.list corporate");
}

#[test]
fn drill_list_matches_python() {
    strict(NOW);
    // Route key: "drill.list".
    let home = prepare_setup(&Setup {
        id: "drill",
        cli: &[],
        files: &[],
    });
    assert_same(&home, &["drill", "list"], true, "drill.list base");
    let gap = Setup {
        id: "drill-gap",
        cli: &[],
        files: &[(
            "tutor/gap-items.yaml",
            "items:\n- id: gap-queues-1\n  topic: queues\n  round: technical\n",
        )],
    };
    let home = prepare_setup(&gap);
    assert_same(&home, &["drill", "list"], true, "drill.list generated");
    let bad = Setup {
        id: "drill-bad",
        cli: &[],
        files: &[(
            "tutor/gap-items.yaml",
            "items:\n- id: gap-x-1\n  round: technical\n",
        )],
    };
    refuses(&bad, &["drill", "list"], "drill.list missing topic");
    let terms = Setup {
        id: "drill-terms",
        cli: &[],
        files: &[ODD_PROFILE],
    };
    refuses(&terms, &["drill", "list"], "drill.list redaction");
}

/// The files a `Setup` writes.
type Files = &'static [(&'static str, &'static str)];

const GAPS: (&str, &str) = (
    "jobs/strategy.json",
    "{\"skill_gaps\": [[\"kafka\", 2], [\"queues\", 1]]}",
);
const GAP_ITEMS: (&str, &str) = (
    "tutor/gap-items.yaml",
    "items:
- id: aaa-gap-kafka-1
  topic: kafka
  round: skill
  rubric: skill
  teach: \"Study K\u{e4}fka \u{2014} a log\"
  prompt: Explain kafka
  extra: [1, true, null, {a: b}]
- id: arrays-two-pointers-1
  topic: data structures
  round: coding
  rubric: coding
  origin: hand
  prompt: A replaced synthetic prompt
",
);
const OFF_FOCUS: (&str, &str) = (
    "tutor/gap-items.yaml",
    "items:\n- id: aaa-off-1\n  topic: gardening\n  round: skill\n  rubric: skill\n  prompt: Off focus\n",
);

#[test]
fn drill_next_matches_python() {
    strict(NOW);
    // Route key: "drill.next".
    let empty = prepare_setup(&Setup {
        id: "next-empty",
        cli: &[],
        files: &[],
    });
    assert_same(&empty, &["drill", "next"], true, "drill.next empty");
    assert_same(
        &empty,
        &["drill", "next", "--item", "sd-staff-feed-1-worked"],
        true,
        "week one staff worked example",
    );
    assert_same(
        &empty,
        &["drill", "next", "--json"],
        true,
        "drill.next empty json",
    );
    let gaps = prepare_setup(&Setup {
        id: "next-gaps",
        cli: &[],
        files: &[GAPS, GAP_ITEMS],
    });
    assert_same(&gaps, &["drill", "next"], true, "drill.next gaps");
    assert_same(
        &gaps,
        &["drill", "next", "--json"],
        true,
        "drill.next gaps json",
    );
    // A generated item that replaces a base one keeps its place and wins.
    let replaced = prepare_setup(&Setup {
        id: "next-replaced",
        cli: &[],
        files: &[GAP_ITEMS],
    });
    assert_same(
        &replaced,
        &["drill", "next", "--json"],
        true,
        "drill.next replaced json",
    );
    let off = prepare_setup(&Setup {
        id: "next-off-focus",
        cli: &[],
        files: &[OFF_FOCUS],
    });
    assert_same(&off, &["drill", "next"], true, "drill.next off focus");
    let encrypted = prepare_setup(&Setup {
        id: "next-encrypted",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: &[GAPS, GAP_ITEMS],
    });
    assert_same(&encrypted, &["drill", "next"], true, "drill.next encrypted");
    // One history file alone: each is read on its own.
    for (id, files) in [
        ("next-cards", ("tutor/cards.json", "{}")),
        ("next-attempts", ("tutor/attempts.jsonl", "")),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: Box::leak(Box::new([files])),
        });
        assert_same(&home, &["drill", "next"], true, id);
    }
    let cases: [(&str, Files, &[&str]); 4] = [
        ("next-corp", &[CORPORATE], &["drill", "next"]),
        ("next-terms", &[ODD_PROFILE], &["drill", "next"]),
        (
            "next-float",
            &[(
                "tutor/gap-items.yaml",
                "items:\n- id: aaa-f-1\n  topic: behavioral\n  round: x\n  weight: 1.5\n",
            )],
            &["drill", "next", "--json"],
        ),
        (
            "next-no-rubric",
            &[(
                "tutor/gap-items.yaml",
                "items:\n- id: aaa-r-1\n  topic: behavioral\n  round: x\n  prompt: P\n",
            )],
            &["drill", "next"],
        ),
    ];
    // Preserve the order of the pinned cases. Only the corporate error is native.
    for (id, files, args) in cases {
        let check = if id == "next-corp" {
            role_error
        } else {
            refuses
        };
        check(
            &Setup {
                id,
                cli: &[],
                files,
            },
            args,
            id,
        );
    }
}

/// Negative control: the comparison sees the generated items.
#[test]
fn drill_next_output_follows_the_items() {
    strict(NOW);
    let empty = prepare_setup(&Setup {
        id: "control-empty",
        cli: &[],
        files: &[],
    });
    let gaps = prepare_setup(&Setup {
        id: "control-gaps",
        cli: &[],
        files: &[GAPS, GAP_ITEMS],
    });
    let a = common::observe(&empty, &["drill", "next"], &common::Side::Native);
    let b = common::observe(&gaps, &["drill", "next"], &common::Side::Native);
    assert_ne!(a, b);
    assert!(a.stdout.starts_with("[learn] arrays-two-pointers-1 "));
    assert!(b.stdout.starts_with("[learn] aaa-gap-kafka-1 "));
}

const QUEUE_DECK: (&str, &str) = (
    "tutor/decks/mine.yaml",
    "cards:\n- id: c1\n  question: What is a heap?\n  answer: A tree with order\n  topic: cs\n- id: c2\n  question: Tell me about a conflict\n  answer: My own story\n  topic: Behavioural\n- id: c3\n  question: How can AI solve customer problems?\n  answer: Ask them\n  topic: ai\n- id: c4\n  question: What is a heap!\n  answer: The same hash\n  topic: cs\n- id: c5\n  question: Skipped one\n  answer: Skip\n  topic: cs\n- id: c6\n  question: \"Unicode \\u00ab \\u00e9 \\u00bb \\t \\\"q\\\"\"\n  answer: \"line\\nbreak \\u00fc\"\n  topic: \"\\u00fcn\\u00ef\"\n- id: c7\n  question: No answer here\n  topic: cs\n",
);
const QUEUE_DECK_B: (&str, &str) = (
    "tutor/decks/zz.yaml",
    "cards:\n- id: c1\n  question: Replaced heap question\n  answer: Later deck wins\n  topic: CS\n",
);
const QUEUE_DECK_PUBLIC: (&str, &str) = (
    "tutor/decks/public.yaml",
    "cards:\n- id: p1\n  question: A deck named public is skipped\n  answer: x\n  topic: cs\n",
);
const QUEUE_REVIEWS: (&str, &str) = (
    "tutor/card-reviews.jsonl",
    "{\"card\": \"c3\", \"rating\": \"again\"}\n{\"card\": \"c3\", \"rating\": \"again\"}\n{\"card\": \"c3\", \"rating\": \"good\"}\n{\"card\": \"c3\", \"rating\": \"again\"}\n{\"rating\": \"good\"}\n",
);
const QUEUE_SKIP: (&str, &str) = (
    "tutor/public-skipped.json",
    "{\"983302043bf9\": \"personal\", \"c11a02003cca\": \"personal\"}",
);
const QUEUE_FLAGS: (&str, &str) = (
    "tutor/explanation-flags.json",
    "{\"kb-5a98eb35e5ae\": {\"note\": \"unclear \\u00e9\", \"at\": \"2026-11-19T09:00:00+00:00\"}, \"me-x\": {\"note\": \"wrong\"}, \"kb-b34d21ae5816\": {\"note\": \"also lapsed\"}}",
);
const QUEUE_PRIVATE: (&str, &str) = (
    "tutor/private-explanations.yaml",
    "cards:\n- id: me-x\n  question: Tell me about a conflict\n  topic: behavioural\n  match:\n  - c11a02003cca\n- id: me-y\n  question: Never flagged\n  topic: cs\n",
);
const QUEUE_FILES: &[(&str, &str)] = &[
    PLAIN,
    QUEUE_DECK,
    QUEUE_DECK_B,
    QUEUE_DECK_PUBLIC,
    QUEUE_REVIEWS,
    QUEUE_SKIP,
    QUEUE_FLAGS,
    QUEUE_PRIVATE,
];

#[test]
fn cards_explain_queue_matches_python() {
    strict(NOW);
    // Route key: "cards.explain-queue".
    let home = prepare_setup(&Setup {
        id: "explain-queue",
        cli: &[],
        files: QUEUE_FILES,
    });
    let cases: &[(&[&str], &str)] = &[
        (&["cards", "explain-queue"], "cards.explain-queue text"),
        (
            &["cards", "explain-queue", "--json"],
            "cards.explain-queue json",
        ),
        (
            &["cards", "explain-queue", "--json", "--topic", "CS"],
            "cards.explain-queue topic",
        ),
        (
            &[
                "cards",
                "explain-queue",
                "--json",
                "--offset",
                "1",
                "--count",
                "2",
            ],
            "cards.explain-queue offset",
        ),
        (
            &["cards", "explain-queue", "--json", "--offset", "99"],
            "cards.explain-queue past the end",
        ),
        (
            &["cards", "explain-queue", "--json", "--count", "0"],
            "cards.explain-queue count 0",
        ),
        (
            &["cards", "explain-queue", "--topic", "nothing"],
            "cards.explain-queue text ignores topic",
        ),
    ];
    for (args, label) in cases {
        assert_same(&home, args, true, label);
    }
    let sealed = prepare_setup(&Setup {
        id: "explain-queue-sealed",
        cli: SEED,
        files: &[],
    });
    assert_same(
        &sealed,
        &["cards", "explain-queue", "--json"],
        true,
        "cards.explain-queue sealed deck",
    );
    let empty = prepare_setup(&Setup {
        id: "explain-queue-empty",
        cli: &[],
        files: &[],
    });
    assert_same(
        &empty,
        &["cards", "explain-queue"],
        true,
        "cards.explain-queue empty",
    );
    assert_same(
        &empty,
        &["cards", "explain-queue", "--json"],
        true,
        "cards.explain-queue empty json",
    );
    role_error(
        &Setup {
            id: "eq-corp",
            cli: &[],
            files: &[CORPORATE],
        },
        &["cards", "explain-queue"],
        "eq-corp",
    );
    // Shapes Python reads differently or crashes on: refused natively.
    type Case = (
        &'static str,
        &'static [(&'static str, &'static str)],
        &'static [&'static str],
    );
    let refused: &[Case] = &[
        ("eq-terms", &[ODD_PROFILE], &["cards", "explain-queue"]),
        (
            "eq-negative",
            &[PLAIN, QUEUE_DECK],
            &["cards", "explain-queue", "--json", "--offset", "-1"],
        ),
        (
            "eq-flag-text",
            &[
                PLAIN,
                (
                    "tutor/explanation-flags.json",
                    "{\"kb-5a98eb35e5ae\": \"bad\"}",
                ),
            ],
            &["cards", "explain-queue"],
        ),
        (
            "eq-review-card",
            &[
                PLAIN,
                QUEUE_DECK,
                (
                    "tutor/card-reviews.jsonl",
                    "{\"card\": 3, \"rating\": \"again\"}\n",
                ),
            ],
            &["cards", "explain-queue"],
        ),
        (
            "eq-skip-list",
            &[
                PLAIN,
                QUEUE_DECK,
                ("tutor/public-skipped.json", "[\"983302043bf9\"]"),
            ],
            &["cards", "explain-queue", "--json"],
        ),
        (
            "eq-answer-int",
            &[
                PLAIN,
                (
                    "tutor/decks/mine.yaml",
                    "cards:\n- id: c1\n  question: Q\n  answer: 12\n  topic: cs\n",
                ),
            ],
            &["cards", "explain-queue", "--json"],
        ),
    ];
    for (id, files, args) in refused {
        if *id == "eq-negative" {
            // Python counts a negative offset from the end of the queue.
            // Native names the limit instead, before any handler.
            let home = prepare_setup(&Setup {
                id,
                cli: &[],
                files,
            });
            let got = oracle::native_stop(&home, args, id);
            assert_eq!(got.code, Some(2), "{id}");
            assert!(got.stdout.is_empty() && got.events.is_empty(), "{id}");
            continue;
        }
        refuses(
            &Setup {
                id,
                cli: &[],
                files,
            },
            args,
            id,
        );
    }
}

/// Negative control: the native queue follows the data root's cards.
#[test]
fn cards_explain_queue_output_follows_the_decks() {
    strict(NOW);
    let empty = prepare_setup(&Setup {
        id: "eq-control-empty",
        cli: &[],
        files: &[PLAIN],
    });
    let full = prepare_setup(&Setup {
        id: "eq-control-full",
        cli: &[],
        files: QUEUE_FILES,
    });
    let args = ["cards", "explain-queue"];
    let a = common::observe(&empty, &args, &common::Side::Native);
    let b = common::observe(&full, &args, &common::Side::Native);
    assert_ne!(a, b);
    assert!(a.stdout.starts_with("explain queue: 0 card(s)  · prompt "));
    assert!(b.stdout.contains("new: "));
}

#[test]
fn cards_review_matches_python() {
    strict(NOW);
    // Route key: "cards.review". The harness gives every run `/dev/null` as
    // standard input, so the first prompt reads end of file.
    let home = prepare_setup(&Setup {
        id: "review",
        cli: SEED,
        files: &[PLAIN],
    });
    assert_same(
        &home,
        &["cards", "review"],
        true,
        "cards.review stops at EOF",
    );
    assert_same(
        &home,
        &["cards", "review", "--count", "0"],
        true,
        "cards.review count 0",
    );
    let graded = prepare_setup(&Setup {
        id: "review-graded",
        cli: &[
            &["cards", "add", "What is a heap?", "A tree with order"],
            &["cards", "grade", PUBLIC_ID, "good"],
        ],
        files: &[PLAIN],
    });
    assert_same(
        &graded,
        &["cards", "review", "--count", "3"],
        true,
        "cards.review after a grade",
    );
    let quiet = prepare_setup(&Setup {
        id: "review-quiet",
        cli: &[],
        files: &[PLAIN, ("settings.yaml", "cards_new_per_day: 0\n")],
    });
    assert_same(
        &quiet,
        &["cards", "review"],
        true,
        "cards.review empty queue",
    );
    let sealed = prepare_setup(&Setup {
        id: "review-sealed",
        cli: SEED,
        files: &[],
    });
    assert_same(
        &sealed,
        &["cards", "review"],
        true,
        "cards.review sealed home",
    );
    let corporate = Setup {
        id: "review-corp",
        cli: &[],
        files: &[PLAIN, CORPORATE],
    };
    role_error(&corporate, &["cards", "review"], "cards.review corporate");
    let terms = Setup {
        id: "review-terms",
        cli: &[],
        files: &[PLAIN, ODD_PROFILE],
    };
    refuses(&terms, &["cards", "review"], "cards.review redaction");
    // Negative control: a deck card with no topic is a Python KeyError.
    let topicless = Setup {
        id: "review-topicless",
        cli: &[],
        files: &[
            PLAIN,
            (
                "tutor/decks/mine.yaml",
                "cards:\n- id: m-1\n  question: Q\n",
            ),
        ],
    };
    refuses(
        &topicless,
        &["cards", "review"],
        "cards.review card without topic",
    );
}

#[test]
fn notion_reimport_keeps_saved_review_history_and_store_rows() {
    strict(NOW);
    let mut files = with(&[]);
    files.push(PLAIN);
    let h = prepare_setup(&Setup {
        id: "notion-review-reimport",
        cli: &[],
        files: Box::leak(files.into_boxed_slice()),
    });
    let run = |args: &[&str]| {
        let out = common::observe_current(&h, args, &common::Side::Native);
        assert_eq!(out.code, Some(0), "{out:?}");
    };
    run(&["import", "notion"]);
    run(&["cards", "grade", "notion-f1", "good"]);
    let paths = [
        "tutor/card-reviews.jsonl",
        "tutor/card-state.json",
        "jobs/applications.jsonl",
        "library/notion/index.json",
    ];
    let snapshot = || paths.map(|path| std::fs::read(h.data.join(path)).unwrap());
    let before = snapshot();
    assert!(String::from_utf8_lossy(&before[0]).contains("notion-f1"));
    run(&["import", "notion"]);
    assert_eq!(snapshot(), before);
}

const NOTION_MANIFEST: (&str, &str) = (
    "imports/notion/manifest.json",
    r#"{"counts": {"pages": 1, "jobs": 1, "flashcards": 2, "plan": 1, "skills": 2, "stories": 1, "past_job": 0}}"#,
);
const NOTION_ROWS: &[(&str, &str)] = &[
    NOTION_MANIFEST,
    (
        "imports/notion/pages.json",
        r#"[{"id": "p1aaaaaaaaaa", "title": "Synthetic notes", "markdown": "Some notes."}]"#,
    ),
    (
        "imports/notion/jobs.json",
        r#"[{"id": "j1bbbbbbbbbb", "title": "Examplecorp: engineer", "stage": "HR stage", "markdown": ""}]"#,
    ),
    (
        "imports/notion/flashcards.json",
        r#"[{"id": "f1", "question": "What is a queue?", "answer": "First in, first out."}, {"id": "f2", "question": "  "}]"#,
    ),
    (
        "imports/notion/plan.json",
        r#"[{"id": "g1cccccccccc", "goal": "Learn graphs", "status": "open", "markdown": ""}]"#,
    ),
    (
        "imports/notion/skills.json",
        r#"[{"id": "s1", "name": "Rust", "years": 3}, {"id": "s2", "name": "Graphs", "years": 1}]"#,
    ),
    (
        "imports/notion/stories.json",
        r#"[{"id": "t1", "title": "Fixed a flaky test", "markdown": "It was slow."}]"#,
    ),
];
const IMPORT: &[&[&str]] = &[&["import", "notion"]];

fn with(extra: &[(&'static str, &'static str)]) -> Vec<(&'static str, &'static str)> {
    let mut out = NOTION_ROWS.to_vec();
    for (name, text) in extra {
        out.retain(|(known, _)| known != name);
        out.push((name, text));
    }
    out
}

#[test]
fn import_notion_check_matches_python() {
    strict(NOW);
    // Route key: "import.notion" (with `--check`; the import itself is
    // `import_notion_matches_python`).
    let mut fresh_files = with(&[]);
    fresh_files.push(PLAIN);
    let fresh_files: &'static [(&str, &str)] = Box::leak(fresh_files.into_boxed_slice());
    let fresh = prepare_setup(&Setup {
        id: "notion-fresh",
        cli: &[],
        files: fresh_files,
    });
    assert_same(
        &fresh,
        &["import", "notion", "--check"],
        true,
        "import.notion check before the import",
    );
    let dir = format!("{}/imports/notion", fresh.data.display());
    assert_same(
        &fresh,
        &["import", "notion", "--check", "--dir", &dir],
        true,
        "import.notion check with a folder",
    );
    let done = prepare_setup(&Setup {
        id: "notion-done",
        cli: IMPORT,
        files: fresh_files,
    });
    assert_same(
        &done,
        &["import", "notion", "--check"],
        true,
        "import.notion check after the import",
    );
    let sealed_files: &'static [(&str, &str)] = Box::leak(with(&[]).into_boxed_slice());
    let sealed = prepare_setup(&Setup {
        id: "notion-sealed",
        cli: IMPORT,
        files: sealed_files,
    });
    assert_same(
        &sealed,
        &["import", "notion", "--check"],
        true,
        "import.notion check of a sealed bundle",
    );
    let none = prepare_setup(&Setup {
        id: "notion-none",
        cli: &[],
        files: &[PLAIN],
    });
    assert_same(
        &none,
        &["import", "notion", "--check"],
        true,
        "import.notion check without a bundle",
    );
    let mut short = with(&[(
        "imports/notion/skills.json",
        r#"[{"id": "s1", "name": "Rust"}]"#,
    )]);
    short.push(PLAIN);
    let short = prepare_setup(&Setup {
        id: "notion-short",
        cli: &[],
        files: Box::leak(short.into_boxed_slice()),
    });
    assert_same(
        &short,
        &["import", "notion", "--check"],
        true,
        "import.notion check with a short file",
    );
    let mut corporate = with(&[]);
    corporate.extend([PLAIN, CORPORATE]);
    role_error(
        &Setup {
            id: "notion-corp",
            cli: &[],
            files: Box::leak(corporate.into_boxed_slice()),
        },
        &["import", "notion", "--check"],
        "import.notion check corporate",
    );
    let mut terms = with(&[]);
    terms.extend([PLAIN, TERMS]);
    let quiet_terms = prepare_setup(&Setup {
        id: "notion-terms",
        cli: &[],
        files: Box::leak(terms.into_boxed_slice()),
    });
    assert_same(
        &quiet_terms,
        &["import", "notion", "--check"],
        true,
        "import.notion check with a term the line lacks",
    );
    // A term in the line itself (`pages`, in any case): `say` redacts.
    let mut matching = with(&[]);
    matching.extend([PLAIN, ("sensitive-terms.txt", "# mine\nPaGes\n")]);
    refuses(
        &Setup {
            id: "notion-match",
            cli: &[],
            files: Box::leak(matching.into_boxed_slice()),
        },
        &["import", "notion", "--check"],
        "import.notion check redaction",
    );
    let mut locked = with(&[]);
    locked.push(PLAIN);
    let plugged = prepare_setup(&Setup {
        id: "notion-plugins",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: Box::leak(locked.into_boxed_slice()),
    });
    assert_same(
        &plugged,
        &["import", "notion", "--check"],
        true,
        "import.notion check with a plugin",
    );
    assert_same(
        &plugged,
        &["import", "notion"],
        true,
        "import.notion with a plugin",
    );
    // Negative control: a count of `true` equals 1 in Python's compare.
    let mut truthy = with(&[(
        "imports/notion/manifest.json",
        r#"{"counts": {"pages": true, "jobs": 1, "flashcards": 2, "plan": 1, "skills": 2, "stories": 1, "past_job": 0}}"#,
    )]);
    truthy.push(PLAIN);
    refuses(
        &Setup {
            id: "notion-truthy",
            cli: &[],
            files: Box::leak(truthy.into_boxed_slice()),
        },
        &["import", "notion", "--check"],
        "import.notion check with a boolean count",
    );
}

/// A bundle with every kind and the shapes the import reads: sections,
/// mapped, unmapped and missing stages, each date form, skill years as a
/// float, text, null and `true`, a skill twice in two cases, Markdown in
/// card questions, cards with no answer or no question, and past jobs with
/// and without people.
const RICH: &[(&str, &str)] = &[
    (
        "imports/notion/manifest.json",
        r#"{"counts": {"pages": 2, "jobs": 6, "flashcards": 4, "plan": 1, "skills": 4, "stories": 2, "past_job": 2}}"#,
    ),
    (
        "imports/notion/pages.json",
        r#"[{"id": "p1aaaaaaaaaa", "title": "Synthetic notes!", "markdown": "Some notes.", "path": "Career/Notes", "updated": "2026-11-01", "truncated": true}, {"id": "p2", "title": "Ünïcode Title — long", "section": "interview", "markdown": null}]"#,
    ),
    (
        "imports/notion/jobs.json",
        r#"[{"id": "j1", "title": "Examplecorp: engineer", "stage": "Resume stage", "last_their_contact": "2026-10-01T10:00:00Z", "markdown": "Notes on the role.", "salary": 150000.5}, {"id": "j2", "title": "Samplehouse : staff", "stage": "No: Onsite", "last_my_contact": "2026-09-15"}, {"id": "j3", "title": "Nocolon", "stage": "Custom stage", "created": "2026-08-01T09:30:00.123456-04:00", "markdown": "  "}, {"id": "j4", "title": "Nostage: dev"}, {"id": "j5", "title": "Later: dev", "stage": "Not started"}, {"id": "j6", "title": "Won: lead", "stage": "Hired", "created": "2026-07-04T23:30+02:00", "remote": true}]"#,
    ),
    (
        "imports/notion/flashcards.json",
        r#"[{"id": "f1", "question": "**What** is a `heap`\\?", "answer": "", "markdown": "A tree.", "tags": ["DS", "heap"]}, {"id": "f2", "question": "Plain?"}, {"id": "f3", "question": null}, {"id": "f4", "question": "__Bold__ \\[x\\] \\\\*", "answer": " Yes ", "tags": []}]"#,
    ),
    (
        "imports/notion/plan.json",
        r#"[{"id": "g1cccccccccc", "goal": "Learn graphs", "status": "open", "markdown": "Plan text"}]"#,
    ),
    (
        "imports/notion/skills.json",
        r#"[{"id": "s1", "name": "Rust", "years": 2.5, "highlight": "Ownership  "}, {"id": "s2", "name": "Python", "years": "6"}, {"id": "s3", "name": "go", "years": null, "highlight": "Goroutines"}, {"id": "s4", "name": "Go", "years": true}]"#,
    ),
    (
        "imports/notion/stories.json",
        r#"[{"id": "t1", "title": "Fixed a flaky test", "tags": [" Debugging ", "DEBUGGING", " "], "markdown": "It was slow."}, {"id": "t2", "title": "Led a migration"}]"#,
    ),
    (
        "imports/notion/past_job.json",
        r#"[{"id": "q1", "title": "Weekly 1:1s", "person": "Avery Sample", "employer": "Samplecorp", "updated": "2026-05-01", "markdown": "Talked."}, {"id": "q2", "title": "Other 1:1s"}]"#,
    ),
    // Stores an earlier import and the owner wrote.
    ("profile.yaml", "name: Sample Person\nskills:\n  python: 4\n"),
    ("sensitive-terms.txt", "zebrafruit\nSamplecorp\n"),
    (
        "jobs/applications.jsonl",
        "{\"company\": \"Manual\", \"stage\": \"applied\", \"at\": \"2026-01-01T00:00:00+00:00\"}\n\n{\"company\": \"Old\", \"origin\": \"notion\", \"notion_id\": \"x\"}\n",
    ),
    (
        "work/evidence.jsonl",
        "{\"id\": \"e1\", \"kind\": \"note\", \"title\": \"manual\", \"at\": \"2026-01-01T00:00:00+00:00\"}\n{\"id\": \"notion:old\", \"origin\": \"notion\"}\n",
    ),
    (
        "prep/stories.yaml",
        "stories:\n- id: s01\n  title: Manual story\n  competencies:\n  - ownership\n  situation: ''\n  action: ''\n  result: ''\n  added: '2026-01-02'\n- id: notion-old\n  title: Old\n  origin: notion\n",
    ),
    ("library/notion/old-page-zzzz.md", "old\n"),
    ("library/notion/keep.txt", "keep\n"),
    PLAIN,
];

fn rich(extra: &[(&'static str, &'static str)]) -> &'static [(&'static str, &'static str)] {
    let mut out = RICH.to_vec();
    for (name, text) in extra {
        out.retain(|(known, _)| known != name);
        out.push((name, text));
    }
    Box::leak(out.into_boxed_slice())
}

#[test]
fn import_notion_matches_python() {
    strict(NOW);
    // Route key: "import.notion" (the import itself, issue 294).
    let mut fresh_files = with(&[]);
    fresh_files.push(PLAIN);
    let fresh_files: &'static [(&str, &str)] = Box::leak(fresh_files.into_boxed_slice());
    // No profile yet: the import starts it from the example profile.
    let fresh = prepare_setup(&Setup {
        id: "import-fresh",
        cli: &[],
        files: fresh_files,
    });
    assert_same(&fresh, &["import", "notion"], true, "import.notion fresh");
    let dir = format!("{}/imports/notion", fresh.data.display());
    assert_same(
        &fresh,
        &["import", "notion", "--dir", &dir],
        true,
        "import.notion with a folder",
    );
    // A second import replaces what the first one wrote.
    let again = prepare_setup(&Setup {
        id: "import-again",
        cli: IMPORT,
        files: fresh_files,
    });
    assert_same(&again, &["import", "notion"], true, "import.notion again");
    let full = prepare_setup(&Setup {
        id: "import-rich",
        cli: &[],
        files: rich(&[]),
    });
    assert_same(&full, &["import", "notion"], true, "import.notion rich");
    let full_again = prepare_setup(&Setup {
        id: "import-rich-again",
        cli: IMPORT,
        files: rich(&[]),
    });
    assert!(!full_again
        .data
        .join("library/notion/old-page-zzzz.md")
        .exists());
    assert_same(
        &full_again,
        &["import", "notion"],
        true,
        "import.notion rich again",
    );
    // An import that stopped half way: a deck with an earlier card, a review
    // of it, a written page and no Library index.
    let mut cut_files = with(&[
        (
            "tutor/decks/notion.yaml",
            "cards:\n- {id: notion-f1, question: What is a queue?, answer: Old., topic: general, tags: [], source: notion}\n",
        ),
        (
            "tutor/card-reviews.jsonl",
            "{\"card\": \"notion-f1\", \"rating\": \"good\", \"at\": \"2026-11-20T08:00:00+00:00\"}\n",
        ),
        (
            "library/notion/synthetic-notes-p1aaaaaa.md",
            "Some notes.",
        ),
    ]);
    cut_files.push(PLAIN);
    let cut = prepare_setup(&Setup {
        id: "import-interrupted",
        cli: &[],
        files: Box::leak(cut_files.into_boxed_slice()),
    });
    assert_same(
        &cut,
        &["import", "notion"],
        true,
        "import.notion interrupted",
    );
    // Teach me's saved fix survives a re-import; a stale fix is pruned (#846).
    let mut fixed_files = with(&[(
        "tutor/card-overrides.json",
        r#"{
  "notion-f1": {
    "answer": "First in, first out, in O(1).",
    "previous": "First in, first out.",
    "question": "What is a queue?"
  },
  "notion-f2": {
    "answer": "kept",
    "previous": "old",
    "question": "Blank in Notion?"
  }
}"#,
    )]);
    fixed_files.push(PLAIN);
    let fixed = prepare_setup(&Setup {
        id: "import-with-fixes",
        cli: IMPORT,
        files: Box::leak(fixed_files.into_boxed_slice()),
    });
    assert_same(
        &fixed,
        &["import", "notion"],
        true,
        "import.notion with fixes",
    );

    let sealed_files: &'static [(&str, &str)] = Box::leak(with(&[]).into_boxed_slice());
    let sealed = prepare_setup(&Setup {
        id: "import-sealed",
        cli: &[],
        files: sealed_files,
    });
    assert_same(&sealed, &["import", "notion"], true, "import.notion sealed");
    let mut corporate = with(&[]);
    corporate.extend([PLAIN, CORPORATE]);
    role_error(
        &Setup {
            id: "import-corp",
            cli: &[],
            files: Box::leak(corporate.into_boxed_slice()),
        },
        &["import", "notion"],
        "import.notion corporate",
    );
    // Negative control: Python's `fromisoformat` reads a space separator;
    // this port reads only the `T` form, so it refuses.
    refuses(
        &Setup {
            id: "import-space-date",
            cli: &[],
            files: rich(&[(
                "imports/notion/past_job.json",
                r#"[{"id": "q1", "title": "Weekly", "updated": "2026-05-01 10:00:00"}, {"id": "q2", "title": "Other"}]"#,
            )]),
        },
        &["import", "notion"],
        "import.notion space date",
    );
    // `glob("*.md")` lists a hidden page too.
    refuses(
        &Setup {
            id: "import-hidden-md",
            cli: &[],
            files: rich(&[("library/notion/.hidden.md", "x\n")]),
        },
        &["import", "notion"],
        "import.notion hidden page",
    );
    // A new leak term that the printed counts hold: `say` redacts.
    refuses(
        &Setup {
            id: "import-new-term",
            cli: &[],
            files: rich(&[(
                "imports/notion/past_job.json",
                r#"[{"id": "q1", "title": "Weekly", "employer": "Pages"}, {"id": "q2", "title": "Other"}]"#,
            )]),
        },
        &["import", "notion"],
        "import.notion new term in a line",
    );
    // Tags as text: Python iterates its characters.
    refuses(
        &Setup {
            id: "import-text-tags",
            cli: &[],
            files: rich(&[(
                "imports/notion/flashcards.json",
                r#"[{"id": "f1", "question": "Q?", "tags": "abc"}, {"id": "f2"}, {"id": "f3"}, {"id": "f4"}]"#,
            )]),
        },
        &["import", "notion"],
        "import.notion text tags",
    );
}

// ---------- "cards.grade" (rust-28d) ----------

use careerbrew_vault::canon::Canon;

/// One graded run: the observation plus the card states and review rows it
/// wrote (plaintext homes only).
struct Graded {
    seen: common::Observed,
    states: Canon,
    reviews: Vec<Canon>,
}

fn graded(home: &common::Home, args: &[&str], side: &common::Side) -> Graded {
    let read = |name: &str| std::fs::read_to_string(home.data.join(name)).unwrap_or_default();
    let json = |text: &str| careerbrew_vault::json_yaml::json_read(text).unwrap();
    let probe = || {
        let seen = if matches!(side, common::Side::Python) {
            common::restore(home);
            let out = seed::fixture_command(home, args, 0).output().unwrap();
            common::observation(home, out)
        } else {
            common::observe(home, args, side)
        };
        serde_json::json!({"args":args,"observed":oracle::result(&seen),
           "state":read("tutor/card-state.json"),"reviews":read("tutor/card-reviews.jsonl")})
    };
    let value = if matches!(side, common::Side::Python) {
        oracle::answer(
            &format!("grade/{}", oracle::next_case()),
            oracle::start(home, args),
            probe,
        )
    } else {
        probe()
    };
    assert_eq!(value["args"], serde_json::json!(args));
    Graded {
        seen: oracle::observed(value["observed"].clone()),
        states: json(value["state"].as_str().unwrap()),
        reviews: value["reviews"]
            .as_str()
            .unwrap()
            .lines()
            .map(json)
            .collect(),
    }
}

/// `value[key]` for a JSON object read as `Canon`.
fn field<'a>(value: &'a Canon, key: &str) -> &'a Canon {
    let Canon::Map(pairs) = value else {
        panic!("not a map: {value:?}");
    };
    pairs
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
        .map(|(_, v)| v)
        .unwrap_or_else(|| panic!("no {key} in {value:?}"))
}

/// A copy of a JSON object with `key` set to null.
fn without(value: &Canon, key: &str) -> Canon {
    let Canon::Map(pairs) = value else {
        panic!("not a map: {value:?}");
    };
    Canon::Map(
        pairs
            .iter()
            .map(|(k, v)| {
                if matches!(k, Canon::Str(k) if k == key) {
                    (k.clone(), Canon::Null)
                } else {
                    (k.clone(), v.clone())
                }
            })
            .collect(),
    )
}

fn as_text(value: &Canon) -> &str {
    let Canon::Str(text) = value else {
        panic!("not text: {value:?}");
    };
    text
}

/// Days since 1970-01-01 of a `YYYY-MM-DD...` stamp.
fn day_number(stamp: &str) -> i64 {
    let y: i64 = stamp[..4].parse().unwrap();
    let m: i64 = stamp[5..7].parse().unwrap();
    let d: i64 = stamp[8..10].parse().unwrap();
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// A first review: py-fsrs gives the new card a wall-clock `card_id`, so
/// the two sides differ in that field only. Every other byte of stdout,
/// the review row, the state and the event rows must match, and the file
/// list must match apart from the state file's digest.
fn first_grade_matches(home: &common::Home, rating: &str) {
    let args = ["cards", "grade", PUBLIC_ID, rating];
    let want = graded(home, &args, &common::Side::Python);
    for side in [common::Side::Native, common::Side::Console] {
        if matches!(side, common::Side::Console) && !oracle::recording() {
            continue;
        }
        let got = graded(home, &args, &side);
        assert_eq!(got.seen.code, want.seen.code, "{rating}");
        assert_eq!(got.seen.stdout, want.seen.stdout, "{rating}");
        assert_eq!(got.seen.events, want.seen.events, "{rating}");
        assert_eq!(got.reviews, want.reviews, "{rating}");
        let got_state = field(&got.states, PUBLIC_ID);
        let want_state = field(&want.states, PUBLIC_ID);
        assert_eq!(
            without(got_state, "card_id"),
            without(want_state, "card_id"),
            "{rating}"
        );
        // The record has a fixed id. Check the current run against its own clock.
        let id = |state: &Canon| -> i64 {
            let Canon::Int(id) = field(state, "card_id") else {
                panic!("card_id {state:?}");
            };
            id.to_string().parse().unwrap()
        };
        assert!(
            (id(got_state)
                - std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_millis() as i64)
                .abs()
                < 600_000,
            "{got_state:?} {want_state:?}"
        );
        let other = |files: &[String]| -> Vec<String> {
            files
                .iter()
                .map(|line| {
                    if line.starts_with("tutor/card-state.json ") {
                        "tutor/card-state.json".to_owned()
                    } else {
                        line.clone()
                    }
                })
                .collect()
        };
        assert_eq!(other(&got.seen.files), other(&want.seen.files), "{rating}");
    }
}

#[test]
fn cards_grade_first_reviews_match_python() {
    strict(NOW);
    // Route key: "cards.grade". Again, hard and good stay in Learning:
    // py-fsrs does not fuzz them.
    let home = prepare_setup(&Setup {
        id: "grade-first",
        cli: SEED,
        files: &[PLAIN],
    });
    for rating in ["again", "hard", "good"] {
        first_grade_matches(&home, rating);
    }
}

/// Later reviews read the card id from the saved state, so every byte
/// matches: reviews of a Learning card (one graduates with 2 days, below
/// the fuzz floor) and a lapse of a Review card into Relearning.
#[test]
fn cards_grade_later_reviews_match_python_byte_for_byte() {
    strict(NOW);
    let learning = prepare_setup(&Setup {
        id: "grade-learning",
        cli: &[
            &["cards", "add", "What is a heap?", "A tree with order"],
            &["cards", "grade", PUBLIC_ID, "good"],
        ],
        files: &[PLAIN],
    });
    for rating in ["again", "hard", "good"] {
        assert_same(
            &learning,
            &["cards", "grade", PUBLIC_ID, rating],
            true,
            "cards.grade in learning",
        );
    }
    let review = prepare_setup(&Setup {
        id: "grade-review",
        cli: &[
            &["cards", "add", "What is a heap?", "A tree with order"],
            &["cards", "grade", PUBLIC_ID, "easy"],
        ],
        files: &[PLAIN],
    });
    assert_same(
        &review,
        &["cards", "grade", PUBLIC_ID, "again"],
        true,
        "cards.grade lapse",
    );
}

/// `Card.from_dict` ignores a key it does not know, and the next save
/// writes the state without it (#1995).
#[test]
fn cards_grade_and_review_read_a_state_with_one_more_key() {
    strict(NOW);
    const MORE: &str = r#"{"kb-b34d21ae5816": {"card_id": 7, "difficulty": 2.118103970459016, "due": "2026-11-20T08:00:00+00:00", "last_review": "2026-11-20T07:50:00+00:00", "stability": 2.3065, "state": 1, "step": 1, "suspended": true}}
"#;
    let home = prepare_setup(&Setup {
        id: "grade-more-keys",
        cli: &[&["cards", "add", "What is a heap?", "A tree with order"]],
        files: &[PLAIN, ("tutor/card-state.json", MORE)],
    });
    assert_same(
        &home,
        &["cards", "grade", PUBLIC_ID, "hard"],
        true,
        "cards.grade with one more key",
    );
    assert_same(
        &home,
        &["cards", "review", "--count", "1"],
        true,
        "cards.review with one more key",
    );
}

/// An "easy" first review graduates to Review with an 8-day interval,
/// which py-fsrs fuzzes to 6 to 11 days with `random()`. Both sides' due
/// must land in that range; every other field must match.
#[test]
fn cards_grade_fuzzed_interval_lands_in_the_py_fsrs_range() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "grade-easy",
        cli: SEED,
        files: &[PLAIN],
    });
    let args = ["cards", "grade", PUBLIC_ID, "easy"];
    let want = graded(&home, &args, &common::Side::Python);
    let got = graded(&home, &args, &common::Side::Native);
    assert_eq!(got.seen.code, Some(0));
    assert_eq!(got.seen.events, want.seen.events);
    for side in [&got, &want] {
        let row = side.reviews.last().unwrap();
        let state = field(&side.states, PUBLIC_ID);
        assert_eq!(field(state, "state"), &Canon::Int(2.into()));
        assert_eq!(field(state, "stability"), &Canon::Float(8.2956));
        assert_eq!(field(state, "difficulty"), &Canon::Float(1.0));
        let (due, at) = (as_text(field(row, "due")), as_text(field(row, "at")));
        assert_eq!(as_text(field(state, "due")), due);
        assert_eq!(due[10..], at[10..], "whole days");
        let span = day_number(due) - day_number(at);
        assert!((6..=11).contains(&span), "{span} {row:?}");
        assert_eq!(
            side.seen.stdout,
            format!("{PUBLIC_ID}: easy; next review {}\n", &due[..10])
        );
    }
    assert_eq!(
        without(got.reviews.last().unwrap(), "due"),
        without(want.reviews.last().unwrap(), "due")
    );
    assert_eq!(
        without(&without(field(&got.states, PUBLIC_ID), "due"), "card_id"),
        without(&without(field(&want.states, PUBLIC_ID), "due"), "card_id")
    );
}

/// Python's errors (an unknown or suspended card) print natively; an input
/// the port does not read the same way refuses, and the console script
/// prints Python's result.
#[test]
fn cards_grade_refuses_what_python_must_run() {
    strict(NOW);
    let unknown = Setup {
        id: "grade-unknown",
        cli: SEED,
        files: &[PLAIN],
    };
    assert_same(
        &prepare_setup(&unknown),
        &["cards", "grade", "no-such-card", "good"],
        true,
        "cards.grade unknown",
    );
    let suspended = Setup {
        id: "grade-suspended",
        cli: SEED,
        files: &[
            PLAIN,
            (
                "tutor/card-meta.json",
                "{\"suspended\": [\"kb-b34d21ae5816\"]}",
            ),
        ],
    };
    assert_same(
        &prepare_setup(&suspended),
        &["cards", "grade", PUBLIC_ID, "good"],
        true,
        "cards.grade suspended",
    );
    // A whole-number stability: py-fsrs rewrites it as a float.
    let odd = Setup {
        id: "grade-odd-state",
        cli: SEED,
        files: &[
            PLAIN,
            (
                "tutor/card-state.json",
                "{\"kb-b34d21ae5816\": {\"card_id\": 1, \"difficulty\": 5.0, \"due\": \"2026-11-19T09:00:00+00:00\", \"last_review\": \"2026-11-16T09:00:00+00:00\", \"stability\": 3, \"state\": 2, \"step\": null}}",
            ),
        ],
    };
    refuses(
        &odd,
        &["cards", "grade", PUBLIC_ID, "again"],
        "cards.grade odd state",
    );
    let corporate = Setup {
        id: "grade-corp",
        cli: &[],
        files: &[CORPORATE],
    };
    role_error(
        &corporate,
        &["cards", "grade", PUBLIC_ID, "good"],
        "cards.grade corporate",
    );
    let home = prepare_setup(&Setup {
        id: "grade-terms",
        // No seed: Python's own setup run would stop at its first `say`.
        cli: &[],
        files: &[PLAIN, ODD_PROFILE],
    });
    common::assert_refused(
        &home,
        &["cards", "grade", PUBLIC_ID, "good"],
        "cards.grade terms",
    );
}

#[test]
fn cards_grade_uses_configured_day_across_utc_midnight() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "grade-local",
        cli: SEED,
        files: &[PLAIN, ("settings.yaml", "timezone: Pacific/Kiritimati\n")],
    });
    first_grade_matches(&home, "again");
}

/// Every command prints through `say`: with terms to redact, the native
/// lines are Python's lines.
#[test]
fn lines_are_redacted_as_say_does() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "say-terms",
        cli: SEED,
        files: &[
            PLAIN,
            SAY_TERMS,
            (
                "library/notion/index.json",
                "[{\"id\": \"a1b2c3d4e5f6\", \"section\": \"guides\", \"title\": \"Graph notes\", \"file\": \"graph.md\"}]",
            ),
            (
                "library/notion/graph.md",
                "Graph notes body.\nSecond line on heaps.\n",
            ),
        ],
    });
    let native = |args: &[&str]| common::observe(&home, args, &common::Side::Native).stdout;
    let served: [&[&str]; 13] = [
        &["cards", "next"],
        &["cards", "next", "--json"],
        &["cards", "add", "What is a queue?", "First in first out"],
        &["cards", "stats"],
        &["cards", "unsuspend", PUBLIC_ID],
        &["cards", "public-check"],
        &["cards", "explain-queue"],
        &["cards", "explain-queue", "--json"],
        &["library", "list"],
        &["library", "show", "a1b2c3d4"],
        &["drill", "list"],
        &["drill", "next"],
        &["cards", "review"],
    ];
    for args in served {
        assert!(assert_same(&home, args, true, "say-terms"), "{args:?}");
    }
    let exact: [(&[&str], &str); 4] = [
        (
            &["cards", "unsuspend", PUBLIC_ID],
            "kb-b34d21ae5816 is [REDACTED]\n",
        ),
        (&["library", "list"], "guides    a1b2c3d4  [REDACTED]\n"),
        // One `say` text: a term matches across the line break, as in Python.
        (
            &["library", "show", "a1b2c3d4"],
            "# [REDACTED]\n\n[REDACTED] [REDACTED] line on [REDACTED]s.\n\n",
        ),
        (
            &["cards", "review", "--count", "0"],
            "[REDACTED]: 0 card(s); due now 0, [REDACTED]ed today 0\n",
        ),
    ];
    for (args, text) in exact {
        assert_eq!(native(args), text, "{args:?}");
    }
    let added = native(&["cards", "add", "What is a queue?", "First in first out"]);
    assert!(
        added.starts_with("[REDACTED] mine-") && added.ends_with(" to deck mine\n"),
        "{added}"
    );
    let queue = native(&["cards", "next"]);
    assert!(
        queue.ends_with(" card(s) [REDACTED]. [REDACTED]: careerbrew [REDACTED] [REDACTED]\n"),
        "{queue}"
    );
    // A JSON text printed with `say` is redacted as one text, keys too.
    let json = native(&["cards", "next", "--json"]);
    assert!(json.contains("\"[REDACTED]\": "), "{json}");
    // `explain-queue --json` is a plain `print`: nothing is redacted.
    let raw = native(&["cards", "explain-queue", "--json"]);
    assert!(raw.contains("heap") && !raw.contains("[REDACTED]"), "{raw}");
    // The `input()` prompt is not a `say` text: it stays as it is.
    let review = native(&["cards", "review"]);
    assert!(
        review.ends_with(
            "press Enter to see the answer (q quits)... \n[REDACTED]: 0 card(s); due now 0, [REDACTED]ed today 0\n"
        ),
        "{review}"
    );
    // A grade writes a card id from the wall clock, so only its line is
    // compared here (`cards_grade_first_reviews_match_python` has the rest).
    let grade = ["cards", "grade", PUBLIC_ID, "good"];
    let want = graded(&home, &grade, &common::Side::Python).seen;
    let got = common::observe(&home, &grade, &common::Side::Native);
    assert_eq!(got.code, Some(0));
    assert_eq!(got.stdout, want.stdout);
    assert!(
        got.stdout
            .starts_with("kb-b34d21ae5816: good; next [REDACTED] "),
        "{}",
        got.stdout
    );

    // Card stats read the plugin's terms. Drill commands also read its item.
    let plugin = prepare_setup(&Setup {
        id: "say-terms-plugin",
        cli: &[
            &["plugin", "add", "tests/fixtures/plugin-acme"],
            &["plugin", "add", "tests/fixtures/plugin-1249-rubric"],
        ],
        files: &[PLAIN],
    });
    assert_same(&plugin, &["cards", "stats"], true, "cards.stats plugin");
    assert_same(&plugin, &["drill", "list"], true, "plugin drill list");
    assert_same(
        &plugin,
        &["drill", "next", "--item", "acme-values-1"],
        true,
        "plugin drill item",
    );
}

#[test]
fn drill_reads_the_last_plugin_rubric_and_the_overridden_base_item() {
    use common::{observe, Side};

    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "drill-plugin-overrides",
        cli: &[
            &[
                "plugin",
                "add",
                "tests/fixtures/plugin-1249-rubric-override",
            ],
            &["plugin", "add", "tests/fixtures/plugin-1249-rubric"],
        ],
        files: &[PLAIN],
    });
    let args = ["drill", "next", "--item", "beh-conflict-1"];
    assert_same(
        &home,
        &args,
        true,
        "a base item and plugin rubric are overridden",
    );
    let got = observe(&home, &args, &Side::Native);
    assert!(got.stdout.contains("Describe a synthetic review."));
    assert!(got.stdout.contains("Compared two synthetic options."));
    assert!(!got.stdout.contains("Named a measurable outcome."));
}

#[test]
fn broken_plugin_inputs_refuse_before_writing() {
    use common::{observe_current, restore, walk, Side};

    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "drill-broken-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-rubric"]],
        files: &[PLAIN],
    });
    let plugin = home.data.join("plugins/demo-drill-rubric");
    for (label, file, bytes) in [
        (
            "broken manifest",
            "careerbrew-plugin.yaml",
            b"name: []\n".as_slice(),
        ),
        ("unreadable rubric", "rubric.yaml", b"\xff".as_slice()),
        ("missing plugin folder", "", b"".as_slice()),
    ] {
        restore(&home);
        if file.is_empty() {
            std::fs::remove_dir_all(&plugin).unwrap();
        } else {
            std::fs::write(plugin.join(file), bytes).unwrap();
        }
        let mut before = Vec::new();
        walk(&home.data, &home.data, &mut before);
        before.sort();
        let got = observe_current(
            &home,
            &["drill", "next", "--item", "beh-conflict-1"],
            &Side::Native,
        );
        assert_eq!(got.code, Some(64), "{label}: {got:?}");
        assert!(
            got.stdout.is_empty() && got.events.is_empty(),
            "{label}: {got:?}"
        );
        assert_eq!(got.files, before, "{label}");
        if file.is_empty() {
            assert!(!plugin.exists());
        }
    }
}

#[test]
fn drill_matches_python_in_an_initialized_home() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "drill-init",
        cli: &[&["init"]],
        files: &[PLAIN],
    });
    assert!(assert_same(&home, &["drill", "next"], true, "drill next"));
    let session = ["drill", "session"];
    assert!(assert_same(&home, &session, true, "drill session"));
    let next: &[&str] = &["drill", "next"];
    assert_parity_after_init_with(
        prepare_setup,
        assert_same,
        ["drill-terms", "drill-sealed"],
        &[next, &session],
        &[next],
    );
    let staff = prepare_setup(&Setup {
        id: "drill-staff",
        cli: &[],
        files: &[PLAIN, ("settings.yaml", "target_level: Staff-Engineer\n")],
    });
    let args = ["drill", "next"];
    assert!(assert_same(&staff, &args, true, "staff topics"));
}

/// `target_level` and the team can come from a plugin. Python stops on a
/// `settings.yaml` that is not a map: that one is refused before any write.
#[test]
fn drill_refuses_a_plugin_default_and_settings_that_are_not_a_map() {
    strict(NOW);
    let plugin = prepare_setup(&Setup {
        id: "drill-plugin-level",
        cli: &[],
        files: &[
            PLAIN,
            (
                "plugins.lock.json",
                r#"{"plugins":{"example-plugin":{"name":"example-plugin","version":"1"}}}"#,
            ),
            (
                "plugins/example-plugin/careerbrew-plugin.yaml",
                "name: example-plugin\nversion: '1'\nteam_settings: teams.yaml\nsettings_defaults: {target_level: staff, selected_team: team-a}\n",
            ),
            ("plugins/example-plugin/teams.yaml", "team-a: {}\n"),
        ],
    });
    let listed = prepare_setup(&Setup {
        id: "drill-settings-list",
        cli: &[],
        files: &[PLAIN, ("settings.yaml", "- target_level\n")],
    });
    assert_same(
        &plugin,
        &["drill", "next"],
        true,
        "drill.next plugin default",
    );
    assert_same(
        &plugin,
        &["drill", "session"],
        false,
        "drill.session plugin default",
    );
    for args in [["drill", "next"], ["drill", "session"]] {
        common::assert_refused_unwritten(&listed, &args, "settings list");
    }
}

/// Keep the original name for the four recorded answers. Both commands
/// now serve the AI goal and still reject a damaged file.
#[test]
fn drill_refuses_an_ai_goal_and_a_damaged_goals_file() {
    strict(NOW);
    let ai = prepare_setup(&Setup {
        id: "drill-ai-goal",
        cli: &[],
        files: &[
            PLAIN,
            (
                "goals.yaml",
                "queue: [{id: g, kind: job-search, title: x, topics: [ai engineering]}]\n",
            ),
        ],
    });
    let damaged = prepare_setup(&Setup {
        id: "drill-damaged-goals",
        cli: &[],
        files: &[PLAIN, ("goals.yaml", "queue: [\n")],
    });
    for (home, label) in [(&ai, "AI goal"), (&damaged, "damaged goals")] {
        for args in [["drill", "next"], ["drill", "session"]] {
            let serve = label == "AI goal";
            assert_eq!(assert_same(home, &args, serve, label), serve, "{label}");
            if !serve {
                common::assert_refused_unwritten(home, &args, label);
            }
        }
    }
}

/// A level below staff keeps the core topics.
#[test]
fn drill_next_serves_a_senior_target() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "drill-senior",
        cli: &[],
        files: &[PLAIN, ("settings.yaml", "target_level: senior\n")],
    });
    assert!(assert_same(
        &home,
        &["drill", "next"],
        true,
        "senior target"
    ));
}

// ---------- "cards.review" with typed answers ----------

/// One session with `input` on standard input. A new card takes a wall-clock
/// `card_id`, so the state file's digest is left out of the comparison.
fn typed(
    home: &common::Home,
    args: &[&str],
    input: &str,
    side: &common::Side,
) -> (common::Observed, String) {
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
        let reviews =
            std::fs::read_to_string(home.data.join("tutor/card-reviews.jsonl")).unwrap_or_default();
        // A new card's id is the clock, so this file differs between two runs.
        seen.files
            .retain(|line| !line.starts_with("tutor/card-state.json "));
        serde_json::json!({"input":input,"observed":oracle::result(&seen),"reviews":reviews})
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
    (seen, value["reviews"].as_str().unwrap().to_owned())
}

#[test]
fn cards_review_grades_typed_answers_as_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "review-typed",
        cli: SEED,
        files: &[PLAIN],
    });
    let args = ["cards", "review", "--count", "3"];
    // Quit at the question, at the grade, two grades with a bad key first,
    // and input that ends at the grade.
    for input in ["q\n", "\n Q \n", "\n9\n3\nmy answer\n1\nq\n", "\n"] {
        let (want, want_rows) = typed(&home, &args, input, &common::Side::Python);
        let (got, got_rows) = typed(&home, &args, input, &common::Side::Native);
        assert_eq!(got.code, want.code, "{input:?}");
        assert_eq!(got.stdout, want.stdout, "{input:?}");
        assert_eq!(got.events, want.events, "{input:?}");
        assert_eq!(got.files, want.files, "{input:?}");
        assert_eq!(got_rows, want_rows, "{input:?}");
    }
}

#[test]
fn cards_add_without_text_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "add-empty",
        cli: &[],
        files: &[PLAIN],
    });
    for args in [["cards", "add", " ", "A"], ["cards", "add", "Q", ""]] {
        assert_same(&home, &args, true, "cards.add empty text");
    }
}

#[test]
fn a_review_time_that_does_not_exist_hands_over_before_the_first_prompt() {
    use common::{observe_current, restore, walk, Side};

    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "review-bad-time",
        cli: &[],
        files: &[PLAIN],
    });
    let log = home.data.join("tutor/card-reviews.jsonl");
    for at in [
        "2026-11-19T10:00:60+00:00",
        "2026-11-19T24:00:00+00:00",
        "2026-13-19T10:00:00+00:00",
        "2026-02-30T10:00:00+00:00",
    ] {
        restore(&home);
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();
        let row = format!(
            r#"{{"at": "{at}", "card": "m-1", "rating": "good", "topic": "zeta", "first": true}}"#
        );
        std::fs::write(&log, format!("{row}\n")).unwrap();
        let mut before = Vec::new();
        walk(&home.data, &home.data, &mut before);
        before.sort();
        let got = observe_current(&home, &["cards", "review"], &Side::Native);
        assert_eq!(got.code, Some(64), "{at}: {got:?}");
        assert!(got.stdout.is_empty(), "{at}: {got:?}");
        let mut after = Vec::new();
        walk(&home.data, &home.data, &mut after);
        after.sort();
        assert_eq!(before, after, "{at}");
    }
}

/// Normal hand-made inputs these commands once handed to Python (#2905).
#[test]
fn cards_and_drill_read_hand_made_inputs_as_python() {
    strict(NOW);
    let accented = prepare_setup(&Setup {
        id: "accented-level",
        cli: &[],
        files: &[PLAIN, ("settings.yaml", "target_level: s\u{e9}nior\n")],
    });
    assert_same(&accented, &["drill", "next"], true, "accented level");

    let linked = prepare_setup(&Setup {
        id: "linked-tutor",
        cli: &[],
        files: &[PLAIN, ("kept-tutor/gap-items.yaml", GAP_ITEMS.1)],
    });
    std::os::unix::fs::symlink("kept-tutor", linked.data.join("tutor")).unwrap();
    common::keep(&linked);
    let args = ["drill", "next", "--json"];
    assert_same(&linked, &args, true, "linked tutor folder");

    let mut named = prepare_setup(&Setup {
        id: "localtime-tz",
        cli: SEED,
        files: &[PLAIN],
    });
    common::with_env(&mut named, "TZ", ":/etc/localtime");
    assert_same(&named, &["drill", "next"], true, "drill.next TZ file");
    assert_same(&named, &["cards", "stats"], true, "cards.stats TZ file");

    let locked = prepare_setup(&Setup {
        id: "editor-lock",
        cli: &[],
        files: &[PLAIN, ("tutor/decks/mine.yaml", MANY_TOPICS)],
    });
    let lock = locked.data.join("tutor/decks/.#mine.yaml");
    std::os::unix::fs::symlink("writer@host.123:1700000000", lock).unwrap();
    common::keep(&locked);
    assert_same(&locked, &["cards", "next"], true, "cards.next lock link");
    assert_same(&locked, &["cards", "stats"], true, "cards.stats lock link");

    // A `TZ` that names the zone file takes the card's day from that file. The
    // machine is Berlin here, and the review was after its midnight, not UTC's.
    let mut berlin = prepare_setup(&Setup {
        id: "berlin-midnight",
        cli: &[],
        files: &[
            PLAIN,
            ("settings.yaml", "cards_new_per_day: 1\n"),
            ("tutor/decks/mine.yaml", MANY_TOPICS),
            ("tutor/card-reviews.jsonl", LATE_REVIEW),
            ("tutor/card-state.json", LATE_STATE),
        ],
    });
    common::with_env(&mut berlin, "TZ", "Europe/Berlin");
    let cases: [&[&str]; 2] = [&["cards", "next"], &["cards", "stats"]];
    let want = cases.map(|args| {
        assert_same(&berlin, args, true, "cards in Berlin");
        common::observe(&berlin, args, &common::Side::Native).stdout
    });
    common::with_env(&mut berlin, "TZ", "UTC");
    let utc = cases.map(|args| common::observe(&berlin, args, &common::Side::Native).stdout);
    common::with_env(&mut berlin, "TZ", ":/etc/localtime");
    let zone = "/usr/share/zoneinfo/Europe/Berlin";
    common::with_env(&mut berlin, "CAREERBREW_TEST_LOCALTIME", zone);
    for (at, args) in cases.into_iter().enumerate() {
        let got = common::observe(&berlin, args, &common::Side::Native);
        assert_ne!(want[at], utc[at], "{args:?} cannot see the zone");
        assert_eq!((got.code, &got.stdout), (Some(0), &want[at]), "{args:?}");
    }

    // `ZoneInfo` finds a zone file in another case only on a disk that ignores
    // case. On Linux it fails, so the command goes to Python; on a Mac the
    // answer is the exact name's. The recorded answer is Linux's.
    let exact = std::path::Path::new("/usr/share/zoneinfo/europe/berlin").is_file();
    let saved = prepare_setup(&Setup {
        id: "zone-case",
        cli: &[],
        files: &[
            PLAIN,
            ("settings.yaml", "timezone: europe/berlin\n"),
            ("tutor/decks/mine.yaml", MANY_TOPICS),
            ("tutor/card-reviews.jsonl", REVIEWS),
            ("tutor/card-state.json", STATES),
        ],
    });
    let args = ["cards", "stats"];
    if exact {
        let lower = common::observe(&saved, &args, &common::Side::Native);
        std::fs::write(
            saved.data.join("settings.yaml"),
            "timezone: Europe/Berlin\n",
        )
        .unwrap();
        common::keep(&saved);
        let want = common::observe(&saved, &args, &common::Side::Native);
        assert_eq!((lower.code, lower.stdout), (Some(0), want.stdout));
    } else {
        assert!(!assert_same(
            &saved,
            &args,
            false,
            "cards.stats lower-case zone"
        ));
    }
}

const LATE_REVIEW: &str = r#"{"at": "2026-11-19T23:30:00+00:00", "card": "m-1", "rating": "good", "topic": "zeta", "first": true}
"#;
const LATE_STATE: &str = r#"{"m-1": {"card_id": 1, "state": 2, "step": null, "stability": 9.0, "difficulty": 4.0, "due": "2026-12-20T20:00:00+00:00", "last_review": "2026-11-19T23:30:00+00:00"}}
"#;

const LINKED_QUESTION: &str = "What is a binary heap?";

fn public_deck(home: &mut common::Home, name: &str, cards: &[(&str, &str)]) {
    let dir = home.data.parent().unwrap().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let rows: String = cards
        .iter()
        .map(|(id, question)| {
            format!("- {{id: {id}, question: '{question}', answer: Words, topic: heaps}}\n")
        })
        .collect();
    std::fs::write(dir.join("heaps.yaml"), format!("cards:\n{rows}")).unwrap();
    common::with_env(home, "CAREERBREW_PUBLIC_CARDS", dir.to_str().unwrap());
}

fn link(home: &common::Home, id: &str, private_question: &str) {
    let hash = careerbrew_tutor::public::qhash(private_question);
    std::fs::create_dir_all(home.data.join("tutor")).unwrap();
    std::fs::write(
        home.data.join("tutor/public-links.json"),
        format!("{{\"{id}\": [\"{hash}\"]}}"),
    )
    .unwrap();
}

fn said(home: &common::Home, args: &[&str]) -> String {
    let out = common::observe_current(home, args, &common::Side::Native);
    assert_eq!(out.code, Some(0), "{out:?}");
    out.stdout
}

/// The public files hold no links (#3): a linked public card is the private
/// card again, so it adds nothing to the counts.
#[test]
fn cards_stats_uses_the_private_links() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "stats-linked",
        cli: &[],
        files: &[
            PLAIN,
            (
                "tutor/decks/mine.yaml",
                "cards:\n- {id: m-1, question: 'What does a heap give you?', answer: Words, topic: heaps}\n",
            ),
        ],
    });
    link(&home, "kb-000000000001", "What does a heap give you?");
    let other = ("kb-000000000002", "What is a trie?");
    public_deck(&mut home, "without", &[other]);
    let without = said(&home, &["cards", "stats"]);
    public_deck(
        &mut home,
        "with",
        &[("kb-000000000001", LINKED_QUESTION), other],
    );
    let stats = said(&home, &["cards", "stats"]);
    assert_eq!(stats, without);
    // The study queue holds the same cards that the counts name.
    let queue = said(&home, &["cards", "next", "--json", "--count", "10"]);
    let answer: serde_json::Value = serde_json::from_str(&queue).unwrap();
    let queue = answer["cards"].as_array().unwrap();
    assert_eq!(queue.len(), 2, "{queue:?}");
    assert!(stats.starts_with("cards 2  new 2  "), "{stats}");
}

/// A public card linked to a private one does not take its id's deck.
#[test]
fn import_notion_check_uses_the_private_links() {
    strict(NOW);
    let mut files = with(&[]);
    files.push(PLAIN);
    let mut home = prepare_setup(&Setup {
        id: "notion-linked",
        cli: &[],
        files: Box::leak(files.into_boxed_slice()),
    });
    link(&home, "notion-f1", "What is a queue?");
    let other = ("kb-000000000002", "What is a trie?");
    public_deck(&mut home, "without", &[other]);
    said(&home, &["import", "notion"]);
    let without = said(&home, &["import", "notion", "--check"]);
    public_deck(&mut home, "with", &[("notion-f1", LINKED_QUESTION), other]);
    assert_eq!(said(&home, &["import", "notion", "--check"]), without);
}

// Intentional differences from Python (#3350). Check the real native commands.
#[test]
fn duplicate_flashcards_refuse_the_whole_bundle() {
    strict(NOW);
    for second in ["Another?", "First?"] {
        let mut files = with(&[]);
        files.push(PLAIN);
        let h = prepare_setup(&Setup {
            id: "duplicate-cards",
            cli: &[],
            files: Box::leak(files.into_boxed_slice()),
        });
        let rows = serde_json::json!([
            {"id":"f1","question":"First?","answer":"Yes"},
            {"id":"f1","question":second,"answer":"Yes"}
        ]);
        std::fs::write(
            h.data.join("imports/notion/flashcards.json"),
            rows.to_string(),
        )
        .unwrap();
        for args in [&["import", "notion"][..], &["import", "notion", "--check"]] {
            let out = common::observe_current(&h, args, &common::Side::Native);
            assert!(
                out.stdout
                    .contains("Duplicate flashcard ID f1 in rows 1 and 2. Nothing imported."),
                "{out:?}"
            );
            assert_ne!(out.code, Some(0));
            for path in [
                "tutor/decks/notion.yaml",
                "library/notion/index.json",
                "jobs/notion-board.json",
                "profile.yaml",
            ] {
                assert!(!h.data.join(path).exists(), "{path}");
            }
        }
    }
}

#[test]
fn flashcard_code_keeps_operators() {
    strict(NOW);
    let mut files = with(&[(
        "imports/notion/flashcards.json",
        r#"[{"id":"f1","question":"What does `2 ** 3` return in Python?","answer":"8"},{"id":"f2","question":"*one* **two** ***three*** `* ** ***`\n```\n* ** *** __x__\n```","answer":"Stars"}]"#,
    )]);
    files.push(PLAIN);
    let h = prepare_setup(&Setup {
        id: "code-cards",
        cli: &[],
        files: Box::leak(files.into_boxed_slice()),
    });
    said(&h, &["import", "notion"]);
    let deck = std::fs::read_to_string(h.data.join("tutor/decks/notion.yaml")).unwrap();
    assert!(
        deck.contains("What does 2 ** 3 return in Python?"),
        "{deck}"
    );
    assert!(deck.contains("*one* two *three* * ** ***"), "{deck}");
    assert!(deck.contains("* ** *** __x__"), "{deck}");
}

#[test]
fn a_b_tree_keeps_its_own_answer_and_the_public_plus_card() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "plus-tree",
        cli: &[],
        files: &[PLAIN],
    });
    said(&h, &["cards", "add", "What is a B tree?", "My B tree"]);
    // Intentional difference from Python: no B+ explanation or hidden public card.
    assert_eq!(
        said(&h, &["cards", "next", "--answer", "mine-e43779a2ec"]),
        "My B tree\n"
    );
    let plus = said(&h, &["cards", "next", "--answer", "kb-50c67ccba5d9"]);
    assert!(plus.starts_with("A B+ tree"), "{plus}");
}

#[test]
fn a_saved_deck_keeps_its_ids_due_dates_and_reviews() {
    strict(NOW);
    let old = [
        PLAIN,
        ("tutor/decks/mine.yaml", "cards:\n- {id: mine-e43779a2ec, question: 'What is a B tree?', topic: trees, answer: Mine}\n"),
        ("tutor/card-state.json", r#"{"mine-e43779a2ec":{"card_id":1,"state":2,"step":null,"stability":3.5,"difficulty":5.0,"due":"2026-11-19T10:00:00+00:00","last_review":"2026-11-17T10:00:00+00:00"},"kb-50c67ccba5d9":{"card_id":2,"state":2,"step":null,"stability":4.5,"difficulty":4.0,"due":"2026-11-18T10:00:00+00:00","last_review":"2026-11-16T10:00:00+00:00"}}"#),
        ("tutor/card-reviews.jsonl",r#"{"at":"2026-11-17T10:00:00+00:00","card":"mine-e43779a2ec","rating":"good","topic":"trees"}
{"at":"2026-11-16T10:00:00+00:00","card":"kb-50c67ccba5d9","rating":"hard","topic":"trees"}
"#),
    ];
    let mut h = prepare_setup(&Setup {
        id: "saved-trees",
        cli: &[],
        files: Box::leak(Box::new(old)),
    });
    public_deck(
        &mut h,
        "trees",
        &[("kb-50c67ccba5d9", "What is a B+ tree?")],
    );
    link(&h, "kb-50c67ccba5d9", "What is a B tree?");
    assert_eq!(
        careerbrew_tutor::public::qhash("What is a B+ tree?"),
        "50c67ccba5d9"
    );
    let queue = said(&h, &["cards", "next", "--json", "--count", "10"]);
    for id in ["mine-e43779a2ec", "kb-50c67ccba5d9"] {
        assert!(queue.contains(id), "{queue}");
    }
    assert!(said(&h, &["cards", "stats"]).starts_with("cards 2  "));
    for (path, contents) in &old[1..] {
        assert_eq!(
            std::fs::read_to_string(h.data.join(path)).unwrap(),
            *contents
        );
    }
}

// Intentional difference from Python (#3350). Even an old link must not
// hide a different language or operator from the study queue.
#[test]
fn signs_distinguish_questions_in_the_study_queue() {
    strict(NOW);
    for (mine, other) in [
        ("C", "C++"),
        ("C", "C#"),
        ("C++", "C#"),
        ("NET", ".NET"),
        ("a b", "a * b"),
    ] {
        let mut h = prepare_setup(&Setup {
            id: "symbols",
            cli: &[],
            files: &[PLAIN],
        });
        public_deck(&mut h, "symbols", &[("kb-000000000001", other)]);
        link(&h, "kb-000000000001", mine);
        said(&h, &["cards", "add", mine, "Personal"]);
        let out = said(&h, &["cards", "next", "--json", "--count", "10"]);
        let queue: serde_json::Value = serde_json::from_str(&out).unwrap();
        let rows = queue["cards"].as_array().unwrap();
        assert_eq!(rows.len(), 2, "{out}");
        for question in [mine, other] {
            assert!(rows.iter().any(|row| row["question"] == question), "{out}");
        }
    }
}

// Review regressions for #3350. Use the actual queue as the publish input.
fn explanation_home(questions: &[&str]) -> common::Home {
    strict(NOW);
    let mut h = prepare_setup(&Setup {
        id: "explanation-links",
        cli: &[],
        files: &[PLAIN],
    });
    let dir = h.home.join("published");
    std::fs::create_dir_all(&dir).unwrap();
    common::with_env(&mut h, "CAREERBREW_PUBLIC_CARDS", dir.to_str().unwrap());
    for q in questions {
        said(&h, &["cards", "add", q, "Original"]);
    }
    h
}

fn explanations(h: &common::Home) -> Vec<serde_json::Value> {
    let output: serde_json::Value =
        serde_json::from_str(&said(h, &["cards", "explain-queue", "--json"])).unwrap();
    output["cards"].as_array().unwrap().clone()
}

fn publish_explanations(h: &common::Home, rows: &mut [serde_json::Value], private: bool) {
    for row in rows.iter_mut() {
        let q = row["question"].as_str().unwrap().to_owned();
        let explanation = careerbrew_tutor::public::SECTIONS
            .iter()
            .map(|heading| format!("{heading}\n{q} {}", ["detail"; 35].join(" ")))
            .collect::<Vec<_>>()
            .join("\n\n");
        row["answer"] = serde_json::json!("A synthetic answer long enough to publish.");
        row["topic"] = serde_json::json!("trees");
        row["private"] = serde_json::json!(private);
        row["explanation"] = serde_json::json!(explanation);
    }
    let path = h.home.join("batch.json");
    std::fs::write(&path, serde_json::to_vec(rows).unwrap()).unwrap();
    said(h, &["cards", "publish", path.to_str().unwrap()]);
}

fn reveal_explanation(h: &common::Home, q: &str) -> String {
    let id = format!("mine-{}", &careerbrew_tutor::digest(q)[..10]);
    said(h, &["cards", "next", "--answer", &id])
}

#[test]
fn a_saved_link_survives_public_rewording() {
    let pairs = [
        ("Explain Promise.all", "How does Promise.all work?"),
        (
            "How to use multiple cores in node?",
            "How does Node.js use multiple cores?",
        ),
    ];
    let h = explanation_home(&[pairs[0].0, pairs[1].0]);
    let mut rows = explanations(&h);
    for row in &mut rows {
        let (_, other) = pairs.iter().find(|(q, _)| row["question"] == *q).unwrap();
        row["question"] = serde_json::json!(other);
    }
    publish_explanations(&h, &mut rows, false);
    let stats = said(&h, &["cards", "stats"]);
    assert!(stats.starts_with("cards 2  "), "{stats}");
    for (mine, other) in pairs {
        assert!(reveal_explanation(&h, mine).contains(other), "{mine}");
    }
    assert!(explanations(&h).is_empty());
}

const TREES: [&str; 2] = ["What is a B tree?", "What is a B+ tree?"];

fn publish_both_trees(private: bool) {
    let mut previous = None;
    for order in [TREES, [TREES[1], TREES[0]]] {
        let h = explanation_home(&order);
        let mut rows = explanations(&h);
        assert_eq!(rows.len(), 2);
        if order != TREES {
            rows.reverse();
        }
        publish_explanations(&h, &mut rows, private);
        let path = if private {
            h.data.join("tutor/private-explanations.yaml")
        } else {
            h.home.join("published/trees.yaml")
        };
        let saved = std::fs::read_to_string(path).unwrap();
        let prefix = if private { "id: me-" } else { "id: kb-" };
        let ids = saved
            .lines()
            .filter_map(|line| line.split_once(prefix).map(|(_, id)| id))
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(ids.len(), 2, "two different stored IDs required");
        assert_ne!(rows[0]["source_id"], rows[1]["source_id"]);
        for q in TREES {
            assert!(reveal_explanation(&h, q).contains(q), "{q}");
        }
        rows.sort_by_key(|row| row["question"].to_string());
        let keys = (rows[0]["source_id"].clone(), rows[1]["source_id"].clone());
        if let Some(expected) = previous {
            assert_eq!(keys, expected);
        }
        previous = Some(keys);
    }
}

#[test]
fn public_trees_publish_together() {
    publish_both_trees(false);
}

#[test]
fn private_trees_do_not_overwrite_each_other() {
    publish_both_trees(true);
}

#[test]
fn private_plus_notes_survive_a_later_plain_tree_in_both_orders() {
    let [plain, plus] = ["B tree", "B+ tree"];
    let first = explanation_home(&[plus]);
    let mut skip = explanations(&first);
    skip[0]["skip"] = serde_json::json!(true);
    publish_explanations(&first, &mut skip, false);
    let mut private = explanations(&first);
    assert_eq!(private[0]["private"], true);
    let other = "How do leaves connect?";
    private[0]["question"] = serde_json::json!(other);
    publish_explanations(&first, &mut private, true);
    for order in [[plain, plus], [plus, plain]] {
        let h = explanation_home(&order);
        for file in [
            "tutor/public-skipped.json",
            "tutor/private-explanations.yaml",
        ] {
            std::fs::copy(first.data.join(file), h.data.join(file)).unwrap();
        }
        // Intentional Python difference. The signed source survives a later collision.
        assert!(reveal_explanation(&h, plus).contains(other));
        assert_eq!(reveal_explanation(&h, plain), "Original\n");
        let rows = explanations(&h);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["question"], plain);
        assert_eq!(rows[0]["private"], true);
        assert_eq!(rows[0]["hint"], "");
        assert_ne!(rows[0]["source_id"], skip[0]["source_id"]);

        let file = h.data.join("tutor/private-explanations.yaml");
        let hash = careerbrew_tutor::public::qhash(plus);
        let old = serde_json::json!({"cards":[{
            "id":format!("me-{hash}"),"question":other,"topic":"trees",
            "explanation":"Old notes","match":[hash]
        }]})
        .to_string();
        std::fs::write(&file, &old).unwrap();
        for q in order {
            assert!(reveal_explanation(&h, q).contains("Old notes"));
        }
        assert_eq!(explanations(&h).len(), 2);
        assert_eq!(std::fs::read_to_string(file).unwrap(), old);
        for q in order {
            let row = explanations(&h)
                .into_iter()
                .find(|r| r["question"] == q)
                .unwrap();
            publish_explanations(&h, &mut [row], true);
        }
        assert!(explanations(&h).is_empty());
    }
}

#[test]
fn private_publish_names_a_damaged_deck_without_its_contents() {
    let h = explanation_home(&["B+ tree"]);
    let mut row = explanations(&h).remove(0);
    row["private"] = serde_json::json!(true);
    row["answer"] = serde_json::json!("Links connect adjacent leaves.");
    row["explanation"] = serde_json::json!("Synthetic notes");
    let path = h.home.join("batch.json");
    std::fs::write(&path, serde_json::to_vec(&[row]).unwrap()).unwrap();
    std::fs::write(
        h.data.join("tutor/decks/damaged.yaml"),
        "cards: [synthetic-canary",
    )
    .unwrap();
    let out = common::observe_current(
        &h,
        &["cards", "publish", path.to_str().unwrap()],
        &common::Side::Native,
    );
    assert_eq!(out.code, Some(1), "{out:?}");
    assert!(out.stdout.contains("damaged.yaml"), "{out:?}");
    assert!(!out.stdout.contains("synthetic-canary"));
    assert!(!out.stdout.contains(h.data.to_str().unwrap()));
}

#[test]
fn private_rewording_wins_and_leaves_the_other_tree_private() {
    for order in [TREES, [TREES[1], TREES[0]]] {
        let h = explanation_home(&order);
        let hash = careerbrew_tutor::public::qhash(TREES[0]);
        let rows = order.map(|q| {
            serde_json::json!({
                "id":format!("public-{q}"), "question":q, "topic":"trees", "answer":"Shared answer",
                "explanation":"Shared notes", "match":[hash]
            })
        });
        std::fs::write(
            h.home.join("published/trees.yaml"),
            serde_json::json!({"cards":rows}).to_string(),
        )
        .unwrap();
        std::fs::write(
            h.data.join("tutor/public-skipped.json"),
            serde_json::json!({(hash.clone()):"personal"}).to_string(),
        )
        .unwrap();
        let pending = || {
            let rows = explanations(&h);
            assert!(rows.iter().all(|r| r["hint"] == ""));
            rows.into_iter()
                .filter(|r| r.get("rewrite").is_none())
                .collect::<Vec<_>>()
        };
        let before = pending();
        assert_eq!(before.len(), 2);
        assert!(before
            .iter()
            .all(|r| r["private"] == true && r["hint"] == ""));
        std::fs::write(
            h.data.join("tutor/private-explanations.yaml"),
            serde_json::json!({"cards":[{
                "id":"me-tree", "question":"How does branching work?", "topic":"trees",
                "explanation":"My notes", "match":[hash], "source_key":careerbrew_tutor::public::comparison_key(TREES[0])
            }]})
            .to_string(),
        )
        .unwrap();
        let answer = reveal_explanation(&h, TREES[0]);
        assert!(
            answer.contains("My notes") && !answer.contains("Shared notes"),
            "{answer}"
        );
        assert!(reveal_explanation(&h, TREES[1]).contains("Shared notes"));
        // Intentional difference from Python: one plain link completes one question.
        let after = pending();
        assert_eq!(after.len(), 1);
        assert_eq!(after[0]["question"], TREES[1]);
        assert_eq!(after[0]["private"], true);
        assert_eq!(after[0]["hint"], "");
    }
}

#[test]
fn an_old_plain_hash_skip_keeps_both_trees_private() {
    let h = explanation_home(&TREES);
    let path = h.data.join("tutor/public-skipped.json");
    std::fs::write(&path, r#"{"50c67ccba5d9":"personal"}"#).unwrap();
    let rows = explanations(&h);
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter().all(|r| r["private"] == true && r["hint"] == ""),
        "{rows:?}"
    );
    assert_ne!(rows[0]["source_id"], rows[1]["source_id"]);
}

#[test]
fn an_alternate_skip_is_specific_even_after_the_other_question_is_removed() {
    let h = explanation_home(&TREES);
    let mut plus = explanations(&h)
        .into_iter()
        .find(|r| r["question"] == TREES[1])
        .unwrap();
    assert_ne!(plus["source_id"], "50c67ccba5d9");
    plus["skip"] = serde_json::json!(true);
    publish_explanations(&h, &mut [plus], false);
    let rows = explanations(&h);
    assert_eq!(rows.len(), 2);
    for row in rows {
        let private = row["question"] == TREES[1];
        assert_eq!(row["private"] == true, private);
        assert_eq!(row["hint"] == "", private);
    }
    let single = explanation_home(&[TREES[1]]);
    let skip = "tutor/public-skipped.json";
    std::fs::copy(h.data.join(skip), single.data.join(skip)).unwrap();
    let rows = explanations(&single);
    assert_eq!(rows[0]["private"], true);
    assert_eq!(rows[0]["hint"], "");
}

#[test]
fn reworded_trees_reveal_and_rewrite_the_right_explanations_in_either_order() {
    let names = [
        "How do internal records work?",
        "Where are leaf records linked?",
    ];
    for wording in [names, [names[1], names[0]]] {
        let h = explanation_home(&TREES);
        let mut rows = explanations(&h);
        for row in &mut rows {
            let i = usize::from(row["question"] == TREES[1]);
            row["question"] = serde_json::json!(wording[i]);
        }
        publish_explanations(&h, &mut rows, false);
        for (question, expected) in TREES.iter().zip(wording) {
            assert!(
                reveal_explanation(&h, question).contains(expected),
                "{question} needs {expected}"
            );
        }
        let id = format!("mine-{}", &careerbrew_tutor::digest(TREES[1])[..10]);
        let lapse = serde_json::json!({"card":id,"rating":"again"});
        std::fs::write(
            h.data.join("tutor/card-reviews.jsonl"),
            format!("{lapse}\n").repeat(3),
        )
        .unwrap();
        let rewrites = explanations(&h);
        assert_eq!(rewrites.len(), 1, "{rewrites:?}");
        assert_eq!(rewrites[0]["question"], wording[1]);
    }
}

#[test]
fn reimport_keeps_the_answer_corrected_under_the_old_code_spelling() {
    strict(NOW);
    let mut files = with(&[(
        "imports/notion/flashcards.json",
        r#"[{"id":"f1","question":"What does `__init__` do?","answer":"Original"},{"id":"f2","question":" "}]"#,
    )]);
    files.push(PLAIN);
    files.push(("tutor/card-overrides.json",r#"{"notion-f1":{"question":"What does init do?","previous":"Original","answer":"Corrected"}}"#));
    let h = prepare_setup(&Setup {
        id: "code-correction",
        cli: &[],
        files: Box::leak(files.into_boxed_slice()),
    });
    for _ in 0..2 {
        said(&h, &["import", "notion"]);
        assert_eq!(
            said(&h, &["cards", "next", "--answer", "notion-f1"]),
            "Corrected\n"
        );
        let saved: serde_json::Value = serde_json::from_slice(
            &std::fs::read(h.data.join("tutor/card-overrides.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(saved["notion-f1"]["question"], "What does __init__ do?");
    }
}

#[test]
fn a_saved_private_plus_tree_keeps_its_plain_hash() {
    let h = explanation_home(&[TREES[1]]);
    let mut initial = explanations(&h);
    assert_eq!(initial[0]["source_id"], "50c67ccba5d9");
    publish_explanations(&h, &mut initial, true);
    std::fs::write(
        h.data.join("tutor/public-skipped.json"),
        r#"{"50c67ccba5d9":"personal"}"#,
    )
    .unwrap();
    said(&h, &["cards", "add", TREES[0], "Original"]);
    let rows = explanations(&h);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["question"], TREES[0]);
    assert_ne!(rows[0]["source_id"], "50c67ccba5d9");
    assert_eq!(rows[0]["private"], true);
    assert_eq!(rows[0]["hint"], "");
    assert!(reveal_explanation(&h, TREES[1]).contains(TREES[1]));
    assert_eq!(reveal_explanation(&h, TREES[0]), "Original\n");
}

#[test]
fn interrupted_grade_finishes_once_before_the_queue_or_retry() {
    strict(NOW);
    for retry in [false, true] {
        let home = prepare_setup(&Setup {
            id: "interrupted-grade",
            cli: &[],
            files: &[PLAIN],
        });
        let tutor = home.data.join("tutor");
        std::fs::create_dir_all(&tutor).unwrap();
        let lock = tutor.join(".card-reviews.jsonl.lock");
        std::fs::create_dir(&lock).unwrap();
        let grade = ["cards", "grade", PUBLIC_ID, "good"];
        let failed = common::native_command(&home, &grade).output().unwrap();
        assert_eq!(failed.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&failed.stdout).contains("card-reviews.jsonl"));
        std::fs::remove_dir(lock).unwrap();
        if retry {
            assert!(common::native_command(&home, &grade)
                .output()
                .unwrap()
                .status
                .success());
        }
        for _ in 0..2 {
            assert!(common::native_command(&home, &["cards", "next", "--json"])
                .output()
                .unwrap()
                .status
                .success());
        }
        let log = std::fs::read_to_string(tutor.join("card-reviews.jsonl")).unwrap();
        assert_eq!(log.lines().count(), 1);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&log).unwrap()["first"],
            true
        );
    }
}

#[test]
fn linked_metadata_only_stops_a_suspension() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "linked-suspension",
        cli: &[],
        files: &[PLAIN],
    });
    let tutor = home.data.join("tutor");
    std::fs::create_dir_all(&tutor).unwrap();
    let target = home.home.join("metadata");
    std::fs::write(&target, "{}").unwrap();
    let meta = tutor.join("card-meta.json");
    std::os::unix::fs::symlink(&target, &meta).unwrap();
    let grade = |rating: &str| {
        common::native_command(&home, &["cards", "grade", PUBLIC_ID, rating])
            .output()
            .unwrap()
    };
    assert!(grade("easy").status.success());
    let log = tutor.join("card-reviews.jsonl");
    let mut history = std::fs::read_to_string(&log).unwrap();
    let lapse = serde_json::json!({"card": PUBLIC_ID, "lapse": true});
    history.push_str(&format!("{lapse}\n").repeat(7));
    std::fs::write(&log, &history).unwrap();
    let state = tutor.join("card-state.json");
    let before = std::fs::read(&state).unwrap();
    let failed = grade("again");
    assert_eq!(failed.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&failed.stdout).contains("card-meta.json"));
    assert_eq!(std::fs::read(state).unwrap(), before);
    assert_eq!(std::fs::read_to_string(log).unwrap(), history);
    assert!(meta.is_symlink());
}

#[test]
fn linked_deck_folders_save_but_file_links_stay_intact() {
    strict(NOW);
    for name in ["tutor", "tutor/decks", "tutor/decks/mine.yaml"] {
        let home = prepare_setup(&Setup {
            id: "linked-deck",
            cli: &[],
            files: &[PLAIN],
        });
        let path = home.data.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let target = home.home.join("outside");
        if name.ends_with(".yaml") {
            std::fs::write(&target, "cards: []\n").unwrap();
        } else {
            std::fs::create_dir(&target).unwrap();
        }
        std::os::unix::fs::symlink(&target, &path).unwrap();
        let got = common::native_command(&home, SEED[0]).output().unwrap();
        assert!(path.is_symlink());
        if target.is_dir() {
            assert!(got.status.success());
            assert!(home.data.join("tutor/decks/mine.yaml").is_file());
        } else {
            assert_eq!(got.status.code(), Some(1));
            assert_eq!(std::fs::read_to_string(target).unwrap(), "cards: []\n");
        }
    }
}
