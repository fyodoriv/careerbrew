//! Public facts for the private LinkedIn proof pack.

use super::{clean, no_numbers, number, prefix, private_terms, rank, rank_of, ticket, LIMIT};
use crate::{evidence, py, py_str, read_yaml, text_of, truthy, Error, Result};
use careerbrew_policy::{allow, canary, scrub, Rules};
use careerbrew_setup::redaction::{installed, plugin_resources, profile};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

pub struct Row {
    pub text: String,
    pub why: String,
    pub links: Vec<String>,
    pub held_links: usize,
    pub tickets: usize,
    pub metric: String,
    pub plugin: bool,
    pub day: String,
}

pub struct Pack {
    pub rows: Vec<Row>,
    pub skipped: usize,
    pub plugins: usize,
    pub headline: String,
    pub about: String,
    pub bullets: Vec<String>,
}

pub fn build(repo: &Path, role: &str, since: Option<&str>, public_metrics: bool) -> Result<Pack> {
    let root = crate::root()?;
    let terms = private_terms()?;
    let (profile, _) =
        profile(&root).ok_or_else(|| Error::value("could not read the public proof profile"))?;
    let words = |key: &str| {
        profile
            .get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|word| py::lower(word.trim()))
            .filter(|word| !word.is_empty())
            .collect::<BTreeSet<_>>()
    };
    let public_repos = words("public_repos");
    let approved = words("approved_words");
    let mut items = evidence::load()?;
    items.retain(|item| {
        !matches!(item["kind"].as_str(), Some("slack" | "zoom")) && !truthy(item.get("personal"))
    });
    let (extra, skipped) = plugin_proofs(repo)?;
    let plugins = extra
        .iter()
        .filter_map(|item| item["origin"].as_str())
        .collect::<BTreeSet<_>>()
        .len();
    items.extend(extra);
    if let Some(since) = since {
        items.retain(|item| item["at"].as_str().unwrap_or("") >= since);
    }
    let repos = items
        .iter()
        .filter_map(|item| item["repo"].as_str())
        .filter(|repo| !repo.is_empty())
        .map(|repo| repo.rsplit('/').next().unwrap_or(repo).to_owned())
        .filter(|repo| {
            !public_repos
                .iter()
                .any(|public| public.rsplit('/').next() == Some(repo.as_str()))
        })
        .collect::<BTreeSet<_>>();
    items.sort_by_key(|item| std::cmp::Reverse(text_of(item.get("at"))));
    items.sort_by_key(|item| rank(item).0);
    let mut rows = Vec::new();
    let mut scan = Vec::new();
    // Every accomplishment: the page has no length limit, and an agent gets
    // counts only. The LinkedIn suggestions below keep their own limits.
    for item in &items {
        let title = text_of(item.get("title"));
        let base = if truthy(item.get("impact")) {
            format!("{title}: {}", py_str(item.get("impact")))
        } else {
            title.clone()
        };
        let text = clean(&base, &repos, &terms, public_metrics)?;
        let bare = prefix().sub(&ticket().sub(&base, ""), "");
        let said = if public_metrics {
            bare
        } else {
            no_numbers(&bare)
        };
        let gutted = py::len(&text) < 12 || py::len(&text) * 2 < py::len(&said);
        let suspects = allow::public_suspects(&text)
            .into_iter()
            .filter(|word| {
                !approved.contains(&py::lower(word)) && canary::find_leaks(word, &terms).is_empty()
            })
            .collect::<Vec<_>>();
        let safe = safe(&text, &terms);
        let (text, why) = if !gutted && suspects.is_empty() && safe {
            (text, String::new())
        } else {
            let why = if !suspects.is_empty() {
                scan.extend(suspects.iter().cloned());
                format!("unusual word: {}", suspects.join(", "))
            } else if gutted {
                "mostly internal names or ids".to_owned()
            } else if !safe {
                "has a sensitive term, ticket key, link or personal detail".to_owned()
            } else {
                "too short after the filter".to_owned()
            };
            (String::new(), why)
        };
        let mut links = Vec::new();
        let mut held_links = 0;
        let links_in = item
            .get("url")
            .and_then(Value::as_str)
            .map(|url| (url, false))
            .into_iter()
            .chain(
                item["links"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|link| {
                        link.as_str()
                            .map(|url| (url, false))
                            .or_else(|| Some((link["url"].as_str()?, link["public"] == true)))
                    }),
            );
        for (url, marked) in links_in {
            match public_link(url, marked, &public_repos, &terms) {
                Some(link) => links.push(link),
                None => held_links += 1,
            }
        }
        let mut tickets = ticket()
            .find_iter(&title)
            .into_iter()
            .map(|(value, _)| value.trim_matches([':', ' ']).to_owned())
            .collect::<BTreeSet<_>>();
        if truthy(item.get("ticket")) {
            tickets.insert(py_str(item.get("ticket")).trim().to_owned());
        }
        let metric = if public_metrics {
            metric(item, &terms)?
        } else {
            String::new()
        };
        let day = text_of(item.get("at"));
        let day = day
            .get(..10)
            .filter(|day| chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").is_ok())
            .unwrap_or("")
            .to_owned();
        scan.extend([text.clone(), metric.clone(), day.clone()]);
        scan.extend(links.iter().cloned());
        scan.extend(tags(item).map(str::to_owned));
        rows.push(Row {
            text,
            why,
            links,
            held_links,
            tickets: tickets.len(),
            metric,
            plugin: item["origin"]
                .as_str()
                .is_some_and(|source| source.starts_with("plugin:")),
            day,
        });
    }
    let role = scrub_text(role, &terms)?;
    let role = if public_metrics {
        role
    } else {
        no_numbers(&role)
    };
    let role = if safe(&role, &terms) {
        role
    } else {
        String::new()
    };
    let tags = items.iter().flat_map(tags).collect::<BTreeSet<_>>();
    let mut tags = tags.into_iter().collect::<Vec<_>>();
    tags.sort_by_key(|tag| -rank_of(tag));
    let focus = if tags.is_empty() {
        "delivery".to_owned()
    } else {
        tags.into_iter().take(3).collect::<Vec<_>>().join(", ")
    };
    let headline = format!(
        "{} | {focus}",
        if role.is_empty() {
            "Software engineer"
        } else {
            &role
        }
    );
    let prefix = if role.is_empty() {
        String::new()
    } else {
        format!("{}. ", role.trim_end_matches('.'))
    };
    let mut about = format!("{prefix}I focus on {focus}.");
    let numbered = rows
        .iter()
        .filter(|row| !row.text.is_empty() && !row.metric.is_empty())
        .take(2)
        .map(|row| row.text.as_str())
        .collect::<Vec<_>>();
    if !numbered.is_empty() {
        about.push_str(&format!(" Recent results: {}", numbered.join(" ")));
    }
    let headline = py::take(&headline, 220);
    let about = py::take(&about, LIMIT);
    let bullets = rows
        .iter()
        .filter(|row| !row.text.is_empty())
        .take(6)
        .map(|row| row.text.clone())
        .collect::<Vec<_>>();
    scan.extend([role, headline.clone(), about.clone()]);
    scan.extend(bullets.iter().cloned());
    final_check(&scan, &terms)?;
    Ok(Pack {
        rows,
        skipped,
        plugins,
        headline,
        about,
        bullets,
    })
}

