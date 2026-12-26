//! The notification cases of `tests/unit/test_issue_409.py`: a quiet project
//! holds its own asks, never an unrelated one. Each case has the steps and the
//! expected values of one Python test. A fake notification program counts the
//! pop-ups. The cases run in one test because they share the process variables.
mod port_home;

use careerbrew_live::notify;
use port_home::Home;
use serde_json::{json, Value};
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};

const START: &str = "2026-10-21T10:00:00+00:00";
const DUE: &str = "2026-10-23T09:00:00+00:00";
const LATER: &str = "2026-10-24T09:00:00+00:00";
const SETTINGS: &str = "timezone: Etc/UTC\nnotify_events: true\nnotify_backend: alerter\nnotify_quiet_hours: ''\nnotify_batch_minutes: 0\nnotify_min_priority: 1\nnotify_snooze_minutes: 15\n";
const INVOICE: &str = "project_priority: ['billing=*invoice*']\n";

struct Case {
    home: Home,
    now: &'static str,
}

impl Case {
    fn with(settings: &str) -> Self {
        let home = Home::new(&[("settings.yaml", settings)]);
        drop(home.front(START));
        let bin = home.base.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let fake = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/notifier/fake-notifier.sh");
        std::os::unix::fs::symlink(fake, bin.join("alerter")).unwrap();
        std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bin.display()));
        std::env::set_var("FAKE_NOTIFIER_LOG", home.base.join("alerts"));
        std::env::set_var("CAREERBREW_NOTIFY", "on");
        std::env::remove_var("FAKE_NOTIFIER_CLICK");
        let case = Self { home, now: START };
        case.run(&["work", "project", "add", "billing"]);
        case
    }
    /// A project whose name matches the invoice ask.
    fn invoice() -> Self {
        Self::with(&format!("{SETTINGS}{INVOICE}"))
    }
    /// A project found through its saved source, with no priority rule.
    fn sourced(kind: &str, reference: &str) -> Self {
        let case = Self::with(SETTINGS);
        case.run(&["work", "project", "source", "billing", kind, reference]);
        case.home.write(
            "work/connectors.yaml",
            "connectors:\n- kind: github\n  api: https://api.github.com\n  token: env:SYNTHETIC_TOKEN\n",
        );
        case
    }
    fn run(&self, args: &[&str]) -> String {
        self.home.ok(self.now, args)
    }
    fn at(&mut self, now: &'static str) {
        self.now = now;
        std::env::set_var("CAREERBREW_NOW", now);
    }
    fn click(&self, label: Option<&str>) {
        match label {
            Some(label) => std::env::set_var("FAKE_NOTIFIER_CLICK", label),
            None => std::env::remove_var("FAKE_NOTIFIER_CLICK"),
        }
    }
    fn quiet(&self, project: &str, date: &str) {
        self.run(&["work", "project", "set", project, "--quiet-until", date]);
    }
    fn add(&self, rows: &[Value]) {
        let path = self.home.data.join("work/feed/events.jsonl");
        let mut text = if path.exists() {
            self.home.read("work/feed/events.jsonl")
        } else {
            String::new()
        };
        for row in rows {
            text += &format!("{row}\n");
        }
        self.home.write("work/feed/events.jsonl", &text);
    }
    fn check(&self) {
        notify::run(&self.home.data, true, None).unwrap();
    }
    /// Reserve a pop-up without showing it, as a detached launch does first.
    fn reserve(&self) -> Option<String> {
        let (_, popup) = notify::process(&self.home.data, None).unwrap();
        popup.map(|popup| popup["id"].as_str().unwrap().to_owned())
    }
    fn present(&self, id: &str) {
        notify::present(&self.home.data, id).unwrap();
    }
    fn alerts(&self) -> usize {
        fs::read_to_string(self.home.base.join("alerts"))
            .unwrap_or_default()
            .lines()
            .filter(|line| *line == "--- alerter")
            .count()
    }
    fn state(&self) -> Value {
        notify::load(&self.home.data).unwrap()
    }
    /// The saved notification of one feed event.
    fn item(&self, reference: &str) -> Value {
        let state = self.state();
        let items = state["items"].as_array().unwrap();
        let found = items.iter().find(|row| row["refs"][0] == reference);
        found
            .unwrap_or_else(|| panic!("{reference}: {state}"))
            .clone()
    }
    fn popup(&self, reference: &str) -> Value {
        self.item(reference)["popup"].clone()
    }
    /// The feed events the newest pop-up names.
    fn last(&self) -> Vec<String> {
        let state = self.state();
        let popup = state["popups"].as_array().unwrap().last().unwrap();
        let refs = popup["refs"].as_object().unwrap().values();
        refs.flat_map(|refs| refs.as_array().unwrap())
            .map(|r| r.as_str().unwrap().to_owned())
            .collect()
    }
    fn read_first(&self) {
        let id = self.state()["items"][0]["id"].as_str().unwrap().to_owned();
        self.run(&["notify", "act", &id, "read"]);
    }
}

