//! `jobs levels-sign-in`: the levels.fyi sign-in (OAuth 2.1 with PKCE, RFC
//! 7636, and a loopback redirect, RFC 8252) and the renewal before a scan
//! (#414). The tokens go to the Keychain and to levels.fyi only: never to a
//! log, an event or an answer. No client secret and no shared token exist.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use super::rust16::out;
use super::rust19levels::{server_from, ENDPOINT};
use super::rust24::emit;
use super::Ctx;
use crate::{args::Parsed, Outcome};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use careerbrew_sources::{
    http,
    transport::{delete_keychain, form_query, keychain_item, store_keychain, unquoted, Transport},
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub const STEP: super::Step = super::Step {
    id: "levels-sign-in",
    commands: &["jobs.levels-sign-in"],
    run,
};

/// The Keychain items. `ACCESS` is the one `jobs levels` reads by default.
const ACCESS: &str = "levels-fyi";
const CLIENT: &str = "levels-fyi-client";
const REFRESH: &str = "levels-fyi-refresh";
const AGENT: &str = "careerbrew/0.2 (personal job search)";
/// How long the sign-in page may take.
const WAIT: Duration = Duration::from_secs(300);
const AGAIN: &str = "sign in again: careerbrew jobs levels-sign-in";

/// A sign-in that was kept.
pub(super) struct Session {
    client: String,
    refresh: String,
}

/// One Keychain item. An item that cannot be read is not an absent one.
fn item(name: &str) -> Result<Option<String>, String> {
    keychain_item(name).map_err(|error| error.message)
}

fn whole(refresh: Option<String>, client: Option<String>) -> Option<Session> {
    refresh
        .zip(client)
        .map(|(refresh, client)| Session { client, refresh })
}

/// The kept sign-in, if the person made one.
pub(super) fn session() -> Result<Option<Session>, String> {
    Ok(whole(item(REFRESH)?, item(CLIENT)?))
}

/// The Keychain command can end well and write nothing, so read it back.
fn keep(name: &str, value: &str) -> Result<(), String> {
    store_keychain(name, value).map_err(|error| error.message)?;
    if item(name)?.as_deref() != Some(value) {
        return Err(
            "the Keychain did not keep the levels.fyi sign-in (unlock the login keychain)".into(),
        );
    }
    Ok(())
}

struct Levels {
    /// The server, `ENDPOINT` but in a test.
    base: String,
    allowed: Option<Vec<String>>,
    transport: Transport,
    /// How long the requests of one `transport` may take together.
    timeout: Duration,
}

struct Endpoints {
    issuer: String,
    /// The redirect then names the issuer (RFC 9207).
    names_issuer: bool,
    authorize: String,
    token: String,
    register: String,
    revoke: String,
}

fn levels() -> Result<Levels, String> {
    let allowed = careerbrew_sources::allowed_hosts().map_err(|error| error.message)?;
    http::check_host(ENDPOINT, allowed.as_deref()).map_err(|error| error.message)?;
    let (base, timeout) = server_from(std::env::var("CAREERBREW_LEVELS_URL").ok());
    let local = (base != ENDPOINT).then(|| vec!["127.0.0.1".to_owned()]);
    // A test sets a short limit, for its own server only.
    let timeout = std::env::var("CAREERBREW_LEVELS_SECONDS")
        .ok()
        .filter(|_| base != ENDPOINT)
        .and_then(|seconds| seconds.parse().ok())
        .map_or(timeout, Duration::from_secs);
    Ok(Levels {
        allowed: local.or(allowed),
        base,
        transport: Transport::from_env().within(timeout),
        timeout,
    })
}

impl Levels {
    /// What levels.fyi says about its sign-in. Every address must be its own:
    /// a token goes to no other server.
    fn endpoints(&self) -> Result<Endpoints, String> {
        let url = format!("{}.well-known/oauth-authorization-server", self.base);
        let body = self
            .transport
            .get_page(&url, AGENT, self.allowed.as_deref())
            .map_err(|error| format!("levels.fyi sign-in is unreachable ({})", error.class))?;
        let found: Value = serde_json::from_slice(&body)
            .map_err(|_| "levels.fyi did not describe its sign-in".to_owned())?;
        let address = |name: &str| {
            found[name]
                .as_str()
                .filter(|url| http::same_origin(url, &self.base))
                .map(str::to_owned)
                .ok_or_else(|| format!("levels.fyi names no {name} of its own"))
        };
        Ok(Endpoints {
            issuer: address("issuer")?,
            names_issuer: found["authorization_response_iss_parameter_supported"] == true,
            authorize: address("authorization_endpoint")?,
            token: address("token_endpoint")?,
            register: address("registration_endpoint")?,
            revoke: address("revocation_endpoint")?,
        })
    }

    /// The access and refresh tokens of one grant. An error never quotes the
    /// reply.
    fn grant(&self, url: &str, fields: &[(&str, &str)]) -> Result<(String, String), Refused> {
        let mut all = fields.to_vec();
        all.push(("resource", ENDPOINT));
        let reply = self
            .transport
            .post_form(url, &all, self.allowed.as_deref())
            .map_err(|_| Refused::Failed)?;
        if reply["error"] == "invalid_grant" {
            return Err(Refused::Grant);
        }
        let token = |name: &str| {
            reply[name]
                .as_str()
                .filter(|text| !text.is_empty() && !text.contains(char::is_whitespace))
                .map(str::to_owned)
        };
        let access = token("access_token").ok_or(Refused::Failed)?;
        // A server that does not rotate the refresh token sends none.
        let kept = fields.iter().find(|(name, _)| *name == "refresh_token");
        let refresh = token("refresh_token")
            .or_else(|| kept.map(|(_, value)| (*value).to_owned()))
            .ok_or(Refused::Failed)?;
        Ok((access, refresh))
    }
}

enum Refused {
    /// The sign-in no longer works.
    Grant,
    Failed,
}

/// A new access token for this scan. levels.fyi may also rotate the refresh
/// token, so both are kept.
pub(super) fn renew(session: &Session) -> Result<String, String> {
    let levels = levels()?;
    let endpoints = levels.endpoints()?;
    let fields = [
        ("grant_type", "refresh_token"),
        ("refresh_token", session.refresh.as_str()),
        ("client_id", session.client.as_str()),
    ];
    let (access, refresh) = levels
        .grant(&endpoints.token, &fields)
        .map_err(|why| match why {
            Refused::Grant => format!("levels.fyi no longer accepts this sign-in; {AGAIN}"),
            Refused::Failed => {
                "levels.fyi did not renew the sign-in; try again in a minute".to_owned()
            }
        })?;
    keep(REFRESH, &refresh)?;
    keep(ACCESS, &access)?;
    Ok(access)
}

fn random() -> Result<String, String> {
    let mut bytes = [0; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|_| "this computer gave no random number".to_owned())?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// The query of a `/callback` request. Any other request is not the answer.
fn callback(stream: &mut TcpStream) -> Option<String> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut reader = BufReader::new(Read::take(&mut *stream, 16 * 1024));
    let mut first = String::new();
    reader.read_line(&mut first).ok()?;
    // The whole head is read, so the close resets nothing.
    let mut line = String::new();
    while reader.read_line(&mut line).ok()? > 0 && !line.trim().is_empty() {
        line.clear();
    }
    let mut words = first.split_whitespace();
    if words.next()? != "GET" {
        return None;
    }
    let (path, query) = words.next()?.split_once('?')?;
    (path == "/callback").then(|| query.to_owned())
}

fn page(stream: &mut TcpStream, status: &str, text: &str) {
    // The terminal has the result, so a lost page changes nothing.
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
        text.len()
    );
}

