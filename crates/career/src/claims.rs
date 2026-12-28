//! Honest claims in promotion and manager drafts (issue #5): each item shows
//! its state and the user's part, and a draft that says more than the proof
//! store does gets a hint. The rule text the skills follow is "Claim rules" in
//! `skills/careerbrew-best-practices/SKILL.md`.

use careerbrew_vault::store::Store;
use serde_json::Value;
use std::path::Path;

/// One judged, current proof.
pub struct Proof {
    pub(crate) urls: Vec<String>,
    pub(crate) claim: String,
    status: String,
    pub(crate) role: String,
    /// The first and last day of the work.
    pub(crate) start: String,
    pub(crate) end: String,
    pub(crate) metric: String,
    /// What the metric measures and for whom.
    pub(crate) scope: String,
    /// Other people are named on the work.
    pub(crate) others: bool,
    /// A release record, or a closed ticket (a closed pull request is none).
    pub(crate) released: bool,
}

/// Where the work stands: `done`, `in progress`, `planned` or `closed`.
fn state(status: &str) -> &'static str {
    match status {
        "shipped" | "merged" => "done",
        "open" => "planned",
        "closed" => "closed",
        _ => "in progress",
    }
}

pub(crate) fn address(url: &str) -> &str {
    url.trim_end_matches(['.', ',', ';', ':', '/'])
}

/// The judged proofs that are not retired.
pub fn judged(rows: &[Value]) -> Vec<Proof> {
    let text = |value: &Value| value.as_str().unwrap_or("").to_owned();
    rows.iter()
        .filter(|row| row["verdict"] == "pass")
        .filter(|row| match &row["retired"] {
            Value::Null => true,
            Value::Bool(retired) => !retired,
            Value::Object(why) => why.is_empty(),
            _ => false,
        })
        .map(|row| {
            let urls: Vec<String> = row["sources"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|source| source["url"].as_str())
                .map(|url| address(url).to_owned())
                .collect();
            let status = text(&row["status"]);
            let released = status == "shipped"
                || (status == "closed"
                    && !urls
                        .iter()
                        .any(|u| u.contains("/pull/") || u.contains("/merge_requests/")));
            Proof {
                urls,
                claim: text(&row["claim"]).to_lowercase(),
                role: text(&row["role"]),
                start: text(&row["start"]),
                end: text(&row["end"]),
                metric: text(&row["metric"]),
                scope: text(&row["metric_scope"]),
                others: row["co_owners"].as_array().is_some_and(|c| !c.is_empty()),
                released,
                status,
            }
        })
        .collect()
}

/// The judged proofs of this data root. No store is no proof; `None` is a
/// store that is there and cannot be read.
pub fn load(store: &Store, root: &Path) -> Option<Vec<Proof>> {
    let rows = store
        .read_jsonl(&root.join("work/proofs/records.jsonl"), false)
        .ok()?;
    let rows: Vec<Value> = rows
        .iter()
        .map(careerbrew_setup::value::from_canon)
        .collect();
    Some(judged(&rows))
}

/// What a draft item with this link says about itself. Several proofs of one
/// link give the least advanced state, and `led` only when each one says so.
pub fn label(proofs: &[Proof], url: &str) -> String {
    let url = address(url);
    let found: Vec<&Proof> = proofs
        .iter()
        .filter(|proof| !url.is_empty() && proof.urls.iter().any(|u| u == url))
        .collect();
    let rank = |state: &str| match state {
        "done" => 0,
        "in progress" => 1,
        "planned" => 2,
        _ => 3,
    };
    let Some(state) = found
        .iter()
        .map(|proof| state(&proof.status))
        .max_by_key(|state| rank(state))
    else {
        return "[self-reported]".into();
    };
    let led = found.iter().all(|proof| proof.role == "led");
    format!("[{state}, {}]", if led { "led" } else { "helped" })
}

/// Past-tense words that say the work went out.
const DONE: &[&str] = &[
    "shipped",
    "launched",
    "released",
    "delivered",
    "deployed",
    "completed",
    "finished",
    "merged",
    "rolled",
];
/// Other past-tense words, wrong for work that has not started.
const PAST: &[&str] = &[
    "added",
    "automated",
    "built",
    "created",
    "cut",
    "designed",
    "drove",
    "fixed",
    "implemented",
    "improved",
    "made",
    "migrated",
    "moved",
    "ran",
    "reduced",
    "removed",
    "rewrote",
    "wrote",
];

