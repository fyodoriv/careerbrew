//! rust-13 native handlers: "work.feed.rules", "work.feed.show",
//! "work.feed.links", "work.feed.open" and "work.team.list" (and the wave 4
//! handlers below) match Python in
//! synthetic homes (stdout, exit code, data-root files, event rows).
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::assert_same;
#[path = "common/seed.rs"]
pub mod seed;
fn prepare_setup(setup: &Setup) -> Home {
    let mut h = seed::prepare_setup(setup);
    native_checkout(&mut h);
    h
}
#[path = "common/terminal.rs"]
mod terminal;
use terminal::{assert_same_tty, observe_tty};

use common::*;
use std::os::unix::fs::PermissionsExt;

/// One clock for every test in this binary (the variable is per process).
const NOW: &str = "2026-11-20T09:00:00+00:00";

/// A profile that is not a map stops Python's `say`: the native side must
/// refuse, and the console script then gives Python's result.
const ODD_PROFILE: (&str, &str) = ("profile.yaml", "- one\n- two\n");

/// Terms that match the words these commands print.
const SAY_TERMS: (&str, &str) = (
    "sensitive-terms.txt",
    "careerbrew\nteammate\nterminal\nevents\ninbox\nproposal\nproposed\nbuilt in\nfeed\nteam\n",
);

/// Terms for the team list: a word of the count line, a JSON key, the
/// hidden name and a word of the last line.
const ROSTER_TERMS: (&str, &str) = (
    "sensitive-terms.txt",
    "teammate\nlogin\nname hidden\nterminal\n",
);

fn empty(id: &'static str) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files: &[],
    })
}

#[test]
fn invalid_feed_rule_names_the_unknown_filter() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "bad-feed-filter",
        cli: &[],
        files: &[(
            "work/feed-rules.yaml",
            "rules: [{when: {chanel: x}, triage: noise}]\n",
        )],
    });
    let (got, _) =
        oracle::compare_live(&home, &["work", "feed", "rules"], true, "US-61 unknown key");
    assert_eq!(got.code, Some(2));
    assert!(got.stdout.contains("unknown key chanel"));
}

#[test]
fn feed_rules_show_links_and_open_match_python() {
    strict(NOW);
    let home = empty("feed-empty");
    let served: [(&str, &[&str]); 6] = [
        ("work.feed.rules", &["work", "feed", "rules"]),
        ("work.feed.show", &["work", "feed", "show"]),
        ("work.feed.show", &["work", "feed", "show", "--top", "3"]),
        ("work.feed.links", &["work", "feed", "links"]),
        ("work.feed.links", &["work", "feed", "links", "--pending"]),
        ("work.feed.open", &["work", "feed", "open", "ev-1"]),
    ];
    for (label, args) in served {
        assert_same(&home, args, true, label);
    }
}

#[test]
fn feed_visibility_and_plugin_terms_match_python() {
    strict(NOW);
    const GRANTED: &[&[&str]] = &[
        &["init"],
        &["plugin", "add", "tests/fixtures/plugin-1249-business"],
    ];
    const HIDDEN: &[&[&str]] = &[&["init"], &["plugin", "add", "tests/fixtures/plugin-acme"]];
    for (cli, grant) in [(GRANTED, true), (HIDDEN, false)] {
        let home = prepare_setup(&Setup {
            id: if grant {
                "feed-business"
            } else {
                "feed-hidden"
            },
            cli,
            files: &[
                PLAIN,
                (
                    "work/feed/events.jsonl",
                    concat!(
                        r#"{"id":"ev-1","at":"2026-11-22T10:00:00+00:00","title":"working on synthetic task","text":"working notes","source":"chat","triage":"fyi","rule":"default","links":["https://example.com/ref"]}"#,
                        "\n"
                    ),
                ),
            ],
        });
        for args in [
            &["work", "feed", "show", "--show"][..],
            &["work", "feed", "links"],
            &["work", "feed", "open", "ev-1"],
            &["work", "feed", "pending"],
            &["work", "team", "feed"],
        ] {
            assert!(assert_same(&home, args, true, "piped plugin feed"));
            assert_same_tty(&home, args, "terminal plugin feed");
        }
        let out = observe(&home, &["work", "feed", "open", "ev-1"], &Side::Native);
        if grant {
            assert!(
                out.stdout.contains("[REDACTED] on synthetic task"),
                "{out:?}"
            );
            assert!(!out.stdout.contains("working"), "{out:?}");
        } else {
            assert!(out.stdout.contains("hidden:"), "{out:?}");
        }
    }
}

#[test]
fn adding_a_teammate_uses_the_business_grant() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "team-add-business",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        files: &[PLAIN],
    });
    let args = ["work", "team", "add", "Still working"];
    assert!(assert_same(
        &home,
        &args,
        true,
        "team add with business grant"
    ));
    assert_same_tty(&home, &args, "team add from a plugin terminal");
    let result = observe(&home, &args, &Side::Native);
    assert!(result.stdout.contains("Still [REDACTED]"), "{result:?}");
}

#[test]
fn inbox_uses_the_plugin_business_grant() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "inbox-business-grant",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        files: &[PLAIN],
    });
    let args = ["day", "inbox"];
    assert!(assert_same(&home, &args, true, "inbox from a plugin grant"));
    assert_same_tty(&home, &args, "inbox in a plugin terminal");
}

#[test]
fn feed_commands_refuse_what_they_cannot_repeat() {
    strict(NOW);
    // The owner's own rules file: Python prints them first.
    let rules = prepare_setup(&Setup {
        id: "feed-rules-own",
        cli: &[],
        files: &[(
            "work/feed-rules.yaml",
            "rules: [{name: alerts, when: {source: slack}, triage: noise}]\n",
        )],
    });
    assert_same(
        &rules,
        &["work", "feed", "rules"],
        false,
        "work.feed.rules own rules",
    );
    // A stored events file: Python loads and ranks it.
    let events = prepare_setup(&Setup {
        id: "feed-events",
        cli: &[],
        files: &[("work/feed/events.jsonl", "")],
    });
    for (label, args) in [
        ("work.feed.show", ["work", "feed", "show"]),
        ("work.feed.links", ["work", "feed", "links"]),
    ] {
        assert_same(&events, &args, false, label);
    }
    // Python's `say` cannot read the terms of a profile that is not a map.
    let profile = prepare_setup(&Setup {
        id: "feed-profile",
        cli: &[],
        files: &[ODD_PROFILE],
    });
    assert_same(
        &profile,
        &["work", "feed", "rules"],
        false,
        "work.feed.rules profile",
    );
    // A plugin lock: a plugin policy may allow business reading.
    let plugin = prepare_setup(&Setup {
        id: "feed-plugin",
        cli: &[],
        files: &[("plugins.lock.json", "{}\n")],
    });
    assert_same(
        &plugin,
        &["work", "feed", "open", "ev-1"],
        false,
        "work.feed.open plugin lock",
    );
}

#[test]
fn configured_rules_and_plugin_roster_stay_native() {
    strict(NOW);
    const TEAM: &str = "team:\n- {name: Synthetic Reader, chat: U0SHARED}\n- {name: Synthetic Peer, login: demo-peer}\n";
    let home = prepare_setup(&Setup {
        id: "feed-policy-handover",
        cli: &[],
        files: &[
            PLAIN,
            ("plugins.lock.json", r#"{"plugins":{"demo-feed":{"name":"demo-feed","version":"1","origin":"plugin:demo-feed"}}}"#),
            ("plugins/demo-feed/careerbrew-plugin.yaml", "name: demo-feed\nversion: '1'\npolicy:\n  agent_may_read_business: false\nlive:\n  team: team.yaml\n  sources: sources.yaml\n"),
            ("plugins/demo-feed/team.yaml", TEAM),
            ("plugins/demo-feed/sources.yaml", "sources:\n- name: chat\n  kind: chat\n  adapter: file\n  required: true\n  inbox: /nonexistent/synthetic-demo.json\n"),
            ("work/team.yaml", "team:\n- {name: Synthetic Reader, email: reader@example.com}\n"),
            ("work/feed-rules.yaml", "rules:\n- name: demo\n  when: {to_me: true, kind: [dm, mention]}\n  triage: fyi\n"),
        ],
    });
    let rules = observe(&home, &["work", "feed", "rules"], &Side::Native);
    assert_eq!(rules.code, Some(0), "{rules:?}");
    assert!(rules
        .stdout
        .lines()
        .next()
        .unwrap()
        .contains("to_me=True, kind=['dm', 'mention'] -> triage=fyi"));

    // Recorded: the `native-cli` part has no Python.
    oracle::compare_live(
        &home,
        &["work", "team", "list"],
        true,
        "local roster in a plaintext plugin home",
    );

    let added = observe(
        &home,
        &["work", "team", "add", "Synthetic Added"],
        &Side::Native,
    );
    assert_eq!(added.code, Some(0), "{added:?}");
    assert_eq!(
        std::fs::read_to_string(home.data.join("plugins/demo-feed/team.yaml")).unwrap(),
        TEAM
    );

    let cycle = observe(&home, &["work", "feed", "cycle"], &Side::Native);
    assert_eq!(cycle.code, Some(1), "{cycle:?}");
    assert!(cycle.stdout.contains("not stored  chat"));
}

const ADD_SAM: &[&str] = &["work", "team", "add", "Sam Lee", "--chat", "U0SAM"];
const ADD_ALEX: &[&str] = &[
    "work",
    "team",
    "add",
    "Alex Kim",
    "--email",
    "alex@example.com",
    "--login",
    "alexk",
];
const ADD_PAT: &[&str] = &["work", "team", "add", "Pat Doe"];

#[test]
fn team_list_matches_python() {
    strict(NOW);
    let none = empty("team-empty");
    assert_same(
        &none,
        &["work", "team", "list"],
        true,
        "work.team.list empty",
    );
    assert_same(
        &none,
        &["work", "team", "list", "--json"],
        true,
        "work.team.list empty json",
    );
    let roster = prepare_setup(&Setup {
        id: "team-roster",
        cli: &[ADD_SAM, ADD_ALEX, ADD_PAT],
        files: &[],
    });
    assert_same(
        &roster,
        &["work", "team", "list"],
        true,
        "work.team.list roster",
    );
    assert_same(
        &roster,
        &["work", "team", "list", "--json"],
        true,
        "work.team.list roster json",
    );
}

#[test]
fn team_list_refuses_what_it_cannot_repeat() {
    strict(NOW);
    // A number field: Python's `str(value)` reading is not repeated.
    let odd = prepare_setup(&Setup {
        id: "team-number",
        cli: &[ADD_SAM],
        files: &[],
    });
    let raw = prepare_setup(&Setup {
        id: "team-plain-number",
        cli: &[],
        files: &[("work/team.yaml", "team:\n  - {name: Sam Lee, chat: 1234}\n")],
    });
    assert_same(
        &raw,
        &["work", "team", "list"],
        false,
        "work.team.list number field",
    );
    let plugin = prepare_setup(&Setup {
        id: "team-plugin",
        cli: &[ADD_SAM],
        // A valid empty lock: Python's `work team add` reads `plugins`.
        files: &[("plugins.lock.json", "{\"plugins\": {}}\n")],
    });
    assert_same(
        &plugin,
        &["work", "team", "list"],
        false,
        "work.team.list plugin lock",
    );
    // Still served with one teammate (the control for the refusals above).
    assert_same(&odd, &["work", "team", "list"], true, "work.team.list one");
}

/// Negative control: the comparison sees a difference when one exists.
#[test]
fn a_different_home_gives_a_different_observation() {
    strict(NOW);
    let none = empty("control-empty");
    let roster = prepare_setup(&Setup {
        id: "control-roster",
        cli: &[ADD_SAM],
        files: &[],
    });
    let args = ["work", "team", "list"];
    let got = observe(&none, &args, &Side::Native);
    let want = oracle::control(&roster, &args);
    assert_ne!(got.stdout, want.stdout);
}

// ---------- wave 4: "work.team.add", "work.team.remove", "work.team.feed",
// "work.feed.retriage", "work.feed.mark" and "work.feed.research" ----------

/// The hosted Linux runner seals a home without this marker: every write
/// case gets it.
const PLAIN: (&str, &str) = (".plaintext", "");

fn plain(id: &'static str, cli: &'static [&'static [&'static str]]) -> Home {
    prepare_setup(&Setup {
        id,
        cli,
        files: &[PLAIN],
    })
}

#[test]
fn team_add_matches_python() {
    strict(NOW);
    let fresh = plain("add-fresh", &[]);
    for args in [
        &[
            "work",
            "team",
            "add",
            "Sam Lee",
            "--chat",
            "U0SAM",
            "--email",
            "Sam@Example.com",
            "--login",
            "@samlee",
        ][..],
        &["work", "team", "add", "  Bo   Rae "],
        &["work", "team", "add", "Pat", "--chat", "W0PAT9"],
    ] {
        assert_same(&fresh, args, true, "work.team.add new");
    }
    let roster = plain("add-roster", &[ADD_SAM, ADD_PAT]);
    for args in [
        // The same ids: no change, no retriage.
        &["work", "team", "add", "sam lee", "--chat", "U0SAM"][..],
        // New ids for a known name.
        &["work", "team", "add", "SAM LEE", "--login", "samlee"],
        &[
            "work",
            "team",
            "add",
            "Alex Kim",
            "--email",
            "alex@example.com",
        ],
    ] {
        assert_same(&roster, args, true, "work.team.add roster");
    }
    // `TeamError` lines, before any lock is taken.
    let long = "N".repeat(81);
    let chat = format!("U{}", "A".repeat(120));
    for args in [
        &["work", "team", "add", ""][..],
        &["work", "team", "add", "   "],
        &["work", "team", "add", long.as_str()],
        &["work", "team", "add", "X", "--chat", "bad"],
        &["work", "team", "add", "X", "--chat", chat.as_str()],
        &["work", "team", "add", "X", "--email", "Nope.Example"],
    ] {
        assert_same(&fresh, args, true, "work.team.add error");
    }
    // Errors are served in a sealed home too: they write nothing sealed.
    let sealed = empty("add-sealed");
    assert_same(
        &sealed,
        &["work", "team", "add", "X", "--chat", "bad"],
        true,
        "work.team.add sealed error",
    );
    // An unchanged teammate in a sealed home: no write.
    let sealed_roster = prepare_setup(&Setup {
        id: "add-sealed-roster",
        cli: &[ADD_SAM],
        files: &[],
    });
    assert_same(
        &sealed_roster,
        &["work", "team", "add", "Sam Lee", "--chat", "U0SAM"],
        true,
        "work.team.add sealed no change",
    );
}

#[test]
fn team_add_refuses_what_it_cannot_repeat() {
    strict(NOW);
    let sealed = empty("add-sealed");
    assert!(assert_same(
        &sealed,
        &["work", "team", "add", "Sam Lee"],
        true,
        "work.team.add sealed write"
    ));
    // Feed events: the retriage after a change reads them.
    let events = prepare_setup(&Setup {
        id: "add-refuse-events",
        cli: &[],
        files: &[PLAIN, ("work/feed/events.jsonl", "")],
    });
    assert_same(
        &events,
        &["work", "team", "add", "Sam Lee"],
        false,
        "work.team.add feed events",
    );
    // A quote in the email: its repr is not plain single quotes.
    let fresh = plain("add-refuse-quote", &[]);
    assert_same(
        &fresh,
        &["work", "team", "add", "X", "--email", "o'x"],
        false,
        "work.team.add quoted email",
    );
    // A number in the roster: Python's `str(value)` is not repeated.
    let number = prepare_setup(&Setup {
        id: "add-refuse-number",
        cli: &[],
        files: &[
            PLAIN,
            ("work/team.yaml", "team:\n  - {name: Sam Lee, chat: 1234}\n"),
        ],
    });
    assert_same(
        &number,
        &["work", "team", "add", "Pat"],
        false,
        "work.team.add number field",
    );
}

#[test]
fn team_remove_matches_python() {
    strict(NOW);
    let roster = plain("remove-roster", &[ADD_SAM, ADD_ALEX, ADD_PAT]);
    for args in [
        &["work", "team", "remove", "sam   LEE"][..],
        &["work", "team", "remove", "Pat Doe"],
        &["work", "team", "remove", "Nobody"],
    ] {
        assert_same(&roster, args, true, "work.team.remove roster");
    }
    let fresh = empty("remove-empty");
    assert_same(
        &fresh,
        &["work", "team", "remove", "Sam"],
        true,
        "work.team.remove empty",
    );
    // A sealed roster: the error reads it with the key and writes nothing.
    let sealed = prepare_setup(&Setup {
        id: "remove-sealed",
        cli: &[ADD_SAM],
        files: &[],
    });
    assert_same(
        &sealed,
        &["work", "team", "remove", "Nobody"],
        true,
        "work.team.remove sealed error",
    );
    assert!(assert_same(
        &sealed,
        &["work", "team", "remove", "Sam Lee"],
        true,
        "work.team.remove sealed write"
    ));
}

#[test]
fn team_feed_and_feed_retriage_match_python() {
    strict(NOW);
    let fresh = empty("team-feed-empty");
    for args in [
        &["work", "team", "feed"][..],
        &["work", "team", "feed", "--days", "3"],
        &["work", "team", "feed", "--days", "0", "--top", "2"],
    ] {
        assert_same(&fresh, args, true, "work.team.feed empty");
    }
    assert_same(
        &fresh,
        &["work", "feed", "retriage"],
        true,
        "work.feed.retriage empty",
    );
    let roster = plain("retriage-roster", &[ADD_SAM, ADD_PAT]);
    assert_same(
        &roster,
        &["work", "feed", "retriage"],
        true,
        "work.feed.retriage roster",
    );
    // Refusals: a settings file, stored events, the owner's rules.
    let settings = prepare_setup(&Setup {
        id: "team-feed-settings",
        cli: &[],
        files: &[("settings.yaml", "project_priority: [alpha]\n")],
    });
    assert_same(
        &settings,
        &["work", "team", "feed"],
        false,
        "work.team.feed settings",
    );
    let events = prepare_setup(&Setup {
        id: "team-feed-events",
        cli: &[],
        files: &[("work/feed/events.jsonl", "")],
    });
    for (label, args) in [
        ("work.team.feed events", ["work", "team", "feed"]),
        ("work.feed.retriage events", ["work", "feed", "retriage"]),
    ] {
        assert_same(&events, &args, false, label);
    }
    let rules = prepare_setup(&Setup {
        id: "retriage-rules",
        cli: &[],
        files: &[(
            "work/feed-rules.yaml",
            "rules: [{name: alerts, when: {source: slack}, triage: noise}]\n",
        )],
    });
    assert_same(
        &rules,
        &["work", "feed", "retriage"],
        false,
        "work.feed.retriage rules",
    );
}

#[test]
fn feed_mark_and_research_match_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "mark-research",
        cli: &[],
        files: &[
            (
                "in/list.json",
                "[{\"url\": \"https://example.com/a\", \"summary\": \"A page.\"}]\n",
            ),
            ("in/object.json", "{\"url\": \"https://example.com/a\"}\n"),
            ("in/empty.json", "[]\n"),
            ("in/text.json", "not json\n"),
        ],
    });
    for value in ["done", "not-ask", "ask", "personal", "work"] {
        assert_same(
            &home,
            &["work", "feed", "mark", "ev-1", value],
            true,
            "work.feed.mark no events",
        );
    }
    let file = |name: &str| home.data.join("in").join(name).display().to_string();
    for name in ["list.json", "object.json", "empty.json"] {
        let path = file(name);
        assert_same(
            &home,
            &["work", "feed", "research", "ev-1", path.as_str()],
            true,
            "work.feed.research no events",
        );
    }
    // Python prints its own "not JSON" line, and its own error for a
    // missing file.
    let text = file("text.json");
    let missing = file("missing.json");
    for path in [&text, &missing] {
        assert_same(
            &home,
            &["work", "feed", "research", "ev-1", path.as_str()],
            false,
            "work.feed.research refused",
        );
    }
    let events = prepare_setup(&Setup {
        id: "mark-events",
        cli: &[],
        files: &[("work/feed/events.jsonl", "")],
    });
    assert_same(
        &events,
        &["work", "feed", "mark", "ev-1", "done"],
        false,
        "work.feed.mark events",
    );
}

