//! Direct native controls for rust-15's synthetic component boundary.

use careerbrew_workday::{questions, stages, status, steps, work_session};
use serde_json::json;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Mutex;

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn setup(root: &Path) {
    std::fs::create_dir_all(root.join("home")).unwrap();
    std::env::set_var("HOME", root.join("home"));
    std::env::set_var("CAREERBREW_HOME", root.join("data"));
    std::env::set_var("CAREERBREW_KEY_FILE", root.join("keys/backup.key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_ENCRYPT", "on");
    std::env::set_var("CAREERBREW_NOW", "2026-11-02T09:00:00+00:00");
    std::env::set_var("TZ", "UTC");
}

#[test]
fn canonical_unicode_write_readiness_privacy_and_lock_controls() {
    let _guard = ENV_LOCK.lock().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    setup(scratch.path());
    let root = scratch.path().join("data");
    std::fs::create_dir_all(&root).unwrap();
    let day = careerbrew_workday::day("2026-11-02").unwrap();
    let names = vec!["/careerbrew".to_owned(), "/standup".to_owned()];
    let accepted = format!("Approve\u{2003}{}", "é".repeat(192));
    assert_eq!(accepted.chars().count(), 200);
    let running = status::update(
        &root,
        "/careerbrew",
        &names,
        &status::Update {
            status: Some("running".into()),
            summary: Some(accepted),
            ..Default::default()
        },
        day,
    )
    .unwrap();
    assert_eq!(running["attempt"], 1);
    let error = status::update(
        &root,
        "/careerbrew",
        &names,
        &status::Update {
            summary: Some("x".repeat(201)),
            ..Default::default()
        },
        day,
    )
    .unwrap_err();
    assert_eq!(error.class, "ValueError");
    assert!(std::fs::read(status::path_for(&root, day))
        .unwrap()
        .starts_with(b"CBV1\n"));

    let before = std::fs::read(status::path_for(&root, day)).unwrap();
    assert!(
        status::timed_out(&root, "/careerbrew", &names, "stale-start", day)
            .unwrap()
            .is_none()
    );
    assert_eq!(before, std::fs::read(status::path_for(&root, day)).unwrap());

    let question = questions::add(
        &root,
        "/careerbrew",
        "Approve synthetic?",
        Some(&["yes".into(), "no".into()]),
        "yes",
        "true",
        "agent",
        day,
    )
    .unwrap();
    let before = std::fs::read(status::path_for(&root, day)).unwrap();
    let repeated = questions::add(
        &root,
        "/careerbrew",
        "Approve synthetic?",
        Some(&["yes".into(), "no".into()]),
        "yes",
        "true",
        "agent",
        day,
    )
    .unwrap();
    assert_eq!(question, repeated);
    assert_eq!(
        before,
        std::fs::read(status::path_for(&root, day)).unwrap(),
        "an identical open-question save writes nothing"
    );
    let public = questions::public(&question);
    assert!(public.get("text").is_none() && public.get("pick").is_none());
    assert_eq!(public["options"], 2);
    assert_eq!(public["recheck"], "command");

    let mut changed = question.clone();
    changed["text"] = json!("stale");
    assert!(!questions::close(
        &root,
        question["id"].as_str().unwrap(),
        "stale",
        day,
        Some(&changed)
    )
    .unwrap());
    assert!(questions::close(
        &root,
        question["id"].as_str().unwrap(),
        "answered",
        day,
        Some(&question)
    )
    .unwrap());

    let declared = [
        json!({"step": "/a", "scope": "repo"}),
        json!({"step": "/b", "scope": "repo/web", "after": "/a"}),
        json!({"step": "/c", "uses": "browser:sso"}),
        json!({"step": "/d", "uses": "browser:sso"}),
    ]
    .into_iter()
    .map(|raw| steps::entry(&raw, "settings").unwrap())
    .collect::<Vec<_>>();
    let (found, _) = stages::build(&declared, &BTreeSet::new()).unwrap();
    assert_eq!(
        stages::ready(&found, &[json!({"step": "/a", "status": "running"})]),
        vec!["/c"]
    );
    assert_eq!(
        stages::ready(&found, &[json!({"step": "/a", "status": "failed"})]),
        vec!["/c"]
    );

    let mut pr = json!({"pr_state": "ready", "has_handoff": true});
    assert_eq!(work_session::attention(&pr), "soon");
    pr["pr_state"] = json!("merged");
    assert_eq!(work_session::attention(&pr), "done");
    pr["has_handoff"] = json!(false);
    assert_eq!(work_session::attention(&pr), "soon");

    let raw = json!({
        "id": "sess-a", "project": "billing", "day": "2026-11-02", "started": "2026-11-02T09:00:00+00:00",
        "ended": "", "state": "live", "questions": 1, "has_handoff": false, "wrap_requested_at": "", "handoff_at": "",
        "activity": {"status": "running", "at": "2026-11-02T09:00:00+00:00", "events": 1, "title": "SYNTHCANARY"},
        "claims": [{"resource": "slack-draft:C0SYN/1.0"}],
    });
    let projected = work_session::public(&raw);
    assert_eq!(projected["project"], "0c95c7ec");
    assert_eq!(projected["claims"], 1);
    assert_eq!(work_session::attention(&raw), "now"); // an open ask beats a running event and a claim
    assert!(projected["activity"].get("title").is_none());
    assert!(!projected.to_string().contains("SYNTHCANARY"));

    let plan = (0..8).map(|n| format!("/step-{n}")).collect::<Vec<_>>();
    std::thread::scope(|scope| {
        for step in &plan {
            let root = &root;
            let plan = &plan;
            scope.spawn(move || {
                status::update(
                    root,
                    step,
                    plan,
                    &status::Update {
                        status: Some("done".into()),
                        ..Default::default()
                    },
                    day,
                )
                .unwrap();
            });
        }
    });
    let rows = status::rows(&root, &plan, day).unwrap();
    assert_eq!(rows.len(), 8);
    assert!(
        rows.iter().all(|row| row["status"] == "done"),
        "the shared day lock preserves every concurrent row"
    );
}

#[test]
fn canonical_agentfile_inventory_drives_workflow_resolution() {
    let _guard = ENV_LOCK.lock().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    setup(scratch.path());
    let resolved = steps::resolve_origin("/work", "careerbrew").unwrap();
    assert!(resolved["path"].is_string());
    assert!(resolved["description"]
        .as_str()
        .unwrap()
        .starts_with("careerbrew's one main command"));

    let repo = scratch.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("Agentfile.yaml"), "commands: not-a-list\n").unwrap();
    let inventory = careerbrew_setup::workflow::repository(&repo).unwrap();
    assert!(!inventory.problems.is_empty());
}

