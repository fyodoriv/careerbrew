//! `tests/unit/test_issue_180.py` for the commands: links found in an added
//! event, a roster add that re-reads kept events, and what an agent sees,
//! each compared with Python.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use oracle::{assert_same, prepare_setup};

const NOW: &str = "2026-10-21T16:00:00+00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const NOISE: (&str, &str) = (
    "work/feed-rules.yaml",
    "rules:\n  - {name: chatter, when: {source: slack, kind: message}, triage: noise}\n",
);
const ROSTER: (&str, &str) = (
    "work/team.yaml",
    "team:\n  - {name: Sam Lee, chat: U0SAM}\n",
);

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    strict(NOW);
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

#[test]
fn links_are_found_in_slack_and_bare_form() {
    const ADDED: &str = concat!(
        r#"{"id":"slack:C1:1","source":"slack","kind":"message","at":"2026-10-21T14:00:00Z","title":"one","actor":"other","actor_id":"U0SAM","text":"spec <https://docs.example.com/d/1|the spec> and https://tickets.example.com/PROJ-7, see <#C1|eng> <@U0SAM> (https://ci.example.com/b/9)."}"#,
        "\n",
        r#"{"id":"slack:C1:2","source":"slack","kind":"message","at":"2026-10-21T14:01:00Z","title":"two","actor":"other","actor_id":"U0SAM","text":"<https://x.example.com/a?b=1&amp;c=2|doc> https://en.example.org/wiki/Foo_(bar). `https://y.example.com/z` HTTPS://C.example.com/k,https://d.example.com/m"}"#,
        "\n",
    );
    let h = home("links-180", &[PLAIN, ROSTER, ("in/added.jsonl", ADDED)]);
    let file = h.data.join("in/added.jsonl").display().to_string();
    let args = ["work", "feed", "add", file.as_str()];
    assert_same(&h, &args, true, "add events with links");
    let made = observe(&h, &args, &Side::Native);
    assert_eq!(made.code, Some(0), "{}", made.stdout);
    let text = std::fs::read_to_string(h.data.join("work/feed/events.jsonl")).unwrap();
    let links: Vec<serde_json::Value> = text
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap()["links"].clone())
        .collect();
    assert_eq!(
        links,
        [
            serde_json::json!([
                "https://docs.example.com/d/1",
                "https://tickets.example.com/PROJ-7",
                "https://ci.example.com/b/9"
            ]),
            serde_json::json!([
                "https://x.example.com/a?b=1&c=2",
                "https://en.example.org/wiki/Foo_(bar)",
                "https://y.example.com/z",
                "HTTPS://C.example.com/k",
                "https://d.example.com/m"
            ]),
        ]
    );
}

#[test]
fn adding_a_teammate_re_reads_the_kept_events() {
    let h = home(
        "retriage-180",
        &[
            PLAIN,
            NOISE,
            (
                "work/feed/events.jsonl",
                concat!(
                    r#"{"id":"slack:C1:1","source":"slack","kind":"message","at":"2026-10-21T14:00:00Z","title":"plan","actor":"other","actor_id":"U0ANA","to_me":false,"channel":"","from":"","status":"","importance":"","url":"","thread":"","tags":[],"project":"","triage":"noise","rule":"chatter","team":[]}"#,
                    "\n",
                ),
            ),
            (
                "work/feed/originals.jsonl",
                concat!(
                    r#"{"id":"slack:C1:1","at":"2026-10-21T14:00:00Z","text":"the plan is in the doc"}"#,
                    "\n",
                ),
            ),
        ],
    );
    let args = ["work", "team", "add", "Ana Ruiz", "--chat", "U0ANA"];
    assert_same(&h, &args, true, "add a teammate with kept events");
    let made = observe(&h, &args, &Side::Native);
    assert!(made.stdout.ends_with("1 changed\n"), "{}", made.stdout);
}

