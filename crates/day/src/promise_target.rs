//! PM bullet identity and project lookup for one sent update.
use crate::{text, truthy};
use careerbrew_projects::{project_priority, promises::name_for, ProjectError, Result};
use careerbrew_vault::{canon::Canon, helpers::digest};
use regex::Regex;
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::Path, sync::LazyLock};

static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)https?://[^\s<>]+").unwrap());

fn fold(s: &str) -> String {
    icu_casemap::CaseMapper::new().fold_string(s).into_owned()
}

// Parsing as a browser URL would collapse path segments and empty delimiters.
#[derive(PartialEq)]
struct Target<'a> {
    scheme: String,
    authority: String,
    path: &'a str,
    query: Option<&'a str>,
    fragment: Option<&'a str>,
}

impl<'a> Target<'a> {
    fn parse(link: &'a str) -> Option<Self> {
        let (scheme, rest) = link.split_once("://")?;
        let (rest, fragment) = rest
            .split_once('#')
            .map_or((rest, None), |(s, v)| (s, Some(v)));
        let (rest, query) = rest
            .split_once('?')
            .map_or((rest, None), |(s, v)| (s, Some(v)));
        let (raw, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        let (user, host) = raw.split_at(raw.rfind('@').map_or(0, |i| i + 1));
        let end = if let Some(literal) = host.strip_prefix('[') {
            let (addr, port) = literal.split_once(']')?;
            if !port.is_empty() && !port.starts_with(':') {
                return None;
            }
            let ip = addr.split('%').next()?;
            ip.parse::<std::net::Ipv6Addr>().ok()?;
            ip.len() + 1
        } else {
            if host.contains(['[', ']']) {
                return None;
            }
            host.find(':').unwrap_or(host.len())
        };
        let authority = format!("{user}{}{}", host[..end].to_lowercase(), &host[end..]);
        Some(Self {
            scheme: scheme.to_ascii_lowercase(),
            authority,
            path,
            query,
            fragment,
        })
    }

    fn key(&self) -> Value {
        json!([
            self.scheme,
            self.authority,
            self.path,
            self.query.unwrap_or_default(),
            self.fragment.unwrap_or_default(),
            self.query.is_some(),
            self.fragment.is_some()
        ])
    }

    fn origin(&self) -> Option<String> {
        let raw = self.authority.as_str();
        if raw.is_empty() || raw.starts_with(':') || raw.contains('@') {
            return None;
        }
        let port = match self.scheme.as_str() {
            "https" => ":443",
            "http" => ":80",
            _ => return None,
        };
        if let Some((_, suffix)) = raw.rsplit_once(':') {
            if !suffix.ends_with(']') && !suffix.is_empty() {
                suffix.parse::<u16>().ok()?;
            }
        }
        Some(format!(
            "{}://{}",
            self.scheme,
            raw.strip_suffix(port).unwrap_or(raw)
        ))
    }
}

fn key(title: &str) -> (bool, String) {
    let mut parts = Vec::new();
    let mut last = 0;
    for link in LINK.find_iter(title) {
        parts.push(json!(fold(&title[last..link.start()])));
        parts.push(
            Target::parse(link.as_str())
                .map_or_else(|| json!(["invalid-url", link.as_str()]), |url| url.key()),
        );
        last = link.end();
    }
    if parts.is_empty() {
        return (false, fold(title));
    }
    parts.push(json!(fold(&title[last..])));
    (
        true,
        format!(
            "url-v2:{}",
            careerbrew_vault::data::ascii_json(&Value::Array(parts))
        ),
    )
}

pub(super) fn identity(title: &str) -> Result<String> {
    let (linked, key) = key(title);
    Ok(digest(&[Canon::Bool(linked), Canon::Str(key)])?)
}

pub(super) fn promise_name(every: &Value, day: &str, title: &str, id: &str) -> Result<String> {
    let (linked, value) = key(title);
    let kind = if linked { "url" } else { "prose" };
    let legacy = name_for(&format!("pm-update:{day}:{}", fold(title)));
    let typed = name_for(&format!("pm-update:{kind}-v3:{day}:{value}"));
    let previous = name_for(&format!("pm-update:{kind}:{day}:{value}"));
    let v2 = name_for(&format!("pm-update:{day}:{value}"));
    for name in [&typed, &previous, &legacy]
        .into_iter()
        .chain(linked.then_some(&v2))
    {
        let row = &every[name];
        let p = &row["promise"];
        if p["source"] != "pm-update" || p["pm_day"] != day {
            continue;
        }
        if p["identity_digest"] == id {
            return Ok(name.clone());
        }
        let stored = row["title"].as_str().unwrap_or_default();
        if !p["identity_digest"].is_null() || LINK.is_match(stored) != linked {
            continue;
        }
        let old = key(stored);
        if old.1 == value
            || (linked
                && name == &v2
                && title.chars().count() > 200
                && old == key(crate::strip(&careerbrew_projects::chars(title, 200))))
        {
            return Ok(name.clone());
        }
    }
    if !linked && every.get(&legacy).is_none() {
        Ok(legacy)
    } else if every.get(&typed).is_none() {
        Ok(typed)
    } else {
        Err(ProjectError::project("a PM promise id belongs to another identity; preserve it and repair the promise identity"))
    }
}

fn origins(sources: &[Value]) -> BTreeSet<String> {
    let mut origins = BTreeSet::new();
    for cfg in sources.iter().filter(|s| s["kind"] == "github") {
        let api = cfg["api"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("https://api.github.com");
        let Some(origin) = Target::parse(api).and_then(|url| url.origin()) else {
            return BTreeSet::new();
        };
        let origin = match origin.strip_suffix("://api.github.com") {
            Some(scheme) => format!("{scheme}://github.com"),
            None => origin,
        };
        origins.insert(origin);
    }
    match origins.len() {
        0 => ["https://github.com".into(), "http://github.com".into()].into(),
        1 => origins,
        _ => BTreeSet::new(),
    }
}

fn matches_source(target: &Target, source: &Value, repo: &str) -> bool {
    static TICKET: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"/browse/([A-Z][A-Z0-9]+-\d+)").unwrap());
    static DOC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/d/([\w-]+)").unwrap());
    static CHAT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/archives/(\w+)").unwrap());
    let expected = source["ref"].as_str().unwrap_or_default();
    let kind = source["kind"].as_str().unwrap_or_default();
    if kind == "url" {
        return Target::parse(expected).as_ref() == Some(target);
    }
    if kind == "repo" {
        return !repo.is_empty() && fold(repo) == fold(expected);
    }
    if target.path.starts_with("/pages/") {
        return false;
    }
    if let Some(ticket) = TICKET.captures(target.path) {
        return kind == "tracker" && fold(&ticket[1]) == fold(expected);
    }
    let host = target
        .authority
        .rsplit('@')
        .next()
        .unwrap_or_default()
        .split(':')
        .next()
        .unwrap_or_default();
    match kind {
        "doc" if host == "docs.google.com" => {
            DOC.captures(target.path).is_some_and(|c| &c[1] == expected)
        }
        "chat" if host.ends_with("slack.com") => CHAT
            .captures(target.path)
            .is_some_and(|c| fold(&c[1]) == fold(expected)),
        _ => false,
    }
}

