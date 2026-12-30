//! Public inputs for a new profession report. The posting bridge has an empty home.

use super::{refuse, ApiResult};
use careerbrew_career::py::Re;
use careerbrew_day::strip;
use careerbrew_sources::{transport, SourceError};
use careerbrew_vault::{canon::Canon, helpers, transfer::Context};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const ONET: &str = "https://www.onetcenter.org/dl_files/database/db_31_1_csv/";
const RATES: &str =
    "https://www.bankofcanada.ca/valet/observations/group/FX_RATES_DAILY/json?recent=1";
const DAY: f64 = 86_400.0;
const CODE: &str = "O*NET-SOC Code";

const SOURCES: [(&str, &str, &str); 5] = [
    ("O*NET 31.1", "https://www.onetcenter.org/license_db.html", "CC BY 4.0. Includes information from the O*NET 31.1 Database by the U.S. Department of Labor, Employment and Training Administration (USDOL/ETA). careerbrew modified it. USDOL/ETA has not approved these changes."),
    ("Bank of Canada rates", "https://www.bankofcanada.ca/terms/", "free to reuse with the source named: Bank of Canada, daily average exchange rates"),
    ("Company job boards", "https://github.com/career-ops-hq/career-ops", "public posting APIs, read through career-ops; kept in this private report only"),
    ("Job Bank Canada", "https://www.jobbank.gc.ca/", "free for non-commercial use with the source named; career-ops waits 5 s between pages, as robots.txt asks"),
    ("Hacker News", "https://hn.algolia.com/api", "public search API; Hacker News terms bar republishing, so posts stay in this private report"),
];

#[derive(Default, Deserialize, Serialize)]
pub(super) struct Occupation {
    title: String,
    titles: Vec<String>,
    education: BTreeMap<String, f64>,
    pub(super) tools: Vec<String>,
    knowledge: BTreeMap<String, f64>,
}

#[derive(Serialize)]
pub(super) struct Meaning {
    pub(super) name: String,
    pub(super) titles: Vec<String>,
    pub(super) soc: String,
    pub(super) slug: String,
}

#[derive(Deserialize)]
struct Query(String, String, String, String, Vec<String>, bool);

struct PublicReads<'a> {
    ctx: &'a Context,
    transport: transport::Transport,
    allowed: Option<Vec<String>>,
    fresh: bool,
    caches: Vec<(PathBuf, Canon)>,
    /// A cache entry is not what a read wrote, so Python takes the check.
    odd: bool,
}

pub(super) struct Read {
    pub report: Value,
    caches: Vec<(PathBuf, Canon)>,
}

impl Read {
    pub fn save_caches(&self, ctx: &Context) -> Option<()> {
        let store = ctx.store();
        for (path, value) in &self.caches {
            store.write_json(path, value).ok()?;
        }
        Some(())
    }
}

/// A cache entry as a read writes it: a time and a mapping.
fn plain_entry(ctx: &Context, path: &Path) -> bool {
    ctx.store()
        .read_json(path, Canon::Null, false)
        .is_ok_and(|entry| {
            let entry = careerbrew_setup::value::from_canon(&entry);
            entry["at"].is_number() && entry["value"].is_object()
        })
}

/// The two caches whose names are known before a read are absent or plain.
pub(super) fn caches_plain(ctx: &Context, fresh: bool) -> bool {
    fresh
        || [onet_key(), rates_key()].iter().all(|key| {
            cache_file(ctx, key).is_ok_and(|path| !path.exists() || plain_entry(ctx, &path))
        })
}

fn onet_key() -> Value {
    json!(["profession-onet", ONET, 1])
}

fn rates_key() -> Value {
    json!(["profession-rates", RATES])
}

fn cache_file(ctx: &Context, key: &Value) -> Result<PathBuf, &'static str> {
    let parts = key
        .as_array()
        .ok_or("ValueError")?
        .iter()
        .map(careerbrew_setup::value::to_canon)
        .collect::<Vec<_>>();
    helpers::cache_path(&ctx.root, &parts).map_err(|_| "ValueError")
}

