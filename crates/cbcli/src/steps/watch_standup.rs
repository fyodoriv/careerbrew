//! The day watcher's standup page step (#39, #100). The decision is
//! `careerbrew_day::standup_prep`; the answer is kept in `day/watch.json`, so
//! a restart builds nothing twice. Off until `standup_prep_minutes` is set.

use super::{get_pair, key, log, read_state, refresh, update_state, SuggestionNotifier};
use crate::steps::Ctx;
use careerbrew_day::standup_prep::{self, Step};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;

/// One pass. Some(seconds): the window opens then, so sleep no longer.
pub(super) fn tick(ctx: &Ctx, vault: &Context, notify: SuggestionNotifier<'_>) -> Option<u64> {
    let cfg = careerbrew_day::standup::cfg(&ctx.root)?;
    if cfg.prep_minutes == 0 {
        return None;
    }
    let store = vault.store();
    let now = crate::steps::rust18::py_now(ctx)?;
    let tz = careerbrew_career::when::zone(&cfg.tz).ok()?;
    let today = careerbrew_career::when::into(&now, tz)
        .date_naive()
        .to_string();
    let state = read_state(&store, &ctx.root)?;
    let text = |name: &str| match get_pair(&state, name) {
        Some(Canon::Str(text)) => text.as_str(),
        _ => "",
    };
    let (saved_day, saved) = (text("standup_day"), text("standup_page"));
    // A built page is final, so the calendar is not read again that day.
    if saved_day == today && saved == "built" {
        return None;
    }
    let meetings = refresh::standup_meetings(ctx, &store, now.date_naive());
    let standup = standup_prep::of_day(&cfg, &now, &meetings)?;
    let save = |page: &str, reason: &str| {
        update_state(
            &store,
            &ctx.root,
            vec![
                ("standup_day", key(&standup.day)),
                ("standup_page", key(page)),
                ("standup_reason", key(reason)),
            ],
        )
    };
    match standup_prep::step(&now, &standup, cfg.prep_minutes, saved_day, saved) {
        Step::Idle => {}
        Step::Wait(seconds) => return Some(seconds),
        Step::Build => {
            let built = ctx
                .say_terms()
                .and_then(|terms| crate::steps::rust18::publish_live_standup(ctx, &terms))
                .is_some();
            if built {
                save("built", "")?;
                log("watcher: standup page built (out/standup.html)");
                let _ = notify(&ctx.root, "Standup page is ready: out/standup.html");
            } else if !(saved_day == standup.day && saved == "failed") {
                save("failed", "")?;
                log("watcher: the standup page was not built; the next pass tries again (fix: careerbrew work standup)");
            }
        }
        Step::Missed(reason) => {
            save("missed", &reason)?;
            log(&format!("watcher: standup page missed: {reason}"));
            let _ = notify(&ctx.root, &format!("Standup page missed: {reason}"));
        }
    }
    None
}