pub(super) struct Parents {
    origins: BTreeSet<String>,
    ranked: Vec<Value>,
}

impl Parents {
    pub(super) fn load(root: &Path) -> crate::Result<Self> {
        Ok(Self {
            origins: origins(&careerbrew_feed::sources::inventory(root)?),
            ranked: project_priority::entries(root)?,
        })
    }

    pub(super) fn attach(&self, every: &Value, title: &str, row: &mut Value) {
        if let Some(link) = LINK.find(title) {
            row["sources"] = json!([{"kind":"url","ref":link.as_str(),"checked_at":null,"status":"","reference":true}]);
        }
        let active = every
            .as_object()
            .unwrap()
            .iter()
            .filter(|(_, p)| p["kind"] != "promise" && !truthy(p.get("archived_at")))
            .collect::<Vec<_>>();
        if active.is_empty() {
            return;
        }
        let ranked = self
            .ranked
            .iter()
            .filter(|entry| {
                active
                    .iter()
                    .any(|(name, _)| entry["name"] == name.as_str())
            })
            .cloned()
            .collect::<Vec<_>>();
        let mut keys = project_priority::keys(title, "", title, "", &ranked);
        let mut candidates = BTreeSet::new();
        for link in LINK.find_iter(title) {
            let Some(target) = Target::parse(link.as_str()) else {
                continue;
            };
            let mut repo = String::new();
            if target
                .origin()
                .is_some_and(|origin| self.origins.contains(&origin))
            {
                let mut parts = target.path.strip_prefix('/').unwrap_or_default().split('/');
                if let (Some(owner), Some(name)) = (parts.next(), parts.next()) {
                    if !owner.is_empty() && !name.is_empty() {
                        repo = format!("{owner}/{name}");
                    }
                }
            }
            keys.extend(project_priority::keys("", &repo, "", "", &ranked));
            for (name, p) in &active {
                if p["sources"].as_array().is_some_and(|sources| {
                    sources.iter().any(|s| matches_source(&target, s, &repo))
                }) {
                    candidates.insert((*name).clone());
                }
            }
        }
        for entry in ranked {
            if project_priority::matching(&keys, std::slice::from_ref(&entry)).is_some() {
                candidates.insert(text(entry.get("name")));
            }
        }
        if candidates.is_empty() {
            let prose = LINK.replace_all(title, " ");
            for (name, _) in active {
                if Regex::new(&format!(r"(?i)\b{}\b", regex::escape(name)))
                    .is_ok_and(|re| re.is_match(&prose))
                {
                    candidates.insert(name.clone());
                }
            }
        }
        if candidates.len() == 1 {
            row["parent"] = json!(candidates.first());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_identity_folds_only_scheme_host_and_prose() {
        let original = "Straße HTTPS://Reader@[2001:DB8::1%25Zone]:443/Path?Q#F";
        let same = "STRASSE https://Reader@[2001:db8::1%25Zone]:443/Path?Q#F";
        assert_eq!(key(original), key(same));
        for part in ["Reader", "Zone", "Path", "Q", "F"] {
            assert_ne!(
                key(original),
                key(&same.replace(part, &part.to_lowercase()))
            );
        }
        for link in ["https://example.test/?", "https://example.test/#"] {
            assert_ne!(key(link), key("https://example.test/"));
        }
        assert_ne!(key("https://straße.test/"), key("https://strasse.test/"));
        assert_ne!(
            key("https://example.test/one https://example.test/A"),
            key("https://example.test/one https://example.test/a")
        );
    }

    #[test]
    fn restrict_repo_matching_to_one_configured_origin() {
        let sources = [
            json!({"kind":"github","api":"https://code.example.test:8443/api/v3"}),
            json!({"kind":"github"}),
        ];
        let mut parents = Parents {
            origins: origins(&sources[..1]),
            ranked: vec![],
        };
        let rows = json!({"atlas":{"sources":[{"kind":"repo","ref":"Demo/Sample"}]},"ledger":{"sources":[]},"closed":{"archived_at":"2026-11-01"}});
        let parent = |p: &Parents, title: &str| {
            let mut row = json!({});
            p.attach(&rows, title, &mut row);
            row["parent"].clone()
        };
        let trusted = "https://code.example.test:8443/demo/sample/pull/7";
        assert_eq!(parent(&parents, trusted), "atlas");
        for title in [
            "https://github.com/demo/sample",
            "https://code.example.test/demo/sample",
            "https://reader@code.example.test:8443/demo/sample",
            "Atlas and Ledger",
            "Closed",
        ] {
            assert!(parent(&parents, title).is_null());
        }
        assert_eq!(parent(&parents, "Review Ledger"), "ledger");
        parents.origins = origins(&sources);
        assert!(parent(&parents, trusted).is_null());
    }
}
