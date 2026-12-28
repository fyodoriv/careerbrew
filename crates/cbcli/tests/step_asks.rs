//! Sent asks (issue 119) on synthetic homes: the brief names the open asks,
//! a new draft to the same thread is warned, and a reply closes the ask.
mod port_home;
use port_home::{Home, Ran};

/// Three days after `SENT_LINK`, so past the 48 hours of the issue.
const NOW: &str = "2026-11-02T09:00:00+00:00";
const SENT_LINK: &str = "https://x.example.com/archives/C1/p1793350800000100";
const TARGET: &str = "C1/1793350800.000100";
const QUESTION: &str = "Can you review the Zorblatt rollout plan?";

fn ok(ran: Ran) -> String {
    let (code, out, err) = ran;
    assert_eq!(code, 0, "{out}{err}");
    out
}

fn run(home: &Home, args: &[&str]) -> String {
    ok(home.run_with(NOW, &[], args))
}

fn brief(home: &Home) -> String {
    let (code, out) = home.tty(NOW, &[], &["day", "handoff", "show", "--today", "--json"]);
    assert_eq!(code, 0, "{out}");
    out
}

/// A home with one ask sent three days ago, and the ask's name.
fn asked() -> (Home, String) {
    let home = Home::new(&[("sensitive-terms.txt", "Zorblatt\n")]);
    let out = run(
        &home,
        &[
            "work", "promise", "add", QUESTION, "--to", "Kim", "--link", SENT_LINK,
        ],
    );
    assert!(out.contains("a reply in its thread closes it"), "{out}");
    let name = out.split_whitespace().nth(1).unwrap().to_owned();
    (home, name)
}

#[test]
fn the_brief_names_an_old_ask_with_its_age_and_hides_private_terms() {
    let (home, _) = asked();
    let out = brief(&home);
    assert!(out.contains(r#""section": "waiting""#), "{out}");
    assert!(
        out.contains("rollout plan? (asked Kim, sent 3 days ago)"),
        "{out}"
    );
    assert!(!out.contains("Zorblatt"), "{out}");
}

#[test]
fn the_brief_shows_the_oldest_five_and_counts_the_rest() {
    let (home, name) = asked();
    for number in 1..=5 {
        let line = format!("Is synthetic step {number} done?");
        run(&home, &["work", "promise", "add", &line]);
    }
    let out = brief(&home);
    assert!(
        out.contains("1 more open ask: careerbrew work promise list"),
        "{out}"
    );
    assert!(
        out.find(&name).unwrap() < out.find("synthetic step").unwrap(),
        "{out}"
    );
    assert_eq!(out.matches("synthetic step").count(), 4, "{out}");
}

#[test]
fn a_draft_to_the_same_thread_names_the_open_ask_first() {
    let (home, name) = asked();
    let draft = home.base.join("draft.txt");
    std::fs::write(&draft, "Any news on the plan?\n").unwrap();
    let file = draft.to_str().unwrap();
    let out = run(&home, &["draft", "replace", TARGET, "--file", file]);
    let first = out.lines().next().unwrap();
    assert!(
        first.contains(&format!("open ask in this thread: {name}")),
        "{out}"
    );
    assert!(first.contains("sent 3 days ago"), "{out}");
    let (code, shown) = home.tty(NOW, &[], &["draft", "replace", TARGET, "--file", file]);
    assert_eq!(code, 0, "{shown}");
    assert!(shown.contains("rollout plan? (asked Kim"), "{shown}");
    assert!(!shown.contains("Zorblatt"), "{shown}");
    let other = run(&home, &["draft", "replace", "C1/1.000100", "--file", file]);
    assert!(!other.contains("open ask"), "{other}");
}

#[test]
fn a_reply_in_the_thread_closes_the_ask() {
    let (home, name) = asked();
    let row = |actor: &str, at: &str| {
        format!(
            r#"{{"id":"slack:C1:{at}","source":"slack","kind":"reply","at":"{at}","title":"Synthetic reply","actor":"{actor}","thread":"slack:{}","text":"synthetic"}}"#,
            TARGET.replace('/', ":"),
        )
    };
    // My own follow-up and a reply older than the ask close nothing.
    let quiet = [
        row("me", "2026-10-31T10:00:00Z"),
        row("other", "2026-10-29T10:00:00Z"),
    ];
    home.write("work/feed/events.jsonl", &format!("{}\n", quiet.join("\n")));
    run(&home, &["work", "promise", "scan"]);
    assert!(brief(&home).contains(&name));
    let reply = row("other", "2026-11-01T10:00:00Z");
    home.write("work/feed/events.jsonl", &format!("{reply}\n"));
    run(&home, &["work", "promise", "scan"]);
    assert!(!brief(&home).contains(&name));
}

#[test]
fn a_person_closes_an_ask_by_hand_and_a_promise_stays_a_promise() {
    let (home, name) = asked();
    let listed = run(&home, &["work", "promise", "list", "--json"]);
    assert!(listed.contains(r#""ask": true"#), "{listed}");
    run(&home, &["work", "promise", "done", &name]);
    assert!(!brief(&home).contains(&name));
    let out = run(
        &home,
        &["work", "promise", "add", "Send the synthetic notes"],
    );
    assert!(out.starts_with("promise "), "{out}");
    let listed = run(&home, &["work", "promise", "list", "--json"]);
    assert!(!listed.contains(r#""ask""#), "{listed}");
}