#[test]
fn removing_a_teammate_turns_the_kept_event_back_to_noise() {
    let h = home(
        "remove-180",
        &[
            PLAIN,
            NOISE,
            (
                "work/team.yaml",
                "team:\n  - {name: Ana Ruiz, chat: U0ANA}\n",
            ),
            (
                "work/feed/events.jsonl",
                concat!(
                    r#"{"id":"slack:C1:1","source":"slack","kind":"message","at":"2026-10-21T14:00:00Z","title":"plan","actor":"other","actor_id":"U0ANA","to_me":false,"channel":"","from":"","status":"","importance":"","url":"","thread":"","tags":[],"project":"","triage":"fyi","rule":"teammate","team":["Ana Ruiz"]}"#,
                    "\n",
                ),
            ),
            (
                "work/feed/originals.jsonl",
                concat!(
                    r#"{"id":"slack:C1:1","at":"2026-10-21T14:00:00Z","text":"the plan is in the doc"}"#,
                    "\n",
                ),
            ),
        ],
    );
    let args = ["work", "team", "remove", "ana ruiz"];
    assert_same(&h, &args, true, "remove a teammate with kept events");
    let made = observe(&h, &args, &Side::Native);
    assert_eq!(made.code, Some(0), "{}", made.stdout);
    let text = std::fs::read_to_string(h.data.join("work/feed/events.jsonl")).unwrap();
    let row: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
    assert_eq!(row["triage"], "noise", "{row}");
}

#[test]
fn an_agent_sees_no_teammate_names_or_links() {
    let h = home(
        "agent-180",
        &[
            PLAIN,
            ROSTER,
            (
                "work/feed/events.jsonl",
                concat!(
                    r#"{"id":"slack:C1:1","source":"slack","kind":"message","at":"2026-10-21T14:00:00Z","title":"see","actor":"other","triage":"fyi","team":["Sam Lee"],"links":["https://docs.example.com/secret-canary"]}"#,
                    "\n",
                    r#"{"id":"slack:C1:2","source":"slack","kind":"message","at":"2026-10-21T14:01:00Z","title":"lunch","actor":"other","triage":"noise","team":[],"links":["https://food.example.com"]}"#,
                    "\n",
                    r#"{"id":"slack:C1:3","source":"slack","kind":"message","at":"2026-10-21T14:02:00Z","title":"private","actor":"other","triage":"fyi","personal":true,"team":["Sam Lee"],"links":["https://x.example.com"]}"#,
                    "\n",
                ),
            ),
        ],
    );
    let mut seen = String::new();
    for args in [
        &["work", "team", "list"][..],
        &["work", "feed", "links", "--pending"],
    ] {
        assert_same(&h, args, true, "what an agent sees");
        seen.push_str(&observe(&h, args, &Side::Native).stdout);
    }
    for hidden in ["Sam Lee", "secret-canary", "U0SAM"] {
        assert!(!seen.contains(hidden), "{hidden}: {seen}");
    }
    // Noise and personal events need no research.
    assert!(seen.contains("1 link(s) not researched yet"), "{seen}");
}

#[test]
fn research_survives_a_retriage() {
    let h = home(
        "research-180",
        &[
            PLAIN,
            NOISE,
            (
                "work/feed/events.jsonl",
                concat!(
                    r#"{"id":"slack:C1:1","source":"slack","kind":"message","at":"2026-10-21T14:00:00Z","title":"spec","actor":"other","actor_id":"U0ANA","to_me":false,"channel":"","from":"","status":"","importance":"","url":"","thread":"","tags":[],"project":"","triage":"fyi","rule":"","team":[],"links":["https://example.com/a"],"research":[{"url":"https://example.com/a","opened":true,"summary":"Kept"}]}"#,
                    "\n",
                ),
            ),
            (
                "work/feed/originals.jsonl",
                concat!(
                    r#"{"id":"slack:C1:1","at":"2026-10-21T14:00:00Z","text":"see https://example.com/a"}"#,
                    "\n",
                ),
            ),
        ],
    );
    let args = ["work", "feed", "retriage"];
    assert_same(&h, &args, true, "retriage researched events");
    let made = observe(&h, &args, &Side::Native);
    assert_eq!(made.code, Some(0), "{}", made.stdout);
    let text = std::fs::read_to_string(h.data.join("work/feed/events.jsonl")).unwrap();
    let row: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
    assert_eq!(row["research"][0]["summary"], "Kept", "{row}");
}