/// Negative control for the wave 4 handlers: a home with a teammate and one
/// without give different observations, natively and in Python.
#[test]
fn a_different_roster_gives_a_different_removal() {
    strict(NOW);
    let none = plain("control-remove-empty", &[]);
    let roster = plain("control-remove-roster", &[ADD_SAM]);
    let args = ["work", "team", "remove", "Sam Lee"];
    let got = observe(&none, &args, &Side::Native);
    let want = oracle::control(&roster, &args);
    assert_ne!(got, want);
}

// ---------- wave 7: "work.feed.add", "work.feed.transcript" and
// "work.feed.cycle" (their FeedError lines) ----------

/// Writes files under the home's HOME (outside the data root), then takes
/// the snapshot again so that every run sees them.
fn with_files(home: &Home, files: &[(&str, &str)]) -> Vec<String> {
    let mut out = Vec::new();
    for (name, text) in files {
        let path = home.home.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        out.push(path.to_str().unwrap().to_owned());
    }
    let live = home.home.parent().unwrap().to_path_buf();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    copy_tree(&live, &snap);
    out
}

const TOOLS: &[&str] = &[
    "config",
    "set",
    "feed_tool_sources",
    "mcp__chat__*=chat, mcp__tickets__*=tickets",
];

#[test]
fn feed_add_errors_match_python() {
    strict(NOW);
    let home = empty("feed-add");
    let files = with_files(
        &home,
        &[
            ("in/empty.jsonl", ""),
            ("in/blank.jsonl", "\n  \n\t\n"),
            ("in/words.jsonl", "\n \nhello there\n{\"id\": 1}\n"),
            ("in/first.jsonl", "<not json>"),
        ],
    );
    for file in &files {
        assert_same(&home, &["work", "feed", "add", file], true, "work.feed.add");
    }
    assert_same(
        &home,
        &["work", "feed", "add", &files[0], "--source", ""],
        true,
        "work.feed.add empty source",
    );
}

#[test]
fn feed_transcript_errors_match_python() {
    strict(NOW);
    let home = empty("feed-transcript");
    for args in [
        &["work", "feed", "transcript", "/nonexistent/session.jsonl"][..],
        &["work", "feed", "transcript", "x.jsonl", "--since", "30m"],
    ] {
        assert_same(&home, args, true, "work.feed.transcript no tool map");
    }
    let mapped = plain("feed-transcript-mapped", &[TOOLS]);
    assert_same(
        &mapped,
        &["work", "feed", "transcript", "/nonexistent/session.jsonl"],
        true,
        "work.feed.transcript",
    );
}

#[test]
fn feed_cycle_errors_match_python() {
    strict(NOW);
    let home = empty("feed-cycle");
    for args in [
        &["work", "feed", "cycle"][..],
        &["work", "feed", "cycle", "--json"],
        &["work", "feed", "cycle", "--require", " , ,"],
        &["work", "feed", "cycle", "--require", ""],
    ] {
        assert_same(&home, args, true, "work.feed.cycle");
    }
}

#[test]
fn feed_add_transcript_and_cycle_refuse_what_they_cannot_repeat() {
    strict(NOW);
    let home = plain("feed-refuse", &[]);
    let files = with_files(
        &home,
        &[
            (
                "in/event.jsonl",
                "{\"id\": \"e1\", \"at\": \"2026-11-20T08:00:00Z\", \"title\": \"Hi\"}\n",
            ),
            ("in/raw.json", "{\"tickets\": []}"),
            ("in/number.jsonl", "12 apples\n"),
            ("in/session.jsonl", "{}\n"),
        ],
    );
    let refused: [(&str, &[&str]); 7] = [
        ("work.feed.add event", &["work", "feed", "add", &files[0]]),
        (
            "work.feed.add raw reply",
            &["work", "feed", "add", &files[1]],
        ),
        (
            "work.feed.add number start",
            &["work", "feed", "add", &files[2]],
        ),
        (
            "work.feed.add source",
            &["work", "feed", "add", &files[2], "--source", "chat"],
        ),
        (
            "work.feed.add plugin",
            &["work", "feed", "add", &files[2], "--plugin", "acme"],
        ),
        (
            "work.feed.add missing",
            &["work", "feed", "add", "/nonexistent/x.jsonl"],
        ),
        (
            "work.feed.cycle require",
            &["work", "feed", "cycle", "--require", "chat"],
        ),
    ];
    for (label, args) in refused {
        assert_same(&home, args, false, label);
    }
    // A tool map and a transcript that exists: Python reads it.
    let mapped = plain("feed-refuse-mapped", &[TOOLS]);
    let session = with_files(&mapped, &[("in/session.jsonl", "{}\n")]);
    for (label, args) in [
        (
            "work.feed.transcript file",
            &["work", "feed", "transcript", &session[0]][..],
        ),
        ("work.feed.cycle tools", &["work", "feed", "cycle"]),
    ] {
        assert_same(&mapped, args, false, label);
    }
    // A live list with no required source: native answers as Python did (#3072).
    let live = prepare_setup(&Setup {
        id: "feed-refuse-live",
        cli: &[],
        files: &[PLAIN, ("work/live-sources.yaml", "sources: []\n")],
    });
    assert_same(
        &live,
        &["work", "feed", "cycle"],
        true,
        "work.feed.cycle live sources",
    );
    // Python's `say` cannot read the terms of a profile that is not a map.
    let redact = prepare_setup(&Setup {
        id: "feed-refuse-redact",
        cli: &[],
        files: &[ODD_PROFILE],
    });
    assert_same(
        &redact,
        &["work", "feed", "cycle"],
        false,
        "work.feed.cycle redact",
    );
}

/// Negative control: an input with no events and one whose first line is
/// not JSON print different errors.
#[test]
fn a_not_json_line_gives_a_different_add_error() {
    strict(NOW);
    let home = empty("feed-add-control");
    let files = with_files(
        &home,
        &[("in/empty.jsonl", ""), ("in/words.jsonl", "hello\n")],
    );
    let got = observe(&home, &["work", "feed", "add", &files[0]], &Side::Native);
    let want = oracle::control(&home, &["work", "feed", "add", &files[1]]);
    assert_ne!(got, want);
}

// ---------- wave 8: day inbox ----------

/// A stored inbox with decided items, one expired plugin ask, and an open
/// question that no fresh candidate keeps.
const INBOX_KEPT: &str = r#"{"items": [
 {"id": "plugin-aaaa1111", "type": "proposal", "kind": "plugin", "status": "dismissed", "origin": "plugin:demo", "data": {"plugin": "demo", "ref": "r1"}, "created_at": "2026-11-18T09:00:00+00:00", "decided_at": "2026-11-18T10:00:00+00:00"},
 {"id": "plugin-bbbb2222", "type": "proposal", "kind": "plugin", "status": "expired", "data": {"plugin": "demo", "ref": "r2"}, "expired": {"what": "PR merged", "url": "", "at": "2026-11-19T09:00:00+00:00"}, "created_at": "2026-11-18T09:00:00+00:00"},
 {"id": "impact-cccc3333", "type": "question", "kind": "impact", "status": "open", "data": {"title": "Synthetic work", "source": "pr"}, "created_at": "2026-11-18T09:00:00+00:00"}
]}
"#;

#[test]
fn day_inbox_matches_python() {
    strict(NOW);
    let notices = prepare_setup(&Setup {
        id: "inbox-notifications",
        cli: &[],
        files: &[("settings.yaml", "notify_events: true\nnotify_backend: alerter\nnotify_quiet_hours: 19:00-08:00\nnotify_batch_minutes: 10\n")],
    });
    assert_same(
        &notices,
        &["day", "inbox"],
        true,
        "US-62 notification settings",
    );
    let sealed = prepare_setup(&Setup {
        id: "inbox-sealed",
        cli: &[],
        files: &[],
    });
    assert_same(&sealed, &["day", "inbox"], true, "day.inbox sealed");
    let fresh = plain("inbox-fresh", &[]);
    assert_same(&fresh, &["day", "inbox"], true, "day.inbox");
    assert_same(
        &fresh,
        &["day", "inbox", "--group", "grp-0000000000"],
        true,
        "day.inbox group",
    );
    // A second run: the stored open goal gets the fresh words.
    let again = plain("inbox-again", &[&["day", "inbox"]]);
    assert_same(&again, &["day", "inbox"], true, "day.inbox again");
    // The goal dismissed: nothing open, the decision kept.
    let decided = plain(
        "inbox-decided",
        &[&["day", "inbox"], &["day", "dismiss", "goal-c0a5abd6"]],
    );
    assert_same(&decided, &["day", "inbox"], true, "day.inbox decided");
    let kept = prepare_setup(&Setup {
        id: "inbox-kept",
        cli: &[],
        files: &[PLAIN, ("day/inbox.json", INBOX_KEPT)],
    });
    assert_same(&kept, &["day", "inbox"], true, "day.inbox kept");
    assert_same(
        &kept,
        &["day", "inbox", "--group", "grp-x"],
        true,
        "day.inbox kept group",
    );
    let staff = prepare_setup(&Setup {
        id: "inbox-staff",
        cli: &[],
        files: &[PLAIN, ("settings.yaml", "target_level: staff\n")],
    });
    assert_same(&staff, &["day", "inbox"], true, "day.inbox staff");
}

/// A home in daily use (#1835): more settings, a git source, projects with
/// no notes file, a saved goal, an unread notification and a decided item.
const USED_INBOX: &[(&str, &str)] = &[
    PLAIN,
    (
        "settings.yaml",
        "ladder: generic-swe\ntarget_level: senior\nwork_start: '09:00'\nwork_end: '17:30'\npm_send_via: email\npm_email: pm@example.invalid\nrun_pages: false\nwork_steps: [/sample-step]\nfeed_tool_sources: ['mcp__chat__*=chat']\ntelemetry_consent: 'no'\n",
    ),
    (
        "work/sources.yaml",
        "sources:\n- {kind: git, path: ~/sample-repo, authors: [sample@example.invalid]}\n",
    ),
    (
        "work/projects.yaml",
        "projects:\n  zeta: {memory: '', sources: []}\n  child: {memory: '', parent: zeta, sources: []}\n  alpha: {memory: '', sources: [], proposed: []}\n  kept: {memory: /synthetic/notes.md, sources: []}\n  vow: {memory: '', kind: promise, sources: []}\n  old: {memory: '', archived_at: '2026-01-05', sources: []}\n",
    ),
    (
        "goals.yaml",
        "queue:\n- {id: loop, kind: interview, title: Synthetic loop, date: null}\n",
    ),
    (
        "day/notifications.json",
        r#"{"items": [{"id": "n-1", "key": "feed:ev-1", "kind": "ask", "status": "new"}], "popups": []}"#,
    ),
    (
        "day/inbox.json",
        r#"{"items": [{"id": "agent-task-91bd8eea", "type": "proposal", "kind": "agent-task", "status": "accepted", "data": {"source": "agent", "task": "t001"}, "created_at": "2026-11-18T09:00:00+00:00", "decided_at": "2026-11-18T10:00:00+00:00"}]}"#,
    ),
];

#[test]
fn day_inbox_in_a_used_home_matches_python() {
    strict(NOW);
    let used = prepare_setup(&Setup {
        id: "inbox-used",
        cli: &[],
        files: USED_INBOX,
    });
    assert_same(&used, &["day", "inbox"], true, "day.inbox used");
    let passed = prepare_setup(&Setup {
        id: "inbox-passed-goal",
        cli: &[],
        files: &[
            PLAIN,
            (
                "goals.yaml",
                "queue:\n- {id: old, title: Synthetic goal, date: '2026-01-05'}\n",
            ),
        ],
    });
    assert_same(&passed, &["day", "inbox"], true, "day.inbox passed goal");
    // The good shape of each file the hand-over cases below break.
    let shapes = prepare_setup(&Setup {
        id: "inbox-good-shapes",
        cli: &[],
        files: GOOD_SHAPES,
    });
    assert_same(&shapes, &["day", "inbox"], true, "day.inbox good shapes");
    // A long-term goal ranks the gaps: design comes first, not delivery.
    let ranked = prepare_setup(&Setup {
        id: "inbox-long-term",
        cli: &[],
        files: LONG_TERM,
    });
    assert_same(&ranked, &["day", "inbox"], true, "day.inbox long term");
}

/// The browser-test home (#2165): a Slack connector and three settings that
/// the inbox never reads. An entry with no kind stays with Python.
#[test]
fn day_inbox_ignores_connectors_that_give_no_links() {
    strict(NOW);
    let slack = prepare_setup(&Setup {
        id: "inbox-slack-connector",
        cli: &[],
        files: &[
            PLAIN,
            (
                "work/connectors.yaml",
                "connectors:\n- {kind: slack, token: 'env:CB_SYNTHETIC'}\n",
            ),
            (
                "settings.yaml",
                "notify_events: true\nnotify_min_priority: 3\nstt_command: synthetic-stt\n",
            ),
        ],
    });
    assert_same(&slack, &["day", "inbox"], true, "day.inbox slack connector");
    let home = prepare_setup(&Setup {
        id: "inbox-kindless-connector",
        cli: &[],
        files: &[
            PLAIN,
            ("work/connectors.yaml", "connectors:\n- {token: x}\n"),
        ],
    });
    common::assert_refused_unwritten(&home, &["day", "inbox"], "inbox-kindless-connector");
}

/// The entry that `connect jira` writes, for a site that `fixtures` answers.
const JIRA_CONNECTOR: &str = "connectors:\n- {kind: jira, base_url: 'https://jira.example.invalid', token: 'env:SYNTH_JIRA', email: you@example.invalid}\n";
const CONNECTOR_TICKET: (&str, &str) = (
    "fixtures/jira.example.invalid/rest_api_3_search_jql.json",
    r#"{"issues": [{"key": "ABC-7", "fields": {"summary": "Synthetic ticket"}}]}"#,
);
const OTHER_TICKET: (&str, &str) = (
    "fixtures/other.example.invalid/rest_api_3_search_jql.json",
    r#"{"issues": [{"key": "XYZ-1", "fields": {"summary": "Other ticket"}}]}"#,
);

/// Intentional difference from Python (#3206): only a successful read can withdraw a ticket.
#[test]
fn jira_outage_keeps_an_open_suggestion() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "jira-refresh-outage",
        cli: &[],
        files: &[
            PLAIN,
            ("work/connectors.yaml", JIRA_CONNECTOR),
            CONNECTOR_TICKET,
        ],
    });
    common::with_env(&mut home, "SYNTH_JIRA", "synthetic");
    let fixtures = home.data.join("fixtures");
    common::with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    let run = || {
        let out = common::native_command(&home, &["day", "inbox"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stderr).unwrap()
    };
    let saved = || std::fs::read_to_string(home.data.join("day/inbox.json")).unwrap();
    run();
    assert!(saved().contains("ABC-7"));
    let file = home.data.join(CONNECTOR_TICKET.0);
    std::fs::write(&file, r#"{"__status":503}"#).unwrap();
    assert!(run().contains("Jira unavailable"));
    assert!(saved().contains("ABC-7"));
    std::fs::write(file, r#"{"issues":[]}"#).unwrap();
    run();
    assert!(!saved().contains("ABC-7"));
}

/// A Jira or GitHub connector is read as the Jira source is (#2517).
#[test]
fn day_inbox_reads_jira_and_github_connectors() {
    strict(NOW);
    const CONNECTORS: (&str, &str) = ("work/connectors.yaml", JIRA_CONNECTOR);
    let cases: [(&'static str, Vec<(&'static str, &'static str)>); 11] = [
        (
            "inbox-connector-tickets",
            vec![PLAIN, CONNECTORS, CONNECTOR_TICKET],
        ),
        // No recorded answer for the address: a Jira connector that is down
        // gives no ticket.
        (
            "inbox-connector-down",
            vec![
                PLAIN,
                (
                    "work/connectors.yaml",
                    "connectors:\n- {kind: jira, base_url: 'http://127.0.0.1:1', token: 'env:SYNTH_JIRA'}\n",
                ),
            ],
        ),
        // Python gets no ticket and carries on: no address, no token, or a
        // token that does not resolve.
        (
            "inbox-jira",
            vec![PLAIN, ("work/sources.yaml", "sources:\n- {kind: jira}\n")],
        ),
        (
            "inbox-connector-no-base",
            vec![
                PLAIN,
                (
                    "work/connectors.yaml",
                    "connectors:\n- {kind: jira, token: 'env:SYNTH_JIRA'}\n",
                ),
            ],
        ),
        (
            "inbox-connector-no-token",
            vec![
                PLAIN,
                (
                    "work/connectors.yaml",
                    "connectors:\n- {kind: jira, base_url: 'https://jira.example.invalid'}\n",
                ),
            ],
        ),
        (
            "inbox-connector-secret-missing",
            vec![
                PLAIN,
                (
                    "work/connectors.yaml",
                    "connectors:\n- {kind: jira, base_url: 'https://jira.example.invalid', token: 'env:CB_SYNTH_ABSENT'}\n",
                ),
                CONNECTOR_TICKET,
            ],
        ),
        (
            "inbox-source-secret-missing",
            vec![
                PLAIN,
                (
                    "work/sources.yaml",
                    "sources:\n- {kind: jira, base_url: 'https://jira.example.invalid', token: 'env:CB_SYNTH_ABSENT'}\n",
                ),
                CONNECTOR_TICKET,
            ],
        ),
        // A token that is not a reference: no ticket and no `secret.missing`.
        (
            "inbox-connector-literal-token",
            vec![
                PLAIN,
                (
                    "work/connectors.yaml",
                    "connectors:\n- {kind: jira, base_url: 'https://jira.example.invalid', token: 'not-a-reference'}\n",
                ),
                CONNECTOR_TICKET,
            ],
        ),
        // The source is asked, not the connector.
        (
            "inbox-source-before-connector",
            vec![
                PLAIN,
                CONNECTORS,
                (
                    "work/sources.yaml",
                    "sources:\n- {kind: jira, base_url: 'https://other.example.invalid', token: 'env:SYNTH_JIRA'}\n",
                ),
                CONNECTOR_TICKET,
                OTHER_TICKET,
            ],
        ),
        (
            "inbox-github-connector",
            vec![
                PLAIN,
                (
                    "work/connectors.yaml",
                    "connectors:\n- {kind: github, token: 'env:CB_SYNTHETIC', api: 'https://api.github.com', user: you}\n",
                ),
            ],
        ),
        (
            "inbox-gh-connector",
            vec![PLAIN, ("work/connectors.yaml", "connectors:\n- {kind: gh}\n")],
        ),
    ];
    for (id, files) in cases {
        let files: &'static [(&'static str, &'static str)] = Box::leak(files.into_boxed_slice());
        let mut home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        common::with_env(&mut home, "SYNTH_JIRA", "synthetic");
        let fixtures = home.data.join("fixtures");
        common::with_env(
            &mut home,
            "CAREERBREW_HTTP_FIXTURES",
            fixtures.to_str().unwrap(),
        );
        assert_same(&home, &["day", "inbox"], true, id);
        if id == "inbox-connector-tickets" {
            assert_same_tty(&home, &["day", "inbox"], id);
        }
    }
}

/// A Jira connector is asked before a plugin's Jira source (#2517).
#[test]
fn day_inbox_asks_a_jira_connector_before_a_plugin_source() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "inbox-connector-before-plugin",
        cli: &[],
        files: &[
            PLAIN,
            ("work/connectors.yaml", JIRA_CONNECTOR),
            PLUGIN_LOCK,
            (
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\nprovides:\n  evidence_sources: sources.yaml\n",
            ),
            (
                "plugins/demo/sources.yaml",
                "sources:\n- {kind: jira, base_url: 'https://other.example.invalid', token: 'env:SYNTH_JIRA'}\n",
            ),
            CONNECTOR_TICKET,
            OTHER_TICKET,
        ],
    });
    common::with_env(&mut home, "SYNTH_JIRA", "synthetic");
    let fixtures = home.data.join("fixtures");
    common::with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    let args = ["day", "inbox"];
    assert_same(&home, &args, true, "day.inbox connector before plugin");
    assert_same_tty(&home, &args, "day.inbox connector before plugin");
    let out = observe_tty(&home, &args, &Side::Native);
    assert!(out.stdout.contains("ABC-7"), "{out:?}");
    assert!(!out.stdout.contains("XYZ-1"), "{out:?}");
}

