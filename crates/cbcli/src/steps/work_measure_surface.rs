//! Feature groups map to members in the action, view and workflow inventories.
use crate::registry::Registry;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::Path;

const GROUPS: &[(&str, &[&str])] = &[
    (
        "standup",
        &["work.standup", "standup", "careerbrew-work-companion"],
    ),
    ("search", &["search"]),
    (
        "data",
        &[
            "data.status",
            "data.encrypt",
            "data.decrypt",
            "data.edit",
            "data.set",
            "data.show",
            "privacy.scan",
            "web.rotate-token",
            "careerbrew-privacy-guard",
        ],
    ),
    (
        "today",
        &[
            "day.plan",
            "day.next",
            "work.plan",
            "today",
            "dashboard",
            "week",
            "careerbrew-day-planner",
            "careerbrew-meeting-invite",
            "careerbrew-meeting-deck",
        ],
    ),
    (
        "connect",
        &[
            "plugin.add",
            "plugin.remove",
            "plugin.list",
            "plugin.refresh",
            "plugin.new",
            "plugin.verify",
            "connect",
            "secret.set",
            "connectors.list",
            "machine.ready",
            "machine.split-plugin-evidence",
            "careerbrew-corporate-plugin",
            "careerbrew-corporate-setup",
        ],
    ),
    (
        "handoff",
        &["day.handoff", "day.end", "day.wrap", "day.sessions-page"],
    ),
    (
        "backup",
        &[
            "backup.create",
            "backup.verify",
            "backup.restore",
            "pair.init",
            "pair.join",
            "sync.export",
            "sync.import",
        ],
    ),
    ("indie-dashboard", &["indie.dashboard", "indie"]),
    (
        "job-scan",
        &[
            "jobs.choose",
            "jobs.unchoose",
            "jobs.levels",
            "jobs.levels-sign-in",
            "jobs.market",
            "ops.coverage",
            "ops.install",
            "ops.mode",
            "ops.run",
            "ops.status",
            "jobs",
            "careerbrew-job-hunt",
            "careerbrew-career-ops",
            "careerbrew-linkedin-search",
            "careerbrew-job-market",
        ],
    ),
    (
        "promises",
        &[
            "work.promise.list",
            "work.promise.scan",
            "work.promise.add",
            "work.promise.accept",
            "work.promise.stats",
            "work.promise.done",
            "work.promise.dropped",
            "work.promise.step",
        ],
    ),
    (
        "pm",
        &[
            "day.send",
            "day.pm-sent",
            "day.pm-grade",
            "work.promise.outcomes",
        ],
    ),
    ("proof", &["work.linkedin", "careerbrew-linkedin-profile"]),
    (
        "projects",
        &[
            "work.priority.show",
            "work.priority.set",
            "work.priority.remove",
            "work.project.add",
            "work.project.set",
            "work.project.import",
            "work.project.source",
            "work.project.check",
            "work.project.list",
            "work.project.archive",
            "work.project.unarchive",
            "work.project.remove",
            "work.project.show",
        ],
    ),
    (
        "collect",
        &[
            "work.collect",
            "work.note",
            "day.watch",
            "day.results",
            "day.log",
            "work.proofs.save",
            "work.proofs.import",
            "work.proofs.list",
            "work.proofs.view",
            "work.proofs.correct",
            "work.proofs.retire",
            "careerbrew-day-watch",
        ],
    ),
    (
        "job-plan",
        &[
            "jobs.strategy",
            "jobs.log",
            "jobs.search-start",
            "jobs.hours",
            "jobs.metric",
            "jobs.week",
            "jobs.plan",
        ],
    ),
    (
        "project-push",
        &[
            "work.project.reference",
            "work.project.absorb",
            "work.project.memory",
            "work.project.rules",
            "work.project.rules-set",
            "work.project.sync",
            "work.project.next",
            "work.project.gate",
            "work.project.quiz",
            "work.project.update",
            "careerbrew-project-push",
        ],
    ),
    (
        "promotion",
        &[
            "work.promo",
            "work.gaps",
            "ladder.list",
            "ladder.import",
            "ladder.levels",
            "work",
            "careerbrew-promo-research",
        ],
    ),
    (
        "inbox",
        &[
            "approvals.request",
            "approvals.list",
            "approvals.guidance",
            "approvals.show",
            "approvals.decide",
            "day.inbox",
            "day.accept-all",
            "day.dismiss-all",
            "day.reopen",
            "day.accept",
            "day.dismiss",
            "day.answer",
            "day.suggest",
            "day.suggestions",
            "signals",
        ],
    ),
    (
        "workday",
        &[
            "day.run",
            "day.update",
            "day.check",
            "day.start",
            "day.active",
            "day.history",
            "day.render",
            "day.question.add",
            "day.question.list",
            "day.question.recheck",
            "day.question.close",
            "day.loop",
            "day.budget",
            "workday",
            "careerbrew-work-day",
            "careerbrew-work-plan",
            "/work",
        ],
    ),
    ("prep", &["prep.check", "prep.story", "jobs.interview-gaps"]),
    (
        "feed",
        &[
            "work.feed.show",
            "work.feed.pull",
            "work.feed.add",
            "work.feed.transcript",
            "work.feed.cycle",
            "work.feed.mark",
            "work.feed.rules",
            "work.feed.retriage",
            "work.feed.links",
            "work.feed.research",
            "work.feed.open",
            "work.live.start",
            "work.live.cycle",
            "work.live.status",
            "work.live.stop",
            "work.team.add",
            "work.team.remove",
            "work.team.list",
            "work.team.feed",
            "draft.fit",
            "draft.replace",
            "draft.show",
            "draft.check",
            "draft.route",
            "draft.judge",
            "careerbrew-live-feed",
        ],
    ),
    ("surfaces", &["actions", "actions"]),
    (
        "setup",
        &[
            "init",
            "start",
            "checklist",
            "config.show",
            "config.set",
            "config.unset",
            "machine.show",
            "machine.new-user",
            "machine.set",
            "serve",
            "changes",
            "setup",
            "careerbrew-start-session",
            "/careerbrew",
        ],
    ),
    (
        "research",
        &[
            "interview",
            "interview-patterns",
            "research.page",
            "research.stale",
            "interviews",
            "careerbrew-company-research",
            "careerbrew-browser-research",
        ],
    ),
    (
        "reports",
        &[
            "report.latest",
            "report.list",
            "open",
            "work.agent.event",
            "work.agent.show",
            "reports",
        ],
    ),
    (
        "learn",
        &[
            "learn.list",
            "learn.start",
            "learn.note",
            "learn.concepts",
            "learn.next",
            "learn.answer",
            "learn.status",
            "learn.replay.list",
            "learn.replay.start",
            "learn.replay.check",
            "learn.replay.measure",
            "learn.tour.add",
            "learn.tour.approve",
            "learn.tour.export",
            "careerbrew-learn-project",
        ],
    ),
    (
        "indie-run",
        &[
            "indie.goal",
            "indie.income",
            "indie.scan",
            "indie.bets",
            "indie.bet",
            "indie.decide",
            "indie.measure",
            "indie.review",
            "indie.run",
            "indie.end",
            "peer.status",
            "peer.experiment",
            "peer.export",
            "peer.import",
            "careerbrew-indie",
            "careerbrew-bet-options",
        ],
    ),
    (
        "drills",
        &[
            "drill.next",
            "drill.answer",
            "drill.speak",
            "drill.session",
            "drill.progress",
            "drill.list",
            "careerbrew-interview-drill",
            "careerbrew-interview-coach",
        ],
    ),
    (
        "switch",
        &[
            "jobs.profession",
            "careerbrew-switch-strategy",
            "careerbrew-company-shortlist",
            "careerbrew-study-plan",
            "careerbrew-profession-switch",
        ],
    ),
    (
        "notice",
        &[
            "notify.status",
            "notify.check",
            "notify.list",
            "notify.act",
            "notify.open",
            "notifications",
        ],
    ),
    (
        "project-explain",
        &[
            "work.project.explain",
            "work.project.prd",
            "careerbrew-project-explainer",
        ],
    ),
    ("job-mail", &["mail.scan", "careerbrew-inbox-triage"]),
    ("review-ask", &["work.review-ask"]),
    (
        "checks",
        &["work.check.add", "work.check.done", "work.check.list"],
    ),
    (
        "task",
        &[
            "work.focus",
            "work.task-set",
            "work.impact",
            "work.task",
            "work.done",
        ],
    ),
    (
        "review",
        &[
            "review",
            "metrics.weekly",
            "metrics.time-saved",
            "time.baseline",
            "review",
            "careerbrew-weekly-review",
        ],
    ),
    (
        "gains",
        &[
            "career.gain.add",
            "career.gain.judge",
            "career.gains",
            "careerbrew-career-gains",
        ],
    ),
    (
        "cards",
        &[
            "cards.review",
            "cards.next",
            "cards.grade",
            "cards.add",
            "cards.stats",
            "cards.unsuspend",
            "cards.explain-queue",
            "cards.publish",
            "cards.public-check",
            "practice",
            "careerbrew-card-explainer",
        ],
    ),
    (
        "goals",
        &[
            "goals.show",
            "goals.set",
            "goals.remove",
            "goals.add-long-term",
            "work.growth",
            "teach.next",
            "teach.complete",
            "teach.improvements",
            "teach.feedback",
            "goals",
            "teach",
            "careerbrew-teacher",
            "careerbrew-ai-lessons",
            "/work",
        ],
    ),
    (
        "sessions",
        &[
            "work.session.open",
            "work.session.list",
            "work.session.ask",
            "work.session.handoff",
            "work.session.end",
            "work.claim.take",
            "work.claim.release",
            "work.claim.list",
            "work.tokens",
            "work.measure",
        ],
    ),
    (
        "exercises",
        &[
            "exercises.check",
            "exercises.list",
            "exercises.sync",
            "exercises.submit",
        ],
    ),
    (
        "quality",
        &[
            "checkup",
            "report.public",
            "careerbrew-best-practices",
            "/careerbrew-checkup",
            "/careerbrew-grind",
        ],
    ),
    (
        "notion",
        &[
            "import.notion",
            "library.list",
            "library.show",
            "library",
            "careerbrew-notion-import",
        ],
    ),
    (
        "metrics",
        &[
            "telemetry.status",
            "telemetry.on",
            "telemetry.off",
            "telemetry.send",
            "telemetry.users",
            "telemetry.record-install",
            "metrics.field",
        ],
    ),
];