/// The last gate: no page holds a sensitive term or a ticket key, whatever the
/// scrub and the filter before it let through.
fn final_check(scan: &[String], terms: &[String]) -> Result<()> {
    let text = scan.join("\n");
    let mut leaks = canary::find_leaks(&text, terms);
    if ticket().search(&py::Re::new(r"https://\S+", false).sub(&text, "")) {
        leaks.push("ticket-key".into());
    }
    if !leaks.is_empty() {
        return Err(Error::new(
            "PrivacyError",
            format!(
                "proof pack blocked: {} item(s) would be shown ({})",
                leaks.len(),
                leaks.join(", ")
            ),
        ));
    }
    Ok(())
}

fn plugin_proofs(repo: &Path) -> Result<(Vec<Value>, usize)> {
    let installed = installed().ok_or_else(|| Error::value("could not read installed plugins"))?;
    let mut files = Vec::new();
    let base = repo.join("knowledge/proofs");
    if base.is_dir() {
        for file in std::fs::read_dir(base)? {
            let file = file?.path();
            if file.is_file() {
                files.push(("base".to_owned(), file));
            }
        }
        files.sort();
    }
    files.extend(
        plugin_resources(&installed, "proofs")
            .ok_or_else(|| Error::value("could not read plugin proof paths"))?,
    );
    let mut rows = Vec::new();
    let mut skipped = 0;
    for (origin, file) in files {
        let data = read_yaml(&file, Value::Null);
        let Some(items) = data
            .as_ref()
            .ok()
            .and_then(|value| value["proofs"].as_array())
        else {
            skipped += 1;
            continue;
        };
        for item in items {
            let Some(mut item) = item
                .as_object()
                .cloned()
                .filter(|row| row.get("title").is_some_and(Value::is_string))
            else {
                skipped += 1;
                continue;
            };
            if let Some(at) = item.get("at").filter(|value| !value.is_null()) {
                if !at.is_string() {
                    skipped += 1;
                    continue;
                }
            }
            if let Some(impact) = item.get("impact").filter(|value| !value.is_null()) {
                if !impact.is_number() && !impact.is_string() {
                    skipped += 1;
                    continue;
                }
                item.insert("impact".into(), Value::String(py_str(Some(impact))));
            }
            let tags = match item.get("tags") {
                None | Some(Value::Null) => Vec::new(),
                Some(Value::String(tag)) => vec![Value::String(tag.clone())],
                Some(Value::Array(items)) => items
                    .iter()
                    .filter(|item| item.is_string())
                    .cloned()
                    .collect(),
                _ => {
                    skipped += 1;
                    continue;
                }
            };
            item.insert("tags".into(), Value::Array(tags));
            item.insert("origin".into(), Value::String(origin.clone()));
            rows.push(Value::Object(item));
        }
    }
    Ok((rows, skipped))
}

