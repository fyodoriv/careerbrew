//! Intentional difference (#784): the default loop holds only the steps that
//! more than half of the sourced companies use, capped at the median length.
//! Restore the omitted rounds and shared wording for byte comparisons.
use super::common::{self, Home, Observed};
use std::fs;
#[path = "interview_text.rs"]
mod interview_text;

const NEW_INTRO: &str = "built from the steps that more than half of the sourced companies use, with room for system design from level 3 and offer negotiation. We trim the default to the median length of complete loops unless that would remove the last round of a kind (see";
const OLD_INTRO: &str = "built from the steps most sourced companies use (see";

/// The guide section as recorded; `{n}` is its number and `{k}` its second source.
const SECTION: &str = "## {n}. Team matching (~varies (several conversations over days or weeks) min)
After you pass the loop, you talk with managers of teams that have openings. Both sides must opt in. At Google this step can decide whether and when you get an offer. [13,{k}]
They evaluate: Mutual fit between your skills and the team's needs. Your interest in the team's problems. Fit with the manager's working style.
- Tip: Ask the recruiter to send an updated, tailored resume to managers or the hiring committee. [13,{k}]
- Tip: Prepare questions about team structure, day-to-day work, and the most important problem you would solve. [13,{k}]
- Tip: Talk to several teams if you can, then choose deliberately. [13,{k}]
- Tip: Expect this to take days to weeks and plan other offers around it. [13,{k}]
- Avoid: Assuming a passed onsite means a guaranteed offer. The offer can depend on a successful match. [13,{k}]
- Avoid: Going in with no questions for the manager. [13,{k}]
- Avoid: Being surprised by a short decision window. Ask the recruiter how long you have to decide. [13,{k}]

";

const TAKE_HOME: [&str; 2] = [
    "You practiced this: Read the brief carefully and ask about unclear requirements early.",
    "You practiced this: Plan first. List decisions, sketch the design, and break work into small tasks.",
];

const PREP: [&str; 2] = [
    "You practiced this: Ask the recruiter to send an updated, tailored resume to managers or the hiring committee.",
    "You practiced this: Prepare questions about team structure, day-to-day work, and the most important problem you would solve.",
];

fn once(text: &str, from: &str, to: &str) -> String {
    assert_eq!(text.matches(from).count(), 1, "{from:?} in {text}");
    text.replacen(from, to, 1)
}

/// The number of the offer section, the last step of the loop.
fn offer(guide: &str) -> usize {
    let line = guide
        .lines()
        .find(|line| line.starts_with("## ") && line.contains(". Offer and negotiation ("))
        .expect("an offer section");
    line[3..].split('.').next().unwrap().parse().unwrap()
}

/// Level 3 and up reserve room for design. Put the omitted take-home
/// and its three sources back from the frozen guide before restoring team matching.
fn with_take_home(now: &str) -> String {
    if !now.contains(". System design interview (") {
        return now.to_owned();
    }
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("oracle/step_map_2088_unowned_b.json")).unwrap();
    let guide = cases["cases"]["unknown company guide"]["answer"]["stdout"]
        .as_str()
        .unwrap();
    let section =
        &guide[guide.find("## 4. Take-home").unwrap()..guide.find("## 5. Onsite").unwrap()];
    let sources = &guide[guide.find("\n14. ").unwrap()..guide.find("\n17. ").unwrap()];
    let (body, list) = now.split_once("\n## Sources\n").unwrap();
    let mut body = body.to_owned();
    let mut list = list.to_owned();
    for id in (14..=22).rev() {
        list = once(&list, &format!("\n{id}. "), &format!("\n{}. ", id + 3));
    }
    list = once(&list, "\n17. ", &format!("{sources}\n17. "));
    for (from, to) in [
        ("[10,14,11,9]", "[10,17,11,9]"),
        ("[15,16,17,13]", "[18,19,20,13]"),
        ("[18,9,19]", "[21,9,22]"),
        ("[20,21,7,22]", "[23,24,7,25]"),
    ] {
        assert!(body.contains(from));
        body = body.replace(from, to);
    }
    for n in (4..=7).rev() {
        body = once(&body, &format!("## {n}. "), &format!("## {}. ", n + 1));
    }
    body = once(&body, "## 5. Onsite", &format!("{section}## 5. Onsite"));
    format!("{body}\n## Sources\n{list}")
}

