/// Plaintext data files, so a case can write the inbox as JSON.
pub const PLAIN: (&str, &str) = (".plaintext", "");

/// A Slack channel, a zone name and an email route.
pub const SETTINGS: &str = "pm_slack: '#synthetic-updates'
timezone: America/New_York
pm_email: pm@example.com
";

/// Plain titles: a tagged task the ladder grades, untagged ones, a due
/// date, and a done task.
pub const TASKS: &str = "tasks:
- id: t001
  title: Ship the synthetic billing export
  impact: 5
  urgency: 3
  estimate_h: 2
  competencies: [delivery]
  due: '2026-12-04'
  status: open
- id: t002
  title: Write a design doc for the synthetic cache
  impact: 4
  urgency: 2
  estimate_h: 1.5
  competencies: [collaboration]
  status: open
- id: t003
  title: Review the synthetic teammate's change
  impact: 3
  estimate_h: 0.5
  status: open
- id: t004
  title: Finished synthetic chore
  status: done
";

/// Three open questions, then decisions: two dismissals of the first
/// question's kind and source, one Dismiss all of two rows (counts once),
/// an accepted question of the third kind, and a dismissal too old to
/// count. The weights put the third question first and the first last.
pub const INBOX: &str = r#"{"items": [
 {"id": "question-aaaa0001", "type": "question", "kind": "impact", "status": "open", "text": "Which synthetic change mattered most?", "data": {"source": "pr"}, "created_at": "2026-12-01T09:00:00+00:00"},
 {"id": "question-aaaa0002", "type": "question", "kind": "competency", "status": "open", "text": "Did the synthetic review teach you something?", "data": {}, "created_at": "2026-12-01T09:00:00+00:00"},
 {"id": "question-aaaa0003", "type": "question", "kind": "goal", "status": "open", "text": "Is the synthetic goal still right?", "data": {"project": "alpha"}, "created_at": "2026-12-01T09:00:00+00:00"},
 {"id": "question-bbbb0001", "type": "question", "kind": "impact", "status": "dismissed", "text": "old", "data": {"source": "github"}, "created_at": "2026-11-20T09:00:00+00:00", "decided_at": "2026-11-20T10:00:00+00:00"},
 {"id": "question-bbbb0002", "type": "question", "kind": "impact", "status": "dismissed", "text": "old", "data": {"source": "pr"}, "created_at": "2026-11-25T09:00:00Z", "decided_at": "2026-11-25T10:00:00Z"},
 {"id": "question-bbbb0003", "type": "question", "kind": "competency", "status": "dismissed", "text": "old", "data": {}, "created_at": "2026-11-26T09:00:00", "decided_at": "2026-11-26T10:00:00", "decided_group": "grp-synthetic"},
 {"id": "question-bbbb0004", "type": "question", "kind": "competency", "status": "dismissed", "text": "old", "data": {}, "created_at": "2026-11-26T09:00:00", "decided_at": "2026-11-26T10:00:00", "decided_group": "grp-synthetic"},
 {"id": "question-bbbb0005", "type": "question", "kind": "goal", "status": "answered", "text": "old", "data": {"project": "alpha"}, "created_at": "2026-11-27T09:00:00-05:00", "decided_at": "2026-11-27T10:00:00-05:00"},
 {"id": "question-bbbb0006", "type": "question", "kind": "goal", "status": "dismissed", "text": "old", "data": {"project": "alpha"}, "created_at": "2026-06-01T09:00:00+00:00", "decided_at": "2026-06-01T10:00:00+00:00"}
]}
"#;

/// Files these commands never read.
const UNREAD: &[(&str, &str)] = &[
    ("telemetry.json", "{\"asked\": true, \"consent\": false}"),
    ("day/loops.json", "{\"loops\": {}}"),
    (
        "work/feed/feed-cycle.json",
        "{\"at\": \"2026-12-01T09:00:00+00:00\"}",
    ),
];

pub const HOME: &[(&str, &str)] = &[
    PLAIN,
    ("settings.yaml", SETTINGS),
    ("work/tasks.yaml", TASKS),
    ("day/inbox.json", INBOX),
    UNREAD[0],
    UNREAD[1],
    UNREAD[2],
];