/// A GitHub connector gives a proposed repository its link.
#[test]
fn day_inbox_links_a_proposed_repo_from_a_gh_connector() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "inbox-gh-connector-link",
        cli: &[],
        files: &[
            PLAIN,
            (
                "work/connectors.yaml",
                "connectors:\n- {kind: gh, host: git.example.invalid}\n",
            ),
            (
                "work/projects.yaml",
                "projects:\n  synth:\n    memory: /synthetic/notes.md\n    sources: []\n    proposed:\n    - {kind: repo, ref: sample/demo}\n",
            ),
        ],
    });
    let args = ["day", "inbox"];
    assert_same(&home, &args, true, "day.inbox gh connector link");
    assert_same_tty(&home, &args, "day.inbox gh connector link");
    let out = observe_tty(&home, &args, &Side::Native);
    assert!(
        out.stdout
            .contains("https://git.example.invalid/sample/demo"),
        "{out:?}"
    );
}

/// One `day inbox` asks a Jira connector for assigned tickets one time.
#[test]
fn day_inbox_asks_a_jira_connector_once() {
    use std::io::{Read, Write};
    strict(NOW);
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let seen = asked.clone();
    std::thread::spawn(move || {
        for stream in server.incoming() {
            let mut stream = stream.unwrap();
            let mut head = Vec::new();
            let mut part = [0; 1024];
            while !head.windows(4).any(|end| end == b"\r\n\r\n") {
                match stream.read(&mut part).unwrap() {
                    0 => break,
                    read => head.extend_from_slice(&part[..read]),
                }
            }
            let head = String::from_utf8_lossy(&head);
            let line = head.lines().next().unwrap_or_default().to_owned();
            assert!(head.contains("Basic NzpzeW50aGV0aWM="), "{head}");
            seen.lock().unwrap().push(line);
            let body =
                r#"{"issues": [{"key": "ABC-7", "fields": {"summary": "Synthetic ticket"}}]}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    let connector: &'static str = Box::leak(
        format!("connectors:\n- {{kind: jira, base_url: 'http://127.0.0.1:{port}', email: 7, token: 'env:SYNTH_JIRA'}}\n")
            .into_boxed_str(),
    );
    let files: &'static [(&'static str, &'static str)] =
        Box::leak(Box::new([PLAIN, ("work/connectors.yaml", connector)]));
    let mut home = prepare_setup(&Setup {
        id: "inbox-connector-once",
        cli: &[],
        files,
    });
    common::with_env(&mut home, "SYNTH_JIRA", "synthetic");
    let got = common::observe(&home, &["day", "inbox"], &common::Side::Native);
    assert_eq!(got.code, Some(0), "{}", got.stdout);
    let saved = std::fs::read_to_string(home.data.join("day/inbox.json")).unwrap();
    assert!(saved.contains("ABC-7"), "{saved}");
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        asked[0].starts_with("GET /rest/api/3/search/jql?jql=assignee"),
        "{asked:?}"
    );
}

const LONG_TERM: &[(&str, &str)] = &[
    PLAIN,
    (
        "goals.yaml",
        "long_term: [{id: a, text: get better at design}]\nqueue: []\n",
    ),
    (
        "work/evidence.jsonl",
        concat!(
            "{\"id\": \"n1\", \"at\": \"2026-11-01T09:00:00Z\", \"title\": \"One\", \"tags\": [\"delivery\"]}\n",
            "{\"id\": \"n2\", \"at\": \"2026-11-02T09:00:00+00:00\", \"title\": \"Two\", \"tags\": [\"delivery\"]}\n",
            "{\"id\": \"n3\", \"at\": \"2026-11-03T09:00:00Z\", \"title\": \"Three\", \"tags\": [\"delivery\"]}\n",
            "{\"id\": \"n4\", \"at\": \"2026-11-04T09:00:00+00:00\", \"title\": \"Four\", \"tags\": [\"delivery\"]}\n",
            "{\"id\": \"n5\", \"at\": \"2026-11-05T09:00:00Z\", \"title\": \"Five\", \"tags\": [\"delivery\"]}\n",
            "{\"id\": \"n6\", \"at\": \"2026-11-06T09:00:00+00:00\", \"title\": \"Six\", \"tags\": [\"delivery\"]}\n",
            "{\"id\": \"n7\", \"at\": \"2026-11-07T09:00:00Z\", \"title\": \"Seven\", \"tags\": [\"delivery\"]}\n",
            "{\"id\": \"n8\", \"at\": \"2026-11-08T09:00:00+00:00\", \"title\": \"Eight\", \"tags\": [\"delivery\"]}\n",
            "{\"id\": \"n9\", \"at\": \"2026-11-09T09:00:00Z\", \"title\": \"Nine\", \"tags\": [\"delivery\"]}\n",
            "{\"id\": \"n10\", \"at\": \"2026-11-10T09:00:00+00:00\", \"title\": \"Ten\", \"tags\": [\"delivery\"]}\n",
        ),
    ),
];

const GOOD_SHAPES: &[(&str, &str)] = &[
    PLAIN,
    (
        "settings.yaml",
        "project_priority: [synthetic=sample/*]\n",
    ),
    ("work/sources.yaml", "sources: {}\n"),
    (
        "work/projects.yaml",
        "projects:\n  zeta: {memory: '', sources: [{kind: url, ref: synthetic}], tasks: [], proposed: []}\n  child: {parent: zeta, sources: []}\n  old: {archived_at: '2026-01-05', sources: [], proposed: [{kind: url, ref: other}]}\n",
    ),
    (
        "goals.yaml",
        "long_term: []\nqueue:\n- {id: a, date: null}\n- {id: b, date: '2026-01-05'}\n",
    ),
    (
        "day/notifications.json",
        r#"{"items": [{"id": "n-1", "key": "x:1", "status": "dismissed"}]}"#,
    ),
    (
        "work/tasks.yaml",
        "tasks:\n- id: t1\n  title: Synthetic done task\n  status: done\n  measured_impact:\n    result: one hour\n    evidence:\n    - synthetic\n",
    ),
    (
        "work/evidence.jsonl",
        "{\"kind\": \"note\", \"id\": \"note:1\", \"at\": \"2026-11-19T09:00:00+00:00\", \"title\": \"Synthetic note\", \"tags\": []}\n",
    ),
];

/// Python stops on each of these files, so the native step hands over before
/// it writes.
#[test]
fn day_inbox_hands_over_each_shape_python_stops_on() {
    strict(NOW);
    const PROJECTS: &str = "work/projects.yaml";
    let cases: [(&'static str, &'static str, &'static str); 25] = [
        (
            "no-sources",
            PROJECTS,
            "projects:\n  synth: {memory: ''}\n",
        ),
        (
            "archived-no-sources",
            PROJECTS,
            "projects:\n  synth: {archived_at: '2026-01-05'}\n",
        ),
        (
            "source-no-ref",
            PROJECTS,
            "projects:\n  synth: {sources: [{kind: url}]}\n",
        ),
        (
            "sources-null",
            PROJECTS,
            "projects:\n  synth: {sources: null}\n",
        ),
        (
            "proposed-null",
            PROJECTS,
            "projects:\n  synth: {sources: [], proposed: null}\n",
        ),
        ("projects-list", PROJECTS, "[synthetic]\n"),
        (
            "archived-parent",
            PROJECTS,
            "projects:\n  synth: {sources: [], archived_at: '2026-01-05', parent: [x]}\n",
        ),
        (
            "tasks-null",
            PROJECTS,
            "projects:\n  synth: {sources: [], tasks: null}\n",
        ),
        ("home-sources-null", "work/sources.yaml", "sources: null\n"),
        ("home-sources-list", "work/sources.yaml", "[synthetic]\n"),
        ("home-sources-text", "work/sources.yaml", "synthetic\n"),
        (
            "goal-null-date-then-passed",
            "goals.yaml",
            "queue: [{id: a, date: null}, {id: b, date: 5}]\n",
        ),
        (
            "goal-then-text",
            "goals.yaml",
            "queue: [{id: a, date: null}, text]\n",
        ),
        (
            "goal-yaml-date-ahead",
            "goals.yaml",
            "queue: [{id: a, date: 2027-01-05}]\n",
        ),
        ("long-term-null", "goals.yaml", "long_term: null\nqueue: []\n"),
        (
            "notification-text",
            "day/notifications.json",
            r#"{"items": ["x"]}"#,
        ),
        (
            "priority-number",
            "settings.yaml",
            "project_priority: 5\n",
        ),
        (
            "evidence-title",
            "work/evidence.jsonl",
            "{\"kind\": \"note\", \"title\": 5}\n",
        ),
        (
            "evidence-tags",
            "work/evidence.jsonl",
            "{\"kind\": \"note\", \"tags\": null}\n",
        ),
        (
            "evidence-at-number",
            "work/evidence.jsonl",
            "{\"kind\": \"note\", \"at\": 5}\n",
        ),
        (
            "evidence-at-null",
            "work/evidence.jsonl",
            "{\"kind\": \"note\", \"at\": null}\n",
        ),
        (
            "evidence-at-no-zone",
            "work/evidence.jsonl",
            "{\"kind\": \"note\", \"at\": \"2026-11-01\"}\n",
        ),
        (
            "record-text",
            "work/tasks.yaml",
            "tasks:\n- id: t1\n  title: T\n  status: done\n  measured_impact: x\n",
        ),
        (
            "record-title",
            "work/tasks.yaml",
            "tasks:\n- id: t1\n  status: done\n  measured_impact:\n    result: r\n",
        ),
        (
            "record-evidence",
            "work/tasks.yaml",
            "tasks:\n- id: t1\n  title: T\n  status: done\n  measured_impact:\n    result: r\n    evidence: 5\n",
        ),
    ];
    for (id, path, text) in cases {
        let files: &'static [(&'static str, &'static str)] =
            Box::leak(Box::new([PLAIN, (path, text)]));
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        if id == "priority-number" {
            restore(&home);
            assert_damage(&home,&["day","inbox"],"error: settings.yaml, line 1: project_priority must be a comma-separated list (fix: careerbrew config set project_priority sample). Nothing was changed.");
        } else {
            common::assert_refused_unwritten(&home, &["day", "inbox"], id);
        }
    }
}

/// Task list as `store` writes it: the inbox reads no other form.
const NORMAL_TASKS: &str = "tasks:\n- id: t1\n  title: Improve checkout latency dashboard\n  status: open\n  competencies:\n  - delivery\n- id: t2\n  title: Write the retry budget note\n  status: open\n- id: t3\n  title: Old measured work item\n  status: done\n  measured_impact:\n    result: 2 hours\n    evidence:\n    - https://example.invalid/pr/5\n";

const NORMAL_RESULTS: &str = concat!(
    "{\"id\": \"r1\", \"kind\": \"pr\", \"title\": \"Checkout latency dashboard improvements ABC-12\", \"url\": \"https://example.invalid/pr/1\"}\n",
    "{\"id\": \"r2\", \"kind\": \"commit\", \"title\": \"t2: retry budget DEF-3 and ZZ-1\"}\n",
    "{\"id\": \"r3\", \"kind\": \"jira\", \"title\": \"Named by a note\", \"ref\": \"x\"}\n",
    "{\"id\": \"r4\", \"kind\": \"github\", \"title\": \"Answered by a link\", \"url\": \"https://example.invalid/pr/5\"}\n",
    "{\"id\": \"r5\", \"kind\": \"pr\", \"title\": \"Old measured work item\"}\n",
    "{\"id\": \"r6\", \"kind\": \"pr\", \"title\": \"   \"}\n",
);

const NORMAL_PROJECTS: &str = "projects:\n  zeta:\n    memory: ''\n    sources: [{kind: tracker, ref: ABC-12}]\n    proposed:\n    - {kind: tracker, ref: ABC-20, title: '  Child   ticket ', parent: ABC-12}\n    - {kind: tracker, ref: ABC-21, via: memory}\n    - {kind: url, ref: synthetic, title: null, parent: null}\n  old: {archived_at: '2026-01-05', sources: [{kind: tracker, ref: DEF-3}], proposed: [{kind: url, ref: hidden}]}\n";

const ASKS_FEED: &str = concat!(
    "{\"id\": \"e1\", \"at\": \"2026-11-20T08:00:00+00:00\", \"source\": \"chat\", \"channel\": \"Team [a]*?\", \"title\": \"One\"}\n",
    "{\"id\": \"e2\", \"at\": \"2026-11-20T08:00:00+00:00\", \"source\": \"chat\", \"channel\": \"Team [a]*?\", \"title\": \"Two\"}\n",
    "{\"id\": \"e3\", \"at\": \"2026-11-20T08:00:00+00:00\", \"source\": \"chat\", \"channel\": \"Team [a]*?\", \"title\": \"Three\"}\n",
    "{\"id\": \"e4\", \"at\": \"2026-11-20T08:00:00+00:00\", \"source\": \"mail\", \"from\": \"Pat Sample\", \"title\": \"Four\"}\n",
);

/// Events with the review `work feed analyze` stores (#2154): two asks,
/// one the review closes, one answered later and one personal.
const REVIEWED_FEED: &str = concat!(
    "{\"id\": \"a1\", \"at\": \"2026-11-20T08:00:00+00:00\", \"source\": \"chat\", \"title\": \"One\", \"agent_analysis\": {\"summary\": \"Sample ask\", \"project\": \"zeta\", \"needs_user\": true}}\n",
    "{\"id\": \"a2\", \"at\": \"2026-11-20T08:00:00+00:00\", \"source\": \"chat\", \"title\": \"Two\", \"triage\": \"act\", \"agent_analysis\": {\"summary\": \"Closed by the review\", \"project\": \"\", \"needs_user\": false}}\n",
    "{\"id\": \"a3\", \"at\": \"2026-11-20T08:00:00+00:00\", \"source\": \"chat\", \"thread\": \"s\", \"title\": \"Three\", \"agent_analysis\": {\"summary\": \"Answered later\", \"project\": \"\", \"needs_user\": true}}\n",
    "{\"id\": \"a4\", \"at\": \"2026-11-20T08:30:00+00:00\", \"source\": \"chat\", \"thread\": \"s\", \"actor\": \"me\", \"title\": \"Reply\"}\n",
    "{\"id\": \"a5\", \"at\": \"2026-11-20T08:00:00+00:00\", \"source\": \"mail\", \"title\": \"Five\", \"personal\": true, \"agent_analysis\": {\"summary\": \"Personal ask\", \"project\": \"\", \"needs_user\": true}}\n",
    "{\"id\": \"a6\", \"at\": \"2026-11-20T08:10:00+00:00\", \"source\": \"mail\", \"title\": \"Six\", \"agent_analysis\": {\"summary\": \"Second sample ask\", \"project\": \"\", \"needs_user\": true}}\n",
);

const ASKS_DISMISSED: &str = r#"{"items": [{"key": "feed:e1", "ref": "e1", "status": "dismissed"}, {"key": "feed:e2", "ref": "e2", "status": "dismissed"}, {"key": "feed:e3", "refs": ["gone", "e3"], "status": "dismissed"}, {"key": "feed:e4", "ref": "e4", "status": "dismissed"}, {"key": "feed:ev-1", "status": "dismissed"}, {"key": "x:e1", "ref": "e1", "status": "dismissed"}]}"#;

/// Three skipped competency questions mute that kind; three old impact
/// ones do not.
const SKIPPED: &str = r#"{"items": [
{"id": "c-1", "type": "question", "kind": "competency", "data": {"source": "user"}, "status": "dismissed", "decided_at": "2026-11-19T10:00:00+00:00"},
{"id": "c-2", "type": "question", "kind": "competency", "data": {"source": "user"}, "status": "dismissed", "decided_at": "2026-11-19T10:00:00+00:00"},
{"id": "c-3", "type": "question", "kind": "competency", "data": {"source": "user"}, "status": "dismissed", "decided_at": "2026-11-19T10:00:00+00:00"},
{"id": "i-1", "type": "question", "kind": "impact", "data": {"source": "pr"}, "status": "dismissed", "decided_at": "2026-10-01T10:00:00+00:00"},
{"id": "i-2", "type": "question", "kind": "impact", "data": {"source": "pr"}, "status": "dismissed", "decided_at": "2026-10-01T10:00:00+00:00"},
{"id": "i-3", "type": "question", "kind": "impact", "data": {"source": "pr"}, "status": "dismissed", "decided_at": "2026-10-01T10:00:00+00:00"}]}"#;