impl PublicReads<'_> {
    fn cached(
        &mut self,
        key: Value,
        ttl: f64,
        read: impl FnOnce(&Self) -> Result<Value, &'static str>,
    ) -> Result<Value, &'static str> {
        let path = cache_file(self.ctx, &key)?;
        let now = || {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|stamp| stamp.as_secs_f64())
                .map_err(|_| "OSError")
        };
        if !self.fresh && path.exists() {
            if !plain_entry(self.ctx, &path) {
                self.odd = true;
                return Err("ValueError");
            }
            let entry = self
                .ctx
                .store()
                .read_json(&path, Canon::Null, false)
                .map_err(|_| "VaultError")?;
            let entry = careerbrew_setup::value::from_canon(&entry);
            let created = entry["at"].as_f64().ok_or("ValueError")?;
            if ttl == f64::INFINITY || now()? - created < ttl {
                return entry.get("value").cloned().ok_or("KeyError");
            }
        }
        let value = read(self)?;
        self.caches.push((
            path,
            careerbrew_setup::value::to_canon(&json!({"at":now()?, "value":value})),
        ));
        Ok(value)
    }

    fn get(&self, url: &str) -> Result<Vec<u8>, &'static str> {
        self.transport
            .within(Duration::from_secs(30))
            .get_bytes(url, self.allowed.as_deref())
            .map_err(|error: SourceError| error.class)
    }

    fn csv(&self, table: &str) -> Result<Vec<BTreeMap<String, String>>, &'static str> {
        let data = self.get(&format!("{ONET}{table}.csv"))?;
        let data = data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&data);
        let rows = csv::ReaderBuilder::new()
            .flexible(true)
            .from_reader(data)
            .deserialize()
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "ValueError")?;
        if rows.is_empty() {
            return Err("ValueError");
        }
        Ok(rows)
    }

    fn occupations(&self) -> Result<Value, &'static str> {
        let get =
            |row: &BTreeMap<String, String>, key: &str| row.get(key).cloned().ok_or("KeyError");
        let mut occupations = BTreeMap::<String, Occupation>::new();
        for row in self.csv("occupation_data")? {
            occupations.insert(
                get(&row, CODE)?,
                Occupation {
                    title: get(&row, "Title")?,
                    ..Occupation::default()
                },
            );
        }
        for row in self.csv("job_titles")? {
            if let Some(occupation) = occupations.get_mut(&get(&row, CODE)?) {
                occupation.titles.push(get(&row, "Job Title")?);
            }
        }
        for row in self.csv("education")? {
            if let Some(occupation) = occupations.get_mut(&get(&row, CODE)?) {
                if get(&row, "Scale ID")? != "RL" {
                    continue;
                }
                let category = get(&row, "Category")?
                    .parse::<usize>()
                    .map_err(|_| "ValueError")?;
                let level = [0, 1, 1, 1, 1, 2, 2, 3, 3, 4, 4, 4]
                    .get(category.checked_sub(1).ok_or("KeyError")?)
                    .ok_or("KeyError")?;
                let value = get(&row, "Data Value")?
                    .parse::<f64>()
                    .map_err(|_| "ValueError")?;
                let total = occupation.education.entry(level.to_string()).or_default();
                *total = careerbrew_projects::python_round(*total + value, 2);
            }
        }
        for row in self.csv("software_skills")? {
            if let Some(occupation) = occupations.get_mut(&get(&row, CODE)?) {
                if get(&row, "In Demand")? == "Y" || get(&row, "Hot Technology")? == "Y" {
                    occupation.tools.push(get(&row, "Workplace Example")?);
                }
            }
        }
        for row in self.csv("knowledge")? {
            if let Some(occupation) = occupations.get_mut(&get(&row, CODE)?) {
                if get(&row, "Scale ID")? == "IM" {
                    let value = get(&row, "Data Value")?
                        .parse::<f64>()
                        .map_err(|_| "ValueError")?;
                    occupation
                        .knowledge
                        .insert(get(&row, "Element Name")?, value);
                }
            }
        }
        serde_json::to_value(occupations).map_err(|_| "ValueError")
    }

    fn rates(&self) -> Result<Value, &'static str> {
        let document: Value =
            serde_json::from_slice(&self.get(RATES)?).map_err(|_| "ValueError")?;
        let day = document["observations"]
            .as_array()
            .ok_or("KeyError")?
            .iter()
            .max_by_key(|row| row["d"].as_str().unwrap_or_default())
            .ok_or("ValueError")?;
        let mut rates = Map::new();
        rates.insert("CAD".into(), json!(1.0));
        for (name, value) in day.as_object().ok_or("ValueError")? {
            if let Some(code) = name
                .strip_prefix("FX")
                .and_then(|rest| rest.strip_suffix("CAD"))
                .filter(|code| {
                    code.len() == 3 && code.bytes().all(|letter| letter.is_ascii_uppercase())
                })
            {
                let rate = value["v"]
                    .as_str()
                    .and_then(|rate| rate.parse::<f64>().ok())
                    .or_else(|| value["v"].as_f64())
                    .ok_or("ValueError")?;
                if !rate.is_normal() {
                    return Err("ZeroDivisionError");
                }
                rates.insert(code.into(), json!(1.0 / rate));
            }
        }
        Ok(Value::Object(rates))
    }
}

