//! Board cells from the cached GitHub repository response.
use super::{fact, number};
use crate::json::{self, J};
use careerbrew_projects::python_round;
use serde_json::Value;
use std::collections::BTreeSet;

pub(super) struct Repo<'a> {
    pub slug: Option<&'a str>,
    pub why: &'a str,
    pub task_count: Option<i64>,
}

pub(super) struct Facts {
    pub public: bool,
    pub license: Option<String>,
    pub ci_status: &'static str,
    pub rust: bool,
    pub open_source: J,
    pub ci: J,
    pub language: J,
    pub stars: J,
    pub open_prs: J,
    pub outside_authors: J,
    pub release: J,
}

impl Facts {
    pub(super) fn read(data: &Value) -> Option<Self> {
        let visibility = data["visibility"].as_str().unwrap_or_default();
        let public = visibility == "PUBLIC";
        let open_source = fact(
            J::Bool(public),
            "gh",
            "",
            vec![("visibility", json::s(visibility.to_lowercase()))],
        );
        let license = data["licenseInfo"]["spdxId"]
            .as_str()
            .filter(|name| !name.is_empty() && *name != "NOASSERTION")
            .map(str::to_owned);
        let workflows: i64 = data["workflows"]["entries"]
            .as_array()
            .map_or(0, Vec::len)
            .try_into()
            .ok()?;
        let branch = &data["defaultBranchRef"];
        let ci_status = if workflows == 0 {
            "no checks"
        } else {
            match branch["target"]["statusCheckRollup"]["state"].as_str() {
                Some("SUCCESS") => "green",
                Some("FAILURE" | "ERROR") => "red",
                Some("PENDING" | "EXPECTED") => "running",
                _ => "no checks",
            }
        };
        let plan = match (workflows, public) {
            (0, _) => "none",
            (_, true) => "free (public repo)",
            (_, false) => "plan minutes (private repo)",
        };
        let ci = fact(
            json::s(plan),
            "gh",
            "",
            vec![
                ("status", json::s(ci_status)),
                ("workflows", J::Int(workflows)),
                (
                    "branch",
                    json::s(branch["name"].as_str().unwrap_or_default()),
                ),
            ],
        );
        let languages = &data["languages"];
        let edges = languages["edges"].as_array().map_or(&[][..], Vec::as_slice);
        let rust_size: u64 = edges
            .iter()
            .filter(|edge| edge["node"]["name"] == "Rust")
            .try_fold(0_u64, |sum, edge| sum.checked_add(edge["size"].as_u64()?))?;
        let total_size = languages["totalSize"].as_u64().unwrap_or_default();
        let rust = rust_size > 0;
        let share = if total_size > 0 {
            number(python_round(
                100.0 * rust_size as f64 / total_size as f64,
                1,
            ))?
        } else {
            J::Null
        };
        let language = fact(J::Bool(rust), "gh", "", vec![("share_pct", share)]);
        let owner = data["owner"]["login"].as_str().unwrap_or_default();
        let authors = data["issues"]["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|node| node["author"]["login"].as_str())
            .filter(|login| !login.is_empty() && *login != owner)
            .collect::<BTreeSet<_>>();
        let outside_authors = fact(
            J::Int(authors.len().try_into().ok()?),
            "gh",
            "",
            vec![("of_recent", J::Int(50))],
        );
        let count = |value: &Value| fact(value.as_i64().map_or(J::Null, J::Int), "gh", "", vec![]);
        let release = fact(
            data["latestRelease"]["tagName"]
                .as_str()
                .map_or(J::Null, json::s),
            "gh",
            "no release yet",
            vec![(
                "at",
                json::s(
                    data["latestRelease"]["publishedAt"]
                        .as_str()
                        .unwrap_or_default(),
                ),
            )],
        );
        Some(Self {
            public,
            license,
            ci_status,
            rust,
            open_source,
            ci,
            language,
            stars: count(&data["stargazerCount"]),
            open_prs: count(&data["pullRequests"]["totalCount"]),
            outside_authors,
            release,
        })
    }
}
