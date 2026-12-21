//! Render the pinned manifest from a saved tree, sidebar and page headers.
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
const SOURCE: &str = "https://github.com/yangshun/tech-interview-handbook";
const SITE: &str = "https://www.techinterviewhandbook.org";
const WEB: &str = "apps/website/";
const DOCS: &str = "apps/website/contents/";
const BLOG: &str = "apps/website/blog/";

#[derive(Deserialize)]
pub(super) struct Snapshot {
    pub(super) revision: String,
    pub(super) tree: Vec<Node>,
    pub(super) truncated: bool,
    pub(super) sidebar: String,
    pub(super) pages: BTreeMap<String, String>,
}
#[derive(Deserialize)]
pub(super) struct Node {
    pub(super) path: String,
    sha: String,
    pub(super) r#type: String,
}
#[derive(Serialize)]
struct Manifest {
    source: &'static str,
    revision: String,
    license: &'static str,
    scope: &'static str,
    generated_by: &'static str,
    count: usize,
    items: Vec<Page>,
}
#[derive(Serialize)]
struct Page {
    id: String,
    path: String,
    blob: String,
    kind: &'static str,
    github_url: String,
    site_url: Option<String>,
    in_sidebar: bool,
}

pub(super) fn kind(path: &str) -> &'static str {
    if let Some(rel) = path.strip_prefix(DOCS) {
        if rel.split('/').any(|part| part.starts_with('_')) {
            "partial"
        } else {
            "guide"
        }
    } else if path.starts_with(BLOG) {
        "blog"
    } else if path.starts_with("apps/website/experimental/") {
        "draft"
    } else if path.starts_with("apps/website/src/")
        || matches!(
            path.rsplit('/').next(),
            Some("AGENTS.md" | "README.md" | "CODE_OF_CONDUCT.md" | "CONTRIBUTING.md")
        )
    {
        "meta"
    } else {
        "other"
    }
}

fn routes(header: &str, stem: &str, sidebar: &str, date: &Regex) -> (Option<String>, bool) {
    let mut fields = BTreeMap::new();
    if let Some((front, _)) = header
        .strip_prefix("---\n")
        .and_then(|s| s.split_once("\n---"))
    {
        for (key, value) in front.lines().filter_map(|line| line.split_once(':')) {
            fields.insert(key.trim(), value.trim().trim_matches(['\'', '"']));
        }
    }
    let slug = fields.get("slug").copied().filter(|s| !s.is_empty());
    if let Some(blog) = stem.strip_prefix(BLOG) {
        let url = match slug {
            Some(s) => Some(format!("{SITE}/blog/{}/", s.trim_matches('/'))),
            None => date
                .captures(blog)
                .map(|c| format!("{SITE}/blog/{}/{}/{}/{}/", &c[1], &c[2], &c[3], &c[4])),
        };
        return (url, false);
    }
    let relative = stem.strip_prefix(DOCS).unwrap();
    let folder = &relative[..relative.rfind('/').map_or(0, |idx| idx + 1)];
    let id = fields
        .get("id")
        .map_or_else(|| relative.to_owned(), |id| format!("{folder}{id}"));
    let listed = ['\'', '"']
        .into_iter()
        .any(|q| sidebar.contains(&format!("{q}{id}{q}")));
    let route = match slug {
        Some(s) if s.starts_with('/') => s.to_owned(),
        Some(s) => format!("/{folder}{s}"),
        None => format!("/{id}"),
    };
    (
        Some(format!("{SITE}{}/", route.trim_end_matches('/'))),
        listed,
    )
}

pub(super) fn render() -> Result<String, String> {
    let input: Snapshot = serde_json::from_reader(std::io::stdin().lock())
        .map_err(|_| "invalid handbook snapshot")?;
    build(input).map(|(text, _)| text)
}

pub(super) fn build(input: Snapshot) -> Result<(String, usize), String> {
    let rev = input.revision;
    if !super::revision(&rev) {
        return Err("gen-handbook-manifest: --ref must be a full 40-character commit id".into());
    }
    if input.truncated {
        return Err("gen-handbook-manifest: the tree listing is truncated; cannot build a complete manifest".into());
    }
    let mut items = vec![];
    let mut ids = BTreeSet::new();
    let date = Regex::new(r"^(\d{4})-(\d{2})-(\d{2})-(.+)$").unwrap();
    let separators = Regex::new("[^a-z0-9]+").unwrap();
    for node in input.tree {
        let path = node.path;
        let Some(stem) = path
            .strip_suffix(".md")
            .or_else(|| path.strip_suffix(".mdx"))
        else {
            continue;
        };
        if node.r#type != "blob" || path.contains("node_modules/") {
            continue;
        }
        let name = stem
            .strip_prefix(DOCS)
            .or_else(|| stem.strip_prefix(WEB).filter(|s| s.contains('/')))
            .unwrap_or(stem);
        let id = format!(
            "tih-{}",
            separators
                .replace_all(&name.to_lowercase(), "-")
                .trim_matches('-')
        );
        if !ids.insert(id.clone()) {
            return Err("gen-handbook-manifest: two paths map to one id; change item_id".into());
        }
        let kind = kind(&path);
        let (site_url, in_sidebar) = if matches!(kind, "guide" | "blog") {
            let page = input.pages.get(&path).ok_or("missing page in snapshot")?;
            routes(page, stem, &input.sidebar, &date)
        } else {
            (None, false)
        };
        let github_url = format!("{SOURCE}/blob/{rev}/{path}");
        items.push(Page {
            id,
            path,
            blob: node.sha,
            kind,
            github_url,
            site_url,
            in_sidebar,
        });
    }
    items.sort_by(|a, b| a.path.cmp(&b.path));
    let count = items.len();
    serde_json::to_string_pretty(&Manifest {
        source: SOURCE,
        revision: rev,
        license: "MIT (repository LICENSE at this revision)",
        scope: "every .md and .mdx file in the repository tree at the revision",
        generated_by: "cargo xtask handbook generate",
        count,
        items,
    })
    .map(|text| (text, count))
    .map_err(|e| e.to_string())
}