/// The one answer of the browser. The port closes when this returns.
fn answer(listener: TcpListener) -> Result<String, String> {
    let gone = |_| "the sign-in answer could not be read".to_owned();
    listener.set_nonblocking(true).map_err(gone)?;
    let end = Instant::now() + WAIT;
    while Instant::now() < end {
        match listener.accept() {
            Ok((mut stream, _)) => match callback(&mut stream) {
                Some(query) => {
                    page(
                        &mut stream,
                        "200 OK",
                        "Close this tab and go back to the terminal.",
                    );
                    return Ok(query);
                }
                None => page(&mut stream, "404 Not Found", ""),
            },
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => return Err(gone(error)),
        }
    }
    Err("no sign-in answer came in 5 minutes; try again".into())
}

fn sign_in(mut levels: Levels) -> Result<(), String> {
    let endpoints = levels.endpoints()?;
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|_| "no port is free for the sign-in answer".to_owned())?;
    let port = listener
        .local_addr()
        .map_err(|_| "no port is free for the sign-in answer".to_owned())?
        .port();
    let redirect = format!("http://127.0.0.1:{port}/callback");
    let registration = json!({
        "client_name": "careerbrew",
        "redirect_uris": [redirect],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
        "scope": "mcp",
    });
    let registered = levels
        .transport
        .post_json_as_urllib(
            &endpoints.register,
            &[("Accept", "application/json".to_owned())],
            &registration,
            levels.allowed.as_deref(),
        )
        .map_err(|error| format!("levels.fyi did not register careerbrew ({})", error.class))?;
    let client = registered["client_id"]
        .as_str()
        .filter(|id| !id.is_empty() && !id.contains(char::is_whitespace))
        .ok_or("levels.fyi did not register careerbrew")?;
    let (state, verifier) = (random()?, random()?);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let query = form_query(&[
        ("response_type", "code"),
        ("client_id", client),
        ("redirect_uri", &redirect),
        ("scope", "mcp"),
        ("state", &state),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
        ("resource", ENDPOINT),
    ]);
    let url = format!("{}?{query}", endpoints.authorize);
    eprintln!("Sign in to levels.fyi in your browser. If no page opens, open:\n{url}");
    careerbrew_web::server::open_browser(&url);
    let query = answer(listener)?;
    // The person took their time, so the limit starts again.
    levels.transport = levels.transport.within(levels.timeout);
    let field = |name: &str| {
        query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(key, _)| *key == name)
            .map(|(_, value)| unquoted(value))
    };
    if field("state").as_deref() != Some(state.as_str()) {
        return Err("the sign-in answer is not from this try, so it was refused".into());
    }
    if endpoints.names_issuer && field("iss").as_deref() != Some(endpoints.issuer.as_str()) {
        return Err("the sign-in answer is not from levels.fyi, so it was refused".into());
    }
    let code = field("code").ok_or("levels.fyi did not approve the sign-in")?;
    let fields = [
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("redirect_uri", redirect.as_str()),
        ("client_id", client),
        ("code_verifier", verifier.as_str()),
    ];
    let (access, refresh) = levels
        .grant(&endpoints.token, &fields)
        .map_err(|_| "levels.fyi gave no token for this sign-in; try again".to_owned())?;
    keep(CLIENT, client)?;
    keep(REFRESH, &refresh)?;
    keep(ACCESS, &access)
}

