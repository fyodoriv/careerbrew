//! Native CLI handlers owned by `rust-02` (see `steps/mod.rs`).
use super::rust24::{self, json_map, telemetry_env_off};
use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;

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
    // Each command prints one `say` text. The terms are read first.
    let terms = ctx.say_terms()?;
    let why = env_off()?;
    let line = match name {
        // `telemetry.send()` returns `off` on `env_off()` first, before any
        // lock, file or network. A plugin sink (splunk-hec or file) sends
        // here; `--dry-run` prints the exact body for the active sink.
        "telemetry.send" => {
            let policy = careerbrew_setup::plugins::effective_policy().ok()?;
            let sink = careerbrew_reports::sink::Sink::from_policy(&policy);
            if matches!(sink, careerbrew_reports::sink::Sink::Posthog) {
                if args.flag("dry_run") || args.flag("json") {
                    return None;
                }
                let reason = match why {
                    Some(off) => off,
                    None if super::rust24::posthog_destination("CAREERBREW_TELEMETRY_URL") => {
                        super::rust24::posthog_refusal(ctx)??
                    }
                    None => return None,
                };
                format!("nothing sent: {reason}\n")
            } else {
                // `telemetry.blocked()` checks the off switches first for
                // every sink state, then a plugin `telemetry: false`; only
                // then the sink itself speaks.
                if let Some(off) = why {
                    format!("nothing sent: {off}\n")
                } else if careerbrew_setup::redaction::installed()?
                    .iter()
                    .any(|plugin| {
                        plugin
                            .manifest
                            .get("policy")
                            .and_then(|policy| policy.get("telemetry"))
                            == Some(&serde_json::Value::Bool(false))
                    })
                {
                    "nothing sent: a plugin policy forbids telemetry on this machine\n".to_owned()
                } else {
                    match sink {
                        careerbrew_reports::sink::Sink::Off { plugin } => format!(
                            "nothing sent: telemetry is off (plugin {plugin} turned every send off)\n"
                        ),
                        careerbrew_reports::sink::Sink::Conflict { why: text, .. } => {
                            format!("nothing sent: {text}\n")
                        }
                        sink @ (careerbrew_reports::sink::Sink::Hec(_)
                        | careerbrew_reports::sink::Sink::File(_)) => {
                            return sink_send(ctx, args, &sink, &policy)
                        }
                        careerbrew_reports::sink::Sink::Posthog => unreachable!(),
                    }
                }
            }
        }
        // `record_install` returns None at once when a switch is set or
        // `CAREERBREW_EVENTS=off`.
        "telemetry.record-install" => {
            args.int("started")?;
            if !matches!(args.text("ok"), Some("true" | "false")) {
                return None;
            }
            if why.is_none() && ctx.env.caps.events_on {
                return None;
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

/// `telemetry.send` for a company plugin sink (issue #282): the same
/// allowlisted events the Python transport builds (`reports::telemetry`)
/// delivered to the plugin's own log system (`reports::sink`). The state
/// machine mirrors `telemetry.send`: env off and a user no stop everything,
/// `consent: managed` means the company decided (no question), `ask` keeps
/// the saved answer, and the cursor moves only after the sink accepts a
/// batch, so a failed send keeps the events queued and never fails here.
fn sink_send(
    ctx: &Ctx,
    args: &Parsed,
    sink: &careerbrew_reports::sink::Sink,
    policy: &serde_json::Value,
) -> Option<Outcome> {
    use std::os::fd::AsRawFd;
    let terms = ctx.say_terms()?;
    let destination = sink.destination();
    let say = |text: String, code: i32| {
        super::said(
            crate::Outcome {
                stdout: text,
                stderr: String::new(),
                code,
                emit_event: true,
            },
            &terms,
            super::Said::One,
        )
    };
    if let Some(why) = telemetry_env_off().filter(|why| !why.is_empty()) {
        return say(format!("nothing sent: {why}\n"), 0);
    }
    let vault = rust24::vault_context()?;
    let store = vault.store();
    let settings = rust24::read_map(&store, &ctx.root.join("settings.yaml"))?;
    let state_path = ctx.root.join("telemetry.json");
    let mut state = json_map(&store, &state_path)?;
    let user_no = matches!(
        rust24::get(&settings, "telemetry_consent"),
        Some(careerbrew_vault::canon::Canon::Str(answer)) if answer == "no"
    ) || matches!(
        rust24::get(&settings, "telemetry"),
        Some(careerbrew_vault::canon::Canon::Bool(false))
    );
    if user_no {
        return say(
            "nothing sent: you said no; turn on: careerbrew telemetry on\n".to_owned(),
            0,
        );
    }
    // `install_id()` writes a new random id unless one is saved.
    let install = match rust24::get(&state, "install_id") {
        Some(careerbrew_vault::canon::Canon::Str(id))
            if id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) =>
        {
            id.clone()
        }
        _ => {
            let id = rust24::random_install_id()?;
            rust24::put(
                &mut state,
                "install_id",
                careerbrew_vault::canon::Canon::Str(id.clone()),
            );
            store
                .write_json_if_changed(
                    &state_path,
                    &careerbrew_vault::canon::Canon::Map(state.clone()),
                )
                .ok()?;
            id
        }
    };
    // `consent: ask` keeps the user's question: a saved yes is required, and
    // it covers only what happens after it (the cursor jumps to the log end).
    // `consent: managed` decided by the company: no question, sends are on.
    let stamp = crate::events::stamp(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs(),
    );
    let accept = |state: &mut rust24::Pairs| {
        let log = ctx.root.join("logs").join("events.jsonl");
        let offset = std::fs::read(&log)
            .map(|bytes| bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1))
            .unwrap_or(0);
        rust24::put(
            state,
            "telemetry_consent_time",
            careerbrew_vault::canon::Canon::Str(stamp.clone()),
        );
        rust24::put(
            state,
            "offset",
            careerbrew_vault::canon::Canon::Int((offset as u64).into()),
        );
    };
    let has_time = rust24::get(&state, "telemetry_consent_time").is_some_and(rust24::truthy);
    if sink.managed() {
        if !has_time {
            accept(&mut state);
            store
                .write_json_if_changed(
                    &state_path,
                    &careerbrew_vault::canon::Canon::Map(state.clone()),
                )
                .ok()?;
        }
    } else if !has_time {
        return say(
            "nothing sent: not answered yet; turn on: careerbrew telemetry on\n".to_owned(),
            0,
        );
    }
    // One send at a time on this data folder (an advisory file lock).
    let lock_path = ctx.root.join("telemetry.lock");
    let lock_file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&lock_path)
        .ok()?;
    let held = unsafe { libc::flock(lock_file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0;
    if !held {
        return say("nothing sent: another send is running\n".to_owned(), 0);
    }
    // Read the state again under the lock: a send that just ended moved the
    // cursor, and reusing the pre-lock queue could resend its events.
    let state = json_map(&store, &state_path)?;
    let (queue, end) = pending(ctx, &state, &install)?;
    if args.flag("dry_run") || args.flag("json") {
        let events = queue
            .iter()
            .map(|(event, _)| event.clone())
            .collect::<Vec<_>>();
        let body = match sink {
            careerbrew_reports::sink::Sink::Hec(hec) => {
                careerbrew_reports::sink::hec_body(&events, &install, hec, error_logs(policy))
            }
            _ => careerbrew_reports::sink::file_body(&events, &install, error_logs(policy)),
        };
        let mut out = if body.is_empty() {
            "(no events waiting)\n".to_owned()
        } else {
            format!("{body}\n")
        };
        out.push_str("dry run: nothing sent\n");
        return say(out, 0);
    }
    let mut sent = 0usize;
    let mut failure = None;
    for chunk in queue.chunks(500) {
        let events = chunk
            .iter()
            .map(|(event, _)| event.clone())
            .collect::<Vec<_>>();
        match careerbrew_reports::sink::deliver(
            &events,
            policy,
            &install,
            std::time::Duration::from_secs(10),
        ) {
            Ok(n) => {
                sent += n;
                // The cursor moves only after the sink accepted the batch:
                // after the chunk's last event, or `end` after the last one.
                let at = if queue.len() <= sent {
                    end
                } else {
                    chunk[chunk.len() - 1].1
                };
                let mut now = json_map(&store, &state_path)?;
                rust24::put(
                    &mut now,
                    "offset",
                    careerbrew_vault::canon::Canon::Int((at as u64).into()),
                );
                store
                    .write_json_if_changed(&state_path, &careerbrew_vault::canon::Canon::Map(now))
                    .ok()?;
            }
            Err(error) => {
                failure = Some(error.message);
                break;
            }
        }
    }
    if sent > 0 || queue.is_empty() {
        let mut now = json_map(&store, &state_path)?;
        rust24::put(
            &mut now,
            "offset",
            careerbrew_vault::canon::Canon::Int((end as u64).into()),
        );
        rust24::put(
            &mut now,
            "last_send_day",
            careerbrew_vault::canon::Canon::Str(stamp.chars().take(10).collect()),
        );
        store
            .write_json_if_changed(&state_path, &careerbrew_vault::canon::Canon::Map(now))
            .ok()?;
        super::unowned::emit_fields(
            &ctx.root,
            "telemetry.send",
            &[
                ("status", careerbrew_vault::canon::Canon::Str("ok".into())),
                ("count", super::unowned::canon_int(sent)),
                ("story", careerbrew_vault::canon::Canon::Str("us-89".into())),
            ],
        );
    }
    let _ = destination;
    let why = failure.as_deref().unwrap_or("");
    let out = match (failure.is_some(), sent) {
        (true, 0) => format!("send failed ({why}); the events stay queued for the next send\n"),
        (true, _) => format!(
            "sent {sent} event(s)\nsend failed ({why}); the events stay queued for the next send\n"
        ),
        (false, _) => format!("sent {sent} event(s)\n"),
    };
    let code = if failure.is_some() { 1 } else { 0 };
    say(out, code)
}

/// `policy.telemetry_sink.error_logs` (default false): with it, a failed web
/// control may also carry the exception class.
fn error_logs(policy: &serde_json::Value) -> bool {
    policy
        .get("telemetry_sink")
        .and_then(|sink| sink.get("error_logs"))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

/// `telemetry.pending()`: the allowlisted events not sent yet, each with the
/// byte offset after its log line (the cursor target for a batch ending
/// there), and the offset after the last whole line. Nothing is pending
/// before a consent time; the newest 2000 are kept.
fn pending(
    ctx: &Ctx,
    state: &rust24::Pairs,
    install: &str,
) -> Option<(Vec<(serde_json::Value, usize)>, usize)> {
    let offset = match rust24::get(state, "offset") {
        Some(careerbrew_vault::canon::Canon::Int(n)) => n.to_string().parse().ok()?,
        Some(value) if !rust24::truthy(value) => 0,
        Some(careerbrew_vault::canon::Canon::Str(text)) => text.parse().ok()?,
        Some(_) => return None,
        None => 0,
    };
    let since = match rust24::get(state, "telemetry_consent_time") {
        Some(careerbrew_vault::canon::Canon::Str(text)) if !text.is_empty() => text.clone(),
        _ => return Some((Vec::new(), offset)),
    };
    let log = ctx.root.join("logs").join("events.jsonl");
    let data = match std::fs::read(&log) {
        Ok(data) => data,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some((Vec::new(), offset)),
        Err(_) => return None,
    };
    if offset > data.len() {
        // The log was replaced or cut: start again (the stamps still keep
        // pre-consent lines out), as `telemetry.pending()` does.
        return Some((Vec::new(), 0));
    }
    let mut queue = Vec::new();
    let mut pos = offset;
    while pos < data.len() {
        let Some(rel) = data[pos..].iter().position(|b| *b == b'\n') else {
            break; // a line still being written
        };
        let end = pos + rel + 1;
        if let Ok(record) = serde_json::from_slice::<serde_json::Value>(&data[pos..end - 1]) {
            let event = careerbrew_reports::telemetry::to_event(&record, install, &since);
            if !event.is_null() {
                queue.push((event, end));
            }
        }
        pos = end;
    }
    let keep = queue.len().min(2000);
    queue.drain(..queue.len() - keep);
    Some((queue, pos))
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