#[test]
fn typed_rust14_review_adapter_boundary_is_used() {
    let _guard = ENV_LOCK.lock().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    setup(scratch.path());
    let root = scratch.path().join("data");
    let question = questions::record(
        "/careerbrew",
        "review?",
        None,
        "",
        "careerbrew:review-pr https://github.com/example/tools/pull/7",
        "agent",
        "",
        None,
    )
    .unwrap();
    let expected_root = root.clone();
    let adapter = questions::ReviewRechecks::new(
        move |actual_root: &Path, url: &str, deadline: Option<f64>| {
            assert_eq!(actual_root, expected_root);
            assert_eq!(url, "https://github.com/example/tools/pull/7");
            assert_eq!(deadline, Some(12.5));
            Ok(("closed".into(), "review merged".into()))
        },
    );
    let result = questions::check_one(&root, &question, &adapter, Some(12.5)).unwrap();
    assert_eq!(result, ("closed".into(), "review merged".into()));
}

/// #311: each work step has one plain line that says what it does: its own
/// `about`, else the first sentence of its file's description.
#[test]
fn a_step_declares_one_short_about_line() {
    let _guard = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let own = "Draft today's standup from yesterday's work";
    let step = steps::entry(&json!({"step": "/standup", "about": own}), "settings").unwrap();
    assert_eq!(step["about"], own);
    assert_eq!(
        steps::entry(&json!("/standup"), "settings").unwrap()["about"],
        ""
    );
    let sixteen = ["word"; 16].join(" ");
    for bad in [json!(3), json!(""), json!("a\nb"), json!(sixteen)] {
        let error = steps::entry(&json!({"step": "/standup", "about": bad}), "settings")
            .expect_err("a bad about is refused");
        assert!(error.message.contains("about"), "{bad}: {}", error.message);
    }
}

/// #311: without `about`, the first sentence of the file's description is
/// used; a file with no description gives none.
#[test]
fn a_step_without_about_uses_its_files_first_sentence() {
    let _guard = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let scratch = tempfile::tempdir().unwrap();
    let commands = scratch.path().join("commands");
    std::fs::create_dir_all(&commands).unwrap();
    std::fs::write(
        commands.join("standup.md"),
        "---\ndescription: \"Draft the standup. It reads yesterday.\"\n---\nbody\n",
    )
    .unwrap();
    std::fs::write(commands.join("x.md"), "no front matter\n").unwrap();
    let roots = [scratch.path().to_path_buf()];
    let resolved = steps::resolve("/standup", &roots).unwrap();
    assert_eq!(resolved["description"], "Draft the standup.");
    assert_eq!(
        steps::about(&json!({"about": ""}), &resolved),
        "Draft the standup."
    );
    assert_eq!(
        steps::about(&json!({"about": "Own words"}), &resolved),
        "Own words"
    );
    assert_eq!(steps::resolve("/x", &roots).unwrap()["description"], "");
}

