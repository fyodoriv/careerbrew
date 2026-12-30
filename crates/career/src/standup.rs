//! Saved standup reports. All state belongs to one build. Unsupported
//! data returns None before the CLI writes the page or an event.
use crate::{
    truthy,
    when::{self, At},
};
use careerbrew_projects::project_priority;
use chrono_tz::Tz;
use regex::Regex;
use serde_json::Value;
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
};

pub struct Window {
    pub start: At,
    pub end: At,
    pub zone: Tz,
    pub minutes: i64,
}

struct Stamp {
    at: At,
    local: bool,
}

impl Stamp {
    fn compare(&self, boundary: At) -> Ordering {
        if self.local {
            self.at.naive_local().cmp(&boundary.naive_local())
        } else {
            self.at.cmp(&boundary)
        }
    }
}

impl Window {
    fn stamp(&self, text: &str) -> Option<Stamp> {
        let (dt, offset) = when::parse(text.trim()).ok()?;
        let at = match offset {
            Some(o) => when::fixed(dt, o),
            None => {
                let at = when::attach(dt, self.zone);
                // A nonexistent local action can reorder across a clock change.
                if when::into(&at, self.zone).naive_local() != dt {
                    return None;
                }
                at
            }
        };
        Some(Stamp {
            at,
            local: offset.is_none(),
        })
    }

    fn contains(&self, stamp: &Stamp) -> bool {
        !stamp.compare(self.start).is_lt() && !stamp.compare(self.end).is_gt()
    }

    fn label(&self, at: At) -> String {
        when::strftime(&when::into(&at, self.zone), "%a %b %d, %H:%M")
    }

    fn gate(&self, check: &Value, errors: &mut Vec<String>) -> Option<String> {
        if !truthy(Some(check)) {
            errors.push("no proof for this row".into());
            return Some(String::new());
        }
        check.as_object()?;
        if check["verdict"] != "pass" {
            errors.push("verdict is fail".into());
        }
        let proofs = list(&check["proofs"])?;
        if proofs.is_empty() {
            errors.push("no proof".into());
        }
        // Python adds minutes on the wall clock before comparing the proof.
        let cutoff = |minutes| {
            let wall = self
                .end
                .naive_local()
                .checked_add_signed(chrono::Duration::minutes(minutes))?;
            Some(when::attach(wall, self.zone))
        };
        let oldest = cutoff(-self.minutes)?;
        let future = cutoff(5)?;
        let mut html = String::from("<ul class=\"proofs\">");
        for (i, p) in proofs.iter().enumerate() {
            p.as_object()?;
            let mut fail = |why: &str| errors.push(format!("proof {} {why}", i + 1));
            let url = field(&p["url"])?;
            let source = field(&p["source"])?;
            let quote = field(&p["quote"])?;
            if !http(url) {
                fail("has no http(s) url");
            }
            if source.is_empty() {
                fail("has no source");
            }
            if quote.is_empty() {
                fail("has no quote");
            }
            let text = field(&p["checked_at"])?;
            if text.trim().is_empty() || !text.bytes().any(|b| b.is_ascii_digit()) {
                fail("checked_at is not an ISO time");
                continue;
            }
            let stamp = self.stamp(text)?;
            if !stamp.compare(self.start).is_gt() {
                fail("was checked before the window started");
            } else if stamp.compare(oldest).is_lt() {
                fail(&format!("is older than {} minutes", self.minutes));
            } else if stamp.compare(future).is_gt() {
                fail("checked_at is in the future");
            }
            html.push_str(&format!(
                r#"<li class="proof"><span class="source">Checked {} in {}:</span> {}</li>"#,
                self.label(stamp.at),
                esc(source),
                link(url, quote)
            ));
        }
        html.push_str("</ul>");
        Some(html)
    }
}