pub(super) fn phrase_pattern(name: &str) -> String {
    let escaped = name
        .split_whitespace()
        .map(regex::escape)
        .collect::<Vec<_>>()
        .join(r"[\s/-]+");
    format!(r"(?<!\w){escaped}(?:e?s)?(?!\w)")
}

fn phrase(name: &str) -> Re {
    Re::new(&phrase_pattern(name), true)
}

fn single(name: &str) -> String {
    let name = regex::Regex::new(r"\s*\(.*?\)")
        .expect("parenthetical title")
        .replace_all(name, "");
    let name = careerbrew_tutor::casefold(strip(name.split(',').next().unwrap_or_default()));
    if name.ends_with('s') && !name.ends_with("ss") {
        name[..name.len() - 1].to_owned()
    } else {
        name
    }
}

fn occupations_for<'a>(name: &str, table: &'a BTreeMap<String, Occupation>) -> Vec<&'a str> {
    let pattern = phrase(name);
    let asked = single(name);
    let mut found = Vec::new();
    for (code, occupation) in table {
        let title = pattern.search(&occupation.title);
        let matches = std::iter::once(&occupation.title)
            .chain(&occupation.titles)
            .filter(|name| single(name) == asked)
            .count();
        let hits = occupation
            .titles
            .iter()
            .filter(|name| pattern.search(name))
            .count();
        if title || matches > 0 || hits > 0 {
            found.push((
                single(&occupation.title) != asked,
                std::cmp::Reverse(matches),
                !title,
                std::cmp::Reverse(hits),
                code.as_str(),
            ));
        }
    }
    found.sort_unstable();
    found.into_iter().map(|(_, _, _, _, code)| code).collect()
}