#[test]
fn day_inbox_in_normal_use_matches_python() {
    strict(NOW);
    let results = ("day/2026-11-20.jsonl", NORMAL_RESULTS);
    let tasks = ("work/tasks.yaml", NORMAL_TASKS);
    let cases: [(&'static str, Vec<(&'static str, &'static str)>); 6] = [
        (
            "inbox-reviewed",
            vec![PLAIN, tasks, results, ("work/feed/events.jsonl", REVIEWED_FEED)],
        ),
        (
            "inbox-results",
            vec![
                PLAIN,
                tasks,
                results,
                ("work/projects.yaml", NORMAL_PROJECTS),
                (
                    "work/evidence.jsonl",
                    "{\"kind\": \"note\", \"id\": \"note:1\", \"at\": \"2026-11-19T09:00:00+00:00\", \"title\": \"Named by a note\", \"impact\": \"saved\", \"tags\": []}\n",
                ),
            ],
        ),
        (
            "inbox-asks",
            vec![
                PLAIN,
                ("work/feed/events.jsonl", ASKS_FEED),
                ("day/notifications.json", ASKS_DISMISSED),
            ],
        ),
        (
            "inbox-muted",
            vec![PLAIN, tasks, results, ("day/inbox.json", SKIPPED)],
        ),
        // Nothing listens: a Jira source that is down gives no ticket.
        (
            "inbox-jira-down",
            vec![
                PLAIN,
                (
                    "work/sources.yaml",
                    "sources:\n- {kind: jira, base_url: 'http://127.0.0.1:1', token: 'env:SYNTH_JIRA'}\n",
                ),
            ],
        ),
        (
            "inbox-jira-tickets",
            vec![
                PLAIN,
                (
                    "work/sources.yaml",
                    "sources:\n- {kind: jira, base_url: 'https://jira.example.invalid', token: 'env:SYNTH_JIRA'}\n",
                ),
                (
                    "work/tasks.yaml",
                    "tasks:\n- id: t1\n  title: ABC-8 tracked\n  status: open\n",
                ),
                (
                    "fixtures/jira.example.invalid/rest_api_3_search_jql.json",
                    r#"{"issues": [{"key": "ABC-7", "fields": {"summary": "  Synthetic   ticket "}}, {"key": "ABC-8", "fields": {}}, {"key": "ABC-9", "fields": {}}]}"#,
                ),
            ],
        ),
    ];
    for (id, files) in cases {
        let files: &'static [(&'static str, &'static str)] = Box::leak(files.into_boxed_slice());
        let mut home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        common::with_env(&mut home, "SYNTH_JIRA", "synthetic");
        if id == "inbox-jira-tickets" {
            let fixtures = home.data.join("fixtures");
            common::with_env(
                &mut home,
                "CAREERBREW_HTTP_FIXTURES",
                fixtures.to_str().unwrap(),
            );
        }
        assert_same(&home, &["day", "inbox"], true, id);
        // A terminal also prints what each answer does.
        if matches!(id, "inbox-results" | "inbox-asks") {
            assert_same_tty(&home, &["day", "inbox"], id);
        }
    }
}

const MERGED: &str = "{\"kind\": \"pr\", \"id\": \"pr:sample/demo#7\", \"state\": \"merged\", \"title\": \"Sample\", \"at\": \"2026-11-19T09:00:00+00:00\", \"tags\": []}\n";
const AGENT_ASK: &str = "tasks:\n- id: t1\n  title: Merge sample/demo#7\n  status: proposed\n  source: agent\n  why: sample\n";
const PLUGIN_LOCK: (&str, &str) = (
    "plugins.lock.json",
    r#"{"plugins": {"demo": {"name": "demo", "version": "1", "origin": "plugin:demo"}}}"#,
);
const PLUGIN_MANIFEST: (&str, &str) = (
    "plugins/demo/careerbrew-plugin.yaml",
    "name: demo\nversion: '1'\n",
);
/// One suggestion for each way a plugin ask names what it waits for: its
/// title, its link, a feed thread and the weaker why.
const PLUGIN_ASKS: &str = concat!(
    r#"{"origin": "plugin:demo", "plugin": "demo", "ref": "one", "what": "Merge sample/demo#7", "why": "sample", "accept": "sample", "task": "", "link": "", "at": "2026-11-19T09:00:00+00:00"}"#,
    "\n",
    r#"{"origin": "plugin:demo", "plugin": "demo", "ref": "two", "what": "Land the sample", "why": "sample", "accept": "sample", "task": "", "link": "https://github.com/sample/demo/pull/7", "at": "2026-11-19T09:00:00+00:00"}"#,
    "\n",
    r#"{"origin": "plugin:demo", "plugin": "demo", "ref": "th1", "what": "Review the sample", "why": "sample", "accept": "sample", "task": "", "link": "", "at": "2026-11-19T09:00:00+00:00"}"#,
    "\n",
    r#"{"origin": "plugin:demo", "plugin": "demo", "ref": "four", "what": "Write the sample", "why": "see sample/demo#7", "accept": "sample", "task": "", "link": "", "at": "2026-11-19T09:00:00+00:00"}"#,
    "\n",
);
const MY_REVIEW: &str = "{\"id\": \"e1\", \"thread\": \"th1\", \"at\": \"2026-11-21T09:00:00+00:00\", \"source\": \"chat\", \"kind\": \"review\", \"actor\": \"me\", \"title\": \"Synthetic review\"}\n";

/// #2181: with `inbox_expire_done` on, an ask that is done elsewhere leaves
/// the list. With it off, the ask stays.
#[test]
fn day_inbox_expires_done_asks_as_the_setting_says() {
    strict(NOW);
    let done: Vec<(&'static str, &'static str)> = vec![
        PLAIN,
        PLUGIN_LOCK,
        PLUGIN_MANIFEST,
        ("day/suggestions.jsonl", PLUGIN_ASKS),
        ("work/tasks.yaml", AGENT_ASK),
        ("work/evidence.jsonl", MERGED),
        ("work/feed/events.jsonl", MY_REVIEW),
    ];
    for (id, setting) in [
        ("inbox-expire-default", None),
        ("inbox-expire-on", Some("inbox_expire_done: true\n")),
        ("inbox-expire-off", Some("inbox_expire_done: false\n")),
    ] {
        let mut files = done.clone();
        files.extend(setting.map(|text| ("settings.yaml", text)));
        let files: &'static [(&'static str, &'static str)] = Box::leak(files.into_boxed_slice());
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert_same(&home, &["day", "inbox"], true, id);
    }
}

#[test]
fn day_inbox_refuses_what_it_cannot_repeat() {
    strict(NOW);
    let grouped = r#"{"items": [{"id": "goal-c0a5abd6", "type": "proposal", "kind": "goal", "status": "open", "group": "grp-1", "data": {}}]}"#;
    let cases: [(&'static str, Vec<(&'static str, &'static str)>); 4] = [
        // A hand-written task list: Python's reader decides what it holds.
        (
            "inbox-task",
            vec![
                PLAIN,
                (
                    "work/tasks.yaml",
                    "tasks:\n  - {id: t1, title: Synthetic task}\n",
                ),
            ],
        ),
        // A passed YAML date: Python cannot compare it with today's text.
        (
            "inbox-goals",
            vec![
                PLAIN,
                ("goals.yaml", "queue:\n- {id: g, date: 2026-01-05}\n"),
            ],
        ),
        // An unknown level raises `LadderError` in Python.
        (
            "inbox-level",
            vec![PLAIN, ("settings.yaml", "target_level: nobody\n")],
        ),
        // A stored open goal that carries a group.
        ("inbox-grouped", vec![PLAIN, ("day/inbox.json", grouped)]),
    ];
    for (id, files) in cases {
        let files: &'static [(&'static str, &'static str)] = Box::leak(files.into_boxed_slice());
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert_same(&home, &["day", "inbox"], false, id);
    }
}

/// Feed rows with marks and places of other types.
const ODD_MARKS: &str = concat!(
    r#"{"id": "e0", "at": "2026-11-19T09:00:00+00:00", "source": "chat", "from": "Sample 0", "title": "Please check item 0", "triage": "act", "ask_mark": false, "agent_analysis": {"needs_user": true, "summary": "Please check item 0", "project": ""}}"#,
    "\n",
    r#"{"id": "e1", "at": "2026-11-19T09:00:00+00:00", "source": "chat", "from": "Sample 1", "title": "Please check item 1", "triage": "act", "ask_mark": 0, "agent_analysis": {"needs_user": true, "summary": "Please check item 1", "project": ""}}"#,
    "\n",
    r#"{"id": "e2", "at": "2026-11-19T09:00:00+00:00", "source": "chat", "from": "Sample 2", "title": "Please check item 2", "triage": "act", "ask_mark": "", "agent_analysis": {"needs_user": true, "summary": "Please check item 2", "project": ""}}"#,
    "\n",
    r#"{"id": "e3", "at": "2026-11-19T09:00:00+00:00", "source": "chat", "from": "Sample 3", "title": "Please check item 3", "triage": "act", "ask_mark": [], "agent_analysis": {"needs_user": true, "summary": "Please check item 3", "project": ""}}"#,
    "\n",
    r#"{"id": "e4", "at": "2026-11-19T09:00:00+00:00", "source": "chat", "from": "Sample 4", "title": "Please check item 4", "triage": "act", "ask_mark": {}, "agent_analysis": {"needs_user": true, "summary": "Please check item 4", "project": ""}}"#,
    "\n",
    r#"{"id": "e5", "at": "2026-11-19T09:00:00+00:00", "source": "chat", "from": "Sample 5", "title": "Please check item 5", "triage": "act", "ask_mark": "done", "agent_analysis": {"needs_user": true, "summary": "Please check item 5", "project": ""}}"#,
    "\n",
    r#"{"id": "c0", "at": "2026-11-19T09:00:00+00:00", "source": "chat", "channel": false, "from": "Sample Sender", "ask_mark": "not-ask"}"#,
    "\n",
    r#"{"id": "c1", "at": "2026-11-19T09:00:00+00:00", "source": "chat", "channel": false, "from": "Sample Sender", "ask_mark": "not-ask"}"#,
    "\n",
    r#"{"id": "c2", "at": "2026-11-19T09:00:00+00:00", "source": "chat", "channel": false, "from": "Sample Sender", "ask_mark": "not-ask"}"#,
    "\n",
    r#"{"id": "d0", "at": "2026-11-19T09:00:00+00:00", "source": "chat", "channel": 0, "from": "Sample Other", "ask_mark": "not-ask"}"#,
    "\n",
    r#"{"id": "d1", "at": "2026-11-19T09:00:00+00:00", "source": "chat", "channel": 0, "from": "Sample Other", "ask_mark": "not-ask"}"#,
    "\n",
    r#"{"id": "d2", "at": "2026-11-19T09:00:00+00:00", "source": "chat", "channel": false, "from": "Sample Other"}"#,
    "\n",
    r#"{"id": "o0", "at": "2026-11-19T09:00:00+00:00", "source": "chat", "channel": {"b": true, "a": 1}, "ask_mark": "not-ask"}"#,
    "\n",
    r#"{"id": "o1", "at": "2026-11-19T09:00:00+00:00", "source": "chat", "channel": {"b": true, "a": 1}, "ask_mark": "not-ask"}"#,
    "\n",
    r#"{"id": "o2", "at": "2026-11-19T09:00:00+00:00", "source": "chat", "channel": {"b": true, "a": 1}, "ask_mark": "not-ask"}"#,
    "\n",
    r#"{"id": "p0", "at": "2026-11-19T09:00:00+00:00", "source": "chat", "from": "Sample Number", "marked": 1}"#,
    "\n",
    r#"{"id": "p1", "at": "2026-11-19T09:00:00+00:00", "source": "chat", "from": "Sample Number", "marked": 1}"#,
    "\n",
    r#"{"id": "p2", "at": "2026-11-19T09:00:00+00:00", "source": "chat", "from": "Sample Number", "marked": 1}"#,
    "\n",
);
const ODD_NOTICES: &str =
    r#"{"items": [{"id": "n1", "key": "feed:d2", "status": "dismissed", "refs": ["d2"]}]}"#;

/// Native answers as Python: a summary or a note impact of any type, and
/// marked feed events, three of one place making a feed rule proposal.
#[test]
fn day_inbox_reads_summaries_impacts_and_marks() {
    strict(NOW);
    const SOURCE: &str = "sources:\n- {kind: jira, base_url: 'https://jira.example.invalid', token: 'env:SYNTH_JIRA'}\n";
    const ANSWER: &str = "fixtures/jira.example.invalid/rest_api_3_search_jql.json";
    const HOME_SOURCE: (&str, &str) = ("work/sources.yaml", SOURCE);
    let cases: [(&'static str, Vec<(&'static str, &'static str)>); 8] = [
        (
            "inbox-null-summary",
            vec![
                PLAIN,
                HOME_SOURCE,
                (
                    ANSWER,
                    r#"{"issues": [{"key": "ABC-7", "fields": {"summary": null}}]}"#,
                ),
            ],
        ),
        (
            "inbox-odd-summaries",
            vec![
                PLAIN,
                HOME_SOURCE,
                (
                    ANSWER,
                    r#"{"issues": [{"key": "ABC-1", "fields": {"summary": 5}}, {"key": "ABC-2", "fields": {"summary": false}}, {"key": "ABC-3", "fields": {"summary": ["a", 1.5, null]}}, {"key": "ABC-4", "fields": {}}, {"key": "ABC-5", "fields": null}, {"key": "ABC-6", "fields": {"summary": {"b": true, "a": [null, 1.5]}}}]}"#,
                ),
            ],
        ),
        (
            "inbox-note-odd-impacts",
            vec![
                PLAIN,
                ("day/2026-11-20.jsonl", "{\"kind\": \"pr\", \"id\": \"r1\", \"title\": \"Synthetic None\"}\n{\"kind\": \"pr\", \"id\": \"r2\", \"title\": \"Other [True, 2.5]\"}\n{\"kind\": \"pr\", \"id\": \"r3\", \"title\": \"Third {'b': 1, 'a': False}\"}\n{\"kind\": \"pr\", \"id\": \"r4\", \"title\": \"Unanswered control\"}\n"),
                ("work/evidence.jsonl", "{\"id\": \"note:1\", \"kind\": \"note\", \"title\": \"Synthetic\", \"impact\": null, \"at\": \"2026-11-19T09:00:00+00:00\", \"tags\": []}\n{\"id\": \"note:2\", \"kind\": \"note\", \"title\": \"Other\", \"impact\": [true, 2.5], \"at\": \"2026-11-19T09:00:00+00:00\", \"tags\": []}\n{\"id\": \"note:3\", \"kind\": \"note\", \"title\": \"Third\", \"impact\": {\"b\": 1, \"a\": false}, \"at\": \"2026-11-19T09:00:00+00:00\", \"tags\": []}\n"),
            ],
        ),
        (
            "inbox-odd-marks",
            vec![
                PLAIN,
                ("work/feed/events.jsonl", ODD_MARKS),
                ("day/notifications.json", ODD_NOTICES),
            ],
        ),
        (
            "inbox-marks-make-rules",
            vec![
                PLAIN,
                (
                    "work/feed/events.jsonl",
                    "{\"id\": \"a1\", \"at\": \"2026-11-19T09:00:00+00:00\", \"source\": \"chat\", \"channel\": \"Sample [1]?\", \"ask_mark\": \"not-ask\"}\n{\"id\": \"a2\", \"at\": \"2026-11-19T09:00:00+00:00\", \"source\": \"chat\", \"channel\": \"Sample [1]?\", \"ask_mark\": \"not-ask\"}\n{\"id\": \"a3\", \"at\": \"2026-11-19T09:00:00+00:00\", \"source\": \"chat\", \"channel\": \"Sample [1]?\", \"ask_mark\": \"not-ask\"}\n{\"id\": \"b1\", \"at\": \"2026-11-19T09:00:00+00:00\", \"source\": \"chat\", \"from\": \"Sample Person\", \"marked\": true}\n{\"id\": \"b2\", \"at\": \"2026-11-19T09:00:00+00:00\", \"source\": \"chat\", \"from\": \"Sample Person\", \"marked\": true}\n{\"id\": \"b3\", \"at\": \"2026-11-19T09:00:00+00:00\", \"source\": \"chat\", \"from\": \"Sample Person\", \"marked\": true}\n",
                ),
            ],
        ),
        (
            "inbox-note-impact",
            vec![
                PLAIN,
                ("day/2026-11-20.jsonl", NORMAL_RESULTS),
                (
                    "work/evidence.jsonl",
                    "{\"id\": \"note:1\", \"kind\": \"note\", \"title\": \"Synthetic\", \"impact\": 3, \"at\": \"2026-11-19T09:00:00+00:00\", \"tags\": []}\n",
                ),
            ],
        ),
        (
            "inbox-marked",
            vec![
                PLAIN,
                (
                    "work/feed/events.jsonl",
                    "{\"id\": \"e1\", \"at\": \"2026-11-19T09:00:00+00:00\", \"source\": \"chat\", \"title\": \"Synthetic\", \"marked\": true}\n",
                ),
            ],
        ),
        (
            "inbox-ask-mark",
            vec![
                PLAIN,
                (
                    "work/feed/events.jsonl",
                    "{\"id\": \"e1\", \"at\": \"2026-11-19T09:00:00+00:00\", \"source\": \"chat\", \"title\": \"Synthetic\", \"ask_mark\": \"not-ask\"}\n",
                ),
            ],
        ),
    ];
    for (id, files) in cases {
        let files: &'static [(&'static str, &'static str)] = Box::leak(files.into_boxed_slice());
        let mut home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        common::with_env(&mut home, "SYNTH_JIRA", "synthetic");
        let fixtures = home.data.join("fixtures");
        common::with_env(
            &mut home,
            "CAREERBREW_HTTP_FIXTURES",
            fixtures.to_str().unwrap(),
        );
        assert_same(&home, &["day", "inbox"], true, id);
    }
}

/// A done ticket of a home or a plugin Jira source leaves the list, also
/// with a key that reads as a standard in free text.
#[test]
fn day_inbox_expires_done_tickets_like_python() {
    strict(NOW);
    const SOURCE: &str = "sources:\n- {kind: jira, base_url: 'https://jira.example.invalid', token: 'env:SYNTH_JIRA'}\n";
    const TICKET: (&str, &str) = (
        "fixtures/jira.example.invalid/rest_api_3_search_jql.json",
        r#"{"issues": [{"key": "SHA-12", "fields": {"summary": "Synthetic ticket"}}]}"#,
    );
    const DONE: (&str, &str) = (
        "work/evidence.jsonl",
        "{\"id\": \"jira:SHA-12\", \"kind\": \"jira\", \"title\": \"Synthetic\", \"at\": \"2026-11-19T09:00:00+00:00\", \"tags\": []}\n",
    );
    let home_source = vec![PLAIN, ("work/sources.yaml", SOURCE), TICKET, DONE];
    let plugin_source = vec![
        PLAIN,
        PLUGIN_LOCK,
        (
            "plugins/demo/careerbrew-plugin.yaml",
            "name: demo\nversion: '1'\nprovides:\n  evidence_sources: sources.yaml\n",
        ),
        ("plugins/demo/sources.yaml", SOURCE),
        TICKET,
        DONE,
    ];
    for (id, files) in [
        ("inbox-done-ticket", home_source),
        ("inbox-done-plugin-ticket", plugin_source),
    ] {
        let files: &'static [(&'static str, &'static str)] = Box::leak(files.into_boxed_slice());
        let mut home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        common::with_env(&mut home, "SYNTH_JIRA", "synthetic");
        let fixtures = home.data.join("fixtures");
        common::with_env(
            &mut home,
            "CAREERBREW_HTTP_FIXTURES",
            fixtures.to_str().unwrap(),
        );
        assert_same(&home, &["day", "inbox"], true, id);
    }
}

/// Negative control: a run on a stored inbox prints another listing than a
/// run on a fresh one.
#[test]
fn a_kept_inbox_lists_differently() {
    strict(NOW);
    let fresh = plain("inbox-control-fresh", &[]);
    let kept = prepare_setup(&Setup {
        id: "inbox-control-kept",
        cli: &[],
        files: &[PLAIN, ("day/inbox.json", INBOX_KEPT)],
    });
    let a = observe(&fresh, &["day", "inbox"], &Side::Native);
    let b = observe(&kept, &["day", "inbox"], &Side::Native);
    assert_ne!(a.stdout, b.stdout);
}

// ---------- wave 9: "work.task" (an agent's proposal) ----------

const ADD_FIRST: &[&str] = &["work", "task", "First synthetic task", "--why", "seeded"];

#[test]
fn work_task_matches_python() {
    strict(NOW);
    let fresh = plain("task-fresh", &[]);
    let served: [&[&str]; 9] = [
        &[
            "work",
            "task",
            "Ship the parser",
            "--why",
            "  a synthetic reason  ",
        ],
        &[
            "work",
            "task",
            "Ship  the  linker",
            "--source",
            "agent",
            "--why",
            "see spec",
            "--impact",
            "4",
            "--urgency",
            "2",
            "--hours",
            "1.5",
            "--competencies",
            "design,,impact",
            "--due",
            "2026-12-01",
            "--link",
            "https://example.test/a?b=c",
            "--link",
            "notes.txt",
            "--link",
            "spec=https://example.test/b",
        ],
        &["work", "task", "No why", "--why", "   "],
        &["work", "task", "No why", "--link", "plain-note"],
        &["work", "task", "Mine", "--source", "user"],
        &["work", "task", "Empty due", "--why", "x", "--due", ""],
        // Python takes every ISO form, and names what is no date.
        &[
            "work",
            "task",
            "Short date",
            "--why",
            "x",
            "--due",
            "20261201",
        ],
        &[
            "work",
            "task",
            "Week date",
            "--why",
            "x",
            "--due",
            "2026-W49-2",
        ],
        &["work", "task", "No date", "--why", "x", "--due", "tomorrow"],
    ];
    for args in served {
        assert_same(&fresh, args, true, "work.task");
    }
    let many: Vec<String> = (0..9)
        .map(|i| format!("https://example.test/{i}"))
        .collect();
    let mut args = vec!["work", "task", "Many links", "--why", "x"];
    for link in &many {
        args.extend(["--link", link.as_str()]);
    }
    assert_same(&fresh, &args, true, "work.task many links");
    // A second task: the next id, and the first proposal kept.
    let second = plain("task-second", &[ADD_FIRST]);
    assert_same(
        &second,
        &["work", "task", "Second", "--why", "y"],
        true,
        "work.task second",
    );
    // The same inbox id already open (new words) or already dismissed.
    const OPEN: &str = r#"{"items": [{"id": "agent-task-91bd8eea", "type": "proposal", "kind": "agent-task", "text": "old", "why": "old", "data": {}, "status": "open", "created_at": "2026-11-01T09:00:00+00:00"}]}"#;
    const DISMISSED: &str = r#"{"items": [{"id": "agent-task-91bd8eea", "type": "proposal", "kind": "agent-task", "text": "old", "why": "old", "data": {}, "status": "dismissed"}]}"#;
    const OFFERS: [(&str, [(&str, &str); 2]); 2] = [
        ("task-open", [PLAIN, ("day/inbox.json", OPEN)]),
        ("task-dismissed", [PLAIN, ("day/inbox.json", DISMISSED)]),
    ];
    for (id, files) in &OFFERS {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert_same(
            &home,
            &["work", "task", "Again", "--why", "z"],
            true,
            "work.task offer",
        );
    }
    // The `--source user` refusal reads nothing, so a sealed folder serves it.
    let sealed = empty("task-sealed-user");
    assert_same(
        &sealed,
        &["work", "task", "Mine", "--source", "user"],
        true,
        "work.task user",
    );
}

/// `parse_link` and `is_web` (src/careerbrew/work/priorities.py:73-95) over
/// text outside ASCII, control characters and hosts in brackets (#2274).
#[test]
fn work_task_reads_every_link_as_python_does() {
    strict(NOW);
    let links = [
        "https://example.test/caf\u{e9}",
        "Sp\u{e9}c=https://example.test/a",
        "\u{65e5}\u{672c}",
        "https://ex\u{e4}mple.test",
        "a\tb\nc",
        "\u{1}https://example.test/control",
        "https://example.test/\u{7f}\u{1b}",
        "doc=\u{a0}https://example.test/b\u{3000}c\u{1c}d",
        "https://[::1]/a",
        "http://[2001:db8::1%eth0]:8080",
        "v=http://[v1.name]",
        "http://[::1]x",
        "http://x[::1]",
        "http://[127.0.0.1]",
        "http://[nothex]",
        "http://[::1",
        "http://::1]",
        "http://[::]@example.test",
        "http://[bad]@example.test",
        "http://a\u{ff03}b.test",
        "http://a\u{2100}b.test",
        "http://user@:80",
    ];
    for (number, link) in links.iter().enumerate() {
        let id = Box::leak(format!("task-link-{number}").into_boxed_str());
        let home = plain(id, &[]);
        let args = ["work", "task", "A link", "--why", "x", "--link", link];
        assert_same(&home, &args, true, "work.task link");
    }
    // Rust keeps all 301 characters (#3182). The warning and Unicode
    // formatting still match Python.
    let long = "\u{e9}".repeat(301);
    let more = [
        "caf\u{e9} synthetic",
        long.as_str(),
        "https://example.test/\u{1f600}\u{feff}",
    ];
    for (number, link) in more.iter().enumerate() {
        let id = Box::leak(format!("task-link-more-{number}").into_boxed_str());
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: &[PLAIN, ("sensitive-terms.txt", "synthetic\n")],
        });
        let args = ["work", "task", "A link", "--why", "x", "--link", link];
        let label = "work.task link, long or redacted";
        if *link == long {
            oracle::assert_whole_task_link(&home, &args, link, label);
        } else {
            assert_same(&home, &args, true, label);
        }
    }
}

#[test]
fn work_task_refuses_what_it_cannot_repeat() {
    strict(NOW);
    let sealed = empty("task-sealed");
    assert!(assert_same(
        &sealed,
        &["work", "task", "T", "--why", "x"],
        true,
        "work.task sealed"
    ));
    let fresh = plain("task-refuse", &[]);
    let refused: [&[&str]; 3] = [
        &[
            "work",
            "task",
            "T",
            "--why",
            "x",
            "--link",
            "javascript:alert",
        ],
        &["work", "task", "T", "--why", "x", "--hours", "500"],
        &["work", "task", "Caf\u{e9}", "--why", "x"],
    ];
    for args in refused {
        assert_same(&fresh, args, false, "work.task refused");
    }
    // Python's `say` cannot read the terms of a profile that is not a map.
    let profile = prepare_setup(&Setup {
        id: "task-profile",
        cli: &[],
        files: &[PLAIN, ODD_PROFILE],
    });
    assert_same(
        &profile,
        &["work", "task", "T", "--why", "x"],
        false,
        "work.task profile",
    );
    // A tasks file in another form than `safe_dump` writes.
    let hand = prepare_setup(&Setup {
        id: "task-hand",
        cli: &[],
        files: &[
            PLAIN,
            ("work/tasks.yaml", "tasks: [{id: t001, title: x}]\n"),
        ],
    });
    assert_same(
        &hand,
        &["work", "task", "T", "--why", "x"],
        false,
        "work.task hand",
    );
}

#[test]
fn work_task_keeps_sparse_ids_unique() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "task-sparse",
        cli: &[],
        files: &[
            PLAIN,
            ("work/tasks.yaml", "tasks:\n- id: t1000\n- id: t003\n"),
        ],
    });
    let args = ["work", "task", "Next", "--why", "review"];
    assert_same(&home, &args, true, "work.task sparse IDs");
    assert!(observe(&home, &args, &Side::Native)
        .stdout
        .contains("t1001"));
}

