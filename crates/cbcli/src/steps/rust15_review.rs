//! Verify a question's GitHub review with its configured connector.
use super::super::rust29b_connectors::Conn;
use super::super::Ctx;
use careerbrew_vault::canon::Canon;
use careerbrew_workday::questions::{LocalRechecks, RecheckProvider};
use serde_json::Value;
use std::path::Path;
use std::sync::LazyLock;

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
        if connector.is_some()
            && careerbrew_sources::transport::Transport::from_env().requires_proxy_handoff()
        {
            return None;
        }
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

fn recheck(
    root: &Path,
    url: &str,
    cfg: &Canon,
    allowed: Option<&[String]>,
) -> Option<(&'static str, &'static str)> {
    use careerbrew_sources::http::{check_host, parse_url};

    let link = pull(url)?;
    let api = match super::get(cfg, "api") {
        None | Some(Canon::Null) => "https://api.github.com",
        Some(Canon::Str(api)) if api.is_empty() => "https://api.github.com",
        Some(Canon::Str(api)) => api.trim_end_matches('/'),
        _ => return None,
    };
    let origin = parse_url(api).ok()?;
    let web = origin.host.strip_prefix("api.").unwrap_or(&origin.host);
    if origin.scheme != "https" || api.contains(['?', '#']) || !web.eq_ignore_ascii_case(link.host)
    {
        return None;
    }
    check_host(api, allowed).ok()?;
    let mut client = Conn::new()?;
    let Canon::Str(reference) = super::get(cfg, "token")? else {
        return None;
    };
    let token = match careerbrew_sources::transport::secret(reference) {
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
    let state = client.http_json(&endpoint, &auth).ok()?;
    let reported = pull(state["html_url"].as_str()?)?;
    if !reported.host.eq_ignore_ascii_case(link.host)
        || !reported.owner.eq_ignore_ascii_case(link.owner)
        || !reported.repository.eq_ignore_ascii_case(link.repository)
        || reported.number != link.number
        || state["number"].as_u64()? != link.number.parse::<u64>().ok()?
    {
        return None;
    }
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
    let reviews = client
        .http_json(&format!("{endpoint}/reviews?per_page=100"), &auth)
        .ok()?;
    let reviews = reviews.as_array()?;
    if reviews.len() >= 100 {
        return None;
    }
    let mut responded = false;
    for review in reviews {
        match review["state"].as_str()? {
            "PENDING" | "DISMISSED" => continue,
            "APPROVED" | "CHANGES_REQUESTED" | "COMMENTED" => {}
            _ => return None,
        }
        let (name, human) = login(&review["user"])?;
        if !matches!(
            careerbrew_workexec::parse_iso(review["submitted_at"].as_str()?),
            Some(careerbrew_workexec::Stamp::Aware(_))
        ) {
            return None;
        }
        responded |= human && !same_login(name, author);
    }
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

    fn review_pr(
        &self,
        root: &Path,
        url: &str,
        _deadline: Option<f64>,
    ) -> careerbrew_projects::Result<(String, String)> {
        let (state, why) = self
            .connector
            .as_ref()
            .and_then(|cfg| recheck(root, url, cfg, self.allowed.as_deref()))
            .unwrap_or(UNKNOWN);
        Ok((state.to_owned(), why.to_owned()))
    }
}