/// #311: every declared step carries `about`, and the steps with none are
/// listed by name.
#[test]
fn declared_steps_carry_about() {
    let _guard = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let scratch = tempfile::tempdir().unwrap();
    setup(scratch.path());
    let root = scratch.path().join("data");
    std::fs::create_dir_all(&root).unwrap();
    let found = steps::declared(&root, &json!(["/a", "/b"]), &[], 30).unwrap();
    let about = |name: &str| {
        found
            .iter()
            .find(|step| step["step"] == name)
            .map(|step| step["about"].clone())
    };
    assert_eq!(about("/a"), Some(json!("")));
    assert_eq!(about("/b"), Some(json!("")));
    assert!(about("/careerbrew").is_some());
    // Python's case stubs every file away, so no step has a description.
    let bare =
        ["/a", "/b", "/careerbrew"].map(|name| steps::entry(&json!(name), "settings").unwrap());
    assert_eq!(steps::missing_about(&bare), ["/a", "/b", "/careerbrew"]);
}

/// #221: exercise the text and exit status, then read back the session store.
#[test]
fn a_project_reuses_its_id_without_disclosing_another_project() {
    use careerbrew_projects::projects;
    let _guard = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let scratch = tempfile::tempdir().unwrap();
    setup(scratch.path());
    let root = scratch.path().join("data");
    std::fs::create_dir_all(&root).unwrap();
    for project in ["first-project", "other-project"] {
        projects::add(&root, project, projects::AddOptions::default()).unwrap();
    }
    let open = |project: &str, id: &str, code: i32| {
        let result = work_session::open_cli(&root, project, id, false, false);
        assert_eq!(result["exit"], code, "{result}");
        result["stdout"].as_str().unwrap().to_owned()
    };
    let only_session = || {
        let rows = work_session::listing(&root, true).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "first-session");
        assert_eq!(rows[0]["state"], "live");
    };
    assert!(open("first-project", "first-session", 0).contains("opened"));
    assert!(open("first-project", "first-session", 0).contains("session first-session reused"));
    only_session();
    let occupied = open("first-project", "second-session", 2);
    assert!(occupied.contains("already has a live session today, first-session"));
    let refused = open("other-project", "first-session", 2);
    assert!(refused.contains("belongs to another open session"));
    assert!(refused.contains("work session list"));
    assert!(!refused.contains("first-project"));
    let error =
        careerbrew_sessions::sessions::open_session(&root, "other-project", "first-session")
            .unwrap_err();
    assert_eq!(error.class, "SessionError");
    assert!(refused.contains(&error.message));
    only_session();
}

/// Python's check of `ended` and `until` takes a time without a zone (#2095).
#[test]
fn a_saved_session_may_end_at_a_time_without_a_zone() {
    let _guard = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let scratch = tempfile::tempdir().unwrap();
    setup(scratch.path());
    std::env::set_var("CAREERBREW_ENCRYPT", "off");
    let root = scratch.path().join("data");
    std::fs::create_dir_all(root.join("work")).unwrap();
    let listed = |ended: &str, until: &str| {
        let state = json!({
            "sessions": [{"id": "s1", "project": "demo", "day": "2026-11-02",
                          "started": "2026-11-02T08:00:00", "ended": ended}],
            "claims": [{"resource": "r1", "session": "s1", "until": until}],
        });
        std::fs::write(root.join("work/sessions.json"), state.to_string()).unwrap();
        work_session::listing(&root, true).map(|rows| rows.len())
    };
    assert_eq!(
        listed("2026-11-02T08:30:00", "2026-11-02T10:00").unwrap(),
        1
    );
    assert!(listed("soon", "2026-11-02T10:00").is_err());
    assert!(listed("2026-11-02T08:30:00", "soon").is_err());
}

