//! Native CLI handlers owned by `rust-02` (see `steps/mod.rs`).
use super::rust24;
use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_reports::sink::{self, Hec, Sink};
use careerbrew_vault::canon::Canon;
use serde_json::json;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust02.rs`.
pub const COMMANDS: &[&str] = &["telemetry.send", "telemetry.record-install"];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-02",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
/// Off switches and the PostHog role check can stop a send locally.
/// The Python transport handles every default (PostHog) request that may
/// leave the machine; a company plugin sink delivers here (issue #282).
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if name == "telemetry.send" {
        if let Some(out) = company_command(name, args.flag("dry_run"), args.flag("json"), ctx) {
            return Some(out);
        }
        return rust24::telemetry_send(ctx, args.flag("dry_run"), args.flag("json"));
    }
    let terms = ctx.say_terms()?;
    let why = env_off()?;
    let line = match name {
        // `record_install` returns None at once when a switch is set or
        // `CAREERBREW_EVENTS=off`.
        "telemetry.record-install" => {
            let started = args.int("started")?;
            let ok = match args.text("ok") {
                Some("true") => true,
                Some("false") => false,
                _ => return None,
            };
            if why.is_none() && ctx.env.caps.events_on {
                let out = rust24::record_install(ctx, started, ok)?;
                return super::said(out, &terms, super::Said::One);
            }
            "install numbers not recorded (an off switch is set)\n".to_owned()
        }
        _ => return None,
    };
    let out = Outcome {
        stdout: line,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    };
    super::said(out, &terms, super::Said::One)
}

const BATCH: usize = 500;
const POLICY_UNREADABLE: &str =
    "the plugin policy is unreadable, so telemetry stays off (fix: careerbrew plugin verify)";
const BACKLOG: usize = 2000;
pub(super) const POLICY_ERROR: &str = "Telemetry is off. Check plugins.lock.json and careerbrew-plugin.yaml. Restore a damaged lock from backup, then run `careerbrew plugin refresh`.";

/// Company commands share the send lock. Only the default destination can
/// return to the legacy handler, before reading or writing any send state.
pub(super) fn company_command(
    name: &str,
    dry: bool,
    json_only: bool,
    ctx: &Ctx,
) -> Option<Outcome> {
    if careerbrew_setup::plugins::lock_path(&ctx.root)
        .symlink_metadata()
        .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
    {
        return None;
    }
    let mut terms = None;
    let result = match company(ctx, name, dry, &mut terms) {
        Ok(reply) => reply,
        Err(CompanyError::Failed(why)) => Some((why.into(), 1)),
        Err(CompanyError::Settings(message)) => {
            return Some(super::rust05::settings_refusal(message));
        }
    };
    let (message, code) = result?;
    // `cmd_telemetry` prints this one line as it is: the plain sentence, or
    // for a preview only its JSON.
    let fixed = message == POLICY_ERROR;
    let (stdout, code) = if dry && fixed {
        let text = format!("{{\"would_send\": false, \"why\": \"{POLICY_ERROR}\"}}\n");
        (text, 0)
    } else if dry {
        let preview = match serde_json::from_str::<serde_json::Value>(&message) {
            Ok(value) => value,
            Err(_) => json!({"would_send": false, "why": message}),
        };
        let mut text = format!("{preview}\n");
        if !json_only {
            text.push_str("dry run: nothing sent\n");
        }
        (text, 0)
    } else {
        (format!("{message}\n"), code)
    };
    let out = Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: !dry,
    };
    match terms {
        Some(terms) if !dry => super::said(out, &terms, super::Said::Lines),
        _ => Some(out),
    }
}

enum CompanyError {
    Failed(&'static str),
    Settings(String),
}

impl From<&'static str> for CompanyError {
    fn from(why: &'static str) -> Self {
        Self::Failed(why)
    }
}

fn company(
    ctx: &Ctx,
    name: &str,
    dry: bool,
    terms: &mut Option<Vec<String>>,
) -> Result<Option<(String, i32)>, CompanyError> {
    let mut sent = 0;
    let stopped = |sent, why: &str| {
        let line = if sent == 0 {
            format!("nothing sent: {why}")
        } else {
            format!("sent {sent} event(s)\nstopped: {why}")
        };
        Ok(Some((line, if name == "telemetry.on" { 2 } else { 0 })))
    };
    let status = name == "telemetry.status";
    let enable = name == "telemetry.on";
    let read_only = dry || status;
    let policy_failure = |sent| {
        // `telemetry send` reports a refusal and succeeds, as Python does.
        if name == "telemetry.send" {
            // A corporate machine with its own collector reads the policy
            // to check the host, so Python names the policy files there.
            if sent == 0 && rust24::destination_refusal(ctx) == Some(Some(POLICY_ERROR)) {
                return Some((POLICY_ERROR.to_owned(), 0));
            }
            return stopped(sent, POLICY_UNREADABLE).ok().flatten();
        }
        let code = if status {
            0
        } else if enable {
            2
        } else {
            1
        };
        let message = if sent == 0 {
            POLICY_ERROR.to_owned()
        } else {
            format!("sent {sent} event(s)\n{POLICY_ERROR}")
        };
        Some((message, code))
    };
    // Use the existing plugins directory as the lock inode. A legacy
    // command or a preview can inspect policy without creating a file.
    // Plugin changes replace children of this directory, not the inode.
    let lock = match std::fs::File::open(ctx.root.join("plugins")) {
        Ok(directory) => Ok(directory),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            std::fs::File::open(&ctx.root)
        }
        Err(error) => Err(error),
    };
    let Ok(lock) = lock else {
        return Ok(policy_failure(0));
    };
    let held = if read_only {
        lock.try_lock_shared()
    } else {
        lock.try_lock()
    };
    if held.is_err() {
        return stopped(0, "another send is running");
    }

    let mut initial = None;
    let mut limit = None;
    let mut resolved = None;
    let mut expected_cursor = None;
    loop {
        let Ok(policy) = careerbrew_setup::plugins::effective_policy() else {
            return Ok(policy_failure(sent));
        };
        let selected = Sink::from_policy(&policy);
        if matches!(selected, Sink::Posthog) && initial.is_none() {
            return Ok(None);
        }
        if terms.is_none() {
            *terms = Some(
                ctx.say_terms()
                    .ok_or("the telemetry privacy settings could not be read")?,
            );
        }
        let hec = match selected {
            Sink::Posthog => return stopped(sent, "the telemetry destination changed"),
            Sink::Off { plugin } => {
                return stopped(sent, &format!("telemetry is off (set by plugin {plugin})"));
            }
            Sink::Conflict { why, .. } => return stopped(sent, &why),
            Sink::Hec(hec) => hec,
        };
        let id = destination_key(&hec);
        if initial.get_or_insert_with(|| id.clone()) != &id {
            return stopped(sent, "the telemetry destination changed");
        }
        let url = careerbrew_sources::http::parse_url(&hec.url)
            .map_err(|_| "invalid telemetry collector URL")?;
        // Require a literal DNS name or IPv4 address so the policy check
        // and HTTP client see the same host.
        if !url
            .host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        {
            return Err("invalid telemetry collector host".into());
        }
        let host = url.host.trim_end_matches('.');
        let posthog = host == "posthog.com" || host.ends_with(".posthog.com");
        let refusal =
            rust24::posthog_refusal(ctx).unwrap_or(Some("the machine role could not be read"));
        let corporate = refusal == Some(rust24::CORPORATE_POSTHOG_REFUSAL);
        let host_block = refusal.filter(|_| !corporate || posthog);
        let allowed = careerbrew_sources::allowed_hosts_from_policy(&policy)
            .map_err(|_| "the host policy could not be read")?;
        let permitted = allowed.as_ref().map_or(!corporate, |hosts| {
            hosts.iter().any(|allowed| host == allowed)
        });
        let vault = rust24::vault_context().ok_or("the telemetry store could not be opened")?;
        let store = vault.store();
        let settings = super::rust05::editable_settings(&ctx.root, &store)
            .ok_or("the telemetry settings could not be read")?;
        let user_no = careerbrew_web::consent::says_no(&settings);
        let path = ctx.root.join("telemetry-hec.json");
        let mut state =
            rust24::json_map(&store, &path).ok_or("the telemetry cursor could not be read")?;
        let bound = rust24::get(&state, "destination") == Some(&Canon::Str(id.clone()));
        let seen = careerbrew_web::consent::cursor(&state, "since");
        // A shorter log can put an unchanged cursor beyond the initial end.
        // Stop only if another consent decision actually moved the cursor.
        if expected_cursor
            .as_ref()
            .is_some_and(|expected| expected != &seen)
        {
            return Ok(Some((format!("sent {sent} event(s)"), 0)));
        }
        let managed = hec.consent == "managed";
        let destination = hec.destination();
        let question = format!("Send anonymous usage counts to your organization's log system at {destination}? To agree, run careerbrew telemetry on");
        let off = env_off().ok_or("the telemetry environment could not be read")?;
        let blocked = host_block
            .or_else(|| (!permitted).then_some("the host policy forbids this collector"))
            .or(off)
            .or_else(|| user_no.then_some("you said no; turn on: careerbrew telemetry on"))
            .or_else(|| (!managed && !bound).then_some(question.as_str()));
        if status {
            let mode = if managed { "managed" } else { "ask" };
            let state = blocked.map_or_else(|| "on".to_owned(), |why| format!("off ({why})"));
            return Ok(Some((format!(
                "telemetry: {state}\nsink: splunk-hec to {destination} (set by plugin {}; consent: {mode})",
                hec.plugin
            ), 0)));
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| "the telemetry clock could not be read")?
            .as_secs();
        let log = ctx.root.join("logs/events.jsonl");
        let save = |state: rust24::Pairs| {
            store
                .write_json_if_changed(&path, &Canon::Map(state))
                .map_err(|_| "the telemetry cursor could not be saved")
        };
        if enable || (!bound && managed && !read_only && blocked.is_none()) {
            if host_block.is_some() || !permitted {
                return stopped(
                    sent,
                    blocked.unwrap_or("the host policy forbids this collector"),
                );
            }
            if enable && user_no {
                careerbrew_vault::settings::rewrite_preflight(&ctx.root, &store)
                    .ok_or("the telemetry settings could not be read")?
                    .map_err(CompanyError::Settings)?;
            }
            if !bound || user_no {
                // Include any partial tail in the checkpoint so a record started
                // before consent cannot be sent after its newline arrives.
                let offset = match std::fs::metadata(&log) {
                    Ok(meta) => meta.len(),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => 0,
                    Err(_) => return Err("the event log could not be read".into()),
                };
                if !bound {
                    let install = rust24::random_install_id()
                        .ok_or("could not create a telemetry install id")?;
                    state.clear();
                    rust24::put(&mut state, "destination", Canon::Str(id));
                    rust24::put(&mut state, "install_id", Canon::Str(install));
                }
                rust24::put(&mut state, "since", Canon::Str(crate::events::stamp(now)));
                rust24::put(&mut state, "offset", Canon::Int(offset.into()));
                save(state)?;
            }
            if enable {
                // A company yes must not turn on PostHog when the plugin is removed.
                if user_no {
                    super::rust05::edit_setting(
                        &ctx.root,
                        &store,
                        &settings,
                        "telemetry_consent",
                        None,
                    )
                    .ok_or("the telemetry settings could not be saved")?;
                    let current = super::rust05::editable_settings(&ctx.root, &store)
                        .ok_or("the telemetry settings could not be read")?;
                    if rust24::get(&current, "telemetry") == Some(&Canon::Bool(false)) {
                        super::rust05::edit_setting(&ctx.root, &store, &current, "telemetry", None)
                            .ok_or("the telemetry settings could not be saved")?;
                    }
                }
                return Ok(Some((format!(
                    "telemetry on: anonymous usage counts go to your organization's log system at {destination}"
                ), 0)));
            }
            return Ok(Some((
                format!(
                    "sent 0 event(s); managed telemetry to {destination} (set by plugin {})",
                    hec.plugin
                ),
                0,
            )));
        }
        // A refused send writes nothing: another collector's cursor stays for
        // the day the policy names it again.
        if let Some(why) = blocked {
            return stopped(sent, why);
        }
        let install = match rust24::get(&state, "install_id") {
            Some(Canon::Str(id)) if bound => id.clone(),
            _ if dry => "<install_id>".into(),
            _ => return Err("the telemetry install id could not be read".into()),
        };
        let receipt_path = ctx.root.join("telemetry-hec-receipt.json");
        let (events, offset, end, waiting, receipt) = if bound {
            let receipt = rust24::json_map(&store, &receipt_path)
                .ok_or("the collector receipt could not be read")?;
            pending(&log, &state, &install, now, limit, &receipt)?
        } else {
            (Vec::new(), 0, 0, 0, None)
        };
        limit = Some(end);
        let body = sink::hec_body(&events, &install, &hec, sink::error_logs_on(&policy));
        if dry {
            return Ok(Some((
                json!({
                    "url": hec.url,
                    "body": body,
                    "authorization": "Splunk <token>",
                    "events_pending": waiting,
                    "would_send": true,
                    "why": ""
                })
                .to_string(),
                0,
            )));
        }
        if !events.is_empty() {
            let failed = |sent: usize, why: String| {
                Ok(Some((format!(
                    "sent {sent} event(s)\nsend failed ({why}); the events stay queued for the next send"
                ), 1)))
            };
            // A lookup can outlast `telemetry off` or a policy change. Keep
            // the token and start over, so every check above runs again
            // before anything leaves the machine.
            let Some(token) = resolved.take() else {
                match sink::token(&hec) {
                    Ok(token) => {
                        expected_cursor = Some(seen);
                        resolved = Some(token);
                    }
                    Err(why) => return failed(sent, why),
                }
                continue;
            };
            if let Err(why) = sink::deliver(&hec, &token, &body, allowed.as_deref()) {
                return failed(sent, why);
            }
            sent += events.len();
        }
        // Save the accepted prefix independently before the cursor update.
        // A refused POST never reaches this point.
        let saved =
            receipt.is_none_or(|value| store.write_json_if_changed(&receipt_path, &value).is_ok());
        let moved = careerbrew_web::consent::move_cursor(
            &store,
            &ctx.root,
            &path,
            "since",
            &seen,
            offset as u64,
        );
        let Some(moved) = moved else {
            return Ok(Some((
                format!("sent {sent} event(s); the telemetry cursor could not be saved"),
                1,
            )));
        };
        expected_cursor = Some((seen.0, Some(Canon::Int(offset.into()))));
        if !saved {
            return Ok(Some((
                format!("sent {sent} event(s); the collector receipt could not be saved"),
                1,
            )));
        }
        if !moved || waiting <= BATCH {
            super::unowned::emit_fields(
                &ctx.root,
                "telemetry.send",
                &[
                    ("status", Canon::Str("ok".into())),
                    ("count", super::unowned::canon_int(sent)),
                    ("story", Canon::Str("us-89".into())),
                ],
            );
            return Ok(Some((format!("sent {sent} event(s)"), 0)));
        }
    }
}

fn destination_key(hec: &Hec) -> String {
    json!([hec.url, hec.index, hec.token, hec.plugin, hec.consent]).to_string()
}

/// Read complete lines up to the send's initial end, dropping old backlog.
type Pending = (Vec<serde_json::Value>, usize, usize, usize, Option<Canon>);

fn pending(
    log: &std::path::Path,
    state: &rust24::Pairs,
    install: &str,
    now: u64,
    limit: Option<usize>,
    receipt: &rust24::Pairs,
) -> Result<Pending, &'static str> {
    let offset = match rust24::get(state, "offset") {
        Some(Canon::Int(n)) => n
            .to_string()
            .parse()
            .map_err(|_| "invalid telemetry offset")?,
        _ => return Err("missing telemetry offset"),
    };
    let cap = crate::events::stamp(now.saturating_sub(30 * 86_400));
    let consent = match rust24::get(state, "since") {
        Some(Canon::Str(text)) => text.as_str(),
        _ => return Err("missing telemetry consent time"),
    };
    let since = cap.as_str().max(consent);
    let data = match std::fs::read(log) {
        Ok(data) => data,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok((Vec::new(), offset, 0, 0, None))
        }
        Err(_) => return Err("the event log could not be read"),
    };
    let data = &data[..limit.unwrap_or(data.len()).min(data.len())];
    let fingerprint = |bytes: &[u8]| careerbrew_sessions::digest(&String::from_utf8_lossy(bytes));
    let key = careerbrew_sessions::digest(&format!("{install}:{consent}"));
    let previous = (rust24::get(receipt, "key") == Some(&Canon::Str(key.clone())))
        .then(|| rust24::get(receipt, "end"))
        .flatten()
        .and_then(|v| match v {
            Canon::Int(n) => n.to_string().parse::<usize>().ok(),
            _ => None,
        });
    let mut accepted = std::collections::VecDeque::new();
    let mut replay = std::collections::HashMap::new();
    let mut deferred = std::collections::HashMap::new();
    let mut skipped = Vec::new();
    let mut consent_offset = offset;
    let mut ambiguous_until = 0usize;
    let mut pos = offset.min(data.len());
    let same_cursor = |field| rust24::get(receipt, field) == rust24::get(state, "offset");
    if let Some(end) = previous.filter(|_| same_cursor("start") || same_cursor("end")) {
        if let Some(Canon::Int(n)) = rust24::get(receipt, "consent_offset") {
            consent_offset = n
                .to_string()
                .parse()
                .map_err(|_| "invalid consent offset")?;
        }
        if let Some(Canon::List(rows)) = rust24::get(receipt, "rows") {
            accepted.extend(rows.iter().cloned());
        }
        if end <= data.len()
            && rust24::get(receipt, "prefix") == Some(&Canon::Str(fingerprint(&data[..end])))
        {
            pos = end;
            if let Some(Canon::Int(n)) = rust24::get(receipt, "ambiguous_until") {
                ambiguous_until = n.to_string().parse().map_err(|_| "invalid consent limit")?;
            }
            if let Some(Canon::Map(rows)) = rust24::get(receipt, "deferred") {
                for (at, id) in rows {
                    if let (Canon::Str(at), Canon::Str(id)) = (at, id) {
                        if let Ok(next) = at.parse::<usize>() {
                            deferred.insert(next, id);
                        }
                    }
                }
            }
        } else {
            // Consent and the first event can share a timestamp. Keep the
            // original byte boundary while it still fits the rewritten log.
            pos = consent_offset;
            for row in &accepted {
                if let Canon::Str(id) = row {
                    *replay.entry(id.clone()).or_insert(0usize) += 1;
                }
            }
        }
    }
    if consent_offset > data.len() {
        ambiguous_until = data.len();
        consent_offset = 0;
        pos = 0;
    }
    let mut queue = std::collections::VecDeque::new();
    while let Some(len) = data[pos..].iter().position(|b| *b == b'\n') {
        let next = pos + len + 1;
        if let Ok(record) = serde_json::from_slice::<serde_json::Value>(&data[pos..next - 1]) {
            let event = careerbrew_reports::telemetry::to_event(&record, install, since);
            // Without the byte boundary a timestamp tie cannot prove consent.
            let ambiguous = pos < ambiguous_until && record["ts"] == consent;
            if !event.is_null() && !ambiguous {
                let id = fingerprint(&data[pos..next]);
                if let Some(count) = replay.get_mut(&id).filter(|n| **n > 0) {
                    *count -= 1;
                    skipped.push((next, id));
                } else if deferred.get(&next).copied() == Some(&id) {
                    skipped.push((next, id));
                } else {
                    queue.push_back((event, next, id));
                    if queue.len() > BACKLOG {
                        queue.pop_front();
                    }
                }
            }
        }
        pos = next;
    }
    let waiting = queue.len();
    let mut offset = pos;
    let events = queue
        .into_iter()
        .take(BATCH)
        .map(|(event, next, id)| {
            accepted.push_back(Canon::Str(id));
            if accepted.len() > BACKLOG {
                accepted.pop_front();
            }
            if waiting > BATCH {
                offset = next;
            }
            event
        })
        .collect();
    // The scan can see retained rows beyond this batch. Bind each skip to
    // its position so a byte-identical append remains a new occurrence.
    let deferred = skipped
        .into_iter()
        .filter(|(next, _)| *next > offset)
        .map(|(next, id)| (Canon::Str(next.to_string()), Canon::Str(id)))
        .collect();
    let receipt = Canon::Map(vec![
        (
            Canon::Str("consent_offset".into()),
            Canon::Int(consent_offset.into()),
        ),
        (Canon::Str("deferred".into()), Canon::Map(deferred)),
        (
            Canon::Str("ambiguous_until".into()),
            Canon::Int(ambiguous_until.into()),
        ),
        (Canon::Str("key".into()), Canon::Str(key)),
        (
            Canon::Str("start".into()),
            rust24::get(state, "offset").unwrap().clone(),
        ),
        (Canon::Str("end".into()), Canon::Int(offset.into())),
        (
            Canon::Str("prefix".into()),
            Canon::Str(fingerprint(&data[..offset])),
        ),
        (Canon::Str("rows".into()), Canon::List(accepted.into())),
    ]);
    Ok((events, offset, pos, waiting, Some(receipt)))
}

/// `telemetry.env_off()`: Some(Some(why)) when a switch is set, Some(None)
/// when none is, and None (refuse) when a value is not plain ASCII, where
/// Python's `str.strip` may differ.
fn env_off() -> Option<Option<&'static str>> {
    let var = |key: &str| -> Option<Option<String>> {
        match std::env::var_os(key) {
            None => Some(None),
            Some(raw) => {
                let text = raw.into_string().ok()?;
                text.is_ascii().then_some(Some(text))
            }
        }
    };
    // ASCII whitespace as `str.strip` sees it, \x1c to \x1f included.
    let strip = |value: &String| -> String {
        value
            .trim_matches(|c: char| {
                c.is_ascii_whitespace() || c == '\x0b' || ('\x1c'..='\x1f').contains(&c)
            })
            .to_owned()
    };
    let dnt = var("DO_NOT_TRACK")?.map(|v| strip(&v));
    let tel = var("CAREERBREW_TELEMETRY")?.map(|v| strip(&v));
    if dnt.is_some_and(|v| !v.is_empty() && v != "0") {
        return Some(Some("DO_NOT_TRACK is set"));
    }
    if tel.as_deref() == Some("0") {
        return Some(Some("CAREERBREW_TELEMETRY=0 is set"));
    }
    if std::env::var_os("CI").is_some() {
        return Some(Some("CI is set"));
    }
    Some(None)
}
