//! The usual `work linkedin` run, served for rust-28 (#452) through
//! `rust28ework::run`.
//!
//! Python's `cmd_work_linkedin` (`src/careerbrew/cli.py`) and
//! `linkedin.build` (`work/linkedin.py`) are the reference. The block is
//! built by `careerbrew_career::linkedin::compose` and written by `save`; the
//! model step is `careerbrew_voice::models::complete` on the business route
//! list, so it logs `llm.call` or `llm.unavailable` as Python does, and
//! `CAREERBREW_LLM=off` keeps the fallback intro.
//!
//! Every printed line goes through `privacy.redact` with the same terms, as
//! Python's `say` does, so a `sensitive-terms.txt` or a `profile.yaml` does
//! not send the run to Python.
//!
//! Python still runs:
//! - a remote business model route without an explicit HTTPS host grant;
//! - a `--since` that is not a `YYYY-MM-DD` date (the
//!   `rust28absorb` line serves the plain wrong ones);
//! - a data context, clock, time zone or event version the domain crates
//!   could read another way, and an error before the model step.

#[path = "rust28m_proof_pack.rs"]
mod proof_pack;

use crate::args::Parsed;
use crate::steps::rust14::{cli_error, event_version_ok, pinned_clock_ok, zone_ok};
use crate::steps::rust28c::{emit, F};
use crate::steps::Ctx;
use crate::Outcome;
use careerbrew_career::linkedin;
use serde_json::Value;

/// The prompt `linkedin.build` sends before the intro.
const PROMPT: &str = "Rewrite as one plain sentence for a LinkedIn Experience section. No names, no codenames, no numbers that are not given: ";