fn meanings(query: &Query, table: &BTreeMap<String, Occupation>) -> ApiResult<Vec<Meaning>> {
    let mut out = Vec::new();
    for row in &query.4 {
        let (name, rest) = row.split_once('=').unwrap_or((row, ""));
        let (titles, code) = rest.split_once('@').unwrap_or((rest, ""));
        let (name, code) = (strip(name), strip(code));
        let full = format!("{code}.00");
        let code = if code.len() == 7 && table.contains_key(&full) {
            full.as_str()
        } else {
            code
        };
        if !code.is_empty() && !table.is_empty() && !table.contains_key(code) {
            return Err(refuse("use a valid O*NET 31.1 occupation code"));
        }
        let mut titles = titles
            .split(',')
            .map(strip)
            .filter(|part| !part.is_empty())
            .take(12)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if titles.is_empty() {
            titles.push(name.into());
        }
        let soc = if code.is_empty() {
            occupations_for(&titles[0], table)
                .into_iter()
                .next()
                .unwrap_or("")
        } else {
            code
        };
        out.push(Meaning {
            name: name.into(),
            titles,
            soc: soc.into(),
            slug: String::new(),
        });
    }
    if query.4.is_empty() {
        let asked = strip(&query.1);
        let pattern = phrase(asked);
        for code in occupations_for(asked, table).into_iter().take(5) {
            let occupation = &table[code];
            let mut titles = vec![single(&occupation.title)];
            for title in occupation
                .titles
                .iter()
                .filter(|title| pattern.search(title))
                .map(|title| single(title))
            {
                if !titles.contains(&title) && titles.len() < 12 {
                    titles.push(title);
                }
            }
            let name = if pattern.search(&occupation.title) {
                occupation.title.clone()
            } else {
                format!("{asked} ({})", occupation.title)
            };
            out.push(Meaning {
                name,
                titles,
                soc: code.into(),
                slug: String::new(),
            });
        }
        if out.is_empty() {
            out.push(Meaning {
                name: asked.into(),
                titles: vec![asked.into()],
                soc: String::new(),
                slug: String::new(),
            });
        }
    }
    if out.len() > 5 || out.iter().any(|meaning| meaning.name.is_empty()) {
        return Err(refuse("give 1 to 5 meanings, each with a name"));
    }
    let invalid = regex::Regex::new("[^a-z0-9]+").expect("meaning slug");
    let mut unique = BTreeSet::new();
    for row in &mut out {
        let name = careerbrew_tutor::casefold(&row.name);
        let slug = invalid.replace_all(&name, "-");
        row.slug = slug.trim_matches('-').chars().take(40).collect();
        if row.slug.is_empty() {
            row.slug = "meaning".into();
        }
        if !unique.insert(row.slug.clone()) {
            return Err(refuse("two meanings have the same name"));
        }
    }
    Ok(out)
}

/// The pinned checkout the reader runs from, and whether it is installed.
fn pinned(ctx: &Context, repo: &Path) -> Option<(PathBuf, String)> {
    let raw = fs::read_to_string(repo.join("config/career-ops.yaml")).ok()?;
    let value = careerbrew_vault::json_yaml::yaml_read(&raw).ok()?;
    let manifest = careerbrew_setup::value::from_canon(&value);
    let commit = manifest["commit"].as_str()?;
    let tag = manifest["tag"].as_str()?;
    let path = if let Some(path) =
        env::var_os("CAREERBREW_CAREER_OPS_DIR").filter(|path| !path.is_empty())
    {
        let path = PathBuf::from(path);
        if let Ok(relative) = path.strip_prefix("~") {
            ctx.home.join(relative)
        } else {
            path
        }
    } else {
        let base = env::var_os("XDG_DATA_HOME")
            .filter(|base| !base.is_empty())
            .map_or_else(|| ctx.home.join(".local/share"), PathBuf::from);
        base.join("careerbrew/career-ops")
            .join(format!("{tag}-{}", commit.get(..12)?))
    };
    Some((path, commit.to_owned()))
}

fn installed(path: &Path) -> bool {
    path.join("package.json").is_file()
}

/// The pin is readable and nothing is installed at it.
pub(super) fn reader_missing(ctx: &Context, repo: &Path) -> bool {
    pinned(ctx, repo).is_some_and(|(path, _)| !installed(&path))
}

fn board_rows(yaml: &str) -> Option<Vec<Value>> {
    let portals =
        careerbrew_setup::value::from_canon(&careerbrew_vault::json_yaml::yaml_read(yaml).ok()?);
    if portals.is_null() {
        return Some(Vec::new());
    }
    let portals = portals.as_object()?;
    let mut entries = Vec::new();
    for key in ["tracked_companies", "job_boards"] {
        let Some(rows) = portals.get(key).filter(|rows| !rows.is_null()) else {
            continue;
        };
        for entry in rows.as_array()? {
            entry.as_object()?;
            entries.push(entry.clone());
        }
    }
    Some(entries)
}

// A board can have both a public page and an API. Match either address,
// even when the two lists use different display names.
fn board_keys(entry: &Value) -> Vec<String> {
    let field = |key: &str| entry[key].as_str().unwrap_or("").trim();
    let mut keys = ["api", "careers_url", "url"]
        .into_iter()
        .map(field)
        .filter(|url| !url.is_empty())
        .map(|url| format!("url:{}", url.trim_end_matches('/')))
        .collect::<Vec<_>>();
    for key in ["slug", "channel"] {
        if !field(key).is_empty() {
            keys.push(format!("{}:{key}:{}", field("provider"), field(key)));
        }
    }
    if keys.is_empty() {
        keys.push(format!(
            "{}:name:{}",
            field("provider"),
            field("name").to_lowercase()
        ));
    }
    keys
}