fn field(v: &Value) -> Option<&str> {
    if v.is_null() {
        Some("")
    } else {
        v.as_str()
    }
}
fn list(v: &Value) -> Option<&[Value]> {
    if v.is_null() {
        Some(&[])
    } else {
        Some(v.as_array()?)
    }
}
fn flag(v: &Value) -> Option<bool> {
    if v.is_null() {
        Some(false)
    } else {
        v.as_bool()
    }
}
fn clean(s: &str, n: usize) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(n)
        .collect()
}
/// `clean`, with a saved term on the cut hidden whole.
fn hidden(s: &str, n: usize, terms: &[String]) -> String {
    let joined = s.split_whitespace().collect::<Vec<_>>().join(" ");
    careerbrew_policy::outputs::cut(&joined, n, terms)
}
fn words(v: &Value, terms: &[String]) -> Option<Vec<String>> {
    let mut result = Vec::new();
    let values = if v.is_string() {
        std::slice::from_ref(v)
    } else {
        list(v)?
    };
    for value in values {
        let text = hidden(value.as_str()?, 120, terms);
        if !text.is_empty() && !result.contains(&text) {
            result.push(text);
        }
    }
    Some(result)
}
fn project(v: &Value, terms: &[String]) -> String {
    let name = if v.is_object() {
        if truthy(v.get("title")) {
            &v["title"]
        } else {
            &v["name"]
        }
    } else {
        v
    };
    hidden(name.as_str().unwrap_or(""), 120, terms)
}
fn http(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}
fn esc(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}
fn link(url: &str, title: &str) -> String {
    if !http(url) {
        return esc(title);
    }
    format!(
        r#"<a href="{}" rel="noreferrer noopener">{}</a>"#,
        esc(url),
        esc(title)
    )
}
fn badges(keys: &[String]) -> String {
    keys.iter()
        .map(|k| format!(r#"<span class="key">{}</span>"#, esc(k)))
        .collect()
}

/// The keys to save: the checked ones, or their hidden forms when a term
/// is on a cut.
fn saved_keys(v: &Value, checked: &[String], terms: &[String]) -> Option<Vec<String>> {
    let mut keys: Vec<String> = Vec::new();
    for key in words(&v["keys"], terms)?
        .into_iter()
        .chain(words(&v["key"], terms)?)
    {
        let key = key.to_uppercase();
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    Some(if terms.is_empty() {
        checked.to_vec()
    } else {
        keys
    })
}

/// Is `saved` the title `name`? An older version and Python saved the plain
/// cut; native saves the hidden cut.
fn same_title(saved: &str, name: &str, terms: &[String]) -> bool {
    let saved = clean(saved, 200);
    saved == hidden(name, 200, terms) || saved == clean(name, 200)
}

struct Target {
    title: String,
    project: String,
    keys: Vec<String>,
    repos: Vec<String>,
    aliases: Vec<(String, Regex)>,
    actions: Vec<Action>,
}

impl Target {
    fn new(v: &Value, title: String, valid: &Regex) -> Option<Self> {
        let mut keys = Vec::new();
        for k in words(&v["keys"], &[])?
            .into_iter()
            .chain(words(&v["key"], &[])?)
        {
            if !valid.is_match(&k) {
                return None;
            }
            let key = k.to_uppercase();
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        let mut repos = Vec::new();
        for repo in words(&v["repos"], &[])?
            .into_iter()
            .chain(words(&v["repo"], &[])?)
        {
            repos.push(repo.rsplit('/').next()?.to_lowercase());
            repos.push(repo.to_lowercase());
        }
        let mut aliases = Vec::new();
        for word in words(&v["aliases"], &[])? {
            let re = Regex::new(&format!(r"(?i)(?:^|\W){}(?:$|\W)", regex::escape(&word))).ok()?;
            aliases.push((word, re));
        }
        Some(Self {
            title,
            project: project(&v["project"], &[]).to_lowercase(),
            keys,
            repos,
            aliases,
            actions: vec![],
        })
    }

    fn hit(&self, a: &Action, level: usize) -> Option<String> {
        match level {
            0 if !a.project.is_empty() && a.project.to_lowercase() == self.project => {
                Some(format!("project {}", a.project))
            }
            1 => a
                .keys
                .iter()
                .find(|k| self.keys.contains(k))
                .map(|k| format!("ticket {k}")),
            2 if !a.repo.is_empty()
                && self.repos.iter().any(|r| {
                    *r == a.repo.to_lowercase()
                        || *r == a.repo.rsplit('/').next().unwrap_or("").to_lowercase()
                }) =>
            {
                Some(format!("repo {}", a.repo))
            }
            3 => self
                .aliases
                .iter()
                .find(|(_, re)| re.is_match(&a.title))
                .map(|(s, _)| format!("word \"{s}\"")),
            _ => None,
        }
    }
}

struct Tickets {
    prefixes: BTreeSet<String>,
    pattern: Regex,
}
impl Tickets {
    fn strip(&self, s: &str, keys: &mut Vec<String>) -> String {
        self.pattern
            .replace_all(s, |caps: &regex::Captures<'_>| {
                let m = caps.get(0).unwrap();
                let prefix = caps[1].to_ascii_uppercase();
                if s[..m.start()].ends_with(|c: char| c.is_ascii_alphanumeric())
                    || !self.prefixes.contains(&prefix)
                    || s[m.end()..].starts_with(|c: char| c.is_ascii_alphanumeric())
                {
                    return m.as_str().to_owned();
                }
                let key = m.as_str().to_uppercase();
                if !keys.contains(&key) {
                    keys.push(key);
                }
                " ".to_string()
            })
            .into_owned()
    }
    fn keys(&self, s: &str) -> Vec<String> {
        let mut keys = Vec::new();
        self.strip(s, &mut keys);
        keys
    }
}

struct Action {
    at: At,
    title: String,
    repo: String,
    url: String,
    project: String,
    keys: Vec<String>,
    kinds: Vec<String>,
    via: String,
    extra: bool,
    ids: Vec<String>,
}

struct Copy {
    action: Action,
    same: Vec<String>,
    pull: Option<Pull>,
    pr: String,
}

/// What one record says about its pull request. Only `short` is always set.
struct Pull {
    /// `server/owner/name#7`, from the link of the pull request.
    link: String,
    /// `owner/name#7`
    path: String,
    /// `name#7`
    short: String,
}

/// Name the pull request of each record. The link decides. A record with no
/// link joins a fuller one when exactly one fits. When two or more fit, it
/// joins the only one with its title; with no such one it keeps its own entry,
/// shared with records of the same title.
fn identify(copies: &mut [Copy], suffix: &Regex) {
    let pulls = || copies.iter().filter_map(|c| c.pull.as_ref());
    let links: BTreeSet<(String, String, String)> = pulls()
        .filter(|p| !p.link.is_empty())
        .map(|p| (p.link.clone(), p.path.clone(), p.short.clone()))
        .collect();
    let mut by_path = BTreeMap::<String, BTreeSet<String>>::new();
    let mut by_short = BTreeMap::<String, BTreeSet<String>>::new();
    for (link, path, short) in &links {
        by_path
            .entry(path.clone())
            .or_default()
            .insert(link.clone());
        by_short
            .entry(short.clone())
            .or_default()
            .insert(link.clone());
    }
    for p in pulls().filter(|p| p.link.is_empty() && !p.path.is_empty()) {
        if !by_path.contains_key(&p.path) {
            by_short
                .entry(p.short.clone())
                .or_default()
                .insert(p.path.clone());
        }
    }
    let plain = |title: &str| suffix.replace(title, "").to_lowercase();
    // The titles of each link and of each path that has no link.
    let mut titles = BTreeMap::<String, BTreeSet<String>>::new();
    for c in copies.iter() {
        let Some(p) = &c.pull else { continue };
        let full = if p.link.is_empty() { &p.path } else { &p.link };
        if !full.is_empty() {
            titles
                .entry(full.clone())
                .or_default()
                .insert(plain(&c.action.title));
        }
    }
    for c in copies {
        let Some(p) = &c.pull else { continue };
        let (own, fits) = if !p.link.is_empty() {
            (&p.link, None)
        } else if !p.path.is_empty() {
            (&p.path, by_path.get(&p.path))
        } else {
            (&p.short, by_short.get(&p.short))
        };
        let id = match fits {
            Some(fits) if fits.len() > 1 => {
                let title = plain(&c.action.title);
                let mut same_title = fits
                    .iter()
                    .filter(|fit| titles.get(*fit).is_some_and(|t| t.contains(&title)));
                match (same_title.next(), same_title.next()) {
                    (Some(_), None) => fits.first().unwrap().clone(),
                    _ => format!("{own}:{title}"),
                }
            }
            Some(fits) => fits.first().unwrap_or(own).clone(),
            None => own.clone(),
        };
        c.pr = format!("pr:{id}");
        c.same.push(c.pr.clone());
    }
}

fn lead(kind: &str) -> u8 {
    match kind {
        "pr" | "github" => 0,
        "commit" => 1,
        _ => 2,
    }
}

fn merge(mut group: Vec<Copy>) -> Action {
    group.sort_by_key(|c| (lead(&c.action.kinds[0]), c.action.at));
    let mut items = group.into_iter().map(|c| c.action);
    let mut first = items.next().unwrap();
    for a in items {
        first.at = first.at.max(a.at);
        if first.repo.is_empty() || (!first.repo.contains('/') && a.repo.contains('/')) {
            first.repo = a.repo;
        }
        if first.url.is_empty() {
            first.url = a.url;
        }
        if first.project.is_empty() {
            first.project = a.project;
        }
        first.ids.extend(a.ids);
        for k in a.keys {
            if !first.keys.contains(&k) {
                first.keys.push(k);
            }
        }
        for k in a.kinds {
            if !first.kinds.contains(&k) {
                first.kinds.push(k);
            }
        }
    }
    first
}

/// A copy can bridge two groups. A title alone cannot join two actions
/// from the same source, two distinct links or two different PRs.
fn dedupe(mut copies: Vec<Copy>) -> Vec<Action> {
    copies.sort_by_key(|c| c.action.at);
    let mut index = BTreeMap::<String, usize>::new();
    let mut groups: Vec<Vec<Copy>> = vec![];
    for c in copies {
        let mut pr = c.pr.clone();
        let mut hits = Vec::new();
        for i in c
            .same
            .iter()
            .filter_map(|k| index.get(k).copied())
            .collect::<BTreeSet<_>>()
        {
            let g = &groups[i];
            if let Some(id) = g.iter().find(|o| !o.pr.is_empty()) {
                if !pr.is_empty() && pr != id.pr {
                    continue;
                }
            }
            let strong = c
                .same
                .iter()
                .any(|k| !k.starts_with("t:") && index.get(k) == Some(&i));
            if !strong
                && g.iter().any(|o| {
                    let (a, b) = (&c.action, &o.action);
                    a.kinds == b.kinds || (!a.url.is_empty() && !b.url.is_empty() && a.url != b.url)
                })
            {
                continue;
            }
            if let Some(id) = g.iter().find(|o| !o.pr.is_empty()) {
                pr.clone_from(&id.pr);
            }
            hits.push(i);
        }
        let i = hits.first().copied().unwrap_or_else(|| {
            groups.push(vec![]);
            groups.len() - 1
        });
        for j in hits.into_iter().skip(1) {
            let rest = std::mem::take(&mut groups[j]);
            groups[i].extend(rest);
            for n in index.values_mut() {
                if *n == j {
                    *n = i;
                }
            }
        }
        for key in &c.same {
            index.insert(key.clone(), i);
        }
        groups[i].push(c);
    }
    groups
        .into_iter()
        .filter(|g| !g.is_empty())
        .map(merge)
        .collect()
}

fn collect(
    w: &Window,
    tickets: &Tickets,
    ranked: &[Value],
    evidence: &[Value],
    feed: &[Value],
    terms: &[String],
) -> Option<Vec<Action>> {
    let mut personal = BTreeSet::new();
    let slack = Regex::new(r"^slack:[^:]+:(\d+\.\d+)$").ok()?;
    for r in feed {
        r.as_object()?;
        if truthy(r.get("personal")) {
            let id = r["id"].as_str()?;
            personal.insert(id.to_owned());
            if let Some(m) = slack.captures(id) {
                personal.insert(format!("slack:{}", &m[1]));
            }
        }
    }
    let pr_id = Regex::new(r"(?:^|:)pr:[^#\s]+#(\d+)$").ok()?;
    let pr_url = Regex::new(r"/(?:pull|pulls|merge_requests)/(\d+)").ok()?;
    let pr_link = Regex::new(
        r"(?i)^https?://([^/?#]+)/([^?#]*?)/(?:-/)?(?:pull|pulls|merge_requests)/(\d+)(?:[/?#]|$)",
    )
    .ok()?;
    let issue_url = Regex::new(r"/issues/\d+").ok()?;
    let pr_title = Regex::new(r"(?i)\(#(\d+)\)\s*$|\b(?:PR|pull request|MR)\s*#(\d+)\b").ok()?;
    let suffix = Regex::new(r"\s*\(#\d+\)\s*$").ok()?;
    let mut copies = vec![];
    for (rows, from_feed) in [(evidence, false), (feed, true)] {
        for r in rows {
            r.as_object()?;
            if truthy(r.get("personal")) {
                continue;
            }
            if from_feed
                && (r["actor"] != "me"
                    || matches!(
                        field(&r["kind"])?,
                        "dm" | "mention" | "message" | "mail" | "meeting"
                    ))
            {
                continue;
            }
            let id = field(&r["id"])?;
            if !from_feed && personal.contains(id) {
                continue;
            }
            let stamp = field(&r["at"])?;
            // Python drops a time it cannot read; with no digit it cannot.
            if !stamp.bytes().any(|b| b.is_ascii_digit()) {
                continue;
            }
            let stamp = w.stamp(stamp)?;
            if !w.contains(&stamp) {
                continue;
            }
            let at = stamp.at;
            let kind = if from_feed {
                r["id"].as_str()?;
                r["title"].as_str()?;
                if truthy(r.get("tags")) {
                    for tag in r["tags"].as_array()? {
                        tag.as_str()?;
                    }
                }
                if r["source"].as_str()? == "pagerduty" {
                    "pagerduty"
                } else {
                    "feed"
                }
            } else if truthy(r.get("kind")) {
                r["kind"].as_str()?
            } else {
                "item"
            };
            let title = hidden(field(&r["title"])?, 200, terms);
            let url = field(&r["url"])?;
            let repo = if from_feed || !truthy(r.get("repo")) {
                project_priority::repo_of(id, url)
            } else {
                r["repo"].as_str()?.into()
            };
            let mut project = project(&r["project"], terms);
            if project.is_empty() && !ranked.is_empty() {
                let keys = project_priority::keys(&title, &repo, url, "", ranked);
                if let Some(hit) = project_priority::matching(&keys, ranked) {
                    project = hit["name"].as_str()?.to_owned();
                }
            }
            let linked = pr_link.captures(url);
            let number = linked.as_ref().map(|m| m[3].to_owned()).or_else(|| {
                pr_id
                    .captures(id)
                    .or_else(|| pr_url.captures(url))
                    .or_else(|| {
                        pr_title
                            .captures(&title)
                            .filter(|_| !issue_url.is_match(url))
                    })
                    .and_then(|m| m.get(1).or_else(|| m.get(2)).map(|n| n.as_str().to_owned()))
            });
            let path = linked
                .as_ref()
                .map_or_else(|| repo.clone(), |m| m[2].to_owned())
                .to_lowercase();
            let short = repo.rsplit('/').next()?.to_lowercase();
            let pull = number.and_then(|n| {
                let name = path.rsplit('/').next().filter(|name| !name.is_empty())?;
                Some(Pull {
                    link: linked.as_ref().map_or_else(String::new, |m| {
                        format!("{}/{path}#{n}", m[1].to_lowercase())
                    }),
                    short: format!("{name}#{n}"),
                    path: if path.contains('/') {
                        format!("{path}#{n}")
                    } else {
                        String::new()
                    },
                })
            });
            let mut same = vec![];
            if !id.is_empty() {
                same.push(format!("id:{id}"));
            }
            if !title.is_empty() {
                same.push(format!(
                    "t:{short}:{}",
                    suffix.replace(&title, "").to_lowercase()
                ));
            }
            let keys = tickets.keys(&format!("{title} {url} {id}"));
            let action = Action {
                at,
                title,
                repo,
                url: if http(url) { url.into() } else { String::new() },
                project,
                keys,
                kinds: vec![kind.into()],
                extra: false,
                via: String::new(),
                ids: vec![id.into()],
            };
            copies.push(Copy {
                action,
                same,
                pull,
                pr: String::new(),
            });
        }
    }
    identify(&mut copies, &suffix);
    Some(dedupe(copies))
}

fn noun(kind: &str, extra: bool) -> &'static str {
    if extra {
        return match kind {
            "slack" | "chat" | "thread" | "message" => "thread",
            "meeting" | "call" => "meeting",
            "mail" | "email" => "email",
            "doc" => "doc",
            _ => "action",
        };
    }
    match kind {
        "pr" | "github" => "PR",
        "commit" => "commit",
        "jira" => "ticket",
        "note" => "note",
        "pagerduty" => "incident",
        "gdocs" => "doc",
        "zoom" | "outlook" => "meeting",
        "slack" => "shout-out",
        "feed" => "event",
        _ => "item",
    }
}

struct Speech {
    prefix: Regex,
    number: Regex,
    empty: Regex,
    tail: Regex,
    terms: Vec<String>,
}
impl Speech {
    fn new(terms: &[String]) -> Option<Self> {
        Some(Self{
            terms: terms.to_vec(),
            prefix:Regex::new(r"(?i)^(?:feat|fix|docs|chore|refactor|tests?|perf|build|ci|style|revert)(?:\([^)]*\))?!?:\s*").ok()?,
            number:Regex::new(r"#\d+\b").ok()?,
            empty:Regex::new(r"[(\[][\s,:;]*[)\]]").ok()?,
            tail:Regex::new(r"(?i)\s+(?:for|in|on|of|to|from|re|via|and|with|closes|fixes)$").ok()?,
        })
    }
    /// `standup.plain`: a title in plain words.
    fn plain(&self, title: &str, tickets: &Tickets) -> String {
        let text = tickets.strip(&self.prefix.replace(title.trim(), ""), &mut vec![]);
        let text = self.number.replace_all(&text, " ");
        let text = self.empty.replace_all(&text, " ");
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let trim = &[' ', ':', '-', ',', ';', '.'][..];
        let mut phrase = text.trim_matches(trim);
        while let Some(m) = self.tail.find(phrase) {
            phrase = phrase[..m.start()].trim_matches(trim);
        }
        let mut title = phrase.to_owned();
        if phrase.chars().count() > 70 {
            title = careerbrew_policy::outputs::cut_at_word(phrase, 70, " :-,;.", &self.terms);
        }
        let mut chars = title.chars();
        match (chars.next(), chars.next()) {
            (Some(first), second)
                if first.is_uppercase() && !second.is_some_and(char::is_uppercase) =>
            {
                first.to_lowercase().chain(title.chars().skip(1)).collect()
            }
            _ => title,
        }
    }

    /// `standup.talking_point`: the actions in plain words, latest first.
    fn point(&self, acts: &[Action], tickets: &Tickets) -> String {
        if acts.is_empty() {
            return String::new();
        }
        let nouns: Vec<_> = acts.iter().map(|a| noun(&a.kinds[0], a.extra)).collect();
        let counts = NOUN_ORDER
            .iter()
            .filter_map(|n| {
                let count = nouns.iter().filter(|x| *x == n).count();
                let s = if count == 1 { "" } else { "s" };
                (count > 0).then(|| format!("{count} {n}{s}"))
            })
            .collect::<Vec<_>>()
            .join(", ");
        let named: Vec<_> = acts
            .iter()
            .map(|a| self.plain(&a.title, tickets))
            .filter(|p| !p.is_empty())
            .collect();
        let upper = |text: &str| {
            let mut chars = text.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            })
        };
        match named.as_slice() {
            [] => format!("{}.", upper(&counts)),
            [one] => format!("{} ({counts}).", upper(one)),
            [one, two] => format!("{} and {two} ({counts}).", upper(one)),
            [one, two, rest @ ..] => {
                format!("{}, {two}, and {} more ({counts}).", upper(one), rest.len())
            }
        }
    }

    /// `standup.talking_points`: the latest three as separate bullets.
    fn points(&self, acts: &[Action], tickets: &Tickets) -> Vec<String> {
        acts.iter()
            .take(3)
            .map(|a| self.point(std::slice::from_ref(a), tickets))
            .collect()
    }
}