/// `work linkedin`; None hands the run to Python.
pub(super) fn usual(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if !ctx.root.is_absolute() {
        return None;
    }
    let since = args.text("since").filter(|s| !s.is_empty());
    if let Some(since) = since {
        if !since.is_ascii() || !crate::steps::rust28absorb::valid_day(since) {
            return None;
        }
    }
    let max = usize::try_from(args.int("max").unwrap_or(6)).ok()?;
    let role = args.text("role").unwrap_or("");
    if careerbrew_vault::transfer::Context::from_env().is_err()
        || !event_version_ok()
        || !pinned_clock_ok()
        || !zone_ok(&ctx.root)
    {
        return None;
    }
    let (public_metrics, show) = if ctx.plugins_present() {
        let policy = careerbrew_setup::plugins::effective_policy().ok()?;
        (
            policy.get("public_metrics")?.as_bool()?,
            ctx.terminal() || policy.get("agent_may_read_business")?.as_bool()?,
        )
    } else {
        (true, ctx.terminal())
    };
    if show && !crate::steps::unowned::utf8_stdout() {
        return None;
    }
    let terms = ctx.say_terms()?;
    let repo = crate::steps::unowned::repo_root()?;
    if args.flag("pack") {
        return proof_pack::run(ctx, &repo, role, since, public_metrics, &terms);
    }
    careerbrew_voice::models::set_config_dir(Some(repo.join("config")));
    if ctx.plugins_present() && std::env::var("CAREERBREW_LLM").as_deref() != Ok("off") {
        use careerbrew_voice::models::{allowed_routes, on_this_machine};
        let routes = allowed_routes("business").ok()?;
        if routes.iter().any(|route| !on_this_machine(route)) {
            let policy = careerbrew_setup::plugins::effective_policy().ok()?;
            let names = policy["allowed_routes"].as_array()?;
            let hosts = careerbrew_sources::allowed_hosts().ok()??;
            let transport = careerbrew_sources::transport::Transport::from_env();
            for route in routes.iter().filter(|route| !on_this_machine(route)) {
                let url = careerbrew_sources::http::parse_url(&route.base_url).ok()?;
                if url.scheme != "https"
                    || !names
                        .iter()
                        .any(|name| name.as_str() == Some(route.name.as_str()))
                    || !careerbrew_sources::http::host_allowed(&url.host, Some(&hosts))
                    || transport.proxied(&url.host)
                {
                    return None;
                }
            }
        }
    }

    let mut asked = false;
    let mut route = String::new();
    let mut polish = |intro: &str| -> careerbrew_career::Result<String> {
        asked = true;
        let fallback = || intro.to_owned();
        let mut transport = careerbrew_voice::models::HttpTransport;
        match careerbrew_voice::models::complete(
            &format!("{PROMPT}{intro}"),
            "business",
            &fallback,
            &mut transport,
        ) {
            Ok((Value::String(text), name)) => {
                route = name;
                Ok(text)
            }
            Ok((_, name)) => {
                route = name;
                Err(careerbrew_career::Error::new(
                    "TypeError",
                    "the model answered with no text",
                ))
            }
            Err(error) => {
                let class = match error.class.as_str() {
                    "ValueError" => "ValueError",
                    "KeyError" => "KeyError",
                    "PrivacyError" => "PrivacyError",
                    "PermissionError" => "PermissionError",
                    "FileNotFoundError" => "FileNotFoundError",
                    _ => "RuntimeError",
                };
                Err(careerbrew_career::Error::new(class, error.message))
            }
        }
    };
    let composed = linkedin::compose_with_metrics(role, max, since, public_metrics, &mut polish);
    let composed = match composed {
        Ok(composed) => composed,
        // Nothing was logged yet: Python runs it from the start.
        Err(_) if !asked => return None,
        Err(error) => {
            let message = say(&format!("error: {}", error.message), &terms);
            let mut out = cli_error(ctx, "work.linkedin", &error.class.to_ascii_lowercase(), "");
            out.stdout = message;
            return Some(out);
        }
    };
    let block = match linkedin::save(composed) {
        Ok(block) => block,
        Err(error) => {
            let message = say(&format!("error: {}", error.message), &terms);
            let mut out = cli_error(ctx, "work.linkedin", &error.class.to_ascii_lowercase(), "");
            out.stdout = message;
            return Some(out);
        }
    };
    emit(
        ctx,
        "work.linkedin",
        &[
            ("bullets", F::I(block.bullets as i64)),
            ("route", F::S(&route)),
            ("status", F::S("ok")),
        ],
    );
    let chars = careerbrew_career::py::len(&block.text);
    let out_path = ctx.root.join("out").join("linkedin.md");
    let metrics = if block.public_metrics {
        "kept"
    } else {
        "removed by policy"
    };
    let mut stdout = say(
        &format!(
            "LinkedIn block: {} bullet(s), {chars}/{} chars, public metrics {metrics}",
            block.bullets,
            linkedin::LIMIT
        ),
        &terms,
    );
    stdout.push_str(&say(
        &format!(
            "file: {}  (careerbrew never posts; paste it into LinkedIn > Experience yourself)",
            out_path.display()
        ),
        &terms,
    ));
    if !block.suspects.is_empty() {
        if show {
            stdout.push_str(&say(
                &format!(
                    "review before posting, these may be internal names: {}",
                    block.suspects.join(", ")
                ),
                &terms,
            ));
        } else {
            stdout.push_str(&say(
                &format!(
                    "review before posting: {} suspect word(s) may be internal names (run in your own terminal or the web app to see them)",
                    block.suspects.len()
                ),
                &terms,
            ));
        }
        stdout.push_str(&say(
            &format!(
                "  add any that are internal to {} and rerun",
                ctx.root.join("sensitive-terms.txt").display()
            ),
            &terms,
        ));
    }
    if args.flag("show") {
        if show {
            stdout.push_str(&say("", &terms));
            stdout.push_str(&say(&block.text, &terms));
        } else {
            stdout.push_str(&say(
                "block hidden: stdout is not a terminal and no plugin policy allows agents to read business data (run it in your own terminal or open it in the web app)",
                &terms,
            ));
        }
    }
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

/// Python's `say`: `print(privacy.redact(text))`.
fn say(text: &str, terms: &[String]) -> String {
    format!("{}\n", careerbrew_policy::outputs::redact(text, terms))
}
