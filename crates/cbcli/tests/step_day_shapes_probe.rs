//! Temporary probe (#1995): which hand-written file shapes does a day command
//! hand over or answer in another way? Removed before review.
mod common;
#[path = "python_need/used.rs"]
mod used;

use common::*;

const PLAN: &str = "day/plan-2026-12-03.json";
const HANDOFF: &str = "day/handoff-2026-12-03.json";
const TASKS: &str = "work/tasks.yaml";
const GOALS: &str = "goals.yaml";
const PROJECTS: &str = "work/projects.yaml";
const EVIDENCE: &str = "work/evidence.jsonl";

const SHAPES: &[(&str, &str)] = &[
    (TASKS, ""),
    (TASKS, "tasks:\n"),
    (TASKS, "tasks: {}\n"),
    (TASKS, "other: 1\n"),
    (
        TASKS,
        "tasks:\n- id: t1\n  title: Alpha\n  impact: '5'\n  estimate_h: '2'\n",
    ),
    (
        TASKS,
        "tasks:\n- id: t1\n  title: Alpha\n  impact:\n  estimate_h:\n  due:\n",
    ),
    (
        TASKS,
        "tasks:\n- id: t1\n  title: Alpha\n  due: 2026-12-09\n  extra: yes\n",
    ),
    (TASKS, "tasks:\n- id: t1\n"),
    (TASKS, "tasks:\n- id: 7\n  title: 8\n"),
    (TASKS, "tasks:\n- id: t1\n  title: Alpha\n  links:\n"),
    (
        TASKS,
        "tasks:\n- id: t1\n  title: Alpha\n  links: https://example.com\n",
    ),
    (
        TASKS,
        "tasks:\n- id: t1\n  title: Alpha\n  status: done\n  done_at: 2026-12-03\n",
    ),
    (GOALS, ""),
    (GOALS, "queue:\n"),
    (GOALS, "long_term:\n"),
    (
        GOALS,
        "queue:\n- kind: interview\n  title: Sample\n  date: 2027-01-05\n",
    ),
    (GOALS, "queue:\n- title: Sample\n"),
    (GOALS, "upcoming:\n  title: Sample\n  date: 2027-01-05\n"),
    (GOALS, "extra: 1\n"),
    (PROJECTS, ""),
    (PROJECTS, "projects:\n"),
    (PROJECTS, "projects:\n  alpha:\n"),
    (PROJECTS, "projects:\n  alpha:\n    memory: ''\n"),
    (PROJECTS, "projects:\n  alpha:\n    sources:\n"),
    (
        PROJECTS,
        "projects:\n  alpha:\n    sources: []\n    stale_after_days: '7'\n",
    ),
    (EVIDENCE, ""),
    (EVIDENCE, "{}\n"),
    (EVIDENCE, "{\"title\": \"Alpha\"}\n"),
    (
        EVIDENCE,
        "{\"title\": null, \"at\": null, \"tags\": null}\n",
    ),
    (EVIDENCE, "{\"title\": 5, \"at\": \"2026-12-03\"}\n"),
    (
        EVIDENCE,
        "{\"id\": \"e1\", \"title\": \"Alpha\", \"at\": \"2026-12-03T09:00:00\"}\n",
    ),
    (PLAN, ""),
    (PLAN, "{}"),
    (PLAN, "null"),
    (PLAN, "{\"schedule\": null}"),
    (PLAN, "{\"schedule\": [{\"task\": \"t1\"}]}"),
    (
        PLAN,
        "{\"schedule\": [{\"task\": \"t1\", \"title\": null}]}",
    ),
    (PLAN, "{\"schedule\": [{\"task\": 1}]}"),
    (
        PLAN,
        "{\"schedule\": [{\"task\": \"t1\", \"carry_over\": \"yes\", \"extra\": 1}]}",
    ),
    (HANDOFF, ""),
    (HANDOFF, "{}"),
    (HANDOFF, "{\"items\": null}"),
    ("day/pm-shown-2026-12-03.json", ""),
    ("day/pm-shown-2026-12-03.json", "null"),
    ("day/inbox.json", ""),
    ("day/inbox.json", "{}"),
    ("day/inbox.json", "{\"items\": null}"),
    ("work/sessions.json", ""),
    ("work/sessions.json", "{}"),
    ("day/work-2026-12-03.json", ""),
    ("day/work-2026-12-03.json", "{}"),
    ("day/loops.json", ""),
    ("day/loops.json", "{}"),
    ("day/calendars.yaml", ""),
    ("day/calendars.yaml", "calendars:\n"),
    ("work/team.yaml", ""),
    ("work/sources.yaml", ""),
    ("growth/days.jsonl", "{}\n"),
    ("tutor/synced-solved.json", "{}"),
    ("jobs/search.json", "{}"),
    ("day/cursors.json", ""),
    ("approvals.json", ""),
];

#[test]
fn print_the_shapes_that_differ() {
    strict("2026-12-03T10:00:00");
    let mut report = String::new();
    for (at, (rel, text)) in SHAPES.iter().enumerate() {
        let home = prepare_setup(&Setup {
            id: "day-shapes",
            cli: &[&["init"]],
            files: &[],
        });
        used::fill(&home);
        let _ = std::fs::remove_file(home.data.join("logs/events.jsonl"));
        let keys = |create| {
            careerbrew_vault::synthetic::key_for_data(
                &home.data,
                std::path::Path::new(&home.key),
                create,
            )
        };
        let store = careerbrew_vault::store::Store::new(&home.data, true, &keys);
        if text.is_empty() {
            std::fs::write(home.data.join(rel), "").unwrap();
        } else {
            store.write_text(&home.data.join(rel), text).unwrap();
        }
        keep(&home);
        for command in ["next", "plan", "log", "end"] {
            let args = ["day", command];
            let python = observe(&home, &args, &Side::Python);
            let native = observe(&home, &args, &Side::Native);
            if native == python {
                continue;
            }
            let kind = if native.code == Some(64) {
                "HANDOVER"
            } else {
                "DIFF"
            };
            let first = |text: &str| text.lines().next().unwrap_or_default().to_owned();
            report.push_str(&format!(
                "{kind} #{at} {rel} {text:?} {command}: python {:?} {:?} | native {:?} {:?} | files {} events {}\n",
                python.code,
                first(&python.stdout),
                native.code,
                first(&native.stdout),
                python.files == native.files,
                python.events == native.events,
            ));
        }
    }
    panic!("\n{report}");
}
