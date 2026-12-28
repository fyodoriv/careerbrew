//! Verify a question's GitHub review with its configured connector.
use super::super::Ctx;
use careerbrew_sources::transport::Transport;
use careerbrew_vault::canon::Canon;
use careerbrew_workday::questions::{LocalRechecks, RecheckProvider};
use serde_json::Value;
use std::collections::BTreeSet;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

const UNKNOWN: (&str, &str) = ("unknown", "review recheck: could not verify PR state");

pub(super) struct Reviews {
    connector: Option<Canon>,
    allowed: Option<Vec<String>>,
}

impl Reviews {
    pub(super) fn prepare(ctx: &Ctx) -> Option<Self> {
        let plugins = careerbrew_setup::redaction::installed()?;
        let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
        let policy = careerbrew_setup::plugins::effective_policy().ok()?;
        let enabled = match &policy["allowed_connectors"] {
            Value::Null => true,
            Value::Array(kinds) => kinds.iter().any(|kind| kind == "github"),
            _ => return None,
        };
        let allowed = match &policy["allowed_hosts"] {
            Value::Null => None,
            Value::Array(hosts) => Some(
                hosts
                    .iter()
                    .map(|host| host.as_str().map(str::to_owned))
                    .collect::<Option<_>>()?,
            ),
            _ => return None,
        };
        let connector = if enabled {
            super::super::rust28b2_collect::evidence_sources(&ctx.root, &vault.store(), &plugins)?
                .into_iter()
                .map(|(_, source)| source)
                .find(|source| {
                    super::get(source, "kind")
                        .is_some_and(|kind| matches!(kind, Canon::Str(kind) if kind == "github"))
                })
        } else {
            None
        };
        Some(Self { connector, allowed })
    }
}

#[derive(PartialEq, Eq)]
struct Pull<'a> {
    host: &'a str,
    owner: &'a str,
    repository: &'a str,
    number: &'a str,
}

fn pull(url: &str) -> Option<Pull<'_>> {
    static PR: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i-u)^https://([a-z0-9][a-z0-9.-]*)/([a-z0-9][a-z0-9-]*)/([a-z0-9_.-]+)/pull/([1-9][0-9]{0,15})$").expect("review PR pattern")
    });
    let fields = PR.captures(url)?;
    let field = |n| fields.get(n).map(|part| part.as_str());
    let repository = field(3)?;
    if matches!(repository, "." | "..") {
        return None;
    }
    Some(Pull {
        host: field(1)?,
        owner: field(2)?,
        repository,
        number: field(4)?,
    })
}

fn login(person: &Value) -> Option<(&str, bool)> {
    let name = person["login"].as_str().filter(|name| !name.is_empty())?;
    let human = match person["type"].as_str()? {
        "User" => true,
        "Bot" => false,
        _ => return None,
    };
    Some((name, human))
}

/// The connector's API, when it serves the link's host.
fn api_for<'a>(link: &Pull, cfg: &'a Canon) -> Option<&'a str> {
    use careerbrew_sources::http::parse_url;

    let api = match super::get(cfg, "api") {
        None | Some(Canon::Null) => "https://api.github.com",
        Some(Canon::Str(api)) if api.is_empty() => "https://api.github.com",
        Some(Canon::Str(api)) => api.trim_end_matches('/'),
        _ => return None,
    };
    let origin = parse_url(api).ok()?;
    let web = origin.host.strip_prefix("api.").unwrap_or(&origin.host);
    (origin.scheme == "https" && !api.contains(['?', '#']) && web.eq_ignore_ascii_case(link.host))
        .then_some(api)
}