fn dm(id: &str, at: &str, title: &str, thread: &str) -> Value {
    json!({"id": format!("slack:{id}"), "at": format!("2026-10-21T{at}Z"), "title": title,
        "source": "slack", "kind": "dm", "actor": "other", "to_me": true, "triage": "act",
        "thread": thread})
}

/// My reply in a thread, which answers the asks before it.
fn mine(id: &str, at: &str, thread: &str) -> Value {
    json!({"id": format!("slack:{id}"), "at": format!("2026-10-21T{at}Z"), "title": "answered",
        "source": "slack", "kind": "message", "actor": "me", "to_me": false, "triage": "mine",
        "thread": thread})
}

fn invoice(thread: &str) -> Value {
    dm("C1:1.0", "09:30:00", "invoice export", thread)
}

fn other(thread: &str) -> Value {
    dm("C1:2.0", "09:31:00", "unrelated", thread)
}

fn review(repo: &str, number: u32) -> Value {
    json!({"id": format!("github:pr:example/{repo}#{number}"), "at": "2026-10-21T09:30:00Z",
        "title": "Review requested", "source": "github", "kind": "review-request",
        "actor": "other", "to_me": true, "triage": "act",
        "url": format!("https://github.com/example/{repo}/pull/{number}")})
}

fn unrelated_projects_are_never_held() {
    let case = Case::invoice();
    case.quiet("billing", "2026-10-23");
    case.add(&[invoice("t1"), dm("C2:2.0", "09:30:00", "unrelated", "t2")]);
    let mut held: Vec<(String, bool)> = notify::candidates(&case.home.data, None)
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["ref"].as_str().unwrap().to_owned(),
                row["project_quiet"] == true,
            )
        })
        .collect();
    held.sort();
    assert_eq!(
        held,
        [
            ("slack:C1:1.0".to_owned(), true),
            ("slack:C2:2.0".to_owned(), false)
        ]
    );
    case.check();
    assert_eq!(case.popup("slack:C1:1.0"), "held:project");
    assert_eq!(case.popup("slack:C2:2.0"), "sent");
    assert_eq!(case.alerts(), 1);
}

fn an_open_notification_stays_open_and_a_hold_is_explained() {
    let mut case = Case::invoice();
    case.add(&[invoice("t1")]);
    case.check();
    assert_eq!(case.item("slack:C1:1.0")["status"], "new");
    case.quiet("billing", "2026-10-23");
    case.check();
    assert_eq!(case.item("slack:C1:1.0")["status"], "new");
    case.at(DUE);
    case.check();
    assert_eq!(case.alerts(), 1);

    let mut case = Case::invoice();
    case.quiet("billing", "2026-10-23");
    case.add(&[invoice("t1")]);
    case.check();
    assert_eq!(case.alerts(), 0);
    assert_eq!(case.item("slack:C1:1.0")["status"], "new");
    assert_eq!(case.popup("slack:C1:1.0"), "held:project");
    let view = notify::view(&case.home.data).unwrap();
    assert!(
        view["items"][0]["popup"]
            .as_str()
            .unwrap()
            .contains("project"),
        "{view}"
    );
    case.at(DUE);
    case.check();
    assert_eq!(case.alerts(), 1);
    assert_eq!(case.item("slack:C1:1.0")["status"], "new");
    assert_eq!(case.popup("slack:C1:1.0"), "sent");
    case.check();
    assert_eq!(case.alerts(), 1);
    assert_eq!(case.item("slack:C1:1.0")["status"], "new");
}

