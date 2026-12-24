//! `jobs strategy` on the CLI: `careerbrew_career::strategy` builds the plan.
use super::{knowledge, personal, Io};
use crate::args::Parsed;
use crate::steps::rust18::{emit, ok, same_repo};
use crate::steps::{say_text, Ctx};
use crate::Outcome;
use careerbrew_career::career_ops::{report_files_utf8, ReportFile};
use careerbrew_career::stored::float_repr;
use careerbrew_career::strategy::{self, TIERS};
use careerbrew_vault::{atomic::StoreError, transfer::Context};

fn summary(
    phase: &str,
    percent: &str,
    steps: &[String],
    chosen: &[usize; 3],
    suggested: &[Vec<(String, f64)>; 3],
    path: &str,
    terms: &[String],
) -> Option<String> {
    // One `say` per text, redacted here: the plan is saved before it prints.
    let say = |text: &str| say_text(text, terms);
    let mut out = say(&format!("phase: {phase}  readiness: {percent}"));
    for s in steps {
        out.push_str(&say(&format!("- {s}")))
    }
    out.push_str(&say(&format!(
        "tiers: dream={}, target={}, practice={}",
        chosen[0], chosen[1], chosen[2]
    )));
    if suggested.iter().any(|rows| !rows.is_empty()) {
        out.push_str(&say(
            "suggestions (choose with `careerbrew jobs choose <report number> <tier>`):",
        ));
        for (tier, rows) in TIERS.iter().zip(suggested) {
            if rows.is_empty() {
                continue;
            }
            let mut names = Vec::new();
            for (id, want) in rows.iter().take(5) {
                names.push(format!("{id} (Want {})", float_repr(*want)?))
            }
            if rows.len() > 5 {
                names.push(format!("+{} more", rows.len() - 5))
            }
            out.push_str(&say(&format!("  {tier}: {}", names.join(", "))));
        }
    }
    out.push_str(&say(&format!("full plan: {path}")));
    Some(out)
}

/// The plan and what the CLI prints for it, built before any write.
fn printed(args: &Parsed, ctx: &Ctx, io: &Io, terms: &[String]) -> Option<(Plan, String)> {
    let plan = prepare(ctx, io.ctx, report_files_utf8(&ctx.root)?)?;
    let stdout = if args.flag("json") {
        plan.0.json.clone() + "\n"
    } else {
        summary(
            plan.0.phase,
            &plan.0.percent,
            &plan.0.steps,
            &plan.0.chosen,
            &plan.0.suggested,
            plan.0.path.to_str()?,
            terms,
        )?
    };
    Some((plan, stdout))
}

pub(super) fn run(args: &Parsed, ctx: &Ctx, io: &Io, terms: &[String]) -> Option<Outcome> {
    let (plan, stdout) = printed(args, ctx, io, terms)?;
    if plan.save(ctx, io.ctx).is_err() {
        return Some(crate::steps::rust14::cli_error(
            ctx,
            "jobs.strategy",
            "OSError",
            "could not save the job-search strategy",
        ));
    }
    ok(stdout, 0)
}

/// Refuse before changes.check writes its snapshot. With no evaluation
/// reports Python skips the build entirely, including its settings reads.
pub(in crate::steps) fn prepare_page_strategy(ctx: &Ctx, vault: &Context) -> Option<Option<Plan>> {
    let files = report_files_utf8(&ctx.root)?;
    if files.is_empty() {
        return Some(None);
    }
    if !personal(ctx) || !same_repo() {
        return None;
    }
    prepare(ctx, vault, files).map(Some)
}

pub(in crate::steps) struct Plan(strategy::Plan);

impl Plan {
    pub(in crate::steps) fn save(&self, ctx: &Ctx, vault: &Context) -> Result<(), StoreError> {
        self.0.save(&ctx.root, vault)?;
        emit(
            ctx,
            "jobs.strategy",
            &[("status", "ok"), ("tier", self.0.phase)],
        );
        Ok(())
    }
}

fn prepare(ctx: &Ctx, vault: &Context, files: Vec<ReportFile>) -> Option<Plan> {
    strategy::prepare(&ctx.root, vault, &knowledge(), files, None).map(Plan)
}