/// One pull request that was read, and what reads more about it.
struct PrRead {
    client: Transport,
    auth: [(&'static str, String); 1],
    api: String,
    endpoint: String,
    state: Value,
}

fn read(
    root: &Path,
    link: &Pull,
    cfg: &Canon,
    allowed: Option<&[String]>,
    left: Option<Duration>,
) -> Option<PrRead> {
    use careerbrew_sources::http::check_host;

    let api = api_for(link, cfg)?;
    check_host(api, allowed).ok()?;
    // Both reads end with the time that is left (#2321).
    let client = match left {
        Some(left) => Transport::from_env().within(left),
        None => Transport::from_env(),
    };
    let Canon::Str(reference) = super::get(cfg, "token")? else {
        return None;
    };
    let secret = match left {
        // The token tool gets only the time that is left (#2321).
        Some(left) => careerbrew_sources::transport::secret_within(reference, left),
        None => careerbrew_sources::transport::secret(reference),
    };
    let token = match secret {
        Ok(token) => token,
        Err(error) => {
            if error.class == "MissingSecretError" {
                let kind = careerbrew_vault::secrets::backend_of(reference).ok()?;
                let _ = careerbrew_workday::emit(
                    root,
                    "secret.missing",
                    serde_json::json!({"source_kind": kind}),
                );
            }
            return None;
        }
    };
    let auth = [("Authorization", format!("Bearer {token}"))];
    let endpoint = format!(
        "{api}/repos/{}/{}/pulls/{}",
        link.owner, link.repository, link.number
    );
    let state = client
        .get_json_no_redirect(&endpoint, &auth, allowed)
        .ok()?;
    let reported = pull(state["html_url"].as_str()?)?;
    if !reported.host.eq_ignore_ascii_case(link.host)
        || !reported.owner.eq_ignore_ascii_case(link.owner)
        || !reported.repository.eq_ignore_ascii_case(link.repository)
        || reported.number != link.number
        || state["number"].as_u64()? != link.number.parse::<u64>().ok()?
    {
        return None;
    }
    Some(PrRead {
        client,
        auth,
        api: api.to_owned(),
        endpoint,
        state,
    })
}

/// One posted review: state, user name, whether a person, time.
type Submitted = (String, String, bool, chrono::DateTime<chrono::FixedOffset>);

/// The reviews that count, with their state, author and time. None when the
/// list cannot be trusted or has a second page.
fn submitted(read: &PrRead, allowed: Option<&[String]>) -> Option<Vec<Submitted>> {
    let url = format!("{}/reviews?per_page=100", read.endpoint);
    let reviews = read
        .client
        .get_json_no_redirect(&url, &read.auth, allowed)
        .ok()?;
    let reviews = reviews.as_array()?;
    if reviews.len() >= 100 {
        return None;
    }
    let mut found = Vec::new();
    for review in reviews {
        let state = review["state"].as_str()?;
        match state {
            "PENDING" | "DISMISSED" => continue,
            "APPROVED" | "CHANGES_REQUESTED" | "COMMENTED" => {}
            _ => return None,
        }
        let (name, human) = login(&review["user"])?;
        let Some(careerbrew_workexec::Stamp::Aware(at)) =
            careerbrew_workexec::parse_iso(review["submitted_at"].as_str()?)
        else {
            return None;
        };
        found.push((state.to_owned(), name.to_owned(), human, at));
    }
    Some(found)
}

/// What the question asks the owner to do on the PR, when a posted review
/// answers it: any review, or only an approval. A merge ask waits for the
/// merge.
fn asked_review(question: &str) -> Option<&'static [&'static str]> {
    let words = question
        .split_whitespace()
        .filter(|part| !part.contains("://"))
        .flat_map(|part| part.split(|c: char| !c.is_alphanumeric()))
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>();
    let has = |word: &str| words.iter().any(|w| w == word);
    if has("merge") {
        None
    } else if has("approve") {
        Some(&["APPROVED"])
    } else if has("review") {
        Some(&["APPROVED", "CHANGES_REQUESTED", "COMMENTED"])
    } else {
        None
    }
}

/// A plain link's answer: closed, or None while the agent has to look.
/// The outer None: GitHub could not be read.
fn linked(
    read: &PrRead,
    question: &Value,
    allowed: Option<&[String]>,
) -> Option<Option<(&'static str, &'static str)>> {
    let merged = read.state["merged"].as_bool()?;
    match read.state["state"].as_str()? {
        "closed" => return Some(Some(("closed", "recheck: the PR is merged or closed"))),
        "open" if !merged => {}
        _ => return None,
    }
    let Some(counted) = asked_review(question["text"].as_str().unwrap_or_default()) else {
        return Some(None);
    };
    let Some(careerbrew_workexec::Stamp::Aware(asked)) = question["createdAt"]
        .as_str()
        .and_then(careerbrew_workexec::parse_iso)
    else {
        return Some(None);
    };
    let owner = read
        .client
        .get_json_no_redirect(&format!("{}/user", read.api), &read.auth, allowed)
        .ok()?;
    let owner = owner["login"].as_str().filter(|name| !name.is_empty())?;
    // The owner's own PR: a reply there is no review that was asked for.
    if same_login(owner, read.state["user"]["login"].as_str()?) {
        return Some(None);
    }
    let posted = submitted(read, allowed)?
        .iter()
        .any(|(state, name, _, at)| {
            same_login(name, owner) && counted.contains(&state.as_str()) && *at >= asked
        });
    Some(posted.then_some(("closed", "recheck: your review is posted")))
}

fn recheck(
    root: &Path,
    url: &str,
    cfg: &Canon,
    allowed: Option<&[String]>,
    left: Option<Duration>,
) -> Option<(&'static str, &'static str)> {
    let link = pull(url)?;
    let read = read(root, &link, cfg, allowed, left)?;
    let state = &read.state;
    let merged = state["merged"].as_bool()?;
    match state["state"].as_str()? {
        "closed" => return Some(("closed", "review recheck: PR is closed")),
        "open" if !merged => {}
        _ => return None,
    }
    let author = state["user"]["login"]
        .as_str()
        .filter(|author| !author.is_empty())?;
    let reviewers = state["requested_reviewers"]
        .as_array()?
        .iter()
        .map(login)
        .collect::<Option<Vec<_>>>()?;
    let teams = state["requested_teams"].as_array()?;
    if !teams
        .iter()
        .all(|team| team["slug"].as_str().is_some_and(|slug| !slug.is_empty()))
    {
        return None;
    }
    if !teams.is_empty()
        || reviewers
            .iter()
            .any(|(name, human)| *human && !same_login(name, author))
    {
        return Some(("closed", "review recheck: reviewer requested"));
    }
    let responded = submitted(&read, allowed)?
        .iter()
        .any(|(_, name, human, _)| *human && !same_login(name, author));
    Some(if responded {
        ("closed", "review recheck: reviewer has responded")
    } else {
        ("open", "review recheck: still open")
    })
}

fn same_login(a: &str, b: &str) -> bool {
    careerbrew_learn::casefold(a) == careerbrew_learn::casefold(b)
}

impl RecheckProvider for Reviews {
    fn signin(&self, root: &Path, command: &str) -> careerbrew_projects::Result<(bool, String)> {
        super::super::rust28b::day::rest::StartRechecks.signin(root, command)
    }