fn posting_request(
    root: &Path,
    home: &Path,
    country: &str,
    meanings: &[Meaning],
) -> ApiResult<(Value, String)> {
    let mut entries = Vec::new();
    let mut seen = BTreeSet::new();
    let mut followed = 0;
    for (path, file, personal) in [
        (root.join("career-ops/portals.yml"), "portals.yml", true),
        (
            home.join("templates/portals.example.yml"),
            "portals.example.yml",
            false,
        ),
    ] {
        let yaml = match fs::read_to_string(path) {
            Ok(yaml) => yaml,
            Err(error) if personal && error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => {
                return Err(refuse(format!(
                    "Could not read {file}. Check its permissions."
                )))
            }
        };
        let boards = board_rows(&yaml).ok_or_else(|| {
            refuse(format!(
                "Could not read {file}. Check the tracked_companies and job_boards lists."
            ))
        })?;
        let enabled = |board: &Value| board["enabled"].as_bool().unwrap_or(true);
        if personal {
            // Apply exclusions before either list, regardless of row order.
            // An "on" row wins over an old "off" row of the same board.
            let on = boards
                .iter()
                .filter(|board| enabled(board))
                .flat_map(board_keys)
                .collect::<BTreeSet<_>>();
            seen.extend(
                boards
                    .iter()
                    .filter(|board| !enabled(board))
                    .flat_map(board_keys)
                    .filter(|key| !on.contains(key)),
            );
        }
        for board in boards.into_iter().filter(enabled) {
            let keys = board_keys(&board);
            if !keys.iter().any(|key| seen.contains(key)) {
                entries.push(board);
            }
            seen.extend(keys);
        }
        if personal {
            followed = entries.len();
        }
    }
    let extra = entries.len() - followed;
    let noun = |n| if n == 1 { "board" } else { "boards" };
    let source = if followed == 0 {
        format!("You follow no boards. The example list (portals.example.yml) has {extra} {}, so counts are a lower bound.", noun(extra))
    } else {
        format!("{followed} {} you follow (portals.yml) and {extra} additional {} from the example list (portals.example.yml)", noun(followed), noun(extra))
    };
    let phrases = meanings
        .iter()
        .flat_map(|meaning| &meaning.titles)
        .collect::<BTreeSet<_>>();
    if let Some(national) = match country {
        "CA" => Some("jobbankca"),
        "SE" => Some("platsbanken"),
        _ => None,
    } {
        let mut titles = Vec::new();
        for title in meanings
            .iter()
            .flat_map(|meaning| meaning.titles.iter().take(3))
        {
            if !titles.contains(&title) {
                titles.push(title);
            }
        }
        entries.push(json!({"name":national,"provider":national,(national):{"keywords":titles},"max_pages":2}));
    }
    Ok((
        json!({"entries":entries,"phrases":phrases,"hn_months":1}),
        source,
    ))
}

const READER_TIMEOUT: &str =
    "the posting reader took more than 10 minutes; ask about fewer meanings, or try again later";

fn postings(
    repo: &Path,
    checkout: &Path,
    request: &Value,
    read: impl FnOnce(Command, &str, Duration) -> (Option<String>, Duration),
) -> Result<Value, &'static str> {
    let empty = tempfile::tempdir().map_err(|_| "OSError")?;
    let mut reader = Command::new("node");
    reader
        .env_clear()
        .envs(
            ["PATH", "SYSTEMROOT", "TMPDIR"]
                .into_iter()
                .filter_map(|key| {
                    env::var_os(key)
                        .filter(|value| !value.is_empty())
                        .map(|value| (key, value))
                }),
        )
        .env("HOME", empty.path())
        .env("CAREER_OPS_ROOT", empty.path())
        .current_dir(empty.path())
        .arg(repo.join("crates/web/src/profession/career_ops_postings.mjs"))
        .arg(checkout);
    let limit = Duration::from_secs(600);
    let (answer, elapsed) = read(reader, &request.to_string(), limit);
    if answer.is_none() && elapsed >= limit {
        return Err(READER_TIMEOUT);
    }
    serde_json::from_str(&answer.ok_or("OSError")?).map_err(|_| "OSError")
}