fn a_held_ask_that_is_answered_or_read_never_pops_up() {
    // A later unrelated ask in the held thread is still delivered.
    let case = Case::invoice();
    case.quiet("billing", "2026-10-23");
    case.add(&[invoice("t1")]);
    case.check();
    assert_eq!(case.alerts(), 0);
    case.add(&[other("t1")]);
    case.check();
    assert_eq!(case.alerts(), 1);

    // Answered before the return date.
    let mut case = Case::invoice();
    case.quiet("billing", "2026-10-23");
    case.add(&[invoice("t1")]);
    case.check();
    case.add(&[mine("C1:1.1", "09:50:00", "t1")]);
    case.check();
    case.at(DUE);
    case.check();
    assert_eq!(case.alerts(), 0);

    // Read by the owner.
    let mut case = Case::invoice();
    case.quiet("billing", "2026-10-23");
    case.add(&[invoice("t1")]);
    case.check();
    case.read_first();
    case.at(DUE);
    case.check();
    assert_eq!(case.alerts(), 0);

    // Closing the held ask does not repeat the unrelated alert.
    let case = Case::invoice();
    case.quiet("billing", "2026-10-23");
    case.add(&[invoice("shared"), other("shared")]);
    case.check();
    assert_eq!(case.alerts(), 1);
    case.add(&[mine("C1:1.1", "09:30:30", "shared")]);
    case.check();
    assert_eq!(case.alerts(), 1);

    // A new ask in a handled thread is delivered.
    let mut case = Case::invoice();
    case.quiet("billing", "2026-10-23");
    case.add(&[invoice("t1")]);
    case.check();
    case.read_first();
    case.at("2026-10-21T10:05:00+00:00");
    case.add(&[dm("C1:2.0", "10:04:00", "unrelated", "t1")]);
    case.check();
    assert_eq!(case.alerts(), 1);

    // Reading the unrelated pop-up keeps the held ask.
    let mut case = Case::invoice();
    case.quiet("billing", "2026-10-23");
    case.add(&[invoice("shared"), other("shared")]);
    case.click(Some("Open"));
    case.check();
    assert_eq!(case.alerts(), 1);
    case.click(None);
    case.at(DUE);
    case.check();
    assert_eq!(case.alerts(), 2);
}

fn a_saved_source_holds_only_what_it_surely_names() {
    let case = Case::sourced("repo", "example/billing");
    case.quiet("billing", "2026-10-23");
    case.add(&[review("billing", 12)]);
    case.check();
    assert_eq!(case.alerts(), 0);
    assert_eq!(case.popup("github:pr:example/billing#12"), "held:project");

    // Two projects share the repository, so neither ask is muted.
    let case = Case::sourced("repo", "example/billing");
    case.run(&["work", "project", "add", "ledger"]);
    case.run(&[
        "work",
        "project",
        "source",
        "ledger",
        "repo",
        "example/billing",
    ]);
    case.quiet("billing", "2026-10-23");
    case.add(&[review("billing", 12), review("other", 12)]);
    case.check();
    assert_eq!(case.alerts(), 1);
    assert_eq!(case.state()["items"].as_array().unwrap().len(), 2);

    // A damaged address, and the same repository on another host.
    for url in [
        "https://github.com:bad/example/other/pull/12",
        "https://github.example.com/example/billing/pull/12",
    ] {
        let case = Case::sourced("repo", "example/billing");
        case.quiet("billing", "2026-10-23");
        let repo = if url.contains("other") {
            "other"
        } else {
            "billing"
        };
        let mut row = review(repo, 12);
        row["url"] = json!(url);
        case.add(&[row]);
        case.check();
        assert_eq!(case.alerts(), 1, "{url}");
    }

    let case = Case::sourced("url", "https://github.com/example/billing/pull/12");
    case.quiet("billing", "2026-10-23");
    case.add(&[review("billing", 12), review("billing", 13)]);
    case.check();
    assert_eq!(case.popup("github:pr:example/billing#12"), "held:project");
    assert_eq!(case.popup("github:pr:example/billing#13"), "sent");
}