#[test]
fn a_second_task_gets_another_id() {
    strict(NOW);
    let none = plain("task-control-none", &[]);
    let one = plain("task-control-one", &[ADD_FIRST]);
    let args = ["work", "task", "Next", "--why", "x"];
    let got = observe(&none, &args, &Side::Native);
    let want = oracle::control(&one, &args);
    assert_ne!(got.stdout, want.stdout);
}

#[test]
fn concurrent_task_proposals_keep_their_ids_and_inbox_items() {
    strict(NOW);
    let home = plain("task-concurrent", &[]);
    let work = home.data.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let version = || careerbrew_web::version::files_version(&home.data, &["work"]);
    let empty = version();
    let lock = work.join(".tasks.yaml.lock");
    std::fs::write(&lock, "").unwrap();
    assert_eq!(version(), empty);
    let titles = ["Synthetic first task", "Synthetic second task"];
    let children = titles.map(|title| {
        let mut command = std::process::Command::new(BIN);
        base(&mut command, &home);
        command
            .args(["work", "task", title, "--why", "Synthetic reason"])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap()
    });
    let ids = children.map(|child| {
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{out:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        text.strip_prefix("proposed ")
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .to_owned()
    });
    assert_ne!(ids[0], ids[1]);

    let text = std::fs::read_to_string(work.join("tasks.yaml")).unwrap();
    let tasks = careerbrew_setup::value::yaml_read(&text).unwrap();
    let tasks = tasks["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 2);
    let inbox = std::fs::read_to_string(home.data.join("day/inbox.json")).unwrap();
    let inbox: serde_json::Value = serde_json::from_str(&inbox).unwrap();
    let items = inbox["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    for (id, title) in ids.iter().zip(titles) {
        assert!(tasks
            .iter()
            .any(|task| task["id"] == id.as_str() && task["title"] == title));
        assert!(items.iter().any(|item| item["data"]["task"] == id.as_str()));
    }
    let populated = version();
    assert_ne!(populated, empty);
    std::fs::write(lock, "unexpected lock contents").unwrap();
    assert_ne!(version(), populated);
}

#[test]
fn proposal_and_task_set_wait_for_the_same_task_file() {
    use std::fs::OpenOptions;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    strict(NOW);
    const SEED: &str = "tasks:\n- id: t001\n  title: Synthetic seed\n  impact: 3\n  urgency: 3\n  estimate_h: 1.0\n";
    let home = prepare_setup(&Setup {
        id: "task-cross-writer",
        cli: &[],
        files: &[PLAIN, ("work/tasks.yaml", SEED)],
    });
    let path = home.data.join("work/tasks.yaml");
    let lock = OpenOptions::new()
        .append(true)
        .create(true)
        .open(home.data.join("work/.tasks.yaml.lock"))
        .unwrap();
    lock.lock().unwrap();

    let spawn = |args: &[&str]| {
        let mut command = Command::new(BIN);
        base(&mut command, &home);
        command.args(args).stdout(Stdio::piped()).spawn().unwrap()
    };
    let mut change = spawn(&["work", "task-set", "t001", "--impact", "5"]);
    let mut proposal = spawn(&["work", "task", "Synthetic proposal", "--why", "Review"]);
    let inbox = home.data.join("day/inbox.lock");
    let deadline = Instant::now() + Duration::from_secs(5);
    // The proposal takes the inbox lock first. The edit only takes the task lock.
    let reached_inbox = loop {
        if let Ok(file) = std::fs::File::open(&inbox) {
            if matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock)) {
                break true;
            }
        }
        if proposal.try_wait().unwrap().is_some() || Instant::now() >= deadline {
            break false;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    std::thread::sleep(Duration::from_millis(300));
    let proposal_waited = proposal.try_wait().unwrap().is_none();
    let change_waited = change.try_wait().unwrap().is_none();
    let before = std::fs::read_to_string(&path).unwrap();
    // The prior lock holder adds a change both commands must read after acquiring it.
    std::fs::write(&path, SEED.replace("urgency: 3", "urgency: 4")).unwrap();
    drop(lock);

    for child in [proposal, change] {
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{out:?}");
    }
    assert!(
        reached_inbox && proposal_waited,
        "proposal skipped the task lock"
    );
    assert!(change_waited, "task-set skipped the task lock");
    assert_eq!(before, SEED, "a task writer saved before it held the lock");

    let text = std::fs::read_to_string(path).unwrap();
    let saved = careerbrew_setup::value::yaml_read(&text).unwrap();
    let tasks = saved["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 2);
    assert_eq!(tasks[0]["id"], "t001");
    assert_eq!(tasks[0]["impact"], 5);
    assert_eq!(tasks[0]["urgency"], 4);
    assert_eq!(tasks[1]["id"], "t002");
    assert_eq!(tasks[1]["title"], "Synthetic proposal");
}

// ---------- wave 9: "work.promo" (its ladder errors) ----------

#[test]
fn work_promo_ladder_errors_match_python() {
    strict(NOW);
    let fresh = empty("promo-errors");
    let served: [&[&str]; 4] = [
        &["work", "promo", "--ladder", "no-such-ladder"],
        &["work", "promo", "--level", "wizard"],
        &[
            "work",
            "promo",
            "--ladder",
            "generic-swe",
            "--level",
            "wizard",
            "--show",
        ],
        &[
            "work",
            "promo",
            "--ladder",
            "",
            "--level",
            "principal-wizard",
        ],
    ];
    for args in served {
        assert_same(&fresh, args, true, "work.promo");
    }
    let set = prepare_setup(&Setup {
        id: "promo-settings",
        cli: &[],
        files: &[("settings.yaml", "ladder: synthetic-missing\n")],
    });
    assert_same(&set, &["work", "promo"], true, "work.promo setting");
}

#[test]
fn work_promo_refuses_what_it_cannot_repeat() {
    strict(NOW);
    // A ladder setting that is not text.
    let odd = prepare_setup(&Setup {
        id: "promo-odd",
        cli: &[],
        files: &[("settings.yaml", "ladder: 5\n")],
    });
    assert_same(&odd, &["work", "promo"], false, "work.promo odd");
}

#[test]
fn another_level_gives_another_ladder_error() {
    strict(NOW);
    let home = empty("promo-control");
    let got = observe(
        &home,
        &["work", "promo", "--level", "wizard"],
        &Side::Native,
    );
    let want = oracle::control(&home, &["work", "promo", "--level", "sorcerer"]);
    assert_ne!(got.stdout, want.stdout);
}

#[test]
fn task_proposals_survive_refresh_and_only_strong_evidence_expires_them() {
    strict(NOW);
    let home = plain(
        "proposed",
        &[&["work", "task", "Review sample/demo#7", "--why", "requested"]],
    );
    assert_same(&home, &["day", "inbox"], true, "refresh proposed task");
    let home = prepare_setup(&Setup {
        id: "merged",
        files: &[
            PLAIN,
            (
                "work/evidence.jsonl",
                r#"{"kind":"pr","id":"pr:sample/demo#7","at":"2026-11-19T09:00:00+00:00","title":"Synthetic change","tags":[],"state":"merged"}
"#,
            ),
        ],
        cli: &[
            &["work", "task", "Land sample/demo#7", "--why", "ready"],
            &["work", "task", "Review sample/demo#7", "--why", "requested"],
            &[
                "work",
                "task",
                "Merge another change",
                "--why",
                "like sample/demo#7",
            ],
        ],
    });
    assert_same(&home, &["day", "inbox"], true, "merged and maybe done");
    let got = observe(&home, &["day", "inbox"], &Side::Native);
    assert!(got.stdout.contains("done elsewhere: 1"));
    assert!(got.stdout.contains("agent-task t002") && got.stdout.contains("agent-task t003"));
    assert!(!got.stdout.contains("sample/demo"));
}

#[test]
fn failed_inbox_write_preserves_the_task_list() {
    use std::os::unix::fs::PermissionsExt;
    strict(NOW);
    const TASKS: &str = "tasks:\n- id: t001\n  title: Existing task\n  status: open\n";
    let home = prepare_setup(&Setup {
        id: "no-inbox-write",
        files: &[PLAIN, ("day/inbox.lock", ""), ("work/tasks.yaml", TASKS)],
        cli: &[],
    });
    let day = home.data.join("day");
    let original = day.metadata().unwrap().permissions();
    std::fs::set_permissions(&day, std::fs::Permissions::from_mode(0o555)).unwrap();
    let mut cmd = oracle::setup_command(&home, &["work", "task", "One task", "--why", "test"]);
    let result = cmd
        .env_remove("CAREERBREW_NATIVE")
        .env("CAREERBREW_NATIVE_BIN", BIN)
        .output()
        .unwrap();
    std::fs::set_permissions(&day, original).unwrap();
    assert_eq!(
        std::fs::read_to_string(home.data.join("work/tasks.yaml")).unwrap(),
        TASKS
    );
    assert!(!day.join("inbox.json").exists());
    assert_eq!(result.status.code(), Some(2), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("the task and its inbox proposal"));
    assert!(result.stdout.is_empty());
    let log = std::fs::read_to_string(home.data.join("logs/events.jsonl")).unwrap_or_default();
    assert!(!log.contains("cli.native_unsupported"));
}

#[test]
fn latest_check_for_the_same_pull_request_wins() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "last-ci",
        files: &[
            PLAIN,
            (
                "work/feed/events.jsonl",
                concat!(
                    r#"{"id":"a","at":"2026-11-21T10:00:00+00:00","title":"sample/demo#4","source":"github","kind":"ci","status":"green"}"#,
                    "\n",
                    r#"{"id":"b","at":"2026-11-21T11:00:00+00:00","title":"sample/demo#4","source":"github","kind":"ci","status":"failed"}"#,
                    "\n",
                    r#"{"id":"c","at":"2026-11-21T12:00:00+00:00","title":"sample/demo#5","source":"github","kind":"ci","status":"success"}"#,
                    "\n"
                ),
            ),
        ],
        cli: &[
            &["work", "task", "Fix CI sample/demo#4", "--why", "flaky"],
            &["work", "task", "Fix CI sample/demo#5", "--why", "broken"],
        ],
    });
    assert_same(&home, &["day", "inbox"], true, "only latest green counts");
    let got = observe(&home, &["day", "inbox"], &Side::Native);
    assert!(got.stdout.contains("done elsewhere: 1") && got.stdout.contains("agent-task t001"));
}

#[test]
fn route302_feed_review() {
    strict(NOW);
    const ROWS: &str = concat!(
        r#"{"id":"b","at":"09","source":"test","title":"beta"}"#,
        "\n",
        r#"{"id":"a","at":"09","source":"test","title":"alpha"}"#,
        "\n",
        r#"{"id":"c","at":"08","source":"test","title":"done","agent_analysis":{}}"#,
        "\n"
    );
    let home = prepare_setup(&Setup {
        id: "reviews",
        cli: &[],
        files: &[(".plaintext", ""), ("work/feed/events.jsonl", ROWS)],
    });
    let pending = &["work", "feed", "pending"];
    assert_same(&home, pending, true, "work.feed.pending");
    assert_same_tty(&home, pending, "work.feed.pending");
    let review = r#"{"summary":"  done ","project":" demo ","needs_user":false}"#;
    let unchanged = prepare_setup(&Setup {
        id: "already-reviewed",
        cli: &[],
        files: &[(
            "work/feed/events.jsonl",
            r#"{"id":"a","agent_analysis":{"needs_user":false,"project":"demo","summary":"done"}}"#,
        )],
    });
    assert_same(
        &unchanged,
        &["work", "feed", "analyze", "a", "--json", review],
        true,
        "no rewrite",
    );
    for id in ["a", "c", "missing"] {
        assert_same(
            &home,
            &["work", "feed", "analyze", id, "--json", review],
            true,
            "work.feed.analyze",
        );
    }
    for invalid in ["{}", r#"{"summary":"ok","project":"","needs_user":1}"#] {
        assert_same(
            &home,
            &["work", "feed", "analyze", "a", "--json", invalid],
            false,
            "invalid",
        );
    }
}

/// Every command prints through `say`: with terms to redact, the native
/// lines are Python's lines. The JSON of `work team list` is one `say`
/// text, so it is redacted too.
#[test]
fn lines_are_redacted_as_say_does() {
    strict(NOW);
    let native = |home: &Home, args: &[&str]| observe(home, args, &Side::Native).stdout;
    let home = prepare_setup(&Setup {
        id: "say-terms",
        cli: &[],
        files: &[PLAIN, SAY_TERMS],
    });
    let cases: [(&[&str], &str); 13] = [
        (
            &["work", "feed", "show"],
            "no [REDACTED] yet: [REDACTED] connect slack | pagerduty | outlook, then [REDACTED] work [REDACTED] pull (plugins: [REDACTED] work [REDACTED] add <file.jsonl> --plugin <name>)\n",
        ),
        (
            &["work", "feed", "open", "ev-1"],
            "hidden: stdout is not a [REDACTED] and no plugin policy allows agents to read business data\n",
        ),
        (
            &["work", "team", "list"],
            "no [REDACTED]s yet: [REDACTED] work [REDACTED] add \"Sam Lee\" --chat U0SAM --login samlee --email sam@example.com\n",
        ),
        // A note after a write is one `say` text.
        (
            &["work", "team", "add", "Pat Doe"],
            "on your [REDACTED]: a [REDACTED] (a name only); [REDACTED] [REDACTED] retriaged: 0 changed\n",
        ),
        // An `error:` line is one `say` text too.
        (
            &["work", "team", "remove", "Nobody"],
            "error: that name is not on your [REDACTED] (0 [REDACTED](s); see: [REDACTED] work [REDACTED] list)\n",
        ),
        (
            &["work", "team", "feed"],
            "no kept [REDACTED] [REDACTED] in the last 7 day(s) (add [REDACTED]s: [REDACTED] work [REDACTED] add \"<name>\" --chat <id>)\n",
        ),
        (
            &["work", "feed", "mark", "ev-1", "done"],
            "error: no [REDACTED] event ev-1 (see: [REDACTED] work [REDACTED] show --show)\n",
        ),
        (
            &["work", "feed", "cycle"],
            "error: no required sources (fix: --require slack,jira,mail, or [REDACTED] config set [REDACTED]_tool_sources)\n",
        ),
        // `day inbox` writes the inbox and its event row, and redacts inside.
        (
            &["day", "inbox"],
            "[REDACTED] goal-c0a5abd6        goal  (accept or dismiss)\n",
        ),
        (
            &["day", "inbox", "--group", "grp-0000000000"],
            "no open group grp-0000000000 (see: [REDACTED] day [REDACTED])\n",
        ),
        (
            &["work", "task", "Write the doc", "--why", "the team asked"],
            "[REDACTED] t001 (added by agent): it waits in the [REDACTED] until the owner accepts it ([REDACTED] agent-task-91bd8eea; owner: [REDACTED] day accept agent-task-91bd8eea)\n",
        ),
        // Two `say` texts, one per line.
        (
            &["work", "task", "A link", "--why", "x", "--link", "plain-note"],
            "warning: --link 'plain-note' is not a full http(s):// URL, so the web app shows it as text, not a link (fix: pass the whole address, like https://..., or LABEL=https://...)\n[REDACTED] t001 (added by agent): it waits in the [REDACTED] until the owner accepts it ([REDACTED] agent-task-91bd8eea; owner: [REDACTED] day accept agent-task-91bd8eea)\n",
        ),
        (
            &["work", "task", "Mine", "--source", "user"],
            "only you add tasks directly: agents pass --source agent --why \"...\" and the task waits in your [REDACTED]\n",
        ),
    ];
    for (args, line) in cases {
        assert!(assert_same(&home, args, true, "say-terms"), "{args:?}");
        assert_eq!(native(&home, args), line, "{args:?}");
    }
    // One `say` per rule row, then three fixed lines.
    let rules = ["work", "feed", "rules"];
    assert!(assert_same(&home, &rules, true, "say-terms rules"));
    let listed = native(&home, &rules);
    assert!(listed.starts_with("[REDACTED]  own-action       when actor=me -> triage=mine\n"));
    assert!(listed.ends_with("then: [REDACTED] work [REDACTED] retriage\n"));
    assert_eq!(listed.lines().count(), 12);
    // The kept inbox: the open goal and the count of expired items.
    let kept = prepare_setup(&Setup {
        id: "say-kept",
        cli: &[],
        files: &[PLAIN, ("day/inbox.json", INBOX_KEPT), SAY_TERMS],
    });
    assert!(assert_same(&kept, &["day", "inbox"], true, "say-kept"));
    assert_eq!(
        native(&kept, &["day", "inbox"]),
        "[REDACTED] goal-c0a5abd6        goal  (accept or dismiss)\ndone elsewhere: 1 suggestion(s) hidden because their source shows them done ([REDACTED] day reopen <id> brings one back)\n"
    );
    let roster = prepare_setup(&Setup {
        id: "say-roster",
        cli: &[ADD_SAM, ADD_ALEX, ADD_PAT],
        files: &[ROSTER_TERMS],
    });
    let list = ["work", "team", "list"];
    assert!(assert_same(&roster, &list, true, "say-roster"));
    assert_eq!(
        native(&roster, &list),
        "3 [REDACTED](s)\n- ([REDACTED]): chat\n- ([REDACTED]): email, [REDACTED]\n- ([REDACTED]): name only\nnames hidden: stdout is not a [REDACTED] and no plugin policy allows agents to read business data\n"
    );
    let json = ["work", "team", "list", "--json"];
    assert!(assert_same(&roster, &json, true, "say-roster json"));
    let text = native(&roster, &json);
    assert_eq!(text.matches("\"[REDACTED]\": ").count(), 3, "{text}");
    assert!(!text.contains("login"), "{text}");
}

