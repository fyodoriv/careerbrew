//! #58 twins: the opt-in encrypted iCloud Drive backup (vault `transfer` and
//! `backup`) and an exercise draft that survives a restart (teacher). Each
//! test owns the process environment while it holds `ENV`.
use careerbrew_teacher::{goals, seams::Seams, teacher, Ctx};
use careerbrew_vault::backup::{self, Role};
use careerbrew_vault::transfer::{backup_stamp, Context};
use serde_json::json;
use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

static ENV: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, ()> {
    ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// The `home` fixture of tests/unit/conftest.py: an encrypted data root, a
/// key outside it, one local backup folder, and an iCloud folder.
struct Home {
    _dir: tempfile::TempDir,
    base: PathBuf,
    root: PathBuf,
    key: PathBuf,
    icloud: PathBuf,
}

fn home() -> Home {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    let key = base.join("key/backup.key");
    let icloud = base.join("icloud/careerbrew");
    std::env::set_var("HOME", base.join(".test-client-home"));
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", &key);
    std::env::set_var("CAREERBREW_PAIR_KEY_FILE", base.join("key/pair.key"));
    std::env::set_var("CAREERBREW_BACKUP_DIRS", base.join("backups"));
    std::env::set_var("CAREERBREW_ICLOUD_DIR", &icloud);
    std::env::set_var("CAREERBREW_ENCRYPT", "on");
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_NOW", "2026-11-20T09:00:00+00:00");
    std::env::set_var("TZ", "UTC");
    std::env::remove_var("CAREERBREW_RUST06_ALLOWED");
    Home {
        _dir: dir,
        base,
        root,
        key,
        icloud,
    }
}

/// `config.set_value("backup_icloud", "true")`, sealed like every setting.
fn opt_in(home: &Home) -> Context {
    let context = Context::from_env().unwrap();
    context
        .store()
        .write_text(&home.root.join("settings.yaml"), "backup_icloud: true\n")
        .unwrap();
    context
}

/// `backup.create()`: one verified archive per target.
fn create(home: &Home, context: &Context) -> Vec<PathBuf> {
    let targets = context.targets().unwrap();
    careerbrew_vault::synthetic_transfer::write_legacy_fixture(
        &home.root,
        &home.key,
        &targets,
        &backup_stamp(),
    )
    .unwrap()
}

#[test]
fn quoted_settings_cannot_add_cloud_targets_or_open_links() {
    let _env = lock();
    let home = home();
    let context = Context::from_env().unwrap();
    for value in ["'false'", "'true'", "1", "false", "true"] {
        context
            .store()
            .write_text(
                &home.root.join("settings.yaml"),
                &format!("backup_icloud: {value}\nlive_open_links: {value}\n"),
            )
            .unwrap();
        let (_, warnings) = careerbrew_vault::settings::with_repairs(|| {
            for _ in 0..2 {
                assert_eq!(
                    context.configured_targets().unwrap().contains(&home.icloud),
                    value == "true"
                );
                assert_eq!(
                    careerbrew_live::setting_bool(&home.root, "live_open_links", false).unwrap(),
                    value == "true"
                );
            }
        });
        if matches!(value, "false" | "true") {
            assert!(warnings.is_empty());
        } else {
            assert_eq!(warnings.lines().count(), 2);
            for key in ["backup_icloud", "live_open_links"] {
                assert!(warnings.contains(&format!("careerbrew config set {key} true")));
            }
        }
    }
}

#[test]
fn icloud_backup_is_off_by_default() {
    let _env = lock();
    let home = home();
    let vectors =
        json!({"vectors": [{"id": "get", "op": "get", "input": {"key": "backup_icloud"}}]});
    let got = careerbrew_purevec::run("settings", &vectors).unwrap();
    assert_eq!(
        got["results"][0]["output"],
        json!({"ok": {"value": {"t": "bool", "v": false}}})
    );
    let written = create(&home, &Context::from_env().unwrap());
    assert_eq!(written.len(), 1);
    assert!(
        !home.icloud.exists(),
        "nothing goes to iCloud Drive until the user opts in"
    );
}

#[test]
fn icloud_default_folder_is_the_icloud_drive_careerbrew_folder() {
    let _env = lock();
    let home = home();
    std::env::remove_var("CAREERBREW_ICLOUD_DIR");
    let targets = opt_in(&home).configured_targets().unwrap();
    let last = targets.last().unwrap();
    let parts = last
        .components()
        .rev()
        .take(4)
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    assert_eq!(
        parts,
        [
            "careerbrew",
            "com~apple~CloudDocs",
            "Mobile Documents",
            "Library"
        ]
    );
}

#[test]
fn opt_in_icloud_backup_writes_an_encrypted_file_that_restores() {
    let _env = lock();
    let home = home();
    std::fs::write(
        home.root.join("notes.md"),
        "CANARY-PERSON-7Q shipped the export\n",
    )
    .unwrap();
    let context = opt_in(&home);
    let written = create(&home, &context);
    let in_cloud = written
        .iter()
        .filter(|path| path.parent() == Some(home.icloud.as_path()))
        .collect::<Vec<_>>();
    assert_eq!(
        in_cloud.len(),
        1,
        "the iCloud folder is a target next to the local ones"
    );
    let bytes = std::fs::read(in_cloud[0]).unwrap();
    assert!(
        !bytes
            .windows("CANARY-PERSON-7Q".len())
            .any(|window| window == b"CANARY-PERSON-7Q"),
        "the cloud copy is encrypted"
    );
    let restored = home.base.join("restored");
    let count = backup::restore(
        in_cloud[0],
        &restored,
        &home.key,
        &home.root,
        Role::Personal,
    )
    .unwrap();
    assert!(count >= 1);
    let notes = std::fs::read_to_string(restored.join("notes.md")).unwrap();
    assert!(notes.contains("CANARY-PERSON-7Q"));
}

#[test]
fn career_ops_cv_and_tracker_restore_from_local_and_icloud_backups() {
    let _env = lock();
    let home = home();
    let files = [
        ("career-ops/cv.md", "CANARY-PERSON-7Q"),
        ("career-ops/data/applications.md", "CANARY-EMPLOYER-3X"),
    ];
    for (name, content) in files {
        let path = home.root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
    let context = opt_in(&home);
    let bundles = create(&home, &context);
    let parents = bundles
        .iter()
        .map(|bundle| bundle.parent().unwrap().to_path_buf())
        .collect::<BTreeSet<_>>();
    assert_eq!(
        parents,
        BTreeSet::from([home.base.join("backups"), home.icloud.clone()])
    );
    for (index, bundle) in bundles.iter().enumerate() {
        let restored = home.base.join(format!("restored-{index}"));
        backup::restore(bundle, &restored, &home.key, &home.root, Role::Personal).unwrap();
        for (name, content) in files {
            assert_eq!(
                std::fs::read_to_string(restored.join(name)).unwrap(),
                content
            );
        }
    }
}

#[test]
fn corporate_machine_refuses_the_icloud_target() {
    let _env = lock();
    let home = home();
    std::env::set_var("HOME", &home.base);
    std::env::remove_var("CAREERBREW_ICLOUD_DIR");
    let context = opt_in(&home);
    context
        .store()
        .write_text(
            &home.root.join("machine.yaml"),
            "role: corporate\nlabel: ''\n",
        )
        .unwrap();
    let error = context.cmd_backup_create().unwrap_err();
    assert_eq!(error.class, "RuntimeError");
    assert!(error.message.contains("cloud-synced"), "{}", error.message);
    assert!(!home.base.join("Library").exists());
}

#[test]
fn an_exercise_draft_survives_a_restart() {
    let _env = lock();
    let home = home();
    let repo = repo();
    let public = home.base.join("public-cards");
    std::fs::create_dir_all(&public).unwrap();
    std::env::set_var("CAREERBREW_PUBLIC_CARDS", &public);
    std::env::set_var(
        "CAREERBREW_EXERCISES",
        repo.join("tests/fixtures/exercises"),
    );
    let ctx = Ctx::from_env(&repo, Seams::synthetic(&repo).unwrap()).unwrap();
    let goal = json!({"kind": "custom", "title": "Practice", "minutes_per_day": 90});
    goals::set_upcoming(&ctx, Some(&goal)).unwrap();
    let first = teacher::next_step(&ctx).unwrap();
    let done = teacher::complete(&ctx, &first, &json!({"confirmed": true})).unwrap();
    let id = done["next"]["exercise"]["id"].as_str().unwrap().to_owned();
    let code = "def contains_duplicate(nums):\n    return 42\n";
    teacher::save_draft(&ctx, &id, code).unwrap();
    drop(ctx);
    // A new process: a fresh context keeps nothing in memory.
    let ctx = Ctx::from_env(&repo, Seams::synthetic(&repo).unwrap()).unwrap();
    assert_eq!(
        teacher::next_step(&ctx).unwrap()["exercise"]["starter"],
        code
    );
}

/// US-133: at work the lesson goes on past a pending approval and never
/// repeats the goal's title.
#[test]
fn an_approval_and_the_goal_title_stay_out_of_a_lesson_at_work() {
    let _env = lock();
    let home = home();
    std::env::remove_var("CAREERBREW_PUBLIC_CARDS");
    std::env::remove_var("CAREERBREW_EXERCISES");
    let context = Context::from_env().unwrap();
    let store = context.store();
    store
        .write_text(
            &home.root.join("machine.yaml"),
            "role: corporate\nlabel: ''\n",
        )
        .unwrap();
    let approval = json!([{"id": "0a1b2c3d", "title": "Canary approval", "detail": "canary detail",
        "by": "agent", "at": "2026-11-20T08:00:00+00:00", "status": "pending", "note": ""}]);
    store
        .write_text(&home.root.join("approvals.json"), &approval.to_string())
        .unwrap();
    let repo = repo();
    let ctx = Ctx::from_env(&repo, Seams::synthetic(&repo).unwrap()).unwrap();
    let goal = json!({"kind": "grow", "title": "Canary goal title",
        "topics": ["ai engineering"], "minutes_per_day": 10});
    goals::set_upcoming(&ctx, Some(&goal)).unwrap();
    let mut lesson = teacher::next_step(&ctx).unwrap();
    assert!(
        lesson["kind"] != "approve" && lesson["kind"] != "done",
        "{lesson}"
    );
    assert!(!lesson.to_string().contains("anary"), "{lesson}");
    // The step took longer than the day's minutes.
    lesson["started"] = json!("2020-01-01T00:00:00+00:00");
    let answer = json!({"confirmed": true, "rating": "easy"});
    let done = teacher::complete(&ctx, &lesson, &answer).unwrap();
    let after = teacher::next_step(&ctx).unwrap();
    assert_eq!(after["kind"], "done", "{after}");
    assert!(
        after["why"].as_str().unwrap().contains("for today."),
        "{after}"
    );
    assert!(!done.to_string().contains("anary"), "{done}");
    assert!(!after.to_string().contains("anary"), "{after}");
}
