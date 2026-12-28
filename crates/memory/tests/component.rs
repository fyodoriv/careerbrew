//! Native rust-11 identity and owner-managed memory-file controls, and the
//! #309 source repairs (#452).

use careerbrew_memory::{memory_sync, project_import, research};
use careerbrew_projects::projects;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Tests in this binary share the process env. A test that sets it holds
/// this lock until it puts the env back.
static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

const ENV_NAMES: [&str; 8] = [
    "HOME",
    "CAREERBREW_HOME",
    "CAREERBREW_KEY_FILE",
    "CAREERBREW_ENCRYPT",
    "CAREERBREW_EVENTS",
    "CAREERBREW_NOW",
    "CAREERBREW_TEST_OWNER",
    "TZ",
];

/// One synthetic data folder. Fields drop in order: the env comes back,
/// the folder goes, then the lock is released.
struct Workspace {
    root: PathBuf,
    _restore: RestoreEnv,
    _scratch: tempfile::TempDir,
    _lock: std::sync::MutexGuard<'static, ()>,
}

fn workspace(encrypt: &str) -> Workspace {
    use std::os::unix::fs::PermissionsExt;
    let lock = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let scratch = tempfile::tempdir().unwrap();
    let base = scratch.path();
    let root = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::create_dir_all(base.join("home")).unwrap();
    let restore = RestoreEnv(
        ENV_NAMES
            .into_iter()
            .map(|name| (name, std::env::var_os(name)))
            .collect(),
    );
    std::env::set_var("HOME", base.join("home"));
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", base.join("keys/backup.key"));
    std::env::set_var("CAREERBREW_ENCRYPT", encrypt);
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_NOW", "2026-11-30T09:00:00+00:00");
    std::env::set_var("CAREERBREW_TEST_OWNER", "1");
    std::env::set_var("TZ", "UTC");
    Workspace {
        root,
        _restore: restore,
        _scratch: scratch,
        _lock: lock,
    }
}

/// `_old_sources` of test_issue_309: links saved before refs were made
/// canonical, each beside its canonical twin; the first is a reference.
fn old_sources(root: &Path, extra: &[Value]) {
    projects::add(root, "billing", Default::default()).unwrap();
    let mut every = projects::load(root).unwrap();
    let mut sources = vec![
        json!({"kind": "tracker", "ref": "https://jira.example.com/browse/PROJ-7", "checked_at": null, "status": "", "reference": true}),
        json!({"kind": "tracker", "ref": "PROJ-7", "checked_at": null, "status": ""}),
        json!({"kind": "chat", "ref": "#C0123", "checked_at": null, "status": ""}),
        json!({"kind": "chat", "ref": "C0123", "checked_at": null, "status": ""}),
        json!({"kind": "repo", "ref": "https://github.com/acme/billing/tree/main/src", "checked_at": null, "status": ""}),
        json!({"kind": "repo", "ref": "acme/billing", "checked_at": null, "status": ""}),
    ];
    sources.extend(extra.iter().cloned());
    every["billing"]["sources"] = Value::Array(sources);
    projects::save(root, &every).unwrap();
}

