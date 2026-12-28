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

    let unread = watch_body(&prompt);
    let declared = steps::declared(&root, &json!([]), &plugin, 30).unwrap();
    unread();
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

// --- Own declared step sources (#2088). ---

/// A checkout with this Agentfile and these files, away from the made-up home.
fn own_repo(root: &Path, agentfile: &str, files: &[&str]) -> std::path::PathBuf {
    setup(root);
    let repo = root.join("own-repo");
    std::fs::create_dir_all(&repo).unwrap();
    let repo = repo.canonicalize().unwrap();
    std::fs::write(repo.join("Agentfile.yaml"), agentfile).unwrap();
    for name in files {
        put(&repo.join(name));
    }
    repo
}

fn put(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "---\ndescription: Made up.\n---\n").unwrap();
}

/// The file the step resolves to, if any. A refused name resolves to none.
fn found(step: &str, repo: &Path) -> Option<std::path::PathBuf> {
    // `..` in the checkout path, as the compiled-in checkout path has.
    let spelled = repo.join("..").join(repo.file_name().unwrap());
    let resolved = steps::resolve_in(step, &spelled).ok()?;
    resolved["path"].as_str().map(std::path::PathBuf::from)
}

const DEFAULTS: &str = "commands: [./commands]\nskillDirectories: [./skills]\n";
/// A declared folder that is missing makes every own source unavailable.
const PUBLISHED: &str = "skills/careerbrew-supported/SKILL.md";

/// On hosted Linux, watch the target inode even when a link leads to it.
/// A rejected result alone cannot rule out reading the body before rejection.
#[cfg(target_os = "linux")]
fn watch_body(path: &Path) -> impl FnOnce() {
    use rustix::fs::inotify::{add_watch, init, CreateFlags, WatchFlags};
    let fd = init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC).unwrap();
    add_watch(&fd, path, WatchFlags::ACCESS).unwrap();
    let target = path.to_owned();
    move || {
        assert_eq!(
            rustix::io::read(&fd, &mut [0_u8; 512][..]),
            Err(rustix::io::Errno::WOULDBLOCK),
            "read unselected body {target:?}"
        );
    }
}

#[cfg(not(target_os = "linux"))]
fn watch_body(_path: &Path) -> impl FnOnce() {
    || {}
}

#[test]
fn declared_own_sources_resolve_without_mirrors_and_do_not_widen() {
    let _guard = ENV_LOCK.lock().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let repo = own_repo(
        scratch.path(),
        "commands: [./entrypoints/review.md]\nskillDirectories: [./agent-skills]\n",
        &[
            "entrypoints/review.md",
            "entrypoints/other.md",
            "agent-skills/careerbrew-extra/SKILL.md",
        ],
    );
    let review = repo.join("entrypoints/review.md");
    assert_eq!(found("/review", &repo).unwrap(), review);
    let skill = repo.join("agent-skills/careerbrew-extra/SKILL.md");
    assert_eq!(found("/careerbrew-extra", &repo).unwrap(), skill);
    assert_eq!(found("/extra", &repo).unwrap(), skill, "the old short name");
    let unread = watch_body(&repo.join("entrypoints/other.md"));
    assert_eq!(found("/other", &repo), None, "an undeclared sibling");
    unread();

    // The declared file now points outside the checkout.
    let outside = scratch.path().join("unrelated.md");
    put(&outside);
    for (name, path) in [("/review", review), ("/careerbrew-extra", skill)] {
        assert_eq!(found(name, &repo).as_ref(), Some(&path));
        let kept = path.with_extension("kept");
        std::fs::rename(&path, &kept).unwrap();
        std::os::unix::fs::symlink(&outside, &path).unwrap();
        let unread = watch_body(&outside);
        assert_eq!(found(name, &repo), None);
        assert!(careerbrew_setup::workflow::read(&path, &repo, None).is_err());
        unread();
        std::fs::rename(kept, path).unwrap();
    }
}

#[test]
fn a_declared_source_outside_the_checkout_is_not_used() {
    let _guard = ENV_LOCK.lock().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let outside = scratch.path().canonicalize().unwrap().join("outside.md");
    put(&outside);
    let agentfile = format!(
        "commands: ['{}']\nskillDirectories: []\n",
        outside.display()
    );
    let inside = [PUBLISHED, "commands/regular.md"];
    let repo = own_repo(scratch.path(), &agentfile, &inside);
    let unread = watch_body(&outside);
    assert_eq!(found("/outside", &repo), None);
    unread();
    // The same checkout with a declared folder inside does resolve.
    std::fs::write(repo.join("Agentfile.yaml"), DEFAULTS).unwrap();
    let regular = repo.join("commands/regular.md");
    assert_eq!(found("/regular", &repo).unwrap(), regular);
}

