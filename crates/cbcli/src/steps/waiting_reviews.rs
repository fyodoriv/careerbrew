//! `work review-ask waiting` (issues #142, #171): the reviews that wait for
//! the user, from `careerbrew_live::waiting`. It reads and posts nothing.
//!
//! It is a value of the `work review-ask` argument, not a command of its own:
//! a new command needs a Python parser entry, and no new Python is allowed.
use super::super::{recovery, said, Ctx, Said};
use crate::Outcome;
use careerbrew_live::{digest, listen, waiting};

pub(super) fn run(ctx: &Ctx) -> Option<Outcome> {
    let show = ctx.business_visibility()?;
    let terms = ctx.say_terms()?;
    // A request that only the chat holds is in the day's saved links.
    let links = listen::queued_links(&ctx.root);
    let sweep = match waiting::sweep(&ctx.root, links.as_deref().unwrap_or_default()) {
        Ok(mut sweep) => {
            if links.is_err() {
                sweep.unread.push("the saved chat links".to_owned());
            }
            sweep
        }
        Err(_) => {
            return Some(recovery(
                "the review settings could not be read (fix: careerbrew config show)",
            ))
        }
    };
    // Without leave to show business data, a pull request is an opaque id.
    let name_of = |url: &str| {
        if show {
            url.to_owned()
        } else {
            format!("pr:{}", &digest(url)[..12])
        }
    };
    let mut out = String::new();
    for row in &sweep.rows {
        out.push_str(&format!("{:<30} {}\n", row.state, name_of(&row.url)));
    }
    for part in &sweep.unread {
        out.push_str(&format!("{:<30} {part}\n", waiting::UNREAD));
    }
    if sweep.rows.is_empty() && sweep.unread.is_empty() {
        out.push_str("no review waits for you\n");
    }
    if sweep.scope_unset {
        out.push_str(
            "scope not set: every changed path counts (fix: careerbrew config set review_scope <globs>)\n",
        );
    }
    let left: Vec<String> = sweep
        .skip_counts()
        .iter()
        .map(|(reason, count)| format!("{count} {reason}"))
        .collect();
    if !left.is_empty() {
        out.push_str(&format!("left out: {}\n", left.join(", ")));
    }
    if sweep.current > 0 {
        out.push_str(&format!("{} reviewed, no new commits\n", sweep.current));
    }
    if !show && !sweep.rows.is_empty() {
        out.push_str("(links hidden; run in your terminal)\n");
    }
    let done = Outcome {
        stdout: out,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    };
    said(done, &terms, Said::Lines)
}