    fn may_run(&self, root: &Path, source: &str) -> careerbrew_projects::Result<bool> {
        LocalRechecks.may_run(root, source)
    }

    fn link_pr(
        &self,
        root: &Path,
        question: &Value,
        deadline: Option<f64>,
    ) -> careerbrew_projects::Result<Option<(String, String)>> {
        let url = question["recheck"].as_str().unwrap_or_default();
        // No connector for this host: the agent checks the link, as before.
        let (Some(link), Some(cfg)) = (pull(url), self.connector.as_ref()) else {
            return Ok(None);
        };
        if api_for(&link, cfg).is_none() {
            return Ok(None);
        }
        let left = deadline.map(|seconds| Duration::from_secs_f64(seconds.max(0.0)));
        let allowed = self.allowed.as_deref();
        let found = read(root, &link, cfg, allowed, left)
            .and_then(|read| linked(&read, question, allowed))
            .unwrap_or(Some((
                "unknown",
                "recheck: could not read GitHub, so the question stays open",
            )));
        Ok(found.map(|(state, why)| (state.to_owned(), why.to_owned())))
    }

    fn review_pr(
        &self,
        root: &Path,
        url: &str,
        // The seconds that are left for this recheck.
        deadline: Option<f64>,
    ) -> careerbrew_projects::Result<(String, String)> {
        let left = deadline.map(|seconds| Duration::from_secs_f64(seconds.max(0.0)));
        let (state, why) = self
            .connector
            .as_ref()
            .and_then(|cfg| recheck(root, url, cfg, self.allowed.as_deref(), left))
            .unwrap_or(UNKNOWN);
        Ok((state.to_owned(), why.to_owned()))
    }
}

const MAX_INVENTORY_BYTES: usize = 256 * 1024;

/// `review_cycle.run`: close verified review questions and offer at most one
/// question per eligible PR. False when the inventory cannot be trusted.
pub(super) fn cycle(ctx: &Ctx, reviews: &Reviews, step: &Value, seconds: f64) -> bool {
    run_cycle(ctx, reviews, step, seconds).is_some()
}

fn run_cycle(ctx: &Ctx, reviews: &Reviews, step: &Value, seconds: f64) -> Option<()> {
    use careerbrew_workday::questions;
    let budget = Duration::from_secs_f64(seconds.max(0.0));
    let deadline = Instant::now() + careerbrew_workday::wait_limit(budget);
    let root = ctx.root.as_path();
    let text = |value: &Value, key: &str| value[key].as_str().unwrap_or_default().to_owned();
    let name = text(step, "step");
    let source = match text(step, "from") {
        from if from == "settings" => "owner".to_owned(),
        from => from,
    };
    let identity = |url: &str| pull(url).map(|_| url.to_lowercase());
    let mut existing = BTreeSet::new();
    let today = careerbrew_workday::today();
    for question in questions::open_records(root, today).ok()? {
        let recheck = text(&question, "recheck");
        if questions::kind(&recheck) != "review-pr" {
            continue;
        }
        let Some(known) = recheck.split_once(' ').and_then(|(_, url)| identity(url)) else {
            continue;
        };
        existing.insert(known);
        if text(&question, "step") == name && text(&question, "source") == source {
            let left = deadline.saturating_duration_since(Instant::now());
            let (state, why) =
                questions::check_one(root, &question, reviews, Some(left.as_secs_f64())).ok()?;
            // A late answer is discarded and never closes a record.
            if Instant::now() >= deadline {
                return None;
            }
            if state == "closed" {
                let day = text(&question, "day").parse().ok()?;
                questions::close(root, &text(&question, "id"), &why, day, Some(&question)).ok()?;
            }
        }
        if Instant::now() >= deadline {
            return None;
        }
    }
    let rows = inventory(&text(step, "review_ask_cycle"), deadline)?;
    let mut candidates: Vec<(String, bool)> = Vec::new();
    for row in &rows {
        let url = identity(row.as_object()?.get("url")?.as_str()?)?;
        let ready = [
            ("owned", true),
            ("open", true),
            ("draft", false),
            ("checks_green", true),
            ("mergeable", true),
            ("threads_resolved", true),
            ("reviewer_requested", false),
            ("review_submitted", false),
        ]
        .iter()
        .all(|(key, expected)| row[*key] == Value::Bool(*expected));
        match candidates.iter_mut().find(|(known, _)| *known == url) {
            Some((_, all)) => *all &= ready,
            None => candidates.push((url, ready)),
        }
    }
    for (url, ready) in candidates {
        if Instant::now() >= deadline {
            return None;
        }
        let ask = format!("Draft a review ask for {url}?");
        if ready && !existing.contains(&url) && ask.chars().count() <= questions::MAX_TEXT {
            questions::add(
                root,
                &name,
                &ask,
                None,
                "",
                &format!("careerbrew:review-pr {url}"),
                &source,
                careerbrew_workday::today(),
            )
            .ok()?;
        }
    }
    Some(())
}

/// The approved step's PR list, read from its own process group.
fn inventory(command: &str, deadline: Instant) -> Option<Vec<Value>> {
    let mut argv = careerbrew_voice::shlex::split(command).ok()?;
    let mut dir = None;
    // A setting that still names the retired script runs the Rust program.
    if let Some(at) = argv.iter().position(|word| {
        Path::new(word)
            .file_name()
            .is_some_and(|name| name == "review-github-inventory.py")
            && !Path::new(word).exists()
    }) {
        // The checkout itself, never a Python in it: the program needs none.
        dir = Some(crate::steps::rust28a::checkout_root()?);
        let mut build: Vec<String> = [
            "cargo",
            "run",
            "--quiet",
            "--locked",
            "--release",
            "-p",
            "careerbrew-cli",
            "--bin",
            "review-github-inventory",
            "--",
        ]
        .map(str::to_owned)
        .to_vec();
        build.extend(argv.drain(at + 1..));
        argv = build;
    }
    if Instant::now() >= deadline {
        return None;
    }
    let (program, args) = argv.split_first()?;
    let mut process = Command::new(program);
    process
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .env(careerbrew_workexec::watch::SKIP_ENV, "skip")
        .env("CAREERBREW_REVIEW_GROUP_OWNER", "1")
        .process_group(0);
    if let Some(dir) = dir {
        process.current_dir(dir);
    }
    let mut child = process.spawn().ok()?;
    let stdout = child.stdout.take()?;
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut data = Vec::new();
        let read = stdout
            .take(MAX_INVENTORY_BYTES as u64 + 1)
            .read_to_end(&mut data);
        let _ = send.send(read.map(|_| data));
    });
    let data = receive
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .ok()
        .and_then(std::io::Result::ok)
        .filter(|data| data.len() <= MAX_INVENTORY_BYTES);
    let mut status = None;
    if data.is_some() {
        while status.is_none() && Instant::now() < deadline {
            status = child.try_wait().ok()?;
            if status.is_none() {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
    // Stop the whole group: a step must not leave a child behind.
    let group = libc::pid_t::try_from(child.id()).ok()?;
    crate::review_inventory::stop_owned_group(&mut child, false, &mut || {
        // SAFETY: killpg reads two integers and touches no memory.
        if unsafe { libc::killpg(group, libc::SIGKILL) } == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    })
    .ok()?;
    if !status?.success() {
        return None;
    }
    let body: Value = serde_json::from_slice(&data?).ok()?;
    (body["complete"] == Value::Bool(true))
        .then(|| body["pull_requests"].as_array().cloned())
        .flatten()
}