fn a_reservation_is_checked_again_when_it_is_shown() {
    // Quiet saved between the reservation and the detached presenter.
    let mut case = Case::invoice();
    case.add(&[invoice("t1")]);
    let id = case.reserve().unwrap();
    case.quiet("billing", "2026-10-23");
    case.present(&id);
    assert_eq!(case.alerts(), 0);
    assert_eq!(case.popup("slack:C1:1.0"), "held:project");
    case.at(DUE);
    case.check();
    assert_eq!(case.alerts(), 1);

    // An answered reservation does not close the newer ask of its thread.
    let case = Case::invoice();
    case.add(&[dm("C1:1.0", "09:30:00", "first", "shared")]);
    let id = case.reserve().unwrap();
    case.add(&[dm("C1:2.0", "09:31:00", "second", "shared")]);
    case.reserve();
    case.add(&[mine("C1:1.1", "09:30:30", "shared")]);
    let open = careerbrew_feed::feed::open_asks(&case.home.data, None, false).unwrap();
    let ids: Vec<_> = open.iter().map(|ask| ask["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["slack:C1:2.0"]);
    case.present(&id);
    assert_eq!(case.alerts(), 0);
    assert_eq!(case.state()["items"][0]["status"], "new");
    case.check();
    assert_eq!(case.alerts(), 1);
    assert_eq!(case.last(), ["slack:C1:2.0"]);

    // A launch that never confirms shows as such and is not tried again.
    let case = Case::invoice();
    case.add(&[invoice("t1")]);
    case.reserve().unwrap();
    let view = notify::view(&case.home.data).unwrap();
    assert!(
        view["items"][0]["popup"]
            .as_str()
            .unwrap()
            .contains("not confirmed"),
        "{view}"
    );
    assert_eq!(case.reserve(), None);
    assert_eq!(case.alerts(), 0);

    // The unrelated ask is marked personal before its pop-up shows.
    let mut case = Case::invoice();
    case.quiet("billing", "2026-10-23");
    case.add(&[invoice("shared"), other("shared")]);
    let id = case.reserve().unwrap();
    case.run(&["work", "feed", "mark", "slack:C1:2.0", "personal"]);
    case.present(&id);
    assert_eq!(case.alerts(), 0);
    assert_eq!(case.item("slack:C1:1.0")["status"], "new");
    case.at(DUE);
    case.check();
    assert_eq!(case.alerts(), 1);
}

/// Two asks of one thread after the owner snoozed their pop-up at 10:00.
fn snoozed(billing_until: &str, rows: &[Value]) -> Case {
    let case = Case::invoice();
    case.quiet("billing", billing_until);
    case.add(rows);
    case.click(Some("Snooze"));
    case.check();
    case
}

fn snoozes_and_quiet_dates_stay_separate() {
    // Snoozing the unrelated pop-up keeps the held ask.
    let mut case = snoozed("2026-10-23", &[invoice("shared"), other("shared")]);
    case.click(None);
    case.at("2026-10-21T10:20:00+00:00");
    case.check();
    assert_eq!(case.alerts(), 2);
    case.at(DUE);
    case.check();
    assert_eq!(case.alerts(), 3);

    // A snoozed ask whose project goes quiet returns on its own date.
    let mut case = Case::with(&format!(
        "{SETTINGS}project_priority: ['billing=*invoice*', 'ledger=*ledger*']\n"
    ));
    case.run(&["work", "project", "add", "ledger"]);
    case.quiet("billing", "2026-10-24");
    case.add(&[
        invoice("shared"),
        dm("C1:2.0", "09:31:00", "ledger work", "shared"),
    ]);
    case.click(Some("Snooze"));
    case.check();
    case.click(None);
    case.quiet("ledger", "2026-10-23");
    case.at("2026-10-21T10:20:00+00:00");
    case.check();
    assert_eq!(case.alerts(), 1);
    case.at(DUE);
    case.check();
    assert_eq!(case.alerts(), 2);
    case.at(LATER);
    case.check();
    assert_eq!(case.alerts(), 3);

    // Two snoozed asks keep their own deadlines.
    let second = dm("C1:2.0", "09:31:00", "unrelated B", "shared");
    let third = |at| dm("C1:3.0", at, "unrelated C", "shared");
    let mut case = snoozed("2026-10-24", &[invoice("shared"), second.clone()]);
    case.at("2026-10-21T10:05:00+00:00");
    case.add(&[third("10:04:00")]);
    case.check();
    case.click(None);
    for (now, expected) in [
        ("2026-10-21T10:16:00+00:00", "slack:C1:2.0"),
        ("2026-10-21T10:21:00+00:00", "slack:C1:3.0"),
        (LATER, "slack:C1:1.0"),
    ] {
        case.at(now);
        case.check();
        assert_eq!(case.last(), [expected], "{now}");
    }

    // Closing the held ask does not send the snoozed ask early.
    let mut case = snoozed("2026-10-24", &[invoice("shared"), other("shared")]);
    case.click(None);
    case.run(&["work", "feed", "mark", "slack:C1:1.0", "personal"]);
    case.at("2026-10-21T10:05:00+00:00");
    case.check();
    assert_eq!(case.alerts(), 1);
    case.at("2026-10-21T10:16:00+00:00");
    case.check();
    assert_eq!(case.alerts(), 2);

    // A new ask is not delayed by the snooze of another one.
    let mut case = snoozed("2026-10-24", &[invoice("shared"), second.clone()]);
    case.click(None);
    case.run(&["work", "feed", "mark", "slack:C1:1.0", "personal"]);
    case.at("2026-10-21T10:05:00+00:00");
    case.check();
    case.add(&[third("10:05:30")]);
    case.at("2026-10-21T10:06:00+00:00");
    case.check();
    assert_eq!(case.alerts(), 2);
    assert_eq!(case.last(), ["slack:C1:3.0"]);
    case.at("2026-10-21T10:16:00+00:00");
    case.check();
    assert_eq!(case.alerts(), 3);
    assert_eq!(case.last(), ["slack:C1:2.0"]);

    // Two snoozes, or a snooze and a read, stay independent.
    for click in ["Snooze", "Open"] {
        let mut case = snoozed("2026-10-24", &[invoice("shared"), second.clone()]);
        case.run(&["work", "feed", "mark", "slack:C1:1.0", "personal"]);
        case.at("2026-10-21T10:05:00+00:00");
        case.check();
        case.add(&[third("10:05:30")]);
        case.at("2026-10-21T10:06:00+00:00");
        case.click(Some(click));
        case.check();
        case.click(None);
        case.at("2026-10-21T10:16:00+00:00");
        case.check();
        assert_eq!(case.last(), ["slack:C1:2.0"], "{click}");
        if click == "Snooze" {
            case.at("2026-10-21T10:22:00+00:00");
            case.check();
            assert_eq!(case.last(), ["slack:C1:3.0"]);
        }
    }
}

fn quiet_ends_at_local_midnight() {
    let mut case = Case::with(&format!(
        "{}{INVOICE}",
        SETTINGS.replace("Etc/UTC", "America/New_York")
    ));
    case.at("2026-10-21T23:30:00-04:00");
    case.quiet("billing", "2026-10-22");
    let mut row = invoice("t1");
    row["at"] = json!("2026-10-22T03:00:00Z");
    case.add(&[row]);
    let quiet = |case: &Case| {
        notify::candidates(&case.home.data, None).unwrap()[0]["project_quiet"] == true
    };
    let open = ["work", "session", "open", "billing", "--id", "midnight"];
    assert!(quiet(&case));
    let (code, out, err) = case.home.run(case.now, &open);
    assert!(
        code != 0 && code != 64 && out.contains("quiet"),
        "{out}{err}"
    );
    assert!(case
        .run(&["work", "project", "list"])
        .contains("quiet until"));
    case.at("2026-10-22T00:00:00-04:00");
    assert!(!quiet(&case));
    case.run(&open);
    assert!(!case
        .run(&["work", "project", "list"])
        .contains("quiet until"));
}

fn the_command_says_when_no_pop_up_went_out() {
    for (tool, args, said) in [
        (
            "#!/nonexistent/shell\n",
            &["notify", "check", "--wait"][..],
            "not sent",
        ),
        ("#!/bin/sh\nexit 0\n", &["notify", "check"][..], "scheduled"),
    ] {
        let case = Case::invoice();
        let alerter = case.home.base.join("bin/alerter");
        fs::remove_file(&alerter).unwrap();
        fs::write(&alerter, tool).unwrap();
        fs::set_permissions(&alerter, fs::Permissions::from_mode(0o755)).unwrap();
        case.add(&[invoice("t1")]);
        let path = format!("{}:/usr/bin:/bin", case.home.base.join("bin").display());
        let (code, out, err) = case.home.run_with(case.now, &[("PATH", &path)], args);
        assert_eq!(code, 0, "{out}{err}");
        assert!(out.contains(said), "{said}: {out}");
    }
}

#[test]
fn a_quiet_project_holds_only_its_own_pop_ups() {
    for (name, case) in [
        ("unrelated", unrelated_projects_are_never_held as fn()),
        (
            "open and explained",
            an_open_notification_stays_open_and_a_hold_is_explained,
        ),
        (
            "answered or read",
            a_held_ask_that_is_answered_or_read_never_pops_up,
        ),
        ("sources", a_saved_source_holds_only_what_it_surely_names),
        (
            "reservation",
            a_reservation_is_checked_again_when_it_is_shown,
        ),
        ("snooze", snoozes_and_quiet_dates_stay_separate),
        ("midnight", quiet_ends_at_local_midnight),
        ("command", the_command_says_when_no_pop_up_went_out),
    ] {
        println!("case: {name}");
        case();
    }
}