/// The recorded guide of a company without a sourced loop.
fn old_guide(now: &str) -> String {
    let now = &with_take_home(&interview_text::recorded(now));
    let n = offer(now);
    let heading = format!("## {n}. Offer and negotiation");
    let after = &now[now.find(&heading).unwrap()..];
    let cite = &after[after.find('[').unwrap() + 1..after.find(']').unwrap()];
    let ids: Vec<usize> = cite.split(',').map(|id| id.parse().unwrap()).collect();
    let (first, second, third) = (ids[0], ids[1], ids[3]);
    assert_eq!((ids[2], second, third), (7, first + 1, first + 2), "{cite}");

    let text = once(now, NEW_INTRO, OLD_INTRO);
    let section = SECTION
        .replace("{n}", &n.to_string())
        .replace("{k}", &first.to_string());
    let next = format!("{section}## {}. Offer and negotiation", n + 1);
    let text = once(&text, &heading, &next);
    let text = text.replace(
        &format!("[{cite}]"),
        &format!("[{},{},7,{}]", first + 1, second + 1, third + 1),
    );

    let at = text.find("\n## Sources\n").expect("sources");
    let (body, mut sources) = (&text[..at], text[at..].to_owned());
    for id in [third, second, first] {
        sources = once(&sources, &format!("\n{id}. "), &format!("\n{}. ", id + 1));
    }
    let added = format!("\n{first}. Tech Interview Handbook: Final questions to ask: https://www.techinterviewhandbook.org/final-questions/");
    let before = format!("\n{}. ", first + 1);
    let sources = once(&sources, &before, &format!("{added}{before}"));
    format!("{body}{sources}")
}

/// Restore shared wording and moved notes in a sourced guide.
#[allow(dead_code)]
pub fn sourced(home: &Home, got: &mut Observed) {
    let line = got
        .files
        .iter_mut()
        .find(|line| line.starts_with("out/interview-"))
        .unwrap();
    let rel = line.split_whitespace().next().unwrap();
    let now = fs::read_to_string(home.data.join(rel)).unwrap();
    *line = common::file_line(rel, interview_text::recorded(&now).as_bytes());
    got.stdout = interview_text::recorded(&got.stdout);
}

/// `careerbrew interview <unknown company>`: the saved guide and what it printed.
#[allow(dead_code)]
pub fn guide(home: &Home, show: bool, terms: &str, got: &mut Observed) {
    let terms: Vec<String> = terms.lines().map(str::to_owned).collect();
    let line = got
        .files
        .iter_mut()
        .find(|line| line.starts_with("out/interview-"))
        .expect("a saved guide");
    let rel = line.split(' ').next().unwrap().to_owned();
    let now = fs::read_to_string(home.data.join(&rel)).unwrap();
    let then = old_guide(&now);
    *line = common::file_line(&rel, then.as_bytes());
    if show {
        let printed = |text: &str| careerbrew_policy::redact(text, &terms) + "\n";
        assert_eq!(got.stdout, printed(&now), "the guide as printed");
        got.stdout = printed(&then);
    } else {
        let n = offer(&now);
        let count = |n: usize| format!(": {n} step(s) (");
        got.stdout = once(&got.stdout, &count(n), &count(offer(&then)));
    }
}