fn sources(root: &Path, name: &str) -> Vec<Value> {
    projects::load(root).unwrap()[name]["sources"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// test_issue_309 `[sync]`: the sync repairs old refs inside their kind,
/// keeps one row per canonical ref with the reference choice, and a second
/// sync writes nothing (the sealed bytes stay the same).
#[test]
fn sync_repairs_and_deduplicates_old_sources_and_keeps_the_reference_choice() {
    let w = workspace("on");
    old_sources(&w.root, &[]);
    memory_sync::run(&w.root, false).unwrap();
    let got = sources(&w.root, "billing");
    let pairs = got
        .iter()
        .map(|source| {
            (
                source["kind"].as_str().unwrap(),
                source["ref"].as_str().unwrap(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        pairs,
        [
            ("tracker", "PROJ-7"),
            ("chat", "C0123"),
            ("repo", "acme/billing")
        ]
    );
    assert_eq!(got[0]["reference"], true);
    let path = projects::projects_path(&w.root);
    let before = std::fs::read(&path).unwrap();
    assert!(before.starts_with(b"CBV1\n"), "projects.yaml is sealed");
    memory_sync::run(&w.root, false).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

/// test_issue_309: a link that cannot be parsed stays as saved and does not
/// stop the other repairs.
#[test]
fn a_malformed_legacy_link_does_not_abort_other_source_repairs() {
    let w = workspace("off");
    old_sources(
        &w.root,
        &[json!({"kind": "url", "ref": "https://[bad", "checked_at": null, "status": ""})],
    );
    memory_sync::run(&w.root, false).unwrap();
    let got = sources(&w.root, "billing");
    assert_eq!(got[0]["ref"], "PROJ-7");
    assert_eq!(got.last().unwrap()["ref"], "https://[bad");
}

/// test_issue_309: a promise's tracker link is saved as its key and stays
/// a reference.
#[test]
fn a_tracker_promise_link_is_normalized_but_stays_a_reference() {
    let w = workspace("off");
    projects::add_promise(
        &w.root,
        "promise",
        "Send update",
        "",
        "https://jira.example.com/browse/PROJ-7",
        "tracker",
        json!({}),
    )
    .unwrap();
    let got = sources(&w.root, "promise");
    assert_eq!(got[0]["ref"], "PROJ-7");
    assert_eq!(got[0]["reference"], true);
}

/// test_issue_309: a reference-only chat promise keeps its exact thread
/// link when old sources are repaired.
#[test]
fn a_reference_only_chat_promise_keeps_its_exact_thread_link() {
    let w = workspace("off");
    let link = "https://example.slack.com/archives/C0123/p123";
    projects::add_promise(
        &w.root,
        "promise",
        "Send update",
        "",
        link,
        "chat",
        json!({}),
    )
    .unwrap();
    research::normalize_sources(&w.root).unwrap();
    assert_eq!(sources(&w.root, "promise")[0]["ref"], link);
}

struct RestoreEnv(Vec<(&'static str, Option<std::ffi::OsString>)>);
impl Drop for RestoreEnv {
    fn drop(&mut self) {
        for (name, value) in &self.0 {
            if let Some(value) = value {
                std::env::set_var(name, value);
            } else {
                std::env::remove_var(name);
            }
        }
    }
}

#[test]
fn item_identity_stays_exact_and_repository_identity_stays_separate() {
    let item = research::detect("https://github.com/acme/billing/pull/41/files?x=1#note")
        .expect("item URL");
    assert_eq!(
        item,
        (
            "url".into(),
            "https://github.com/acme/billing/pull/41".into()
        )
    );
    assert_eq!(
        research::github_item("https://github.com/acme/billing/pull/41"),
        Some(vec![
            "acme".into(),
            "billing".into(),
            "pull".into(),
            "41".into()
        ])
    );
    assert_eq!(
        research::detect("https://github.com/acme/billing/tree/main").unwrap(),
        ("repo".into(), "acme/billing".into())
    );
    assert_eq!(
        project_import::slug("Checkout Analytics"),
        "checkout-analytics"
    );
    assert_eq!(
        project_import::sheet_csv_url("https://docs.google.com/spreadsheets/d/abc_1-x/edit#gid=42")
            .unwrap(),
        "https://docs.google.com/spreadsheets/d/abc_1-x/export?format=csv&gid=42"
    );
}

#[test]
fn exact_item_urls_do_not_match_numeric_prefixes_or_repository_scope() {
    let item = serde_json::json!({
        "id": "pr:acme/billing#410",
        "title": "other item",
        "at": "2026-10-21T14:00:00Z",
        "url": "https://github.com/acme/billing/pull/410"
    });
    let project = serde_json::json!({
        "sources": [{"kind": "url", "ref": "https://github.com/acme/billing/pull/41"}]
    });
    assert_eq!(memory_sync::score_item(&item, &project, &[]), 0);
}

#[test]
fn external_rewrite_preserves_mode_and_carries_an_owner_append() {
    let _env = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let scratch = tempfile::tempdir().unwrap();
    let data = scratch.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(scratch.path().join("external")).unwrap();
    let restore = RestoreEnv(
        [
            "HOME",
            "CAREERBREW_HOME",
            "CAREERBREW_KEY_FILE",
            "CAREERBREW_ENCRYPT",
        ]
        .into_iter()
        .map(|name| (name, std::env::var_os(name)))
        .collect(),
    );
    std::env::set_var("HOME", scratch.path().join("home"));
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&data),
    );
    std::env::set_var(
        "CAREERBREW_KEY_FILE",
        scratch.path().join("keys/backup.key"),
    );
    std::env::set_var("CAREERBREW_ENCRYPT", "off");
    let path = scratch.path().join("external/notes.md");
    std::fs::write(&path, "# notes\n- old\n").unwrap();
    let mut permissions = std::fs::metadata(&path).unwrap().permissions();
    use std::os::unix::fs::PermissionsExt;
    permissions.set_mode(0o600);
    std::fs::set_permissions(&path, permissions).unwrap();
    let old = std::fs::read_to_string(&path).unwrap();
    assert!(memory_sync::rewrite_external(&data, &path, &old, "# notes\n").unwrap());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "# notes\n");
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(!memory_sync::rewrite_external(&data, &path, "different", "bad").unwrap());
    drop(restore);
}

/// #230. Use separate processes so each writer must acquire the file lock.
#[test]
fn project_writers_and_import_preserve_the_lock_holders_edit() {
    use std::process::{Child, Command};
    use std::time::{Duration, Instant};

    const ROLE: &str = "CB_PROJECT_LOCK_TEST_ROLE";
    const WRITERS: [&str; 2] = ["billing", "search"];
    if let Ok(role) = std::env::var(ROLE) {
        let base = std::env::current_dir().unwrap();
        let root = PathBuf::from(std::env::var_os("CAREERBREW_HOME").unwrap());
        assert_eq!(root.canonicalize().unwrap(), base.join("data"));
        assert!(matches!(role.as_str(), "billing" | "search" | "import"));
        assert!(base.join("projects.csv").is_file());
        std::fs::write(base.join(format!("{role}.ready")), "").unwrap();
        if role == "import" {
            project_import::run(&root, base.join("projects.csv").to_str().unwrap(), false).unwrap();
        } else {
            projects::record_update(&root, &role, "project", &format!("update from {role}"))
                .unwrap();
            assert_eq!(
                projects::check(&root, &role, None, &format!("seen by {role}")).unwrap(),
                1
            );
        }

        return;
    }

    struct Writer(Child);
    impl Drop for Writer {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let work = workspace("on");
    let root = &work.root;
    let base = root.parent().unwrap();
    std::fs::write(base.join("projects.csv"), "name,title\nreports,Reports\n").unwrap();
    let mut children = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(30);
    projects::with_lock(root, || {
        for name in WRITERS {
            projects::add(root, name, Default::default())?;
            projects::add_source(root, name, "tracker", &format!("PROJ-{}", name.len()))?;
        }
        projects::record_update(root, "billing", "team", "a new lead")?;
        let mut every = projects::load(root)?;
        assert_eq!(every["billing"]["updates"][0]["text"], "a new lead");
        for role in ["billing", "search", "import"] {
            let child = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "project_writers_and_import_preserve_the_lock_holders_edit",
                ])
                .current_dir(base)
                .env(ROLE, role)
                .spawn()
                .unwrap();
            children.push(Writer(child));
            while !base.join(format!("{role}.ready")).is_file() {
                assert!(Instant::now() < deadline, "{role} never started");
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        // All three processes reached their entry points. None may save yet.
        std::thread::sleep(Duration::from_millis(200));
        for child in &mut children {
            assert!(child.0.try_wait().unwrap().is_none());
        }
        assert_eq!(projects::load(root)?, every);
        every["billing"]["title"] = json!("Billing");
        projects::save(root, &every)
    })
    .unwrap();
    for child in &mut children {
        loop {
            if let Some(status) = child.0.try_wait().unwrap() {
                assert!(status.success(), "{status}");
                break;
            }
            assert!(Instant::now() < deadline, "writer did not finish");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    let every = projects::load(root).unwrap();
    assert_eq!(every.as_object().unwrap().len(), 3);
    assert_eq!(every["billing"]["title"], "Billing");
    assert_eq!(every["reports"]["title"], "Reports");
    for name in WRITERS {
        let updates = every[name]["updates"].as_array().unwrap();
        let expected = if name == "billing" {
            vec!["a new lead", "update from billing"]
        } else {
            vec!["update from search"]
        };
        assert_eq!(
            updates
                .iter()
                .map(|row| row["text"].as_str().unwrap())
                .collect::<Vec<_>>(),
            expected
        );
        let sources = every[name]["sources"].as_array().unwrap();
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0]["status"], format!("seen by {name}"));
    }
}

/// The note write previews only the file it wrote (#2088): another
/// project's memory file adds nothing to that preview.
#[test]
fn a_preview_of_one_memory_file_leaves_the_other_projects_alone() {
    let w = workspace("off");
    let folder = w.root.parent().unwrap();
    for name in ["alpha", "beta"] {
        projects::add(&w.root, name, Default::default()).unwrap();
        let file = folder.join(format!("{name}.md"));
        std::fs::write(&file, format!("- https://example.com/{name}\n")).unwrap();
        let mut every = projects::load(&w.root).unwrap();
        every[name]["memory"] = json!(file);
        projects::save(&w.root, &every).unwrap();
    }
    // An import also lists the memory file itself as a source, as Python does,
    // so this counts the links it found.
    let count = |every: &Value, name: &str| {
        let sources = every[name]["sources"].as_array().unwrap();
        sources.iter().filter(|row| row["kind"] == "url").count()
    };
    let alpha = folder.join("alpha.md");
    let one = memory_sync::preview_of(&w.root, alpha.to_str().unwrap()).unwrap();
    assert_eq!((count(&one, "alpha"), count(&one, "beta")), (1, 0), "{one}");
    // Python parses the file for its own projects only, so the other project
    // gets no source at all, not even its memory file.
    assert_eq!(one["beta"]["sources"], json!([]), "{one}");
    let all = memory_sync::preview_in(&w.root).unwrap();
    assert_eq!((count(&all, "alpha"), count(&all, "beta")), (1, 1), "{all}");
}