pub(super) fn read(repo: &Path, registry: &Registry) -> Option<Value> {
    let mut members: BTreeSet<String> = registry
        .rows
        .iter()
        .filter_map(|row| row.get("name")?.as_str().map(str::to_owned))
        .collect();
    let actions = members.len();
    let router = std::fs::read_to_string(repo.join("web/src/router.ts")).ok()?;
    let (_, views) = router.split_once("export const VIEWS = [")?;
    let (views, _) = views.split_once("] as const;")?;
    let views: BTreeSet<_> = views
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("{ id: \"")?.split_once('"'))
        .map(|(id, _)| id.to_owned())
        .collect();
    let view_count = views.len();
    if view_count == 0 || actions == 0 || !repo.join("Agentfile.yaml").is_file() {
        return None;
    }
    members.extend(views);

    let inventory = careerbrew_setup::workflow::repository(repo).ok()?;
    if !inventory.problems.is_empty() {
        return None;
    }
    let mut skill_count = 0;
    let mut agent_commands = 0;
    for entry in inventory.entries {
        use careerbrew_setup::workflow::Kind;
        let id = match entry.kind {
            Kind::Command => {
                agent_commands += 1;
                format!("/{}", entry.path.file_stem()?.to_str()?)
            }
            Kind::Skill => {
                skill_count += 1;
                entry.path.parent()?.file_name()?.to_str()?.to_owned()
            }
        };
        members.insert(id);
    }
    if skill_count == 0 || agent_commands == 0 {
        return None;
    }
    let groups = GROUPS
        .iter()
        .filter(|(_, ids)| ids.iter().any(|id| members.contains(*id)))
        .count();
    Some(
        json!({"groups": groups, "views": view_count, "skills": skill_count,
               "commands": agent_commands, "actions": actions}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_group_table_matches_the_feature_inventory() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let text = std::fs::read_to_string(repo.join("docs/feature-inventory.md")).unwrap();
        let inventory = text.split_once("## By workflow").unwrap().1;
        let groups: Vec<_> = inventory
            .split("<a name=\"")
            .skip(1)
            .map(|section| {
                let (id, section) = section.split_once('"').unwrap();
                let members = section
                    .lines()
                    .filter(|line| {
                        ["Actions", "Web views", "Skills", "Agent commands"]
                            .iter()
                            .any(|kind| line.starts_with(&format!("- **{kind}**")))
                    })
                    // A later sentence can cite a script that is not a group member.
                    .map(|line| line.split_once(". ").map_or(line, |(list, _)| list))
                    .flat_map(|list| list.split('`').skip(1).step_by(2))
                    .filter(|name| {
                        name.bytes().all(|byte| {
                            byte.is_ascii_lowercase()
                                || byte.is_ascii_digit()
                                || b"./_-".contains(&byte)
                        })
                    })
                    .collect::<Vec<_>>();
                (id, members)
            })
            .collect();
        assert_eq!(groups.len(), GROUPS.len());
        for ((documented, members), (runtime, mapped)) in groups.iter().zip(GROUPS) {
            assert_eq!((documented, members.as_slice()), (runtime, *mapped));
        }
        let surface = read(&repo, &Registry::load().expect("action registry")).expect("surface");
        assert_eq!(surface["groups"].as_u64(), Some(groups.len() as u64));
        assert!(surface["actions"].as_u64().unwrap() > surface["commands"].as_u64().unwrap());
    }
}