#[test]
fn a_codex_prompt_alone_is_a_step_source() {
    let _guard = ENV_LOCK.lock().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let nothing = "commands: []\nskillDirectories: []\n";
    let repo = own_repo(scratch.path(), nothing, &[]);
    put(&scratch.path().join("home/.codex/prompts/review.md"));
    let prompt = Path::new("~/.codex/prompts/review.md");
    assert_eq!(found("/review", &repo).unwrap(), prompt);
}

#[test]
fn a_nested_resource_stays_inside_the_declared_scope() {
    let _guard = ENV_LOCK.lock().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let nested = "commands/team/review.md";
    let repo = own_repo(
        scratch.path(),
        DEFAULTS,
        &[
            "commands/regular.md",
            nested,
            "commands/team/other.md",
            "commands/team.v1/review.md",
            "skills/group/deploy/SKILL.md",
            "skills/group.v1/deploy/SKILL.md",
            PUBLISHED,
        ],
    );
    // A nested file resolves, but the folder does not publish it.
    let published = careerbrew_setup::workflow::repository(&repo).unwrap();
    let listed = |name: &str| published.entries.iter().any(|e| e.path == repo.join(name));
    assert!(listed("commands/regular.md") && listed(PUBLISHED));
    assert!(!listed(nested) && !listed("skills/group/deploy/SKILL.md"));
    assert_eq!(found("/team:review", &repo).unwrap(), repo.join(nested));
    assert_eq!(found("/team::review", &repo).unwrap(), repo.join(nested));
    let dotted = repo.join("commands/team.v1/review.md");
    assert_eq!(found("/team.v1:review", &repo).unwrap(), dotted);
    let skill = repo.join("skills/group/deploy/SKILL.md");
    assert_eq!(found("/group:deploy", &repo).unwrap(), skill);
    assert_eq!(found("/group::deploy", &repo).unwrap(), skill);
    let dotted = repo.join("skills/group.v1/deploy/SKILL.md");
    assert_eq!(found("/group.v1:deploy", &repo).unwrap(), dotted);

    let declare = |body: &str| std::fs::write(repo.join("Agentfile.yaml"), body).unwrap();
    // A narrower declaration takes the nested ones out of scope.
    declare("commands: [./commands/regular.md]\nskillDirectories: []\n");
    assert_eq!(found("/team:review", &repo), None);
    assert_eq!(found("/group:deploy", &repo), None);
    // One nested file declared by name is in scope, and only that file.
    declare("commands: [./commands/team/review.md]\nskillDirectories: []\n");
    assert_eq!(found("/team:review", &repo).unwrap(), repo.join(nested));
    assert_eq!(found("/team:other", &repo), None);
}

#[test]
fn an_unsafe_step_name_reads_no_file() {
    let _guard = ENV_LOCK.lock().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let files = [
        PUBLISHED,
        "commands/regular.md",
        "commands/team/keep.md",
        "skills/team/keep/SKILL.md",
        "unselected.md",
        "unselected/SKILL.md",
    ];
    let repo = own_repo(scratch.path(), DEFAULTS, &files);
    assert!(repo.join("commands/team/../../unselected.md").is_file());
    assert!(repo.join("skills/team/../../unselected/SKILL.md").is_file());
    assert!(found("/regular", &repo).is_some());
    let absolute = scratch.path().join("elsewhere.md");
    put(&absolute);
    let raw = absolute.with_extension("");
    let raw = format!(":{}", raw.display()).replace('/', ":");
    let skill = scratch.path().join("elsewhere-skill/SKILL.md");
    put(&skill);
    let unread = [
        repo.join("unselected.md"),
        repo.join("unselected/SKILL.md"),
        absolute,
        skill.clone(),
    ]
    .map(|path| watch_body(&path));
    let skill = skill.parent().unwrap().display().to_string();
    let skill = format!(":{skill}").replace('/', ":");
    for step in ["/team:..:..:unselected", raw.as_str(), skill.as_str(), ""] {
        assert_eq!(found(step, &repo), None, "{step}");
        let direct = steps::resolve(step, std::slice::from_ref(&repo));
        assert!(
            direct.map_or(true, |value| value["path"].is_null()),
            "{step}"
        );
    }
    for check in unread {
        check();
    }
    // Leave one target at a time so the first lookup cannot mask the other.
    for (target, other) in [
        ("unselected.md", "unselected/SKILL.md"),
        ("unselected/SKILL.md", "unselected.md"),
    ] {
        let other = repo.join(other);
        let kept = repo.join("kept");
        std::fs::rename(&other, &kept).unwrap();
        let unread = watch_body(&repo.join(target));
        let step = "/team:..:..:unselected";
        assert_eq!(found(step, &repo), None);
        let direct = steps::resolve(step, std::slice::from_ref(&repo));
        assert!(direct.map_or(true, |value| value["path"].is_null()));
        unread();
        std::fs::rename(kept, other).unwrap();
    }
}

