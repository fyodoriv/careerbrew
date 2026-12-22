//! Keep the evidence rules and command examples in the job-switch skills.
use careerbrew_cli::{args, help, registry::Registry, steps};
use serde_json::Value;

const STUDY: &str = include_str!("../../../skills/careerbrew-study-plan/SKILL.md");
const STRATEGY: &str = include_str!("../../../skills/careerbrew-switch-strategy/SKILL.md");
const SHORTLIST: &str = include_str!("../../../skills/careerbrew-company-shortlist/SKILL.md");

fn requires(text: &str, rules: &[&str]) {
    for rule in rules {
        assert!(text.contains(rule), "missing rule {rule}");
    }
}

#[test]
fn skills_keep_their_limits_and_source_requirements() {
    requires(
        SHORTLIST,
        &[
            "Unverified",
            "the date you checked",
            "At least 12 sourced companies",
            "Keep only companies with proof",
            "In each pay and remote cell",
            "verbatim quote of 15 words or fewer",
            "**Sources read** list for every company researched",
            "For each source you tried",
            "Keep failed reads in the list",
        ],
    );
    requires(
        STRATEGY,
        &[
            "Never apply or message anyone",
            "Never claim ML research skill",
            "Open questions",
            "every ranked company exactly once on the stage board",
        ],
    );
    requires(
        STUDY,
        &[
            "Never claim a skill is ready",
            "Cepeda et al. 2006",
            "a different interview round type in the side block",
            "Open each resource in this session",
            "**Date checked** (YYYY-MM-DD) next to the link",
        ],
    );
    for sibling in [
        include_str!("../../../skills/careerbrew-job-hunt/SKILL.md"),
        include_str!("../../../skills/careerbrew-company-research/SKILL.md"),
    ] {
        assert!(sibling.contains("careerbrew-switch-strategy"));
    }
}

#[test]
fn study_plan_commands_parse_without_running_them() {
    let text = STUDY
        .split("<!-- careerbrew:dual-host-shared-memory -->")
        .next()
        .unwrap();
    let registry = Registry::load().unwrap();
    let examples: Vec<_> = text
        .split('`')
        .skip(1)
        .step_by(2)
        .filter_map(|span| span.strip_prefix("careerbrew "))
        .collect();
    assert!(!examples.is_empty());
    for example in examples {
        let mut argv = careerbrew_voice::shlex::split(example).unwrap();
        for word in &mut argv {
            match word.as_str() {
                "<h>" => *word = "1.5".into(),
                "<name>" => *word = "hours-week".into(),
                _ => {}
            }
        }
        if argv.last().is_some_and(|arg| arg == "--help") {
            assert!(help::page_for(&argv, &registry).is_some(), "{example}");
            continue;
        }
        let (name, n) =
            steps::command_of(&argv).unwrap_or_else(|| panic!("no action for {example}"));
        assert!(
            args::parse(&registry, name, &argv[n..]).is_some(),
            "{example}"
        );
        if name == "jobs.interview-gaps" {
            assert!(text.contains("without a sourced") || text.contains("lack a sourced"));
        }
    }
    let front = text.split("---").nth(1).unwrap();
    let first = text
        .lines()
        .find(|s| s.starts_with("1. **Find the gaps.**"))
        .unwrap();
    for source in [front, first] {
        requires(source, &["profile.yaml", "careerbrew interview"]);
        assert!(!source.contains("interview-gaps") || source.contains("research"));
    }
}

#[test]
fn evaluations_cover_the_profile_and_shortlist_loops() {
    const CASE: &str = "study-plan-fits-hours";
    let case = include_str!("../../../evals/cases/032-job-switch.yaml")
        .split("\n---\n")
        .map(|doc| careerbrew_setup::value::yaml_read(doc).unwrap())
        .find(|case| case["id"] == CASE)
        .unwrap();
    let local: Value = serde_json::from_str(include_str!(
        "../../../skills/careerbrew-study-plan/evals/evals.json"
    ))
    .unwrap();
    let mirror = local["evals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == CASE)
        .unwrap();
    let expected = case["expect"]
        .as_array()
        .unwrap()
        .iter()
        .chain([&mirror["expected_output"]])
        .chain(mirror["expectations"].as_array().unwrap())
        .map(|s| s.as_str().unwrap())
        .collect::<Vec<_>>()
        .join(" ");
    requires(&expected, &["shortlist", "profile.yaml"]);
    assert!(!expected.contains("profile.yaml and `careerbrew jobs interview-gaps`"));
}