#[test]
fn a_timed_out_posting_reader_explains_the_limit() {
    let repo = Path::new(".");
    let error = postings(repo, repo, &json!({}), |_, _, limit| {
        assert_eq!(limit, Duration::from_secs(600));
        (None, limit)
    })
    .unwrap_err();
    assert!(error.contains("more than 10 minutes"), "{error}");
    assert!(super::posting_reader_failure(error));
    assert_eq!(
        postings(repo, repo, &json!({}), |_, _, _| (None, Duration::ZERO)),
        Err("OSError")
    );
}

/// Prepare the report and its cache writes. A handover cannot commit a cache.
pub(super) fn collect(
    ctx: &Context,
    repo: &Path,
    request: &Value,
    read: impl FnOnce(Command, &str, Duration) -> (Option<String>, Duration),
) -> Option<ApiResult<Read>> {
    let query: Query = serde_json::from_value(request.clone()).ok()?;
    let (home, commit) = pinned(ctx, repo).filter(|(path, _)| installed(path))?;
    let terms = careerbrew_feed::sources::redaction_terms(&ctx.root).ok()?;
    let clean = std::iter::once(query.0.as_str())
        .chain(std::iter::once(query.1.as_str()))
        .chain(query.4.iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join("\n");
    if careerbrew_policy::assert_clean(
        &careerbrew_policy::Rules::python(),
        &clean,
        "a public job search",
        &terms,
    )
    .is_err()
    {
        return Some(Err(refuse(
            "blocked: the public job search contains a sensitive term",
        )));
    }
    let transport = transport::Transport::from_env();
    if transport.requires_proxy_handoff() {
        return None;
    }
    let mut reads = PublicReads {
        ctx,
        transport,
        allowed: careerbrew_sources::allowed_hosts().ok()?,
        fresh: query.5,
        caches: Vec::new(),
        odd: false,
    };
    let mut unread = Vec::new();
    let mut recorded = |name: &str, result: Result<Value, &'static str>| match result {
        Ok(value) => value,
        Err(error) => {
            unread.push(json!({"name":name,"provider":"","read":0,"error":error}));
            json!({})
        }
    };
    let table: BTreeMap<String, Occupation> = serde_json::from_value(recorded(
        "O*NET 31.1",
        reads.cached(onet_key(), f64::INFINITY, PublicReads::occupations),
    ))
    .ok()?;
    let meanings = match meanings(&query, &table) {
        Ok(meanings) => meanings,
        Err(error) => return Some(Err(error)),
    };
    let from = strip(&query.0);
    let from_soc = occupations_for(from, &table)
        .into_iter()
        .next()
        .unwrap_or("");
    let question = json!({"from":from,"to":strip(&query.1),"country":query.2,"place":query.3,"meanings":meanings,"from_soc":from_soc});
    let at = crate::token::local_now(ctx)
        .with_timezone(&chrono::Utc)
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    let (request, board_source) = match posting_request(&ctx.root, &home, &query.2, &meanings) {
        Ok(request) => request,
        Err(error) => return Some(Err(error)),
    };
    let kept = reads.caches.len();
    let reply = match reads.cached(json!(["profession-postings", commit, request]), DAY, |_| {
        postings(repo, &home, &request, read)
    }) {
        Ok(reply) => reply,
        Err(READER_TIMEOUT) => return Some(Err(refuse(READER_TIMEOUT))),
        Err(_) => return None,
    };
    let mut boards = reply["boards"].as_array()?.clone();
    if boards
        .iter()
        .all(|board| careerbrew_day::truthy(board.get("error")))
    {
        return Some(Err(refuse(
            "no job source could be read, so nothing was saved; check the network and try again",
        )));
    }
    // A reply from an outage must not answer for a day.
    let failed = boards
        .iter()
        .filter(|board| careerbrew_day::truthy(board.get("error")))
        .count();
    if failed * 2 > boards.len() {
        reads.caches.truncate(kept);
    }
    let country = super::rules::country(&query.2)?;
    let rows = super::classify::rows(&reply, &meanings, &table, country, &query.3)?;
    let rates = recorded(
        "Bank of Canada rates",
        reads.cached(rates_key(), DAY, PublicReads::rates),
    );
    if reads.odd {
        return None;
    }
    boards.append(&mut unread);
    let seed = helpers::digest(&[careerbrew_setup::value::to_canon(&question)]).ok()?;
    let mut occupations = Map::new();
    for code in std::iter::once(from_soc).chain(meanings.iter().map(|meaning| meaning.soc.as_str()))
    {
        if let Some(occupation) = table.get(code) {
            occupations.insert(code.into(), json!({"title":occupation.title,"education":occupation.education,"knowledge":occupation.knowledge}));
        }
    }
    let samples = super::compute::samples(
        &rows,
        meanings.iter().map(|meaning| meaning.slug.as_str()),
        country,
        &seed[..8],
    )?;
    let sources = SOURCES
        .iter()
        .map(|&(name, url, terms)| {
            let name = if name == "Company job boards" {
                board_source.as_str()
            } else {
                name
            };
            json!({"name":name,"url":url,"terms":terms})
        })
        .collect::<Vec<_>>();
    Some(Ok(Read {
        report: json!({
            "version":1,"id":format!("{}-{}", &at[..10], &seed[..8]),"at":at,
            "question":question,"boards":boards,"rates":rates,"occupations":occupations,
            "rows":rows,"sources":sources,"samples":samples
        }),
        caches: reads.caches,
    }))
}