#[test]
fn a_linked_folder_cannot_leave_the_declared_source() {
    let _guard = ENV_LOCK.lock().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let files = [
        PUBLISHED,
        "commands/regular.md",
        "unselected/review.md",
        "unselected/explicit.md",
    ];
    let repo = own_repo(scratch.path(), DEFAULTS, &files);
    let link = |to: &str, at: &str| {
        std::os::unix::fs::symlink(repo.join(to), repo.join(at)).unwrap();
    };
    link("unselected/explicit.md", "commands/alias.md");
    link("unselected", "commands/team");
    let unread = watch_body(&repo.join("unselected/review.md"));
    assert_eq!(found("/team:review", &repo), None);
    unread();
    // A link that the folder publishes itself stays usable.
    let alias = repo.join("commands/alias.md");
    assert_eq!(found("/alias", &repo).unwrap(), alias);
    std::fs::remove_file(repo.join("commands/team")).unwrap();
    put(&repo.join("commands/team/review.md"));
    let safe = repo.join("commands/team/review.md");
    assert_eq!(found("/team:review", &repo).unwrap(), safe);
    // The published link alone, declared by name.
    std::fs::write(
        repo.join("Agentfile.yaml"),
        "commands: [./commands/alias.md]\nskillDirectories: [./skills]\n",
    )
    .unwrap();
    assert_eq!(found("/alias", &repo).unwrap(), alias);
    retargeted(&repo, "commands", "team/review.md");
}

#[test]
fn a_linked_skill_folder_cannot_leave_the_declared_source() {
    let _guard = ENV_LOCK.lock().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let files = [
        PUBLISHED,
        "commands/regular.md",
        "unselected/review/SKILL.md",
        "unselected/explicit/SKILL.md",
    ];
    let repo = own_repo(scratch.path(), DEFAULTS, &files);
    let alias = repo.join("skills/careerbrew-alias/SKILL.md");
    std::fs::create_dir_all(alias.parent().unwrap()).unwrap();
    let explicit = repo.join("unselected/explicit/SKILL.md");
    std::os::unix::fs::symlink(explicit, &alias).unwrap();
    let team = repo.join("skills/team");
    std::os::unix::fs::symlink(repo.join("unselected"), &team).unwrap();
    let unread = watch_body(&repo.join("unselected/review/SKILL.md"));
    assert_eq!(found("/team:review", &repo), None);
    unread();
    // A link that the folder publishes itself stays usable.
    assert_eq!(found("/careerbrew-alias", &repo).unwrap(), alias);
    std::fs::remove_file(&team).unwrap();
    let safe = team.join("review/SKILL.md");
    put(&safe);
    assert_eq!(found("/team:review", &repo).unwrap(), safe);
    retargeted(&repo, "skills", "team/review/SKILL.md");
}

/// The step's folder becomes a link after the step was found and before its
/// body is read: the read refuses the file.
fn retargeted(repo: &Path, source: &str, file: &str) {
    let repo = repo.canonicalize().unwrap();
    let source = repo.join(source);
    let read =
        || careerbrew_setup::workflow::read(&source.join(file), &repo, Some(&source)).is_ok();
    assert!(read());
    std::fs::rename(source.join("team"), source.join("kept")).unwrap();
    std::os::unix::fs::symlink(repo.join("unselected"), source.join("team")).unwrap();
    assert!(source.join(file).is_file());
    let unread = watch_body(&source.join(file));
    assert!(!read(), "a retargeted folder was read");
    unread();
}

