//! The `used` home: made-up data of every kind the app writes in daily use
//! (#1995). The fresh homes hold little, so a step that refuses a home
//! because of one more file looks native there.
use crate::common::{self, Home};
use careerbrew_vault::{store::Store, synthetic::key_for_data};
use std::path::Path;

const SETTINGS: &str = r#"timezone: America/New_York
ladder: generic-swe
target_level: senior
backup_targets:
- ~/Backups/careerbrew
work_start: '09:00'
work_end: '17:30'
work_days: [0, 1, 2, 3, 4]
pm_send_via: email
pm_email: pm@example.invalid
run_pages: false
work_steps:
- /sample-step
project_priority:
- sample-project=sample/*
"#;

const TASKS: &str = r#"tasks:
- id: t001
  title: Write the sample notes
  impact: 3
  urgency: 3
  estimate_h: 2.0
  competencies: []
  due: null
  status: open
  source: user
  added_at: '2026-12-02T10:00:00-05:00'
  why: sample
  links:
  - label: ''
    url: https://example.invalid/t
"#;

const PROJECTS: &str = r#"projects:
  sample-project:
    incarnation_id: a9d632f2c990473ea6d86e46b790de1e
    created_at: '2026-12-02T15:00:00+00:00'
    memory: ''
    stale_after_days: 7
    sources: []
    tasks: []
  promise-6518603a:
    incarnation_id: ba4f693954754f23addc81e3b228e81a
    created_at: '2026-12-02T15:00:00+00:00'
    memory: ''
    stale_after_days: 7
    sources: []
    tasks: []
    kind: promise
    title: Send the sample summary
    promise:
      event: ''
      to: ''
      due: ''
      made_at: '2026-12-02T10:00:00-05:00'
      steps: {}
"#;

const SESSIONS: &str = r#"{"claims": [], "quiet_receipts": {}, "sessions": [{"day": "2026-12-03", "ended": "", "handoff": "", "handoff_id": "", "handoff_link": "", "id": "s1", "opening_brief": "", "project": "sample-project", "project_incarnation": "a9d632f2c990473ea6d86e46b790de1e", "record_id": "1c5b7b18c7d542499943692c2a1a25f8", "started": "2026-12-03T09:00:00-05:00"}]}"#;

const LOOPS: &str = r#"{"inputs": {}, "loops": [{"day": "2026-12-03", "id": "c1", "kind": "cron", "started": "2026-12-03T09:00-05:00", "step": "", "stopped": ""}], "passes": []}"#;

const INBOX: &str = r#"{"items": [{"created_at": "2026-12-02T10:00:00-05:00", "data": {"source": "agent", "task": "t002", "title": "Read the sample", "why": "sample"}, "id": "agent-task-91bd8eea", "kind": "agent-task", "status": "open", "text": "Plan t002: Read the sample (added by agent: sample)", "type": "proposal", "why": "an agent added it: sample"}]}"#;

/// Each file under the data root. Only synthetic words.
const FILES: &[(&str, &str)] = &[
    ("settings.yaml", SETTINGS),
    ("goals.yaml", "queue:\n- {id: g, kind: interview, title: Synthetic loop}\n"),
    ("work/tasks.yaml", TASKS),
    ("work/projects.yaml", PROJECTS),
    (
        "work/evidence.jsonl",
        "{\"at\": \"2026-12-02T10:00:00-05:00\", \"id\": \"note:a2407504aeddd5c0c7d66483\", \"impact\": \"\", \"kind\": \"note\", \"origin\": \"user\", \"tags\": [], \"title\": \"Shipped a sample change\"}\n",
    ),
    (
        "work/feed/events.jsonl",
        "{\"id\": \"e1\", \"at\": \"2026-12-02T10:00:00+00:00\", \"title\": \"Sample event\", \"source\": \"github\", \"kind\": \"commit\", \"actor\": \"me\", \"to_me\": false, \"text\": \"sample\", \"personal\": false}\n",
    ),
    ("work/team.yaml", "team:\n- name: sample-mate\n"),
    ("work/sessions.json", SESSIONS),
    (
        "work/agents/events.jsonl",
        "{\"at\": \"2026-12-02T10:00:00+00:00\", \"session\": \"s1\", \"event\": \"stop\"}\n",
    ),
    ("day/inbox.json", INBOX),
    ("day/loops.json", LOOPS),
    ("day/web.json", "{\"pid\": 999999, \"port\": 8765}"),
    (
        "day/web-token.json",
        "{\"token\": \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\", \"created\": \"2026-12-01T10:00:00+00:00\"}",
    ),
    ("day/watch.json", "{\"state\": \"off\"}"),
    ("day/cursors.json", "{}"),
    ("day/notifications.json", "{\"items\": []}"),
    (
        "day/suggestions.jsonl",
        "{\"at\": \"2026-12-02T10:00\", \"task\": \"t001\"}\n",
    ),
    (
        "day/work-history.json",
        "{\"days\": {\"2026-12-02\": {\"/careerbrew\": {\"seconds\": 60, \"status\": \"done\"}, \"/sample-step\": {\"seconds\": 90, \"status\": \"failed\"}}}}",
    ),
    (
        "day/work-2026-12-02.json",
        "{\"day\": \"2026-12-02\", \"handled\": {}, \"rows\": []}",
    ),
    (
        "day/plan-2026-12-02.json",
        "{\"day\": \"2026-12-02\", \"schedule\": []}",
    ),
    ("day/log-2026-12-02.md", "# 2026-12-02\n"),
    ("day/2026-12-02.jsonl", "{\"kind\": \"commit\", \"title\": \"sample\"}\n"),
    (
        "metrics.jsonl",
        "{\"metric\": \"estimate_ratio\", \"value\": 1.2, \"task\": \"t001\"}\n",
    ),
    (
        "prep/stories.yaml",
        "stories:\n- {id: s01, title: Sample story}\n",
    ),
    ("tutor/cards.json", "{}"),
    (
        "tutor/attempts.jsonl",
        "{\"at\": \"2026-12-02T10:00:00\", \"item\": \"arrays-two-pointers-1\", \"met\": [], \"score\": 0}\n",
    ),
    (
        "jobs/applications.jsonl",
        "{\"at\": \"2026-12-02\", \"company\": \"SampleCo\", \"tier\": \"A\", \"stage\": \"applied\"}\n",
    ),
    ("jobs/chosen.json", "{\"chosen\": []}"),
    ("indie/sample-bet.json", "{\"id\": \"sample-bet\", \"state\": \"proposed\"}"),
    (
        "career/gains.jsonl",
        "{\"at\": \"2026-12-02\", \"stage\": \"reply\", \"tool\": \"careerbrew\"}\n",
    ),
    ("approvals.json", "{\"items\": []}"),
    ("drafts/sample.json", "{}"),
    ("out/reports/latest.html", "<html></html>\n"),
    ("out/reports/latest.json", "{}"),
    ("out/dashboard.html", "<html></html>\n"),
    ("checkup.json", "{}"),
    ("telemetry.json", "{\"consent\": false}"),
    ("peer/experiments.jsonl", "{}\n"),
    ("review.jsonl", "{}\n"),
];

/// Writes the files through the store, so each is sealed as the app seals it,
/// and takes the home's snapshot again.
pub fn fill(h: &Home) {
    let keys = |create| key_for_data(&h.data, Path::new(&h.key), create);
    let store = Store::new(&h.data, true, &keys);
    for (rel, text) in FILES {
        let path = h.data.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        store.write_text(&path, text).unwrap();
    }
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    common::copy_tree(live, &snap);
}