const NOUN_ORDER: [&str; 13] = [
    "PR",
    "commit",
    "ticket",
    "note",
    "incident",
    "doc",
    "meeting",
    "thread",
    "email",
    "shout-out",
    "event",
    "action",
    "item",
];

/// `standup._out`: one action as the view sends it.
fn action_json(a: &Action, w: &Window) -> Value {
    let at = when::into(&a.at, w.zone);
    let nouns: Vec<_> = a.kinds.iter().map(|k| noun(k, a.extra)).collect();
    serde_json::json!({
        "title": a.title,
        "at": when::iso(&at),
        "when": w.label(at),
        "kinds": a.kinds,
        "nouns": nouns,
        "ids": a.ids,
        "repo": a.repo,
        "url": a.url,
        "project": a.project,
        "keys": a.keys,
        "via": a.via,
        "extra": a.extra,
    })
}

fn talk_html(points: &[String], agent: bool) -> String {
    let by = if agent {
        r#" <span class="by">written by an agent</span>"#
    } else {
        ""
    };
    if points.len() == 1 {
        return format!(r#"<p class="talk">{}{by}</p>"#, esc(&points[0]));
    }
    let items: String = points
        .iter()
        .map(|p| format!("<li>{}</li>", esc(p)))
        .collect();
    format!(r#"<ul class="talk">{items}</ul>{by}"#)
}

fn actions_html(actions: &[Action], w: &Window) -> String {
    if actions.is_empty() {
        return r#"<p class="evidence note">No actions of yours since the last standup.</p>"#
            .into();
    }
    let mut html = String::from(r#"<ul class="evidence">"#);
    for a in actions {
        let mut nouns = vec![];
        for k in &a.kinds {
            let n = noun(k, a.extra);
            if !nouns.contains(&n) {
                nouns.push(n);
            }
        }
        let title = if a.url.is_empty() {
            format!(r#"<span class="title">{}</span>"#, esc(&a.title))
        } else {
            link(&a.url, &a.title)
        };
        let mut details = String::new();
        if !a.repo.is_empty() {
            details.push_str(&format!(r#" <span class="repo">{}</span>"#, esc(&a.repo)));
        }
        details.push_str(&badges(&a.keys));
        if !a.via.is_empty() {
            details.push_str(&format!(r#" <span class="via">via {}</span>"#, esc(&a.via)));
        }
        html.push_str(&format!(r#"<li class="action" data-kinds="{}"><time datetime="{}">{}</time> <span class="kinds">{}</span> {title}{details}</li>"#,
            esc(&a.kinds.join(" ")),when::iso(&when::into(&a.at,w.zone)),w.label(a.at),nouns.join(" · ")));
    }
    html + "</ul>"
}

pub struct FailedProof {
    pub row: usize,
    pub title: String,
    pub errors: Vec<String>,
    pub reason: Option<String>,
}

#[derive(Default)]
pub struct Report {
    pub sections: Vec<String>,
    pub actions: usize,
    pub on_rows: usize,
    pub shown: usize,
    pub yours: usize,
    pub hidden: usize,
    pub gated: bool,
    pub failed: Vec<FailedProof>,
    pub groups: Vec<(String, usize)>,
    /// The shown rows and the groups as `GET /api/standup` sends them.
    pub rows: Vec<Value>,
    pub group_data: Vec<Value>,
    pub talked: usize,
    pub extra: usize,
}

pub struct Inputs<'a> {
    pub saved: &'a Value,
    pub notes: &'a Value,
    pub evidence: &'a [Value],
    pub feed: &'a [Value],
    pub ranked: &'a [Value],
    pub me: &'a [String],
    /// The saved terms, hidden before a value is cut.
    pub terms: &'a [String],
}

/// Check whether newly stored events match saved standup rows.
pub fn matches_live_rows(saved: &Value, events: &[Value], at: At) -> Option<bool> {
    let valid_key = Regex::new(r"^[A-Za-z][A-Za-z0-9]+-\d+$").ok()?;
    let rows = list(&saved["rows"])?;
    let groups = list(&saved["groups"])?;
    let targets = rows
        .iter()
        .map(|row| Target::new(row, String::new(), &valid_key))
        .collect::<Option<Vec<_>>>()?;
    let mut prefixes = words(&saved["ticket_projects"], &[])?
        .into_iter()
        .map(|prefix| prefix.to_ascii_uppercase())
        .collect::<BTreeSet<_>>();
    for row in rows.iter().chain(groups) {
        for key in words(&row["keys"], &[])? {
            prefixes.insert(key.split_once('-')?.0.to_ascii_uppercase());
        }
    }
    let tickets = Tickets {
        prefixes,
        pattern: Regex::new(r"([a-zA-Z][a-zA-Z0-9]+)-\d+").ok()?,
    };
    Some(events.iter().any(|event| {
        let title = event["title"].as_str().unwrap_or_default();
        let action = Action {
            at,
            title: title.to_owned(),
            repo: String::new(),
            url: String::new(),
            project: project(&event["project"], &[]),
            keys: tickets.keys(title),
            kinds: Vec::new(),
            via: String::new(),
            extra: false,
            ids: Vec::new(),
        };
        targets
            .iter()
            .any(|target| (0..4).any(|level| target.hit(&action, level).is_some()))
    }))
}

pub fn build(w: &Window, input: Inputs<'_>) -> Option<Report> {
    let Inputs {
        saved,
        notes,
        evidence,
        feed,
        ranked,
        me,
        terms,
    } = input;
    let rows = list(&saved["rows"])?;
    let groups = list(&saved["groups"])?;
    if rows.len() > 300 || !(0..=1440).contains(&w.minutes) {
        return None;
    }
    let key_pattern = Regex::new(r"^[A-Za-z][A-Za-z0-9]+-\d+$").ok()?;
    let mut targets = vec![];
    let mut titles = BTreeMap::new();
    let mut early = vec![];
    let mut late = vec![];
    for (i, row) in rows.iter().enumerate() {
        let title = hidden(row["title"].as_str()?, 200, terms);
        if title.is_empty() || row.get("mine").is_some_and(|v| !v.is_boolean()) {
            return None;
        }
        titles.insert(title.clone(), i);
        targets.push(Target::new(row, title, &key_pattern)?);
    }
    let mut labels = BTreeSet::from(["other work".to_string()]);
    for g in groups {
        let label = hidden(g["label"].as_str()?, 60, terms);
        if label.is_empty() || !labels.insert(label.to_lowercase()) {
            return None;
        }
        let target = Target::new(g, label, &key_pattern)?;
        if target.project.is_empty()
            && target.keys.is_empty()
            && target.repos.is_empty()
            && target.aliases.is_empty()
        {
            return None;
        }
        if g.get("never_rows").is_some_and(|v| !v.is_boolean()) {
            return None;
        }
        if flag(&g["never_rows"])? {
            early.push(targets.len());
        } else {
            late.push(targets.len());
        }
        targets.push(target);
    }
    let other = targets.len();
    targets.push(Target::new(
        &Value::Null,
        "Other work".into(),
        &key_pattern,
    )?);
    let mut prefixes = BTreeSet::new();
    let valid = Regex::new(r"^[a-zA-Z][a-zA-Z0-9]+$").ok()?;
    for name in words(&saved["ticket_projects"], &[])? {
        if !valid.is_match(&name) {
            return None;
        }
        prefixes.insert(name.to_uppercase());
    }
    for target in &targets {
        for key in &target.keys {
            prefixes.insert(key.split_once('-')?.0.into());
        }
    }
    let tickets = Tickets {
        prefixes,
        pattern: Regex::new(r"([a-zA-Z][a-zA-Z0-9]+)-\d+").ok()?,
    };
    let headings: Vec<_> = targets.iter().map(|t| badges(&t.keys)).collect();
    for t in &mut targets[..rows.len()] {
        t.keys.extend(tickets.keys(&t.title));
    }

    let mut actions = collect(w, &tickets, ranked, evidence, feed, terms)?;
    let mut report = Report {
        actions: actions.len(),
        gated: notes["proof"].is_object(),
        ..Report::default()
    };
    for x in list(&notes["extra"])? {
        let stamp = w.stamp(x["at"].as_str()?)?;
        if !w.contains(&stamp) {
            continue;
        }
        let at = stamp.at;
        let title = x["title"].as_str()?.to_owned();
        let url = field(&x["url"])?.to_owned();
        if !url.is_empty() && !http(&url) {
            return None;
        }
        let keys = tickets.keys(&format!("{title} {url}"));
        let mut action = Action {
            at,
            title,
            url,
            keys,
            repo: String::new(),
            project: String::new(),
            kinds: vec![x["kind"].as_str()?.into()],
            extra: true,
            via: String::new(),
            ids: vec![],
        };
        report.actions += 1;
        report.extra += 1;
        if let Some(&i) = titles.get(field(&x["row"])?) {
            action.via = "an agent".to_owned();
            targets[i].actions.push(action);
        } else {
            actions.push(action);
        }
    }
    let row_indices: Vec<_> = (0..rows.len()).collect();
    for mut action in actions {
        let (i, via) = [&early, &row_indices, &late]
            .into_iter()
            .find_map(|indices| {
                (0..4).find_map(|level| {
                    indices
                        .iter()
                        .find_map(|&i| targets[i].hit(&action, level).map(|via| (i, via)))
                })
            })
            .unwrap_or((other, String::new()));
        action.via = via;
        targets[i].actions.push(action);
    }
    let speech = Speech::new(terms)?;
    for (i, t) in targets.iter_mut().enumerate() {
        let done = &mut t.actions;
        done.sort_by_key(|a| std::cmp::Reverse(when::iso(&when::into(&a.at, w.zone))));
        let generated = || speech.points(done, &tickets);
        let Some(row) = rows.get(i) else {
            if !done.is_empty() {
                report.groups.push((t.title.clone(), done.len()));
                report.group_data.push(serde_json::json!({
                    "label": t.title,
                    "never_rows": early.contains(&i),
                    "talking_point": speech.point(done, &tickets),
                    "talking_points": generated(),
                    "actions": done.iter().map(|a| action_json(a, w)).collect::<Vec<_>>(),
                }));
                report.sections.push(format!(
                    r#"<section class="group"><h2>{}</h2>{}{}</section>"#,
                    esc(&t.title),
                    talk_html(&generated(), false),
                    actions_html(done, w)
                ));
            }
            continue;
        };
        let said = &notes["talk"][&t.title];
        let check = &notes["proof"][&t.title];
        if check.is_null() && done.is_empty() && !truthy(Some(said)) {
            report.hidden += 1;
            continue;
        }
        let mut proofs = String::new();
        let mut checked = vec![];
        if report.gated {
            let mut errors = vec![];
            proofs = w.gate(check, &mut errors)?;
            if !errors.is_empty() {
                report.failed.push(FailedProof {
                    row: i + 1,
                    title: t.title.clone(),
                    errors,
                    reason: field(&check["reason"]).map(str::to_owned),
                });
                continue;
            }
            for p in list(&check["proofs"])? {
                let mut proof = p.clone();
                let at = w.stamp(field(&p["checked_at"])?);
                proof.as_object_mut()?.insert(
                    "when".into(),
                    at.map_or_else(String::new, |stamp| w.label(stamp.at))
                        .into(),
                );
                checked.push(proof);
            }
        }
        let agent = truthy(Some(said));
        let mut points = if !agent {
            generated()
        } else if let Some(s) = said.as_str() {
            vec![s.to_owned()]
        } else {
            said.as_array()?
                .iter()
                .map(|v| v.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()?
        };
        if points.is_empty() {
            let n = check["proofs"].as_array()?.len();
            points.push(format!(
                "Checked live in {n} source{}: see the proof below.",
                if n == 1 { "" } else { "s" }
            ));
        }
        let owner = hidden(field(&row["owner"])?, 120, terms);
        let mine = flag(&row["mine"])? || owner_is_me(&owner, me);
        report.shown += 1;
        report.yours += usize::from(mine);
        report.on_rows += done.len();
        let owner = if mine {
            "you"
        } else if owner.is_empty() {
            "no owner"
        } else {
            &owner
        };
        let status = hidden(field(&row["status"])?, 60, terms);
        let status = if status.is_empty() {
            "not given"
        } else {
            &status
        };
        let point = if agent {
            points.join(" ")
        } else {
            Some(speech.point(done, &tickets))
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| points[0].clone())
        };
        report.talked += usize::from(agent);
        report.rows.push(serde_json::json!({
            "title": row["title"],
            "status": row["status"],
            "owner": row["owner"],
            "keys": row["keys"],
            "url": row["url"],
            "project": row["project"],
            "mine": mine,
            "talking_point": point,
            "talking_points": points,
            "agent_written": agent,
            "actions": done.iter().map(|a| action_json(a, w)).collect::<Vec<_>>(),
            "proofs": checked,
        }));
        let heading = link(&hidden(field(&row["url"])?, 500, terms), &t.title);
        let actions = if done.is_empty() && report.gated {
            String::new()
        } else {
            actions_html(done, w)
        };
        report.sections.push(format!(r#"<section class="row{}"><h2>{heading}{}</h2>{}<p class="status"><b>Status:</b> {} · <b>Owner:</b> {}</p>{actions}{proofs}</section>"#,
            if mine{" mine"}else{""},headings[i],talk_html(&points,agent),esc(status),esc(owner)));
    }
    Some(report)
}

/// Normalize the input in memory. The CLI checks the whole report before
/// saving either record. Invalid inputs go to Python for its diagnostics.
pub fn parse_rows(data: &Value, stamp: &str, terms: &[String]) -> Option<Value> {
    use serde_json::json;
    let rows = if data.is_array() {
        data.as_array()?
    } else {
        data["rows"].as_array()?
    };
    if rows.len() > 300 {
        return None;
    }
    let groups = list(&data["groups"])?;
    let key = Regex::new(r"^[A-Za-z][A-Za-z0-9]+-\d+$").ok()?;
    let normalize = |v: &Value, group: bool| -> Option<Value> {
        let target = Target::new(v, String::new(), &key)?;
        let mut repos = words(&v["repos"], terms)?;
        repos.extend(words(&v["repo"], terms)?);
        let mut out = json!({"project":project(&v["project"], terms),"keys":saved_keys(v, &target.keys, terms)?,"repos":repos,"aliases":words(&v["aliases"], terms)?});
        if group {
            out["label"] = hidden(v["label"].as_str()?, 60, terms).into();
            out["never_rows"] = match v.get("never_rows") {
                None => false,
                Some(x) => x.as_bool()?,
            }
            .into();
        } else {
            out["title"] = hidden(v["title"].as_str()?, 200, terms).into();
            out["status"] = hidden(field(&v["status"])?, 60, terms).into();
            out["owner"] = hidden(field(&v["owner"])?, 120, terms).into();
            out["mine"] = match v.get("mine") {
                None => false,
                Some(x) => x.as_bool()?,
            }
            .into();
            let url = hidden(field(&v["url"])?, 500, terms);
            out["url"] = if http(&url) { url } else { String::new() }.into();
        }
        Some(out)
    };
    let rows = rows
        .iter()
        .map(|v| normalize(v, false))
        .collect::<Option<Vec<_>>>()?;
    let groups = groups
        .iter()
        .map(|v| normalize(v, true))
        .collect::<Option<Vec<_>>>()?;
    let prefixes = words(&data["ticket_projects"], terms)?
        .into_iter()
        .map(|p| p.to_ascii_uppercase())
        .collect::<Vec<_>>();
    Some(json!({"rows":rows,"groups":groups,"ticket_projects":prefixes,"saved_at":stamp}))
}

/// Validate one row of speaking notes. Keep the repair hint for native
/// callers. The CLI still forwards invalid inputs for the full diagnostic.
pub fn parse_talk(value: &Value) -> Result<Value, &'static str> {
    const COUNT: &str = "fix: a string or a list of 1 to 5 strings";
    const EMPTY: &str = "fix: use a nonempty string, or leave the row out";
    let points = if value.is_string() {
        std::slice::from_ref(value)
    } else {
        value.as_array().ok_or(COUNT)?
    };
    if !(1..=5).contains(&points.len()) {
        return Err(COUNT);
    }
    let mut out = vec![];
    for point in points {
        let s = clean(point.as_str().ok_or(EMPTY)?, 201);
        if s.is_empty() {
            return Err(EMPTY);
        }
        if s.chars().count() > 200 {
            return Err("fix: at most 200 characters per bullet");
        }
        out.push(s);
    }
    if value.is_string() {
        Ok(out.pop().ok_or(EMPTY)?.into())
    } else {
        Ok(out.into())
    }
}

const PROOF_LIMIT: usize = 20;
const PROOF_FIX: &str = r#"fix: for example {"Order export": {"verdict": "pass", "proofs": [{"source": "github", "url": "https://github.example.com/acme/shop/pull/12", "checked_at": "2026-10-19T09:40", "quote": "Merged"}], "reason": "the PR merged on Friday"}}"#;

/// Diagnose a single submitted check. Multiple keys may have lost their
/// input order, so leave their first error to the original reader.
pub fn proof_error(saved: &Value, data: &Value, terms: &[String]) -> Option<String> {
    let rows = saved["rows"].as_array()?;
    let Some(checks) = data.as_object() else {
        return Some(format!(
            "proof is a mapping of row title to its check ({PROOF_FIX})"
        ));
    };
    if checks.len() != 1 {
        return None;
    }
    let (name, check) = checks.iter().next()?;
    let title = hidden(name, 200, terms);
    let label = crate::py::repr(&careerbrew_policy::outputs::cut(&title, 60, terms));
    let mut known = false;
    for row in rows {
        known |= same_title(row["title"].as_str()?, name, terms);
    }
    if !known {
        return Some(format!(
            "proof: {label} is not a row you report on (fix: use a row title passed with --rows)"
        ));
    }
    let prefix = format!("proof for {label}");
    if !check.is_object() {
        return Some(format!(
            "{prefix}: a check is a mapping with verdict, proofs, and reason ({PROOF_FIX})"
        ));
    }
    let verdict = clean(field(&check["verdict"])?, 10).to_lowercase();
    if !matches!(verdict.as_str(), "pass" | "fail") {
        return Some(format!("{prefix}: verdict is pass or fail"));
    }
    if truthy(check.get("proofs"))
        && !check["proofs"]
            .as_array()
            .is_some_and(|items| items.len() <= PROOF_LIMIT && items.iter().all(Value::is_object))
    {
        return Some(format!("{prefix}: proofs is a list of at most {PROOF_LIMIT} mappings with source, url, checked_at, and quote"));
    }
    None
}

fn parse_check(value: &Value, terms: &[String]) -> Option<Value> {
    use serde_json::json;
    let verdict = clean(value["verdict"].as_str()?, 10).to_lowercase();
    if !matches!(verdict.as_str(), "pass" | "fail") {
        return None;
    }
    let mut proofs = vec![];
    for p in list(&value["proofs"])? {
        p.as_object()?;
        if proofs.len() == PROOF_LIMIT {
            return None;
        }
        proofs.push(json!({"source":hidden(field(&p["source"])?,60,terms),"url":hidden(field(&p["url"])?,500,terms),"checked_at":hidden(field(&p["checked_at"])?,40,terms),"quote":hidden(field(&p["quote"])?,500,terms)}));
    }
    Some(
        json!({"verdict":verdict,"proofs":proofs,"reason":hidden(field(&value["reason"])?,300,terms)}),
    )
}

/// True when a row's owner means the user: `me`, or a `standup_me` name.
pub fn owner_is_me(owner: &str, me: &[String]) -> bool {
    owner.eq_ignore_ascii_case("me")
        || me
            .iter()
            .any(|name| name.to_lowercase() == owner.to_lowercase())
}

/// Match notes against the same whitespace-folded names used when saving them.
pub fn known_row(saved: &Value, name: &str, terms: &[String]) -> Option<bool> {
    Some(saved["rows"].as_array()?.iter().any(|r| {
        r["title"]
            .as_str()
            .is_some_and(|s| same_title(s, name, terms))
    }))
}

fn action_text(value: &Value, limit: usize, terms: &[String]) -> Option<String> {
    if value.is_null() {
        return Some(String::new());
    }
    // A container's JSON spelling is not its Python spelling.
    let text = crate::stored::py_text(&careerbrew_setup::value::to_canon(value))?;
    Some(hidden(&text, limit, terms))
}

/// Python checks the raw row for truth before folding whitespace.
pub fn action_row(action: &Value, terms: &[String]) -> Option<Option<String>> {
    if truthy(action.get("row")) {
        Some(Some(action_text(&action["row"], 200, terms)?))
    } else {
        Some(None)
    }
}

pub fn parse_notes(
    w: &Window,
    saved: &Value,
    current: &Value,
    inputs: &Value,
    stamp: &str,
    terms: &[String],
) -> Option<Value> {
    use serde_json::json;
    let titles = saved["rows"]
        .as_array()?
        .iter()
        .map(|r| Some(clean(r["title"].as_str()?, 200)))
        .collect::<Option<BTreeSet<_>>>()?;
    let mut out =
        json!({"window":when::iso(&w.start),"talk":{},"extra":[],"proof":null,"saved_at":stamp});
    if current["window"] == out["window"] {
        for key in ["talk", "extra", "proof"] {
            if !current[key].is_null() {
                out[key] = current[key].clone();
            }
        }
    }
    for key in ["talk", "proof"] {
        if let Some(data) = inputs.get(key) {
            let mut map = serde_json::Map::new();
            for (name, value) in data.as_object()? {
                let mut title = hidden(name, 200, terms);
                if !titles.contains(&title) {
                    title = clean(name, 200);
                }
                if !titles.contains(&title) || map.contains_key(&title) {
                    return None;
                }
                map.insert(
                    title,
                    if key == "talk" {
                        parse_talk(value).ok()?
                    } else {
                        parse_check(value, terms)?
                    },
                );
            }
            out[key] = map.into();
        }
    }
    if let Some(data) = inputs.get("extra") {
        let mut extras = vec![];
        for x in data.get("extra").unwrap_or(data).as_array()? {
            let title = action_text(&x["title"], 200, terms)?;
            let kind = action_text(&x["kind"], 30, terms)?.to_lowercase();
            let stamp = w.stamp(x["at"].as_str()?)?;
            let mut row = action_row(x, terms)?;
            if row.as_ref().is_some_and(|name| !titles.contains(name)) {
                row = action_row(x, &[])?;
            }
            let url = action_text(&x["url"], 500, terms)?;
            if title.is_empty()
                || kind.is_empty()
                || !w.contains(&stamp)
                || extras.len() == 200
                || row.as_ref().is_some_and(|name| !titles.contains(name))
            {
                return None;
            }
            let row = row.unwrap_or_default();
            let url = if http(&url) { url } else { String::new() };
            extras.push(
                json!({"title":title,"kind":kind,"at":when::iso(&stamp.at),"row":row,"url":url}),
            );
        }
        out["extra"] = extras.into();
    }
    Some(out)
}
