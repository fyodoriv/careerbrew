//! Goal queue writes after renaming a goal (#859).
use careerbrew_teacher::{goals, seams::Seams, Ctx};
use serde_json::{json, Value};
use std::path::Path;

fn assert_pair(result: &Value) {
    let queue = result["queue"].as_array().unwrap();
    assert_eq!(queue.len(), 2);
    assert_eq!(queue[0]["title"], "Learn trees");
    assert_eq!(queue[0]["id"], "learn-graphs");
    assert_eq!(queue[1]["title"], "Learn graphs");
    assert_eq!(queue[1]["id"], "learn-graphs-2");
    assert_eq!(result["history"], json!([]));
}

// One test in its own process. The clock and the store read the environment.
#[test]
fn a_renamed_goal_keeps_its_id_and_releases_its_title() {
    let dir = tempfile::tempdir().unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::env::set_var("HOME", dir.path());
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_NOW", "2026-12-07T09:00");
    std::env::set_var("CAREERBREW_ENCRYPT", "on");
    std::env::set_var("CAREERBREW_KEY_FILE", dir.path().join("backup.key"));
    let fresh = |name: &str| {
        let root = dir.path().join(name);
        std::fs::create_dir(&root).unwrap();
        std::env::set_var(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&root),
        );
        Ctx::from_env(&repo, Seams::synthetic(&repo).unwrap()).unwrap()
    };
    let new = json!({"kind":"learn","title":"Learn graphs"});
    save_queue(&fresh("queue"), new.clone());
    add_one(&fresh("single"), new.clone());
    reject_duplicate(&fresh("duplicate"), new.clone());
    reserve_existing_ids(&fresh("order"), new);
}

fn save_queue(ctx: &Ctx, new: Value) {
    let old = goals::set_queue(ctx, std::slice::from_ref(&new)).unwrap();
    let mut renamed = old["queue"][0].clone();
    renamed["title"] = json!("Learn trees");
    let saved = goals::set_queue(ctx, &[renamed, new]).unwrap();
    assert_pair(&saved);
    assert_pair(&goals::load(ctx).unwrap());
}

fn add_one(ctx: &Ctx, new: Value) {
    let mut dated = new.clone();
    dated["date"] = json!("2026-12-14");
    let old = goals::set_queue(ctx, &[dated]).unwrap();
    let mut renamed = old["queue"][0].clone();
    renamed["title"] = json!("Learn trees");
    goals::set_queue(ctx, &[renamed]).unwrap();
    let saved = goals::set_or_queue(ctx, &new).unwrap();
    assert_pair(&saved);
    assert_eq!(saved["kept"]["title"], "Learn trees");
    assert_pair(&goals::load(ctx).unwrap());
    let edited =
        goals::set_or_queue(ctx, &json!({"title":"LEARN graphs","minutes_per_day":30})).unwrap();
    assert_eq!(edited["queue"].as_array().unwrap().len(), 2);
    assert_eq!(edited["queue"][1]["id"], "learn-graphs-2");
    assert_eq!(edited["queue"][1]["minutes_per_day"], 30);
}

fn reject_duplicate(ctx: &Ctx, new: Value) {
    for other in [
        json!({"kind":"custom","title":"learn  GRAPHS"}),
        json!({"id":"different","title":"LEARN graphs"}),
    ] {
        let err = goals::set_queue(ctx, &[new.clone(), other]).unwrap_err();
        assert_eq!(err.class, "GoalError");
        assert!(err.message.contains("same title"));
        assert!(!ctx.root.join("goals.yaml").exists());
    }
}

fn reserve_existing_ids(ctx: &Ctx, new: Value) {
    let saved = goals::set_queue(
        ctx,
        &[
            new,
            json!({"id":"learn-graphs","title":"Learn trees"}),
            json!({"id":"learn-graphs-2","title":"Learn sorting"}),
            json!({"id":"learn-graphs","title":"Learn graphs!"}),
        ],
    )
    .unwrap();
    let ids: Vec<_> = saved["queue"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "learn-graphs-3",
            "learn-graphs",
            "learn-graphs-2",
            "learn-graphs-4"
        ]
    );
}