#[test]
fn folded_command_descriptions_handle_valid_and_malformed_front_matter() {
    let _guard = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let scratch = tempfile::tempdir().unwrap();
    let commands = scratch.path().join("commands");
    std::fs::create_dir(&commands).unwrap();
    let roots = [scratch.path().to_path_buf()];
    let nested = format!("{}item{}", "[".repeat(700), "]".repeat(700));

    for (name, content, expected) in [
        (
            "folded",
            "description: >-\n  Read the\n  synthetic report. Then file it.\n".to_owned(),
            "Read the synthetic report.",
        ),
        (
            "malformed",
            format!("description: >-\n  Read the report.\nnested: {nested}\n"),
            ">-",
        ),
    ] {
        std::fs::write(
            commands.join(format!("{name}.md")),
            format!("---\n{content}---\n"),
        )
        .unwrap();
        assert_eq!(
            steps::resolve(name, &roots).unwrap()["description"],
            expected,
            "{name}"
        );
    }
}

#[test]
fn stage_layout_keeps_dependencies_and_exclusive_work_apart() {
    for (first, second, expected) in [
        (
            json!({"step": "/a", "uses": "browser:sso"}),
            json!({"step": "/b", "uses": "browser:sso"}),
            json!([["/a"], ["/b"]]),
        ),
        (
            json!({"step": "/a", "scope": "repo"}),
            json!({"step": "/b", "scope": "repo/web"}),
            json!([["/a"], ["/b"]]),
        ),
        (
            json!({"step": "/a", "scope": "repo/api"}),
            json!({"step": "/b", "scope": "repo/web"}),
            json!([["/a", "/b"]]),
        ),
        (
            json!({"step": "/b", "scope": "web", "after": "/a"}),
            json!({"step": "/a", "scope": "api"}),
            json!([["/a"], ["/b"]]),
        ),
    ] {
        let declared = [first, second].map(|raw| steps::entry(&raw, "settings").unwrap());
        let (_, stages) = stages::build(&declared, &BTreeSet::new()).unwrap();
        let names: Vec<_> = stages
            .into_iter()
            .map(|stage| stage["steps"].clone())
            .collect();
        assert_eq!(json!(names), expected, "{declared:?}");
    }

    let declared = [
        json!({"step": "/a", "scope": "api"}),
        json!({"step": "/solo"}),
        json!({"step": "/b", "scope": "web"}),
    ]
    .map(|raw| steps::entry(&raw, "settings").unwrap());
    let (rows, stages) = stages::build(&declared, &BTreeSet::new()).unwrap();
    let names: Vec<_> = stages
        .into_iter()
        .map(|stage| stage["steps"].clone())
        .collect();
    assert_eq!(json!(names), json!([["/a"], ["/solo"], ["/b"]]));
    assert_eq!(rows[1]["ready_when"]["runs_alone"], true);
}

#[test]
fn an_unavailable_plugin_step_does_not_take_the_owners_prompt() {
    let _guard = ENV_LOCK.lock().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    setup(scratch.path());
    let root = scratch.path().join("data");
    std::fs::create_dir_all(&root).unwrap();
    let prompts = scratch.path().join("home/.codex/prompts");
    std::fs::create_dir_all(&prompts).unwrap();
    let prompt = prompts.join("external-checkup.md");
    std::fs::write(&prompt, "---\ndescription: Inspect the sample.\n---\n").unwrap();

    let owner = json!(["external-checkup"]);
    let plugin = [(
        "plugin:sample".to_owned(),
        json!([{"step": "/external-checkup", "scope": ["plugin"]}]),
    )];
    let declared = steps::declared(&root, &owner, &plugin, 30).unwrap();
    assert_eq!(declared.len(), 2);
    assert_eq!(declared[1]["step"], "/external-checkup");
    assert_eq!(declared[1]["from"], "settings");
    let path = declared[1]["path"].as_str().unwrap();
    assert!(
        path.ends_with("/.codex/prompts/external-checkup.md"),
        "{path}"
    );

    let declared = steps::declared(&root, &json!([]), &plugin, 30).unwrap();
    assert_eq!(declared[1]["from"], "plugin:sample");
    assert!(declared[1]["path"].is_null());
    assert!(declared[1]["source_error"]
        .as_str()
        .unwrap()
        .contains("plugin source unavailable"));
}

#[test]
fn owner_step_resolution_prefers_the_skill_in_the_same_root() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let skill = root.join("skills/sample-step/SKILL.md");
    let command = root.join("commands/sample-step.md");
    for (path, description) in [(&skill, "Skill"), (&command, "Command")] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("---\ndescription: {description}\n---\n")).unwrap();
    }

    let roots = [root.to_path_buf()];
    let selected = steps::resolve("/sample-step", &roots).unwrap();
    assert_eq!(selected["description"], "Skill");
    std::fs::remove_file(skill).unwrap();
    let selected = steps::resolve("/sample-step", &roots).unwrap();
    assert_eq!(selected["description"], "Command");
}
