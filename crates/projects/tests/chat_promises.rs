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
    assert!(scores.0 >= 27 && scores.1 <= 2, "{scores:?}");
    assert_eq!(promises::detect(YES[8], said).unwrap()["due"], "2026-11-09");
    assert_eq!(
        promises::detect(YES[17], said).unwrap()["due"],
        "2026-11-06"
    );
}