/// `careerbrew interview-patterns`, as text or JSON.
#[allow(dead_code)]
pub fn patterns(json: bool, got: &mut Observed) {
    if json {
        let at = got.stdout.find("\"typical_order\": [").expect("the order");
        let end = at + got.stdout[at..].find("\n  ]").expect("its end");
        got.stdout.insert_str(end, ",\n    \"team-match\"");
        return;
    }
    let mut changed = 0;
    got.stdout = got
        .stdout
        .split_inclusive('\n')
        .map(|line| {
            if line.starts_with("  typical order: ") {
                changed += 1;
                line.replace('\n', " → team-match\n")
            } else if line.starts_with("  default ") {
                changed += 1;
                once(
                    &once(line, " → coding-onsite", " → take-home → coding-onsite"),
                    " → offer-negotiation",
                    " → team-match → offer-negotiation",
                )
            } else {
                line.to_owned()
            }
        })
        .collect();
    assert_eq!(changed, 2, "{}", got.stdout);
}

/// `careerbrew prep check <unknown company>`: two rounds left.
/// `score` is (native, recorded) when an answered item makes the score differ.
#[allow(dead_code)]
pub fn prep(home: &Home, terms: &str, score: Option<(&str, &str)>, got: &mut Observed) {
    let terms: Vec<String> = terms.lines().map(str::to_owned).collect();
    if score.is_some() {
        got.stdout = once(&got.stdout, "5% ready (trend 5%)", "4% ready (trend 4%)");
    }
    let score = |text: String| match score {
        Some((now, then)) => once(
            &text,
            &format!("score\": {now}"),
            &format!("score\": {then}"),
        ),
        None => text,
    };

    let line = got
        .files
        .iter_mut()
        .find(|line| {
            line.starts_with("prep/") && line.split(' ').next().unwrap().ends_with(".json")
        })
        .expect("the prep history");
    let rel = line.split(' ').next().unwrap().to_owned();
    let saved = fs::read_to_string(home.data.join(&rel)).unwrap();
    let answers = "        \"take-home:prep1\": false,\n        \"take-home:prep2\": false,\n        \"team-match:prep1\": false,\n        \"team-match:prep2\": false,\n";
    let next = "        \"technical-phone-screen:prep1\"";
    let saved = score(once(&saved, next, &format!("{answers}{next}")));
    *line = common::file_line(&rel, saved.as_bytes());

    let event = got
        .events
        .iter_mut()
        .find(|event| event.contains("prep.check") && event.contains("gaps\": "))
        .expect("the prep.check event");
    let at = event.find("gaps\": ").unwrap() + "gaps\": ".len();
    let gaps: String = event[at..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    let now: usize = gaps.parse().unwrap();
    *event = score(once(
        event,
        &format!("gaps\": {now}"),
        &format!("gaps\": {}", now + 4),
    ));

    if got.stdout.starts_with('{') {
        for (step, prep, following) in [
            ("take-home", TAKE_HOME, "coding-onsite"),
            ("team-match", PREP, "offer-negotiation"),
        ] {
            let items: String = prep
                .iter()
                .enumerate()
                .map(|(i, text)| {
                    format!(
                        "    {{\n      \"id\": \"{step}:prep{}\",\n      \"text\": \"{text}\",\n      \"weight\": 1,\n      \"step\": \"{step}\",\n      \"auto\": false,\n      \"action\": \"{text}\",\n      \"done\": false\n    }},\n",
                        i + 1
                    )
                })
                    .collect();
            let items = careerbrew_policy::redact(&items, &terms);
            let next = &format!("    {{\n      \"id\": \"{following}:prep1\"");
            got.stdout = once(&got.stdout, next, &format!("{items}{next}"));
        }
    } else {
        got.stdout = once(
            &got.stdout,
            &format!("; {now} gap(s)"),
            &format!("; {} gap(s)", now + 4),
        );
    }
}

/// The refusal of an unknown answer lists every valid one.
#[allow(dead_code)]
pub fn prep_answers(got: &mut Observed) {
    got.stdout = once(
        &got.stdout,
        "coding-onsite:prep1, ",
        "take-home:prep1, take-home:prep2, coding-onsite:prep1, ",
    );
    let next = "offer-negotiation:prep1, ";
    let added = format!("team-match:prep1, team-match:prep2, {next}");
    got.stdout = once(&got.stdout, next, &added);
}