fn tags(item: &Value) -> impl Iterator<Item = &str> {
    item["tags"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|tag| rank_of(tag) > 0)
}

fn scrub_text(text: &str, terms: &[String]) -> Result<String> {
    scrub::scrub_public(&Rules::python(), text, terms, "an internal project")
        .map_err(super::privacy)
}

fn safe(text: &str, terms: &[String]) -> bool {
    !text.is_empty()
        && canary::find_leaks(text, terms).is_empty()
        && !ticket().search(text)
        && !scrub::PUBLIC_PATTERNS[..4]
            .iter()
            .any(|(pattern, insensitive)| py::Re::new(pattern, *insensitive).search(text))
}

fn metric(item: &Value, terms: &[String]) -> Result<String> {
    let metric = if truthy(item.get("metric")) {
        py_str(item.get("metric"))
    } else {
        let said = format!(
            "{} {}",
            text_of(item.get("title")),
            text_of(item.get("impact"))
        );
        number()
            .find_iter(&ticket().sub(&said, ""))
            .into_iter()
            .map(|(value, _)| value)
            .collect::<Vec<_>>()
            .join("; ")
    };
    let clean = scrub_text(&metric, terms)?;
    Ok(
        if number().search(&clean) && canary::find_leaks(&clean, terms).is_empty() {
            clean
        } else {
            String::new()
        },
    )
}

/// The part of a link that the page may show, or `None` to hold it back.
/// A query or a fragment can carry a token, so both are cut off (#793).
/// `parse_url` refuses login details, and the leak check reads the whole link.
fn public_link(
    url: &str,
    marked: bool,
    repos: &BTreeSet<String>,
    terms: &[String],
) -> Option<String> {
    let parsed = careerbrew_sources::http::parse_url(url).ok()?;
    if parsed.scheme != "https" || !matches!(parsed.host.as_str(), "github.com" | "gitlab.com") {
        return None;
    }
    let mut path = parsed
        .path
        .split('?')
        .next()
        .unwrap_or("")
        .split('/')
        .filter(|part| !part.is_empty());
    let (owner, repo) = (path.next()?, path.next()?);
    ((marked || repos.contains(&py::lower(&format!("{owner}/{repo}"))))
        && canary::find_leaks(url, terms).is_empty())
    .then(|| url.split(['?', '#']).next().unwrap_or(url).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_final_leak_check_blocks_text_that_skipped_the_scrub() {
        let terms = ["zephyrnightingale".to_owned()];
        for text in ["Shipped the zephyrnightingale rollout", "Closed PROJ-77"] {
            let scan = [text.to_owned()];
            let error = final_check(&scan, &terms).unwrap_err();
            assert_eq!(error.class, "PrivacyError");
            assert!(error.message.starts_with("proof pack blocked"), "{error:?}");
            assert!(!error.message.contains("zephyr"), "{error:?}");
        }
        let clean = ["Cut parser latency 40%".to_owned()];
        assert!(final_check(&clean, &terms).is_ok());
    }
}
