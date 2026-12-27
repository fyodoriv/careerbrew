//! Source changes mark prep stale for the companies that cite the source.
mod port_home;

use port_home::Home;
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path};

#[test]
fn source_changes_name_companies_that_cite_the_page() {
    const NOW: &str = "2026-11-30T09:00:00";
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
    let knowledge = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../knowledge/companies");
    let read = |file| {
        careerbrew_setup::value::yaml_read(&std::fs::read_to_string(knowledge.join(file)).unwrap())
            .unwrap()
    };
    let stripe = read("stripe.yaml");
    let amazon = read("amazon.yaml");
    let mut cited = vec![(stripe["sources"][0].as_str().unwrap(), "Stripe")];
    let policy = &amazon["remote_policy"];
    for section in std::iter::once(policy).chain(amazon["company_tips"].as_array().unwrap()) {
        for id in section["sources"].as_array().unwrap() {
            cited.push((id.as_str().unwrap(), "Amazon"));
        }
    }
    home.ok(NOW, &["changes"]);
    let path = "changes/snapshot.json";
    let mut snapshot: Value = serde_json::from_str(&home.read(path)).unwrap();
    let pages: BTreeMap<_, _> = cited
        .iter()
        .map(|&(id, _)| (id, "0000000000000000"))
        .collect();
    snapshot["pages"] = json!(pages);
    home.write(path, &snapshot.to_string());
    let output = home.ok(NOW, &["changes", "--fetch"]);
    for (id, company) in cited {
        let prefix = format!("removed: page {id} -> ");
        let line = output
            .lines()
            .find(|line| line.starts_with(&prefix))
            .unwrap_or_else(|| panic!("{prefix}: {output}"));
        let (_, names) = line.split_once("prep marked stale for ").unwrap();
        let (names, _) = names.split_once(';').unwrap();
        assert!(names.split(", ").any(|name| name == company), "{line}");
    }
}