/// Synthetic inbox with every item type, a group of three, a dismissed item,
/// an accepted one and an expired one (#1255).
const INBOX_FILES: &[(&str, &str)] = &[
    (
        "day/inbox.json",
        r##"{
  "items": [
    {
      "created_at": "2026-11-18T09:00:00+00:00",
      "data": {
        "source": "agent",
        "task": "t001",
        "title": "synthetic agent task 1",
        "why": "synthetic reason"
      },
      "id": "agent-task-1",
      "kind": "agent-task",
      "status": "open",
      "text": "synthetic text",
      "type": "proposal",
      "why": "an agent added it: synthetic reason"
    },
    {
      "created_at": "2026-11-18T09:00:00+00:00",
      "data": {
        "source": "agent",
        "task": "t002",
        "title": "synthetic agent task 2",
        "why": "synthetic reason"
      },
      "id": "agent-task-2",
      "kind": "agent-task",
      "status": "open",
      "text": "synthetic text",
      "type": "proposal",
      "why": "an agent added it: synthetic reason"
    },
    {
      "created_at": "2026-11-18T09:00:00+00:00",
      "data": {
        "source": "agent",
        "task": "t003",
        "title": "synthetic agent task 3",
        "why": "synthetic reason"
      },
      "id": "agent-task-3",
      "kind": "agent-task",
      "status": "open",
      "text": "synthetic text",
      "type": "proposal",
      "why": "an agent added it: synthetic reason"
    },
    {
      "created_at": "2026-11-18T09:00:00+00:00",
      "data": {
        "accept": "Do the synthetic step.",
        "link": "Doc=https://example.com/doc",
        "plugin": "acme",
        "ref": "r1",
        "task": "synthetic plugin task",
        "what": "synthetic idea"
      },
      "id": "plugin-1",
      "kind": "plugin",
      "origin": "plugin:acme",
      "status": "open",
      "text": "synthetic text",
      "type": "proposal",
      "why": "synthetic why"
    },
    {
      "created_at": "2026-11-18T09:00:00+00:00",
      "data": {
        "accept": "Keep it",
        "link": "",
        "plugin": "acme",
        "ref": "r2",
        "task": "",
        "what": "synthetic note"
      },
      "id": "plugin-2",
      "kind": "plugin",
      "origin": "plugin:acme",
      "status": "open",
      "text": "synthetic text",
      "type": "proposal",
      "why": "synthetic why"
    },
    {
      "created_at": "2026-11-18T09:00:00+00:00",
      "data": {
        "kind": "tracker",
        "parent": "SYN-1",
        "project": "synth",
        "ref": "SYN-7",
        "title": "synthetic child",
        "via": ""
      },
      "id": "source-1",
      "kind": "source",
      "status": "open",
      "text": "synthetic text",
      "type": "proposal",
      "why": "synthetic why"
    },
    {
      "created_at": "2026-11-18T09:00:00+00:00",
      "data": {
        "key": "SYN-9",
        "title": "SYN-9: synthetic ticket"
      },
      "id": "new-task-1",
      "kind": "new-task",
      "status": "open",
      "text": "synthetic text",
      "type": "proposal",
      "why": "synthetic why"
    },
    {
      "created_at": "2026-11-18T09:00:00+00:00",
      "data": {
        "date": "2027-02-01",
        "kind": "promotion",
        "minutes_per_day": 30,
        "title": "Close the synthetic gap"
      },
      "id": "goal-1",
      "kind": "goal",
      "status": "open",
      "text": "synthetic text",
      "type": "proposal",
      "why": "synthetic why"
    },
    {
      "created_at": "2026-11-18T09:00:00+00:00",
      "data": {
        "rule": {
          "name": "r",
          "triage": "fyi",
          "when": {
            "channel": "synthetic",
            "source": "chat"
          }
        },
        "source": "chat",
        "where": "#synthetic"
      },
      "id": "feed-rule-1",
      "kind": "feed-rule",
      "status": "open",
      "text": "Treat chat messages from #synthetic as fyi, not asks",
      "type": "proposal",
      "why": "synthetic why"
    },
    {
      "created_at": "2026-11-18T09:00:00+00:00",
      "data": {
        "event": "ev-1",
        "project": "synth",
        "title": "synthetic follow-up"
      },
      "id": "feed-task-1",
      "kind": "feed-task",
      "status": "open",
      "text": "synthetic text",
      "type": "proposal",
      "why": "synthetic why"
    },
    {
      "created_at": "2026-11-18T09:00:00+00:00",
      "data": {
        "task": "t004",
        "title": "synthetic open task"
      },
      "id": "task-done-1",
      "kind": "task-done",
      "maybe_done": {
        "what": "synthetic pull request merged"
      },
      "status": "open",
      "text": "synthetic text",
      "type": "proposal",
      "why": "synthetic why"
    },
    {
      "created_at": "2026-11-18T09:00:00+00:00",
      "data": {
        "source": "pr",
        "title": "synthetic shipped change"
      },
      "id": "impact-1",
      "kind": "impact",
      "status": "open",
      "text": "What was the impact?",
      "type": "question"
    },
    {
      "created_at": "2026-11-18T09:00:00+00:00",
      "data": {
        "kind": "tracker",
        "ref": "SYN-8"
      },
      "id": "project-1",
      "kind": "project",
      "status": "open",
      "text": "Which project?",
      "type": "question"
    },
    {
      "created_at": "2026-11-18T09:00:00+00:00",
      "data": {
        "source": "user",
        "task": "t004"
      },
      "id": "competency-1",
      "kind": "competency",
      "status": "open",
      "text": "Which competency?",
      "type": "question"
    },
    {
      "created_at": "2026-11-18T09:00:00+00:00",
      "data": {
        "project": "synth"
      },
      "id": "memory-1",
      "kind": "memory",
      "status": "open",
      "text": "Where should notes go?",
      "type": "question"
    },
    {
      "created_at": "2026-11-18T09:00:00+00:00",
      "data": {
        "kind": "repo",
        "project": "synth",
        "ref": "acme/old"
      },
      "decided_at": "2026-11-18T09:00:00+00:00",
      "id": "dismissed-1",
      "kind": "source",
      "status": "dismissed",
      "text": "synthetic text",
      "type": "proposal",
      "why": "synthetic why"
    },
    {
      "created_at": "2026-11-18T09:00:00+00:00",
      "data": {
        "key": "SYN-2",
        "title": "SYN-2: synthetic"
      },
      "decided_at": "2026-11-18T09:00:00+00:00",
      "decided_group": "grp-x@2026-11-18T09:00:00+00:00",
      "id": "accepted-1",
      "kind": "new-task",
      "status": "accepted",
      "text": "synthetic text",
      "type": "proposal",
      "why": "synthetic why"
    },
    {
      "created_at": "2026-11-18T09:00:00+00:00",
      "data": {
        "task": "t009",
        "title": "synthetic old task"
      },
      "expired": {
        "at": "2026-11-18T09:00:00+00:00",
        "what": "synthetic merged"
      },
      "id": "expired-1",
      "kind": "agent-task",
      "status": "expired",
      "text": "synthetic text",
      "type": "proposal",
      "why": "synthetic why"
    }
  ]
}"##,
    ),
    (
        "work/tasks.yaml",
        r##"tasks:
- id: t001
  title: synthetic agent task 1
  status: proposed
  source: agent
  why: synthetic reason
  competencies: []
  links: []
- id: t002
  title: synthetic agent task 2
  status: proposed
  source: agent
  why: synthetic reason
  competencies: []
  links: []
- id: t003
  title: synthetic agent task 3
  status: proposed
  source: agent
  why: synthetic reason
  competencies: []
  links: []
- id: t004
  title: synthetic open task
  status: open
  source: user
  why: ''
  competencies: []
  links: []
"##,
    ),
    (
        "work/projects.yaml",
        r##"projects:
  synth:
    sources:
    - kind: repo
      ref: acme/tool
      checked_at: null
      status: ''
    tasks:
    - t004
"##,
    ),
    (
        "work/connectors.yaml",
        r##"connectors:
- kind: jira
  base_url: https://jira.example.com/
- kind: github
"##,
    ),
    (
        "settings.yaml",
        r##"project_priority:
- synth=SYN-*|acme/*
"##,
    ),
];

fn inbox_home() -> Home {
    prepare_setup(&Setup {
        id: "inbox-every-type",
        cli: &[],
        files: INBOX_FILES,
    })
}

#[test]
fn day_decisions_match_python() {
    strict(NOW);
    let home = inbox_home();
    let served: &[(&str, &[&str])] = &[
        ("accept agent task", &["day", "accept", "agent-task-1"]),
        ("accept plugin task", &["day", "accept", "plugin-1"]),
        ("accept plugin note", &["day", "accept", "plugin-2"]),
        ("accept source", &["day", "accept", "source-1"]),
        ("accept new task", &["day", "accept", "new-task-1"]),
        ("accept task done", &["day", "accept", "task-done-1"]),
        ("accept goal", &["day", "accept", "goal-1"]),
        ("accept feed rule", &["day", "accept", "feed-rule-1"]),
        ("accept feed task", &["day", "accept", "feed-task-1"]),
        ("accept question", &["day", "accept", "impact-1"]),
        ("accept unknown", &["day", "accept", "nothing-1"]),
        ("accept decided", &["day", "accept", "dismissed-1"]),
        ("dismiss agent task", &["day", "dismiss", "agent-task-2"]),
        ("dismiss question", &["day", "dismiss", "memory-1"]),
        ("reopen expired", &["day", "reopen", "expired-1"]),
        ("reopen open", &["day", "reopen", "goal-1"]),
        (
            "answer impact",
            &[
                "day",
                "answer",
                "impact-1",
                "cut  the synthetic time by 20%",
            ],
        ),
        ("answer project", &["day", "answer", "project-1", "synth"]),
        (
            "answer unknown project",
            &["day", "answer", "project-1", "nope"],
        ),
        (
            "answer unknown competency",
            &["day", "answer", "competency-1", "nope"],
        ),
        (
            "answer memory",
            &["day", "answer", "memory-1", "/synthetic/notes.md"],
        ),
        ("answer blank", &["day", "answer", "memory-1", " "]),
        ("answer proposal", &["day", "answer", "goal-1", "yes"]),
    ];
    for (label, args) in served {
        let command = format!("day.{}", args[1]);
        assert_same(&home, args, true, &format!("{command}: {label}"));
    }
}

#[test]
fn day_group_decisions_match_python() {
    strict(NOW);
    let home = inbox_home();
    let group = group_probe(&home, "from careerbrew import store; print('grp-' + store.digest('agent-task', 'agent', 'synthetic reason', '', None)[:10])");
    let group = group.as_str();
    for sub in ["accept-all", "dismiss-all"] {
        for rest in [
            &[][..],
            &["--yes", "--count", "2"],
            &["--yes", "--count", "3"],
        ] {
            let mut args = vec!["day", sub, group];
            args.extend_from_slice(rest);
            assert_same(&home, &args, true, &format!("day.{sub}"));
        }
        assert_same(
            &home,
            &["day", sub, "grp-nothing"],
            true,
            &format!("day.{sub}"),
        );
    }
}

/// Three children of one project, and no project of that name: every member
/// of the group fails.
const GONE_PROJECT: (&str, &str) = (
    "day/inbox.json",
    r##"{"items": [
{"id": "source-a", "type": "proposal", "kind": "source", "status": "open", "text": "synthetic", "data": {"kind": "tracker", "project": "gone", "ref": "SYN-1"}},
{"id": "source-b", "type": "proposal", "kind": "source", "status": "open", "text": "synthetic", "data": {"kind": "tracker", "project": "gone", "ref": "SYN-2"}},
{"id": "source-c", "type": "proposal", "kind": "source", "status": "open", "text": "synthetic", "data": {"kind": "tracker", "project": "gone", "ref": "SYN-3"}}
]}"##,
);

/// One member of three fails in Python: a repo link given as a tracker key.
const ONE_BAD_MEMBER: (&str, &str) = (
    "day/inbox.json",
    r##"{"items": [
{"id": "source-a", "type": "proposal", "kind": "source", "status": "open", "text": "synthetic", "data": {"kind": "tracker", "project": "synth", "ref": "SYN-1"}},
{"id": "source-b", "type": "proposal", "kind": "source", "status": "open", "text": "synthetic", "data": {"kind": "tracker", "project": "synth", "ref": "SYN-2"}},
{"id": "source-c", "type": "proposal", "kind": "source", "status": "open", "text": "synthetic", "data": {"kind": "tracker", "project": "synth", "ref": "https://github.com/acme/tool"}}
]}"##,
);

const SYNTH_PROJECT: (&str, &str) = (
    "work/projects.yaml",
    "projects:\n  synth:\n    sources: []\n",
);

fn first_group(home: &Home) -> String {
    group_probe(
        home,
        "from careerbrew.day import inbox; print(inbox.view()['groups'][0]['id'])",
    )
}

fn group_probe(home: &Home, code: &str) -> String {
    restore(home);
    let mut files = Vec::new();
    walk(&home.data, &home.data, &mut files);
    files.sort();
    let key = format!("group/{}", oracle::next_case());
    let inputs = careerbrew_day::sha256_hex(&serde_json::json!([code, files]).to_string());
    let saved = oracle::answer(
        &key,
        serde_json::json!([oracle::start(home, &["-c", code]), inputs]),
        || {
            let mut cmd = std::process::Command::new(repo().join(".venv/bin/python"));
            base(&mut cmd, home);
            let out = cmd.args(["-c", code]).output().unwrap();
            assert!(out.status.success(), "{out:?}");
            serde_json::json!({"inputs":inputs, "group":String::from_utf8(out.stdout).unwrap().trim()})
        },
    );
    assert_eq!(
        saved["inputs"], inputs,
        "{key}: stale inbox probe, record again"
    );
    saved["group"].as_str().unwrap().to_owned()
}

#[test]
fn a_group_with_failing_members_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "inbox-gone-project",
        cli: &[],
        files: &[GONE_PROJECT, SYNTH_PROJECT],
    });
    let group = first_group(&home);
    let args = ["day", "accept-all", &group, "--yes", "--count", "3"];
    assert_same(&home, &args, true, "day.accept-all: every member fails");

    let home = prepare_setup(&Setup {
        id: "inbox-one-bad-member",
        cli: &[],
        files: &[ONE_BAD_MEMBER, SYNTH_PROJECT],
    });
    let group = first_group(&home);
    let args = ["day", "accept-all", &group, "--yes", "--count", "3"];
    assert_same(&home, &args, true, "day.accept-all: one member fails");
}

#[test]
fn day_decisions_hide_terms_as_python_does() {
    strict(NOW);
    let files: Vec<(&str, &str)> = INBOX_FILES
        .iter()
        .copied()
        .chain([("sensitive-terms.txt", "synthetic\nagent-task\n")])
        .collect();
    let home = prepare_setup(&Setup {
        id: "inbox-hidden-terms",
        cli: &[],
        files: Box::leak(files.into_boxed_slice()),
    });
    let group = first_group(&home);
    for args in [
        &["day", "accept", "agent-task-1"][..],
        &["day", "accept", "synthetic-gone"],
        &["day", "accept-all", &group],
    ] {
        let command = format!("day.{}", args[1]);
        assert_same(&home, args, true, &command);
    }
}

#[test]
fn inbox_values_python_reads_another_way_refuse() {
    strict(NOW);
    const TITLE: &[(&str, &str)] = &[(
        "day/inbox.json",
        r##"{"items": [{"id": "a", "type": "proposal", "kind": "new-task", "status": "open", "data": {"title": 5}}]}"##,
    )];
    const TEXT: &[(&str, &str)] = &[(
        "day/inbox.json",
        r##"{"items": [{"id": "a", "type": "proposal", "kind": "new-task", "status": "open", "text": 5, "data": {"title": "synthetic"}}]}"##,
    )];
    const LINK: &[(&str, &str)] = &[(
        "day/inbox.json",
        r##"{"items": [{"id": "a", "type": "proposal", "kind": "plugin", "status": "open", "data": {"link": 5, "task": "synthetic", "plugin": "acme"}}]}"##,
    )];
    for (id, files, sub) in [
        ("inbox-number-title", TITLE, "dismiss"),
        ("inbox-number-text", TEXT, "accept"),
        ("inbox-number-link", LINK, "accept"),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert_refused(&home, &["day", sub, "a"], id);
    }
    // The signal inputs are read for a group decision.
    const DECIDED_NUMBER: &[(&str, &str)] = &[(
        "day/inbox.json",
        r##"{"items": [{"id": "a", "type": "proposal", "kind": "new-task", "status": "dismissed", "decided_at": 20261101, "data": {}}]}"##,
    )];
    const LIST_RESETS: &[(&str, &str)] = &[GONE_PROJECT, ("day/signal-resets.json", "[1]")];
    for (id, files) in [
        ("inbox-decided-number", DECIDED_NUMBER),
        ("inbox-resets-list", LIST_RESETS),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert_refused(&home, &["day", "accept-all", "grp-nothing"], id);
    }
}

/// Python reads `null` resets as none (`read_json(...) or {}`).
#[test]
fn a_group_decision_with_null_signal_resets_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "inbox-resets-null",
        cli: &[],
        files: &[GONE_PROJECT, ("day/signal-resets.json", "null")],
    });
    let args = ["day", "accept-all", "grp-nothing"];
    assert!(assert_same(&home, &args, true, "null signal resets"));
}

#[test]
fn team_feed_matches_python_in_an_initialized_home() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "team-feed-init",
        cli: &[&["init"]],
        files: &[(".plaintext", "")],
    });
    let args = ["work", "team", "feed"];
    assert!(assert_same(&home, &args, true, "team feed after init"));
    let all: &[&[&str]] = &[&args];
    assert_parity_after_init_with(
        prepare_setup,
        assert_same,
        ["team-feed-terms", "team-feed-sealed"],
        all,
        all,
    );
}

/// A team or priority cannot change an empty feed. A broken zone stops the clock.
#[test]
fn team_feed_refuses_the_settings_it_does_not_read() {
    strict(NOW);
    let cases: [(&'static str, &'static [(&'static str, &'static str)]); 4] = [
        (
            "team-feed-priority",
            &[PLAIN, ("settings.yaml", "project_priority: [parsers]\n")],
        ),
        (
            "team-feed-team",
            &[PLAIN, ("settings.yaml", "selected_team: platform\n")],
        ),
        (
            "team-feed-zone-name",
            &[PLAIN, ("settings.yaml", "timezone: Not/AZone\n")],
        ),
        (
            "team-feed-zone-number",
            &[PLAIN, ("settings.yaml", "timezone: 5\n")],
        ),
    ];
    for (id, files) in cases {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        let args = ["work", "team", "feed"];
        if id.starts_with("team-feed-zone") {
            restore(&home);
            assert_damage(&home,&args,"error: settings.yaml, line 1: timezone must be an IANA time zone such as Europe/Berlin (fix: careerbrew config set timezone Europe/Berlin). Nothing was changed.");
        } else {
            let got = observe(&home, &args, &Side::Native);
            assert_eq!(got.code, Some(0));
            assert_eq!(
                got.stdout,
                r#"no kept teammate events in the last 7 day(s) (add teammates: careerbrew work team add "<name>" --chat <id>)
"#
            );
            assert_eq!(got.files.len(), 2, "{got:?}");
        }
    }
}

/// Runs one group decision on both sides while `folder` cannot be written,
/// then again when it can, and checks the codes, files and events of each run.
/// The error line names Python's own temporary file, so it is not compared.
/// Returns `day/inbox.json` after the failed run and `work/tasks.yaml` after
/// the second.
fn group_with_a_locked_folder(home: &Home, folder: &str, counts: [&str; 2]) -> (String, String) {
    use std::os::unix::fs::PermissionsExt;
    const LOCKED_MODE: u32 = 0o555;
    let group = first_group(home);
    let path = home.data.join(folder);
    let read = |name: &str| std::fs::read_to_string(home.data.join(name)).unwrap_or_default();
    let first = ["day", "accept-all", &group, "--yes", "--count", counts[0]];
    let retry = ["day", "accept-all", &group, "--yes", "--count", counts[1]];
    let run = |side| {
        observe(home, &["day", "inbox", "--help"], &Side::Native);
        // Intentional difference (#3202). Review before locking the folder
        // and again before retrying the remaining members.
        let review = || {
            if matches!(side, Side::Native) {
                let preview = native_command(home, &first[..3])
                    .env("CAREERBREW_EVENTS", "off")
                    .output()
                    .unwrap();
                return vec![format!("--review={}", review_code(&preview.stdout))];
            }
            vec![]
        };
        let codes = review();
        let original = path.metadata().unwrap().permissions();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(LOCKED_MODE)).unwrap();
        let run = |args: &[&str], codes: &[String]| {
            observe_configured(home, args, &side, |cmd| {
                cmd.args(codes);
            })
        };
        let failed = run(&first, &codes);
        std::fs::set_permissions(&path, original).unwrap();
        let inbox = read("day/inbox.json");
        // Retry the partially written home without restoring it first.
        let second = run(&retry, &review());
        let tasks = read("work/tasks.yaml");
        let result = serde_json::json!({
            "failed": {"code": failed.code, "files": failed.files, "events": failed.events},
            "retry": {"code": second.code, "files": second.files, "events": second.events},
            "inbox": inbox,
            "tasks": tasks,
        });
        (result, inbox, tasks)
    };
    let key = format!("locked/{}", oracle::next_case());
    let inputs = serde_json::json!([folder, LOCKED_MODE, first, retry]);
    let saved = oracle::answer(
        &key,
        serde_json::json!([oracle::start(home, &first), inputs]),
        || serde_json::json!({"inputs": inputs, "result": run(Side::Python).0}),
    );
    assert_eq!(
        saved["inputs"], inputs,
        "{key}: stale inbox retry, record again"
    );
    let (native, inbox, tasks) = run(Side::Native);
    assert_eq!(native, saved["result"], "{folder}");
    assert_eq!(native["failed"]["code"], 2, "{folder}: the failed run");
    (inbox, tasks)
}

#[test]
fn a_group_saves_each_task_before_the_inbox_write_fails() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "inbox-day-read-only",
        cli: &[],
        files: &[
            (
                "day/inbox.json",
                r##"{"items": [
{"id": "a", "type": "proposal", "kind": "new-task", "status": "open", "text": "synthetic", "data": {"title": "SYN-1 one"}},
{"id": "b", "type": "proposal", "kind": "new-task", "status": "open", "text": "synthetic", "data": {"title": "SYN-2 two"}},
{"id": "c", "type": "proposal", "kind": "new-task", "status": "open", "text": "synthetic", "data": {"title": "SYN-3 three"}}
]}"##,
            ),
            PLAIN,
            ("day/inbox.lock", ""),
            ("work/feed/keep", ""),
        ],
    });
    let (_, tasks) = group_with_a_locked_folder(&home, "day", ["3", "3"]);
    // One task from the failed run and three from the second.
    assert_eq!(tasks.matches("title: SYN-").count(), 4, "{tasks}");
    assert_eq!(tasks.matches("title: SYN-1").count(), 2, "{tasks}");
}

#[test]
fn a_group_keeps_the_members_saved_before_a_failed_write() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "inbox-work-read-only",
        cli: &[],
        files: &[
            (
                "day/inbox.json",
                r##"{"items": [
{"id": "a", "type": "proposal", "kind": "plugin", "status": "open", "text": "synthetic", "data": {"plugin": "acme", "accept": "Do it."}},
{"id": "b", "type": "proposal", "kind": "plugin", "status": "open", "text": "synthetic", "data": {"plugin": "acme", "accept": "Do it.", "task": "synthetic b"}},
{"id": "c", "type": "proposal", "kind": "plugin", "status": "open", "text": "synthetic", "data": {"plugin": "acme", "accept": "Do it.", "task": "synthetic c"}},
{"id": "d", "type": "proposal", "kind": "plugin", "status": "open", "text": "synthetic", "data": {"plugin": "acme", "accept": "Do it.", "task": "synthetic d"}}
]}"##,
            ),
            PLAIN,
            ("work/.tasks.yaml.lock", ""),
            ("work/feed/keep", ""),
        ],
    });
    let (inbox, tasks) = group_with_a_locked_folder(&home, "work", ["4", "3"]);
    // The first member stays decided, and no task is added twice.
    assert_eq!(inbox.matches("\"accepted\"").count(), 1, "{inbox}");
    assert_eq!(tasks.matches("title: synthetic ").count(), 3, "{tasks}");
}

/// A scenario id, its files, and whether native serves it.
type ZoneCase = (&'static str, &'static [(&'static str, &'static str)], bool);

/// A pin without a zone makes Python read the `timezone` setting.
#[test]
fn team_feed_reads_the_zone_as_python_does() {
    strict(NOW);
    let cases: [ZoneCase; 2] = [
        (
            "team-feed-naive-zone",
            &[PLAIN, ("settings.yaml", "timezone: Europe/Paris\n")],
            true,
        ),
        (
            "team-feed-naive-bad-zone",
            &[PLAIN, ("settings.yaml", "timezone: Not/AZone\n")],
            false,
        ),
    ];
    for (id, files, served) in cases {
        let mut home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T09:00:00");
        let args = ["work", "team", "feed"];
        if served {
            assert_same(&home, &args, true, id);
        } else {
            oracle::native_stop(&home, &args, id);
            restore(&home);
            assert_damage(&home,&args,"error: settings.yaml, line 1: timezone must be an IANA time zone such as Europe/Berlin (fix: careerbrew config set timezone Europe/Berlin). Nothing was changed.");
        }
    }
}

const CALL: &str = concat!(
    r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"mcp__chat__search"}]}}"#,
    "\n",
    r#"{"type":"user","timestamp":"2026-11-20T08:00:00Z","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"[{\"id\":\"e1\",\"at\":\"2026-11-20T08:00:00Z\",\"title\":\"Synthetic\"}]"}]}}"#,
    "\n",
);

/// A mapped home with a transcript of one event.
fn transcript_home(id: &'static str) -> (Home, String) {
    let home = plain(id, &[TOOLS]);
    let session = with_files(&home, &[("in/session.jsonl", CALL)]).remove(0);
    (home, session)
}

const BACKUP: &str = "(fix: correct it, or restore it from a good backup)";

/// Each saved file the command reads, in a shape it cannot serve, gets one
/// sentence (#2275). Python stops on `team: 5` (`team.load`, work/team.py),
/// on a `feed_tool_sources` entry with no `=` (`tool_map`,
/// work/transcript.py) and on the listed transcript lines (`_normalized`,
/// `_blocks`); it reads `NaN` and a lone surrogate, which this app does not.
/// A lock or a file it cannot open is still Python's.
#[test]
fn feed_transcript_names_what_is_wrong() {
    strict(NOW);
    let (home, session) = transcript_home("transcript-damaged");
    let args = ["work", "feed", "transcript", session.as_str()];
    let put = |file: &str, text: &str| {
        let path = home.data.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let want = "error: settings.yaml key feed_tool_sources is not a list of glob=source texts";
    for text in [
        "feed_tool_sources: null\n",
        "feed_tool_sources: a=b\n",
        "feed_tool_sources: [chat]\n",
    ] {
        let key = format!("named/settings/{text}");
        let input = serde_json::json!([NOW, text]);
        named_where_python_stops(&home, &args, &key, input, want, &|| {
            put("settings.yaml", text)
        });
    }
    for (text, problem) in [
        ("team: 5\n", "key team is not a list"),
        ("team: *nope\n", "is not valid YAML"),
        ("- one\n", "does not hold a mapping"),
    ] {
        let want = format!("error: work/team.yaml {problem}");
        let key = format!("named/team/{text}");
        let input = serde_json::json!([NOW, text]);
        named_where_python_stops(&home, &args, &key, input, &want, &|| {
            put("work/team.yaml", text)
        });
    }
    // Python reads the roster for a source with no items too.
    let good = std::fs::read(&session).unwrap();
    let call = CALL.lines().next().unwrap();
    let empty = serde_json::json!({"message": {"content": [
        {"type": "tool_result", "tool_use_id": "t1", "content": "{\"messages\": []}"},
    ]}});
    std::fs::write(&session, format!("{call}\n{empty}\n")).unwrap();
    let want = "error: work/team.yaml key team is not a list";
    let input = serde_json::json!([NOW, "quiet"]);
    named_where_python_stops(&home, &args, "named/team/quiet", input, want, &|| {
        put("work/team.yaml", "team: 5\n")
    });
    std::fs::write(&session, good).unwrap();
    let text = "feed_tool_sources: ['mcp__chat__*=chat']\nfeed_keep_days: 999999\n";
    let want = "error: settings.yaml key feed_keep_days reaches outside the years 1 to 9999";
    let input = serde_json::json!([NOW, "range"]);
    named_where_python_stops(&home, &args, "named/keep/range", input, want, &|| {
        put("settings.yaml", text)
    });
    for value in ["many", "[1]", ""] {
        let text = format!("feed_tool_sources: ['mcp__chat__*=chat']\nfeed_keep_days: {value}\n");
        let want = "error: settings.yaml key feed_keep_days is not a whole number of days";
        let key = format!("named/keep-days/{value}");
        let input = serde_json::json!([NOW, text]);
        named_where_python_stops(&home, &args, &key, input, want, &|| {
            put("settings.yaml", &text)
        });
    }
    // A mapped reply with a list as the type of a block.
    let odd = serde_json::json!({"message": {"content": [{"type": "tool_result",
        "tool_use_id": "t1", "content": [{"type": ["a"]}]}]}});
    let text = format!("{}\n{odd}\n", CALL.lines().next().unwrap());
    let want = format!("error: {session} line 2 holds a value the app cannot read");
    let input = serde_json::json!([NOW, text]);
    named_where_python_stops(&home, &args, "named/reply-type", input, &want, &|| {
        std::fs::write(&session, &text).unwrap();
    });
    let lock = home.data.join("work/feed/.lock");
    assert_hands_over_damaged(&home, &args, "lock folder", || {
        std::fs::create_dir_all(&lock).unwrap();
    });
    let closed = std::fs::Permissions::from_mode(0o000);
    assert_hands_over_damaged(&home, &args, "lock not readable", || {
        std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
        std::fs::write(&lock, "").unwrap();
        std::fs::set_permissions(&lock, closed.clone()).unwrap();
    });
    let file = std::path::Path::new(&session);
    assert_hands_over_damaged(&home, &args, "transcript not readable", || {
        std::fs::set_permissions(file, closed.clone()).unwrap();
    });
    for line in [
        "{\"type\":[1]}\n",
        "{\"type\":\"event_msg\",\"payload\":{\"type\":\"mcp_tool_call_end\",\"invocation\":\"x\"}}\n",
    ] {
        let want = format!("error: {session} line 3 holds a value the app cannot read {BACKUP}");
        let key = format!("named/line/{line}");
        let input_of = |line: &str| serde_json::json!([NOW, line]);
        let input = input_of(line);
        let damage = || std::fs::write(file, format!("{CALL}{line}")).unwrap();
        named_where_python_stops(&home, &args, &key, input, &want, &damage);
        // Python reports a bad `--since` first.
        let late = [&args[..], &["--since", "soon"]].concat();
        let run = |side: &Side| {
            restore(&home);
            damage();
            oracle::result(&observe_current(&home, &late, side))
        };
        let want = oracle::answer(&format!("late/line/{line}"), input_of(line), || {
            run(&Side::Python)
        });
        assert_eq!(run(&Side::Native), want, "bad since and a damaged line");
    }
}

/// A reply, and the saved-output file it names, are read by the same rule
/// as a transcript line: the sentence names the line of the reply.
#[test]
fn feed_transcript_names_a_damaged_reply() {
    strict(NOW);
    let (home, session) = transcript_home("transcript-replies");
    let args = ["work", "feed", "transcript", session.as_str()];
    let file = std::path::Path::new(&session);
    let saved = file.parent().unwrap().join("saved.txt");
    let call = CALL.lines().next().unwrap();
    let reply = |content: &str| {
        let row = serde_json::json!({"message": {"content": [
            {"type": "tool_result", "tool_use_id": "t1", "content": content},
        ]}});
        format!("{call}\n{row}\n")
    };
    for content in [
        "[{\"type\":[1]}]",
        "{\"id\":\"a\",\"title\":\"b\",\"at\":1e400}",
        "{\"id\":\"a\",\"title\":\"b\",\"at\":1e20}",
        "{\"n\":1}\n{\"n\":NaN}",
        "{\"id\":\"\\ud800\"}",
    ] {
        common::assert_repairs(&home, &args, content, || {
            std::fs::write(file, reply(content)).unwrap();
        });
        common::assert_repairs(&home, &args, content, || {
            std::fs::write(&saved, content).unwrap();
            let pointer = format!("Full output saved to: {}", saved.display());
            std::fs::write(file, reply(&pointer)).unwrap();
        });
    }
    // Plain text, and a good saved-output file, stay native and match Python.
    // Python counts characters, so this reply of under 2000 of them and over
    // 2000 bytes still names its saved file (#2484).
    let wide = format!("{} Full output saved to: saved.txt", "é".repeat(1500));
    for (n, content) in [
        "no events: NaN",
        "Full output saved to: saved.txt",
        wide.as_str(),
    ]
    .into_iter()
    .enumerate()
    {
        let run = |side: &Side| {
            restore(&home);
            std::fs::write(
                &saved,
                "{\"id\":\"a\",\"title\":\"b\",\"at\":1.7e9}\nplain\n",
            )
            .unwrap();
            std::fs::write(file, reply(content)).unwrap();
            oracle::result(&observe_current(&home, &args, side))
        };
        let want = oracle::answer(
            &format!("good-reply-{n}"),
            serde_json::json!([NOW, content]),
            || run(&Side::Python),
        );
        assert_eq!(run(&Side::Native), want, "{content}");
    }
}

/// Forms a person or another tool can sensibly leave, served as Python does
/// (#2275): `splitlines` pieces that are no JSON are skipped (`_read`, `_parse`,
/// work/transcript.py), a roster value is `str(value or "")` (`team.load`,
/// work/team.py), extra keys are never read, and an empty
/// `feed_tool_sources` text maps no tool (`tool_map`).
#[test]
fn feed_transcript_serves_what_python_skips_or_takes() {
    strict(NOW);
    let (home, session) = transcript_home("transcript-sensible");
    let args = ["work", "feed", "transcript", session.as_str()];
    let file = std::path::Path::new(&session);
    let team = home.data.join("work/team.yaml");
    let settings = home.data.join("settings.yaml");
    let lines = "\nnot json\n[1]\n{\"note\":\"a\u{2028}b\"}\n{\"note\":\"a\"}\u{c}x\n";
    let title = CALL.replace("Synthetic", "Syn\\\\u2028thetic");
    let roster = "extra: 1\nteam:\n- {name: 5, chat: null, extra: x}\n- {name: José}\n- words\n";
    for (key, session_text, team_text, sources) in [
        ("sensible-lines", format!("{CALL}{lines}"), None, None),
        ("sensible-title", title, None, None),
        ("sensible-team", CALL.to_owned(), Some(roster), None),
        (
            "sensible-team-null",
            CALL.to_owned(),
            Some("team: null\n"),
            None,
        ),
        (
            "sensible-no-map",
            CALL.to_owned(),
            None,
            Some("feed_tool_sources: ''\n"),
        ),
        ("sensible-schema", format!("{CALL}{SCHEMA}\n"), None, None),
        // A cut emoji in a line that stores nothing: text, an unmapped tool
        // result, and a key Python never reads (#2380).
        (
            "sensible-cut-emoji",
            format!("{CALL}{CUT}\n{{\"note\":\"\\udc00 \\ud83d\\ude00\"}}\n"),
            None,
            None,
        ),
    ] {
        let run = |side: &Side| {
            restore(&home);
            std::fs::write(file, &session_text).unwrap();
            if let Some(text) = team_text {
                std::fs::create_dir_all(team.parent().unwrap()).unwrap();
                std::fs::write(&team, text).unwrap();
            }
            if let Some(text) = sources {
                std::fs::write(&settings, text).unwrap();
            }
            oracle::result(&observe_current(&home, &args, side))
        };
        let want = oracle::answer(
            key,
            serde_json::json!([NOW, session_text, team_text, sources]),
            || run(&Side::Python),
        );
        assert_eq!(run(&Side::Native), want, "{key}");
    }
}

/// Forms only Python read before (#2380): `NaN` in a line, a line time of any
/// size, a roster with other values, and settings that `int()` takes.
#[test]
fn feed_transcript_serves_what_python_reads_another_way() {
    strict(NOW);
    let (home, session) = transcript_home("transcript-served");
    let args = ["work", "feed", "transcript", session.as_str()];
    let late = [&args[..], &["--since", "2000d"]].concat();
    let spaced = [&args[..], &["--since", " soon "]].concat();
    let put = |name: &str, text: &str| {
        let path = home.data.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let block = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"none","content":[{"type":["a"]}]}]}}"#;
    let call = CALL.lines().next().unwrap().to_owned() + "\n";
    let map = "feed_tool_sources: ['mcp__chat__*=chat']\n";
    let days = |value: &str| format!("{map}feed_keep_days: {value}\n");
    let line = |text: &str| format!("{CALL}{text}\n");
    let none = String::new();
    for (key, session_text, name, text, argv) in [
        (
            "served/nan",
            line(r#"{"n":NaN,"m":1e400}"#),
            "",
            none.clone(),
            &args[..],
        ),
        (
            "served/huge-time",
            line(r#"{"timestamp":1e300}"#),
            "",
            none.clone(),
            &late[..],
        ),
        (
            "served/unmapped-type",
            line(block),
            "",
            none.clone(),
            &args[..],
        ),
        (
            "served/team-map",
            CALL.to_owned(),
            "work/team.yaml",
            "team: {sam: 1}\n".to_owned(),
            &args[..],
        ),
        (
            "served/team-decimal",
            CALL.to_owned(),
            "work/team.yaml",
            "team:\n- {name: 1.5}\n".to_owned(),
            &args[..],
        ),
        (
            "served/team-bool",
            CALL.to_owned(),
            "work/team.yaml",
            "team:\n- {name: true}\n".to_owned(),
            &args[..],
        ),
        (
            "served/team-decimal-named",
            CALL.replace("Synthetic", "Synthetic\\\",\\\"text\\\":\\\"ping 1.5 now"),
            "work/team.yaml",
            "team:\n- {name: 1.5}\n".to_owned(),
            &args[..],
        ),
        (
            "served/team-bool-named",
            CALL.replace("Synthetic", "Synthetic\\\",\\\"text\\\":\\\"ping True now"),
            "work/team.yaml",
            "team:\n- {name: true}\n".to_owned(),
            &args[..],
        ),
        (
            "served/keep-underscore",
            CALL.to_owned(),
            "settings.yaml",
            days("'1_000'"),
            &args[..],
        ),
        (
            "served/keep-wide-digits",
            CALL.to_owned(),
            "settings.yaml",
            days("'\u{ff15}'"),
            &args[..],
        ),
        (
            "served/refused-pointer",
            CALL.lines().next().unwrap().to_owned()
                + "\n"
                + r#"{"message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"{\"messages\": [], \"note\": \"Full output saved to: /nope\"}"}]}}"#
                + "\n",
            "work/team.yaml",
            "team: 5\n".to_owned(),
            &args[..],
        ),
        (
            "served/since-spaced",
            CALL.to_owned(),
            "",
            String::new(),
            &spaced[..],
        ),
        (
            "served/team-merge",
            CALL.to_owned(),
            "work/team.yaml",
            "x: &x {chat: U0SAM}\nteam:\n- {<<: *x, name: Sam}\n".to_owned(),
            &args[..],
        ),
        (
            "served/team-never-read",
            call,
            "work/team.yaml",
            "- one\n".to_owned(),
            &args[..],
        ),
        (
            "served/keep-text",
            CALL.to_owned(),
            "settings.yaml",
            days("'30'"),
            &args[..],
        ),
        (
            "served/keep-large",
            CALL.to_owned(),
            "settings.yaml",
            days("400"),
            &args[..],
        ),
        (
            "served/keep-zero",
            CALL.to_owned(),
            "settings.yaml",
            days("0"),
            &args[..],
        ),
        (
            "served/keep-float",
            CALL.to_owned(),
            "settings.yaml",
            days("2.5"),
            &args[..],
        ),
        (
            "served/sources-map",
            CALL.to_owned(),
            "settings.yaml",
            "feed_tool_sources: {'mcp__chat__*=chat': 1}\n".to_owned(),
            &args[..],
        ),
    ] {
        // A saved original whose fate shows how many days were read: 80 days
        // old stays with 1_000 and not with 30; 10 days old goes with 5.
        let old = match key {
            "served/keep-underscore" => Some(("2026-09-01T00:00:00Z", true)),
            "served/keep-wide-digits" => Some(("2026-11-10T00:00:00Z", false)),
            _ => None,
        };
        let original = old.map_or_else(String::new, |(at, _)| {
            format!("{{\"id\":\"chat:old\",\"at\":\"{at}\",\"original\":{{}}}}\n")
        });
        let run = |side: &Side| {
            restore(&home);
            std::fs::write(&session, &session_text).unwrap();
            if !name.is_empty() {
                put(name, &text);
            }
            if !original.is_empty() {
                put("work/feed/originals.jsonl", &original);
            }
            oracle::result(&observe_current(&home, argv, side))
        };
        let want = oracle::answer(
            key,
            serde_json::json!([NOW, session_text, name, text, original]),
            || run(&Side::Python),
        );
        assert_eq!(run(&Side::Native), want, "{key}");
        if let Some((_, kept)) = old {
            let saved = std::fs::read_to_string(home.data.join("work/feed/originals.jsonl"));
            assert_eq!(saved.unwrap().contains("chat:old"), kept, "{key}");
        }
    }
}

/// Native names the damage in one sentence, and Python stops on the same home.
fn named_where_python_stops(
    home: &Home,
    args: &[&str],
    key: &str,
    input: serde_json::Value,
    want: &str,
    damage: &dyn Fn(),
) {
    if key == "named/reply-type" || want == "error: work/team.yaml is not valid YAML" {
        common::assert_repairs(home, args, key, damage);
    } else {
        assert_one_sentence(home, args, want, damage);
    }
    let stops = oracle::answer(key, input, || {
        restore(home);
        damage();
        let mut cmd = common::python(home, args);
        cmd.env("CAREERBREW_NATIVE", "off").current_dir(&home.data);
        let out = cmd.output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        serde_json::json!(
            !out.stderr.is_empty() || said.lines().any(|line| line.starts_with("error:"))
        )
    });
    assert_eq!(stops, serde_json::json!(true), "{key}: Python serves it");
}

/// Keep the recorded Python control for a damaged input.
fn repair_with_recorded_control(
    home: &Home,
    args: &[&str],
    key: &str,
    input: serde_json::Value,
    said: &str,
    change: &dyn Fn(),
) {
    let want = oracle::answer(key, input, || {
        restore(home);
        change();
        oracle::result(&observe_current(home, args, &Side::Python))
    });
    assert!(
        want["stdout"].as_str().unwrap().contains(said),
        "{key}: {want}"
    );
    common::assert_repairs(home, args, key, change);
}

/// A tool input with a JSON schema, and names and numbers Python never reads.
const SCHEMA: &str = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t9","name":"Write","input":{"type":["string","null"],"properties":{"type":{"type":"string"},"id":{},"name":{},"text":{}},"id":1e20,"name":1e400}}]}}"#;

/// Keep Python controls for forms that now need a repair.
#[test]
fn feed_transcript_refuses_damaged_replies_and_saved_state() {
    strict(NOW);
    let (home, session) = transcript_home("transcript-odd");
    let args = ["work", "feed", "transcript", session.as_str()];
    let file = std::path::Path::new(&session);
    let put = |name: &str, text: &str| {
        let path = home.data.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let big = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"{\"n\":1e20}"}]}}"#;
    let text = format!("{CALL}{big}\n");
    let input = serde_json::json!([NOW, text]);
    repair_with_recorded_control(
        &home,
        &args,
        "reply-large-number",
        input,
        "stored ",
        &|| {
            std::fs::write(file, &text).unwrap();
        },
    );
    // A cut emoji in a stored reply needs repair.
    common::assert_repairs(&home, &args, "cut emoji in a reply", || {
        std::fs::write(file, CALL.replace("Synthetic", "Synthetic \\ud83d")).unwrap();
    });
    // Python stops on this one, and says it.
    assert_hands_over_damaged(&home, &args, "original with a number time", || {
        std::fs::write(file, CALL).unwrap();
        put("work/feed/originals.jsonl", "{\"id\":\"x\",\"at\":5}\n");
    });
    // Memory sync is off: Python never reads its saved state.
    let input = serde_json::json!([NOW, "memory state never read"]);
    repair_with_recorded_control(&home, &args, "memory-never-read", input, "stored ", &|| {
        std::fs::write(file, CALL).unwrap();
        put("work/memory-sync.json", "[1]");
    });
    // `--since` cuts each reply: Python never reads the saved cycle.
    let late = [&args[..], &["--since", "2030-01-01T00:00:00Z"]].concat();
    let input = serde_json::json!([NOW, "since cuts each reply"]);
    repair_with_recorded_control(&home, &late, "since-cuts-all", input, "stored ", &|| {
        std::fs::write(file, CALL).unwrap();
        put("work/feed/feed-cycle.json", "[1]");
    });
}

/// An agent message and another tool's result, each with half an emoji.
const CUT: &str = r#"{"type":"user","message":{"content":[{"type":"text","text":"\ud83d"},{"type":"tool_result","tool_use_id":"other","content":"cut \ud83d"}]}}"#;

/// The control: good files are served with the same answer.
#[test]
fn feed_transcript_reads_good_files_as_python_does() {
    strict(NOW);
    let (home, session) = transcript_home("transcript-good");
    assert_same(
        &home,
        &["work", "feed", "transcript", session.as_str()],
        true,
        "work.feed.transcript good",
    );
}

/// Python saves another value than this crate for these types (`str()` of a
/// bool is `True`, `None or []` is a list), so Python saves the event (#2140).
#[test]
fn feed_transcript_hands_over_a_wrong_typed_event_field() {
    strict(NOW);
    let (home, session) = transcript_home("transcript-damaged");
    let args = ["work", "feed", "transcript", session.as_str()];
    let line = |id: &str, extra: &str| {
        let event =
            format!(r#"{{"at":"2026-11-20T08:00:00Z","id":"e2","title":"Synthetic",{extra}}}"#);
        // A later key replaces an earlier one.
        let content = serde_json::to_string(&format!("[{event}]")).unwrap();
        format!(
            "{}\n{}\n",
            format_args!(
                r#"{{"type":"assistant","message":{{"content":[{{"type":"tool_use","id":{id},"name":"mcp__chat__search"}}]}}}}"#
            ),
            format_args!(
                r#"{{"type":"user","timestamp":"2026-11-20T08:00:00Z","message":{{"content":[{{"type":"tool_result","tool_use_id":{id},"content":{content}}}]}}}}"#
            ),
        )
    };
    let fields = [
        r#""id":true"#,
        r#""id":1.5"#,
        r#""title":false"#,
        r#""title":["a"]"#,
        r#""at":true"#,
        r#""at":-1.5"#,
        r#""at":"inf""#,
        r#""at":"1e300""#,
        r#""kind":true"#,
        r#""actor_id":["a"]"#,
        r#""url":{}"#,
        r#""thread":false"#,
        r#""channel":1.0"#,
        r#""from":true"#,
        r#""status":[]"#,
        r#""importance":{}"#,
        r#""to_me":"no""#,
        r#""personal":1"#,
        r#""tags":null"#,
        r#""tags":0"#,
        r#""project":true"#,
        r#""project":{"name":5}"#,
    ];
    let path = std::path::PathBuf::from(&session);
    for field in fields {
        assert_hands_over_damaged(&home, &args, field, || {
            std::fs::write(&path, line(r#""t2""#, field)).unwrap();
        });
    }
    for id in [r#""""#, "0", "false"] {
        assert_hands_over_damaged(&home, &args, id, || {
            std::fs::write(&path, line(id, r#""kind":"event""#)).unwrap();
        });
    }
}

/// A plugin suggestion whose `what` is a number hands over before the Jira
/// request, so Python does not ask Jira a second time (#2208).
#[test]
fn day_inbox_checks_suggestions_before_jira() {
    strict(NOW);
    let jira = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    jira.set_nonblocking(true).unwrap();
    let source: &'static str = Box::leak(
        format!(
            "sources:\n- {{kind: jira, base_url: 'http://127.0.0.1:{}', token: 'env:SYNTH_JIRA'}}\n",
            jira.local_addr().unwrap().port()
        )
        .into_boxed_str(),
    );
    const NUMBER: &str = "{\"origin\": \"plugin:demo\", \"plugin\": \"demo\", \"ref\": \"one\", \"what\": 5, \"why\": \"sample\", \"accept\": \"sample\", \"task\": \"\", \"link\": \"\"}\n";
    let files = vec![
        PLAIN,
        PLUGIN_LOCK,
        PLUGIN_MANIFEST,
        ("day/suggestions.jsonl", NUMBER),
        ("work/sources.yaml", source),
    ];
    let files: &'static [(&'static str, &'static str)] = Box::leak(files.into_boxed_slice());
    let mut home = prepare_setup(&Setup {
        id: "inbox-numeric-what",
        cli: &[],
        files,
    });
    common::with_env(&mut home, "SYNTH_JIRA", "synthetic");
    assert_refused_unwritten(&home, &["day", "inbox"], "inbox-numeric-what");
    let asked = jira.accept();
    assert!(
        matches!(&asked, Err(e) if e.kind() == std::io::ErrorKind::WouldBlock),
        "Jira was asked: {asked:?}"
    );
}

/// A review of yours with no time counts as after the ask, as in Python.
#[test]
fn day_inbox_expires_on_a_review_with_no_time() {
    strict(NOW);
    const ASK: &str = "{\"origin\": \"plugin:demo\", \"plugin\": \"demo\", \"ref\": \"one\", \"what\": \"Review sample/demo#7\", \"why\": \"sample\", \"accept\": \"sample\", \"task\": \"\", \"link\": \"\", \"at\": \"2026-11-19T09:00:00+00:00\"}\n";
    const REVIEW: &str = "{\"id\": \"e1\", \"thread\": \"one\", \"source\": \"chat\", \"kind\": \"review\", \"actor\": \"me\", \"title\": \"Synthetic review\"}\n";
    let home = prepare_setup(&Setup {
        id: "inbox-review-no-time",
        cli: &[],
        files: &[
            PLAIN,
            PLUGIN_LOCK,
            PLUGIN_MANIFEST,
            ("day/suggestions.jsonl", ASK),
            ("work/feed/events.jsonl", REVIEW),
        ],
    });
    assert_same(&home, &["day", "inbox"], true, "inbox-review-no-time");
}

/// Times that are not text with a zone are read as Python reads them: bad
/// text and a number count as after the ask, and a time with no zone is local.
#[test]
fn day_inbox_reads_other_signal_times_as_python_does() {
    strict(NOW);
    const ASK: &str = "{\"origin\": \"plugin:demo\", \"plugin\": \"demo\", \"ref\": \"one\", \"what\": \"Review sample/demo#7\", \"why\": \"sample\", \"accept\": \"sample\", \"task\": \"\", \"link\": \"\", \"at\": \"2026-11-19T09:00:00+00:00\"}\n";
    const ZONE: (&str, &str) = ("settings.yaml", "timezone: America/Toronto\n");
    for (id, at) in [
        ("inbox-review-bad-time", r#""soon""#),
        ("inbox-review-number-time", "5"),
        ("inbox-review-local-time", r#""2099-01-01T00:00:00""#),
        ("inbox-review-old-local-time", r#""2000-01-01T00:00:00""#),
    ] {
        let review = format!("{{\"id\": \"e1\", \"thread\": \"one\", \"source\": \"chat\", \"kind\": \"review\", \"actor\": \"me\", \"title\": \"Synthetic review\", \"at\": {at}}}\n");
        let files: &'static [(&'static str, &'static str)] = Box::leak(Box::new([
            ZONE,
            PLUGIN_LOCK,
            PLUGIN_MANIFEST,
            ("day/suggestions.jsonl", ASK),
            ("work/feed/events.jsonl", Box::leak(review.into_boxed_str())),
        ]));
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert_same(&home, &["day", "inbox"], true, id);
    }
}

/// An item the owner brought back stays open although it is done elsewhere,
/// and a "maybe done" mark goes away when no signal supports it.
#[test]
fn day_inbox_keeps_brought_back_items_and_drops_old_marks() {
    strict(NOW);
    const KEPT: &str = r#"{"items": [{"id": "agent-task-24ae61cd", "type": "proposal", "kind": "agent-task", "status": "open", "created_at": "2026-11-18T09:00:00+00:00", "keep": true, "text": "Plan t1: Merge sample/demo#7 (added by agent: sample)", "why": "an agent added it: sample", "data": {"source": "agent", "task": "t1", "title": "Merge sample/demo#7", "why": "sample"}}]}"#;
    const MARKED: &str = r#"{"items": [{"id": "agent-task-24ae61cd", "type": "proposal", "kind": "agent-task", "status": "open", "created_at": "2026-11-18T09:00:00+00:00", "maybe_done": {"what": "synthetic", "url": "", "at": "2026-11-19T09:00:00+00:00"}, "text": "Plan t1: Merge sample/demo#7 (added by agent: sample)", "why": "an agent added it: sample", "data": {"source": "agent", "task": "t1", "title": "Merge sample/demo#7", "why": "sample"}}]}"#;
    for (id, files) in [
        (
            "inbox-kept",
            vec![
                PLAIN,
                ("work/tasks.yaml", AGENT_ASK),
                ("work/evidence.jsonl", MERGED),
                ("day/inbox.json", KEPT),
            ],
        ),
        (
            "inbox-mark-gone",
            vec![
                PLAIN,
                ("work/tasks.yaml", AGENT_ASK),
                ("day/inbox.json", MARKED),
            ],
        ),
    ] {
        let files: &'static [(&'static str, &'static str)] = Box::leak(files.into_boxed_slice());
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert_same(&home, &["day", "inbox"], true, id);
    }
}

/// An unknown plugin is refused by name.
#[test]
fn a_feed_add_names_the_plugin_that_is_not_installed() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "unknown-plugin",
        cli: &[],
        files: &[(
            "in.jsonl",
            "{\"id\":\"a\",\"at\":\"2026-11-20T08:00:00Z\",\"title\":\"t\"}\n",
        )],
    });
    let file = h.data.join("in.jsonl");
    assert_same(
        &h,
        &[
            "work",
            "feed",
            "add",
            file.to_str().unwrap(),
            "--plugin",
            "acme",
        ],
        true,
        "unknown feed plugin",
    );
    // With a source, Python records the failure first, so it keeps the case.
    assert_same(
        &h,
        &[
            "work",
            "feed",
            "add",
            file.to_str().unwrap(),
            "--plugin",
            "acme",
            "--source",
            "slack",
        ],
        false,
        "unknown feed plugin with a source",
    );
}

/// A fake Jira that answers every request with `body` and counts them.
fn counting_jira(body: &'static str) -> (u16, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::io::{Read, Write};
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = asked.clone();
    std::thread::spawn(move || {
        for stream in server.incoming() {
            let mut stream = stream.unwrap();
            let mut request = Vec::new();
            let mut chunk = [0; 1024];
            while !request.windows(4).any(|end| end == b"\r\n\r\n") {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => request.extend_from_slice(&chunk[..n]),
                }
            }
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (port, asked)
}

/// #2340: nothing hands over once Jira was asked, so it is asked once. An
/// answer Python cannot read either stops the command natively, and a saved
/// inbox this port cannot merge hands over before the request.
#[test]
fn day_inbox_asks_jira_once() {
    strict(NOW);
    const GROUPED: &str = r#"{"items": [{"id": "goal-c0a5abd6", "type": "proposal", "kind": "goal", "status": "open", "group": "grp-1", "data": {}}]}"#;
    // The saved item of ticket ABC-1, in a group this port cannot merge.
    const TICKET: &str = r#"{"items": [{"id": "new-task-396cfbfc", "type": "proposal", "kind": "new-task", "status": "open", "group": "grp-1", "data": {}}]}"#;
    let cases: [(&'static str, &'static str, Option<&'static str>, i32, usize); 6] = [
        (
            "inbox-once-good",
            r#"{"issues": [{"key": "ABC-1", "fields": {"summary": "Synthetic ticket"}}]}"#,
            None,
            0,
            1,
        ),
        ("inbox-once-issues", r#"{"issues": 5}"#, None, 2, 1),
        (
            "inbox-once-key",
            r#"{"issues": [{"fields": {}}]}"#,
            None,
            2,
            1,
        ),
        (
            "inbox-once-summary",
            r#"{"issues": [{"key": "ABC-1", "fields": {"summary": ["x"]}}]}"#,
            None,
            0,
            1,
        ),
        (
            "inbox-once-grouped",
            r#"{"issues": []}"#,
            Some(GROUPED),
            careerbrew_cli::UNSUPPORTED,
            0,
        ),
        (
            "inbox-once-ticket",
            r#"{"issues": [{"key": "ABC-1", "fields": {"summary": "Synthetic ticket"}}]}"#,
            Some(TICKET),
            careerbrew_cli::UNSUPPORTED,
            0,
        ),
    ];
    for (id, body, inbox, code, requests) in cases {
        let (port, asked) = counting_jira(body);
        let source: &'static str = Box::leak(
            format!(
                "sources:\n- {{kind: jira, base_url: 'http://127.0.0.1:{port}', token: 'env:SYNTH_JIRA'}}\n"
            )
            .into_boxed_str(),
        );
        let mut files = vec![PLAIN, ("work/sources.yaml", source)];
        files.extend(inbox.map(|text| ("day/inbox.json", text)));
        let files: &'static [(&'static str, &'static str)] = Box::leak(files.into_boxed_slice());
        let mut home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        common::with_env(&mut home, "SYNTH_JIRA", "synthetic");
        let got = observe(&home, &["day", "inbox"], &Side::Native);
        assert_eq!(got.code, Some(code), "{id}: {}", got.stdout);
        assert_eq!(
            asked.load(std::sync::atomic::Ordering::SeqCst),
            requests,
            "{id}"
        );
    }
}

#[test]
fn day_inbox_skips_a_denied_jira_connector() {
    strict(NOW);
    for (id, allowed, expected) in [
        ("inbox-denied-jira", "[github]", 0),
        ("inbox-allowed-jira", "[jira]", 1),
    ] {
        let (port, asked) = counting_jira(
            r#"{"issues": [{"key": "ABC-1", "fields": {"summary": "Synthetic ticket"}}]}"#,
        );
        let connector = format!(
            "connectors:\n- {{kind: jira, base_url: 'http://127.0.0.1:{port}', token: 'op://synthetic/item/field'}}\n"
        );
        let manifest =
            format!("name: demo\nversion: '1'\npolicy:\n  allowed_connectors: {allowed}\n");
        let files = [
            PLAIN,
            PLUGIN_LOCK,
            (
                "work/connectors.yaml",
                Box::leak(connector.into_boxed_str()),
            ),
            (
                "plugins/demo/careerbrew-plugin.yaml",
                Box::leak(manifest.into_boxed_str()),
            ),
        ];
        let mut home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: Box::leak(Box::new(files)),
        });
        fake_tools(
            &mut home,
            &[("op", r#"echo read >> "$HOME/token-reads"; echo synthetic"#)],
        );
        let got = observe(&home, &["day", "inbox"], &Side::Native);
        assert_eq!(got.code, Some(0), "{}", got.stdout);
        assert_eq!(
            asked.load(std::sync::atomic::Ordering::SeqCst),
            expected,
            "{id}"
        );
        let reads = std::fs::read_to_string(home.home.join("token-reads")).unwrap_or_default();
        assert_eq!(reads.lines().count(), expected, "{id}");
        let saved = std::fs::read_to_string(home.data.join("day/inbox.json")).unwrap();
        assert_eq!(saved.contains("new-task"), expected == 1, "{id}: {saved}");
    }
}