/// A saved step ID from before the `careerbrew-` names still finds its skill.
#[test]
fn an_old_step_name_finds_the_namespaced_own_skill() {
    let _guard = ENV_LOCK.lock().unwrap();
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let roots = std::slice::from_ref(&checkout);
    let path = |name: &str| steps::resolve(name, roots).unwrap()["path"].clone();
    let found = path("/careerbrew-learn-project");
    // A path below the home folder is printed with `~`.
    let found = found.as_str().unwrap_or_default();
    assert!(
        found.ends_with("skills/careerbrew-learn-project/SKILL.md"),
        "{found}"
    );
    assert_eq!(path("/learn-project"), path("/careerbrew-learn-project"));
}

/// A pointer that moves after the selection and before the body read reads
/// nothing: the reader resolves it again (the second half of Python's
/// retarget cases).
#[test]
fn a_source_retargeted_before_the_body_read_is_not_read() {
    use careerbrew_setup::workflow;
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().canonicalize().unwrap();
    let repo = root.join("own-repo");
    let selected = repo.join("commands/team/review.md");
    put(&selected);
    put(&repo.join("unselected/review.md"));
    put(&root.join("outside.md"));
    let scope = repo.join("commands");
    assert!(workflow::read(&selected, &repo, Some(&scope)).is_ok());

    // The folder now points at a tree of the checkout that is not selected.
    std::fs::rename(repo.join("commands/team"), repo.join("commands/kept")).unwrap();
    std::os::unix::fs::symlink(repo.join("unselected"), repo.join("commands/team")).unwrap();
    assert!(workflow::read(&selected, &repo, Some(&scope)).is_err());

    // The file itself now points outside the checkout.
    let kept = repo.join("commands/kept/review.md");
    assert!(workflow::read(&kept, &repo, None).is_ok());
    std::fs::remove_file(&kept).unwrap();
    std::os::unix::fs::symlink(root.join("outside.md"), &kept).unwrap();
    let unread = watch_body(&root.join("outside.md"));
    assert!(workflow::read(&kept, &repo, None).is_err());
    unread();
}

#[test]
fn a_missing_step_has_no_file_and_a_bare_mapping_is_named() {
    let _guard = ENV_LOCK.lock().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let repo = own_repo(
        scratch.path(),
        DEFAULTS,
        &[PUBLISHED, "commands/regular.md"],
    );
    let missing = steps::resolve_in("/missing", &repo).unwrap();
    assert!(missing["path"].is_null(), "{missing}");
    assert_eq!(missing["description"], "", "{missing}");
    assert_eq!(missing["user_only"], json!(false), "{missing}");
    assert!(missing["source_error"].is_null(), "{missing}");

    let bare = json!([{"name": "/x"}]);
    let error = steps::validate(&bare, "plugin:x").unwrap_err().message;
    assert!(error.contains("without `step:`"), "{error}");
}

// Intentional difference from the recorded Python planner (#255): a step that runs alone and is
// declared before an operator-turn dispatcher comes first.
#[test]
fn a_start_gate_runs_before_the_dispatchers_declared_after_it() {
    let plan = build(json!([
        "/careerbrew",
        {"step":"/tools", "scope":"tools"},
        "/work-start",
        {"step":"/sessions", "operatorTurn":true, "scope":"sessions"},
        {"step":"/oncall", "operatorTurn":true, "scope":"oncall"},
        {"step":"/prs", "scope":"prs"}
    ]));
    let done = |steps: &[&str]| steps.iter().map(|s| row(s, "done")).collect::<Vec<_>>();
    assert_eq!(stages::ready(&plan, &done(&["/careerbrew"])), ["/tools"]);
    assert_eq!(
        stages::ready(&plan, &done(&["/careerbrew", "/tools"])),
        ["/work-start"]
    );
    assert_eq!(
        stages::ready(&plan, &done(&["/careerbrew", "/tools", "/work-start"])),
        ["/sessions", "/oncall"]
    );
    assert!(plan[5]["ready_when"]["after"]
        .as_array()
        .unwrap()
        .contains(&json!("/sessions")));
}

#[test]
fn a_step_that_runs_alone_after_a_dispatcher_still_waits_for_it() {
    let plan = build(json!([
        {"step":"/sessions", "operatorTurn":true, "scope":"sessions"},
        "/late-alone"
    ]));
    assert_eq!(plan[0]["ready_when"]["after"], json!([]));
    assert_eq!(plan[1]["ready_when"]["after"], json!(["/sessions"]));
}