/// Remove the sign-in here, and ask levels.fyi to end it (RFC 7009). The
/// removal here does not wait for levels.fyi, but it must be confirmed.
fn revoke(session: Option<&Session>) -> Result<bool, String> {
    let ended = session.is_some_and(|session| {
        let sent = levels().and_then(|levels| {
            let endpoints = levels.endpoints()?;
            let fields = [
                ("token", session.refresh.as_str()),
                ("token_type_hint", "refresh_token"),
                ("client_id", session.client.as_str()),
            ];
            levels
                .transport
                .post_form_status(&endpoints.revoke, &fields, levels.allowed.as_deref())
                .map_err(|error| error.message)
        });
        sent.is_ok()
    });
    // `REFRESH` goes last: a try that stops early can run again.
    for name in [ACCESS, CLIENT, REFRESH] {
        delete_keychain(name).map_err(|error| error.message)?;
        if item(name)
            .map_err(|why| format!("{why}; the removal of {name} is not confirmed"))?
            .is_some()
        {
            return Err(format!(
                "the Keychain still holds {name}; remove it in Keychain Access"
            ));
        }
    }
    Ok(ended)
}

fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let machine = super::rust18::peek_map_yaml(&ctx.root.join("machine.yaml"))?;
    if let Some(role) = machine.get("role") {
        if let Some(message) = careerbrew_setup::machine::guard_decision("jobs", role.as_str()?) {
            return ctx.python_error(name, "roleerror", &message);
        }
    }
    let terms = ctx.say_terms()?;
    let say = |text: &str, code: i32| Some(out(super::say_text(text, &terms), code));
    let done = |result: &str| emit(ctx, "jobs.levels_sign_in", &[("result", result)]);
    // What `--revoke` found: a sign-in may be kept in part only.
    let kept = if args.flag("revoke") {
        match (item(REFRESH), item(CLIENT)) {
            (Ok(None), Ok(None)) => {
                return say(
                    "levels.fyi: not signed in, so there is nothing to revoke",
                    0,
                )
            }
            (Ok(refresh), Ok(client)) => Some(whole(refresh, client)),
            (Err(why), _) | (_, Err(why)) => return say(&format!("{why}; nothing was removed"), 1),
        }
    } else {
        None
    };
    if let Some(problem) = Transport::from_env().page_proxy_problem("mcp.levels.fyi:443") {
        return super::page_proxy_refusal(problem, "jobs levels-sign-in", &terms);
    }
    let result = match &kept {
        Some(session) => revoke(session.as_ref()).map(|ended| {
            done("revoked");
            if ended {
                "levels.fyi sign-in revoked and removed from the Keychain"
            } else {
                "levels.fyi sign-in removed from the Keychain; levels.fyi did not confirm the revocation, so the token stays valid there until it ends"
            }
        }),
        None => levels().and_then(sign_in).map(|()| {
            done("signed-in");
            "signed in to levels.fyi: `careerbrew jobs levels <company>` now renews the token itself"
        }),
    };
    match result {
        Ok(text) => say(text, 0),
        Err(message) => say(&message, 1),
    }
}
