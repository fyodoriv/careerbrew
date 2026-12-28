//! US-99. These owner messages intentionally extend the recorded Python grammar.
use careerbrew_projects::promises;
use chrono::NaiveDate;

const YES: [&str; 30] = [
    "I'll send it tomorrow",
    "I will post the notes",
    "I'm going to review it",
    "I am going to send it",
    "Let me check the build",
    "I can finish tomorrow",
    "Sure, I’ll take this",
    "I will follow up today",
    "I plan to do phase 1 next week",
    "I plan to review the draft",
    "Okay, I plan to send this today",
    "I'm planning to finish tomorrow",
    "I am planning to merge it",
    "I’m planning to write tests",
    "I'd like to finish next week",
    "I’d like to deliver by Friday",
    "We will ship it Friday",
    "We'll ship it Friday",
    "We’ll send a patch",
    "We're going to deploy today",
    "We are going to post results",
    "We’re going to check it",
    "Will do",
    "Will do!",
    "Will do tomorrow",
    "Sure, will do.",
    "On it",
    "On it!",
    "OK, on it",
    "On it today",
];

const NO: [&str; 30] = [
    "Do you plan to send this?",
    "We will ship it?",
    "I will send this?",
    "On it?",
    "Will do?",
    "I will not ship it",
    "I plan to never publish it",
    "We will probably not ship",
    "I am not planning to send it",
    "I won't do it",
    "> I'll send it tomorrow",
    "“I will share it”",
    "They said: we'll send it",
    "He wrote 'I plan to send it'",
    "The example says on it",
    "They plan to fix it",
    "She will do that",
    "The team is on it",
    "They are planning to go",
    "He said I will fix it",
    "If it passes, I'll ship it",
    "I will ship it if approved",
    "We will ship unless tests fail",
    "If needed, on it",
    "I plan to send it if ready",
    "I planned to send it",
    "I was on it yesterday",
    "We shipped it",
    "I thought I would do this",
    "I finished the review",
];

#[test]
fn owner_chat_precision_and_recall() {
    let said = NaiveDate::from_ymd_opt(2026, 11, 4).unwrap();
    let count = |lines: &[&str]| {
        lines
            .iter()
            .filter(|line| promises::detect(line, said).is_some())
            .count()
    };
    let scores = (count(&YES), count(&NO));
    eprintln!("US-99 hits and false hits out of 30 each: {scores:?}");
    assert_eq!(scores, (30, 0));
    assert_eq!(promises::detect(YES[8], said).unwrap()["due"], "2026-11-09");
    assert_eq!(
        promises::detect(YES[17], said).unwrap()["due"],
        "2026-11-06"
    );
}

#[test]
fn detail_requires_the_same_owner_thread_and_hides_terms_before_cutting() {
    use serde_json::json;
    let first = json!({"actor":"me", "kind":"message","id":"slack:t:a","source":"slack",
        "at":"2026-11-04T08:00:00Z","thread":"t"});
    let mut reply = json!({"actor":"me","kind":"reply","id":"slack:t:b","source":"slack",
        "at":"2026-11-04T09:00:00Z","thread":"t"});
    let rows = [first];
    let prior =
        |row: &serde_json::Value| promises::clarification(&rows, row, "step A + B", |_| true);
    assert_eq!(prior(&reply), Some(promises::name_for("slack:t:a")));
    assert_eq!(
        promises::clarification(&rows, &reply, "Step 1 is done", |_| true),
        None
    );
    reply["thread"] = json!("unrelated");
    assert_eq!(prior(&reply), None);
    reply["thread"] = json!("t");
    reply["actor"] = json!("other");
    assert_eq!(prior(&reply), None);
    let mut project = json!({"kind":"promise","title":"Draft the patch","promise":{}});
    let terms = ["synthetic marker".to_string()];
    let detail = format!("step {} synthetic marker", "a".repeat(89));
    let title = promises::clarified_title(&project, &detail, &terms).unwrap();
    assert!(!title.contains("synt"));
    project["archived_at"] = json!("2026-11-04");
    assert_eq!(promises::clarified_title(&project, "step B", &terms), None);
    let said = NaiveDate::from_ymd_opt(2026, 11, 4).unwrap();
    let hidden =
        promises::detect_hidden("I plan to review synthetic marker tomorrow", said, &terms)
            .unwrap();
    assert!(!hidden["what"].as_str().unwrap().contains("synthetic"));
}

#[test]
fn commitments_keep_context_without_treating_negatives_as_actions() {
    let day = NaiveDate::from_ymd_opt(2026, 11, 4).unwrap();
    for line in [
        "I can't join today",
        "I can’t join today",
        "I can’t ship it Friday",
        "They said, I'll fix it tomorrow",
        "I'll check if it passed unless blocked",
        "The job is on it",
        "I will fix it if approved",
    ] {
        assert_eq!(promises::detect(line, day), None, "{line}");
    }
    for line in [
        "Yeah I'll send the patch tomorrow",
        "Is CI red? I'll check it today",
        "Notes: I'll post them Friday",
        "I'll check if the deploy finished today",
        r#"The "retry" job failed, I'll fix it tomorrow"#,
    ] {
        assert!(promises::detect(line, day).is_some(), "{line}");
    }
}