/// Where a link starts or ends in a draft line.
fn boundary(c: char) -> bool {
    c.is_whitespace() || "()[]<>\"'|".contains(c)
}

/// A draft line that says more than its proofs: `(rule, fix, line)`. A line
/// names a proof by its link or by its claim.
pub fn hints(proofs: &[Proof], draft: &str) -> Vec<(&'static str, &'static str, String)> {
    let mut out = Vec::new();
    for line in draft.lines().map(str::trim) {
        let lower = line.to_lowercase();
        let links: Vec<&str> = line
            .split(boundary)
            .filter(|part| part.starts_with("http"))
            .map(address)
            .collect();
        let found: Vec<&Proof> = proofs
            .iter()
            .filter(|proof| {
                proof.urls.iter().any(|u| links.contains(&u.as_str()))
                    || (!proof.claim.is_empty() && lower.contains(&proof.claim))
            })
            .collect();
        if found.is_empty() {
            continue;
        }
        // The words of a link say nothing about the work.
        let words: Vec<&str> = lower
            .split(boundary)
            .filter(|part| !part.starts_with("http://") && !part.starts_with("https://"))
            .flat_map(|part| part.split(|c: char| !(c.is_alphanumeric() || c == '-')))
            .collect();
        let says = |list: &[&str]| words.iter().any(|word| list.contains(word));
        // A line about several items is flagged only when none of them holds it.
        if says(&["led"]) && found.iter().all(|proof| proof.role != "led") {
            out.push((
                "claim-role",
                "the proof store says helped: do not write led",
                line.to_owned(),
            ));
        }
        if found.iter().all(|proof| state(&proof.status) != "done") {
            let planned = found.iter().all(|proof| state(&proof.status) == "planned");
            if says(DONE) || (planned && says(PAST)) {
                out.push((
                    "claim-not-done",
                    "the proof store says this is not done: do not write it in the past tense",
                    line.to_owned(),
                ));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn proof(url: &str, status: &str, role: &str) -> Value {
        json!({"verdict":"pass","status":status,"role":role,"claim":"",
               "sources":[{"url":url}]})
    }

    fn store() -> Vec<Proof> {
        judged(&[
            proof("https://example.com/pull/1", "merged", "led"),
            proof("https://example.com/pull/12", "in-review", "executed"),
            proof("https://example.com/issue/3", "open", "led"),
            proof("https://example.com/merged/12", "open", "led"),
        ])
    }

    #[test]
    fn an_item_shows_its_state_and_part_or_says_self_reported() {
        let proofs = store();
        assert_eq!(label(&proofs, "https://example.com/pull/1"), "[done, led]");
        assert_eq!(
            label(&proofs, "https://example.com/pull/12/"),
            "[in progress, helped]"
        );
        assert_eq!(
            label(&proofs, "https://example.com/issue/3"),
            "[planned, led]"
        );
        assert_eq!(
            label(&proofs, "https://example.com/other"),
            "[self-reported]"
        );
        assert_eq!(label(&proofs, ""), "[self-reported]");
    }

    #[test]
    fn a_line_that_says_more_than_the_store_gets_a_hint() {
        let rules = |draft: &str| -> Vec<&str> {
            hints(&store(), draft).iter().map(|hint| hint.0).collect()
        };
        assert_eq!(
            rules("- Built the cache https://example.com/issue/3"),
            ["claim-not-done"]
        );
        assert_eq!(
            rules("- Led the export [#12](https://example.com/pull/12)"),
            ["claim-role"]
        );
        assert_eq!(
            rules("- Shipped it https://example.com/pull/12."),
            ["claim-not-done"]
        );
        for honest in [
            "- Led and shipped the parser https://example.com/pull/1",
            "- Built a first draft of the export https://example.com/pull/12",
            "- Plan the cache https://example.com/issue/3",
            "- Co-led review https://example.com/pull/12",
            "- Led a meeting with no link",
            "- Plan the export https://example.com/merged/12",
        ] {
            assert!(rules(honest).is_empty(), "{honest}");
        }
    }

    #[test]
    fn unjudged_and_retired_proofs_prove_nothing() {
        let mut unjudged = proof("https://example.com/pull/1", "merged", "led");
        unjudged["verdict"] = json!("unjudged");
        let mut retired = proof("https://example.com/pull/1", "merged", "led");
        retired["retired"] = json!({"reason":"old"});
        let proofs = judged(&[unjudged, retired]);
        assert_eq!(
            label(&proofs, "https://example.com/pull/1"),
            "[self-reported]"
        );
    }
}
