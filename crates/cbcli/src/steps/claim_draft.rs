//! `work proofs list --check <draft>` (issue #7) and the manager's rating,
//! saved by `work proofs save` (issue #9). Both are new in Rust. The answer
//! holds line numbers and rule names, never a line of the draft.

use super::rust10::work::{emit, quote};
use super::rust16::out;
use super::Ctx;
use crate::{args::Parsed, Outcome};
use careerbrew_career::{claim_check, claims};
use careerbrew_vault::store::Store;
use serde_json::{json, Value};

pub(super) fn fail(message: &str, story: &str) -> Outcome {
    out(format!("error: {message} (breaks {story})\n"), 2)
}

pub(super) fn save_rating(ctx: &Ctx, store: &Store, value: &Value, json: bool) -> Outcome {
    let rating = match claim_check::Rating::parse(value) {
        Ok(rating) => rating,
        Err(shape) => return fail(shape, "US-129"),
    };
    let path = claim_check::rating_path(&ctx.root);
    let saved = path
        .parent()
        .is_some_and(|dir| std::fs::create_dir_all(dir).is_ok())
        && store.write_text(&path, &rating.value().to_string()).is_ok();
    if !saved {
        return fail("could not save the rating", "US-129");
    }
    emit(
        ctx,
        "work.proofs",
        &[("action", quote("save")), ("status", quote("ok"))],
    );
    let said = if json {
        format!("{}\n", json!({"rating_saved":rating.date}))
    } else {
        format!(
            "manager rating of {} saved; a draft shows it first\n",
            rating.date
        )
    };
    out(said, 0)
}

pub(super) fn check(args: &Parsed, ctx: &Ctx, store: &Store, draft: &str) -> Option<Outcome> {
    let terms = ctx.say_terms()?;
    let show = ctx.business_visibility()?;
    super::said(
        answer(args, ctx, store, draft, show),
        &terms,
        super::Said::One,
    )
}

fn answer(args: &Parsed, ctx: &Ctx, store: &Store, draft: &str, show: bool) -> Outcome {
    let text = crate::events::expand_user(draft, std::env::var("HOME").ok()).and_then(|path| {
        store
            .read_text(std::path::Path::new(&path), None, false)
            .ok()
            .flatten()
    });
    let Some(text) = text else {
        return fail("could not read the draft file as UTF-8 text", "US-129");
    };
    let Some(proofs) = claims::load(store, &ctx.root) else {
        return fail("the proof store cannot be read", "US-129");
    };
    let zone = careerbrew_tutor::local_zone(&ctx.root);
    let Some(collected) = claim_check::collected(store, &ctx.root, zone) else {
        return fail(
            "the evidence log work/evidence.jsonl cannot be read",
            "US-129",
        );
    };
    let rating = match claim_check::rating(store, &ctx.root) {
        Ok(rating) => rating,
        Err(why) => return fail(why, "US-129"),
    };
    let found = claim_check::check(&proofs, &collected, rating.as_ref(), &text);
    let failing = found.iter().filter(|c| c.status == "failing").count();
    let code = i32::from(failing > 0);
    let part = |led: bool| if led { "led" } else { "executed" };
    // The rating's words are the owner's; an agent's pipe learns its date.
    let first = rating.as_ref().map(|r| {
        if show {
            r.line()
        } else {
            format!("Manager rating of {}: shown to the owner only", r.date)
        }
    });
    emit(
        ctx,
        "work.proofs",
        &[("action", quote("check")), ("status", quote("ok"))],
    );
    if args.flag("json") {
        let rows: Vec<Value> = found
            .iter()
            .map(|c| json!({"line":c.line,"status":c.status,"part":part(c.led),"rules":c.rules}))
            .collect();
        return out(
            format!(
                "{}\n",
                json!({"rating":first,"claims":rows,"failing":failing})
            ),
            code,
        );
    }
    let mut text = first.map_or_else(
        || "Manager rating: none saved\n".to_owned(),
        |line| format!("{line}\n"),
    );
    for claim in &found {
        let rules = if claim.rules.is_empty() {
            String::new()
        } else {
            format!(": {}", claim.rules.join(", "))
        };
        text.push_str(&format!(
            "line {}: {}, {}{rules}\n",
            claim.line,
            claim.status,
            part(claim.led)
        ));
    }
    let mut rules: Vec<&str> = found.iter().flat_map(|c| c.rules.clone()).collect();
    rules.sort_unstable();
    rules.dedup();
    for rule in rules {
        text.push_str(&format!("{rule}: {}\n", claim_check::fix(rule)));
    }
    text.push_str(&format!("claims: {}, failing: {failing}\n", found.len()));
    out(text, code)
}