#[test]
fn timeout_reaches_the_caller_once_without_partial_writes() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    if env::var_os("CB_TEST_READER_LIMIT").is_none() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::create_dir_all(root.join("data/jobs")).unwrap();
        fs::create_dir_all(root.join("checkout/templates")).unwrap();
        fs::write(root.join("data/.plaintext"), "").unwrap();
        fs::write(root.join("data/profile.yaml"), "name: Synthetic\n").unwrap();
        fs::write(root.join("checkout/package.json"), "{}").unwrap();
        fs::write(
            root.join("checkout/templates/portals.example.yml"),
            "tracked_companies:\n- {name: Sample board, provider: sample}\n",
        )
        .unwrap();
        let child = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "profession::public::timeout_reaches_the_caller_once_without_partial_writes",
            ])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("CB_TEST_READER_LIMIT", "1")
            .env("HOME", root)
            .env("CAREERBREW_HOME", root.join("data"))
            .env("CAREERBREW_KEY_FILE", root.join("key"))
            .env("CAREERBREW_CAREER_OPS_DIR", root.join("checkout"))
            .env("CAREERBREW_HTTP_FIXTURES", repo.join("tests/fixtures/http"))
            .output()
            .unwrap();
        assert!(
            child.status.success() && String::from_utf8_lossy(&child.stdout).contains("1 passed"),
            "{child:?}"
        );
        return;
    }
    let ctx = Context::from_env().unwrap();
    let body = json!({"from":"software developer","to":"AI engineer","country":"CA","place":"remote",
        "meanings":["AI engineer=ai engineer@15-2051.00"],"fresh":true,"me":{"education":"bachelor"}});
    let fields = super::request_fields(body.to_string().as_bytes())
        .ok()
        .unwrap();
    let mut calls = 0;
    let result = super::check_saved_with(&ctx, &fields, |request| {
        collect(&ctx, &repo, request, |_, _, limit| {
            calls += 1;
            (None, limit)
        })
    });
    let Some(Err(error)) = result else {
        panic!("expected a refusal without handover")
    };
    assert_eq!(calls, 1);
    assert_eq!(error.status, 400);
    assert_eq!(error.message, READER_TIMEOUT);
    assert!(!ctx.root.join(super::INPUTS).exists());
    assert!(!ctx.root.join(super::FOLDER).exists());
    assert!(!cache_file(&ctx, &onet_key()).unwrap().exists());
}
