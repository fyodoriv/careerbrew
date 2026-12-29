//! Pure rust-18 helpers: tag rules, keyword patterns, ranking and the scrub.

use careerbrew_career::{evidence, linkedin, promo};
use serde_json::json;
use std::collections::BTreeSet;

#[test]
fn tags_read_the_commit_kind_and_signal_words() {
    assert_eq!(
        evidence::tags_for("perf(api): cut latency"),
        ["impact", "quality"]
    );
    assert_eq!(evidence::tags_for("Mentored a hire"), ["leadership"]);
    assert!(evidence::tags_for("").is_empty());
}

#[test]
fn a_star_keyword_matches_a_word_start_and_a_plain_one_the_whole_word() {
    let comp = |k: &str| json!({"id": "c", "signals": {"keywords": [k]}});
    let item = |t: &str| json!({"title": t, "tags": []});
    assert!(promo::matches(&item("Migrating jobs"), &comp("migrat*")));
    assert!(!promo::matches(&item("remigrate"), &comp("migrat*")));
    assert!(!promo::matches(&item("shipped"), &comp("ship")));
    assert!(promo::matches(
        &json!({"title": "x", "tags": ["dim:c"]}),
        &comp("none")
    ));
}

#[test]
fn the_clean_drops_tickets_prefixes_repos_and_optional_numbers() {
    let repos: BTreeSet<String> = ["shopfront".to_owned()].into();
    let kept = linkedin::clean(
        "feat: add the shopfront export 2x faster",
        &repos,
        &[],
        true,
    )
    .unwrap();
    assert_eq!(kept, "Added an internal service export 2x faster.");
    let qualitative = linkedin::clean("cut $1.5m cost", &repos, &[], false).unwrap();
    assert_eq!(qualitative, "Cut cost.");
    // #787: `public_metrics: false` removes every digit and number word.
    for (title, want) in [
        (
            "Grew checkout revenue to 1.2 million dollars a quarter.",
            "Grew checkout revenue.",
        ),
        (
            "Scaled the queue to 50000 requests per second.",
            "Scaled the queue.",
        ),
        (
            "Onboarded 300 enterprise customers.",
            "Onboarded enterprise customers.",
        ),
        ("Cut build time from 40 to 12 minutes", "Cut build time."),
        (
            "Scaled checkout to 50000 orders per hour: revenue up 25%",
            "Scaled checkout.",
        ),
        (
            "feat: add the shopfront export 2x faster",
            "Added an internal service export faster.",
        ),
        (
            "Mentored four engineers to promotion",
            "Mentored engineers to promotion.",
        ),
        (
            "Led one of the largest migrations",
            "Led the largest migrations.",
        ),
        ("Built one-click deploys", "Built one-click deploys."),
        (
            "Built one-click team invites",
            "Built one-click team invites.",
        ),
        ("Led a five-designer team", "Led team."),
        ("Led a twenty-analyst squad", "Led squad."),
        ("Led a 21-person team", "Led a team."),
        ("Led an eight-member team", "Led team."),
        ("Led a ten-engineer team", "Led team."),
        ("Led a six-strong team", "Led team."),
        ("Led a dozen-developer team", "Led team."),
        ("Led a hundred-researchers team", "Led team."),
        ("Led a five-dev team", "Led a five-dev team."),
        ("Led a ten-man team", "Led a ten-man team."),
        ("Led a five-people team", "Led team."),
        ("Led a two-pizza team", "Led a two-pizza team."),
        ("Led a one-person team", "Led a one-person team."),
        // Intentional difference from Python (#3266): hide tens just like smaller headcounts.
        ("Led a thirty-designer team", "Led team."),
        ("Led a team of twenty-one", "Led a team."),
        (
            "Grew revenue 25% year over year",
            "Grew revenue year over year.",
        ),
    ] {
        assert_eq!(
            linkedin::clean(title, &repos, &[], false).unwrap(),
            want,
            "{title}"
        );
    }
    assert_eq!(linkedin::clean("fix: ", &repos, &[], true).unwrap(), "");
}

#[test]
fn impact_and_numbers_rank_first() {
    let plain = linkedin::rank(&json!({"title": "x", "tags": ["quality"], "at": "a"}));
    let strong =
        linkedin::rank(&json!({"title": "cut 40%", "impact": "y", "tags": ["impact"], "at": "b"}));
    assert_eq!(plain, (-2, 0, "a".to_owned()));
    assert_eq!(strong, (-10, 0, "b".to_owned()));
}

#[test]
fn the_role_keeps_its_words_and_still_scrubs() {
    for role in [
        "Lead Engineer, Platform",
        "Support Engineer",
        "Design Lead, Payments",
    ] {
        assert_eq!(linkedin::role(role, &[], true).unwrap(), role);
    }
    let terms = vec!["Zorblax".to_owned()];
    assert_eq!(
        linkedin::role("Lead Engineer, Zorblax", &terms, true).unwrap(),
        "Lead Engineer, an internal project"
    );
    assert_eq!(
        linkedin::role("Lead Engineer, 3rd Platform", &[], false).unwrap(),
        "Lead Engineer"
    );
}

#[test]
fn a_ladder_with_a_missing_expectation_is_refused() {
    let ladder = json!({"id": "x", "levels": ["a"], "competencies": [
        {"id": "c", "name": "C", "weight": 1, "signals": {}, "expect": {}}]});
    let error = promo::validate_ladder(&ladder).unwrap_err();
    assert_eq!(error.class, "LadderError");
    assert!(error.message.contains("no expectation for levels"));
}
