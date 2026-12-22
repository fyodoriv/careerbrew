//! A `projects.yaml` that a person edited reads as Python reads it: a false
//! `archived_at` is not an archive, and a task that two projects link belongs
//! to the first one in the file. One test: `CAREERBREW_HOME` is process-wide.
use careerbrew_projects::{priorities, project_priority, projects};
use chrono::NaiveDate;
use serde_json::json;

#[test]
fn edited_projects_read_as_python_reads_them() {
    let home = std::env::temp_dir().join(format!("careerbrew-edited-{}", std::process::id()));
    std::fs::create_dir_all(home.join("work")).unwrap();
    std::env::set_var("CAREERBREW_HOME", &home);
    std::fs::write(home.join(".plaintext"), "").unwrap();
    std::fs::write(
        home.join("settings.yaml"),
        "project_priority: [zulu, alpha]\n",
    )
    .unwrap();
    std::fs::write(
        home.join("work/tasks.yaml"),
        "tasks:\n- {id: t001, title: Synthetic}\n",
    )
    .unwrap();
    std::fs::write(
        home.join("work/projects.yaml"),
        "projects:
  zulu:
    archived_at: false
    sources: [{kind: url, ref: synthetic}]
    tasks: [t001]
  alpha:
    archived_at: 0
    sources: []
    tasks: [t001]
",
    )
    .unwrap();

    let status = projects::status_fields(&json!({"archived_at": false}));
    assert_eq!(status["status"], "active");
    for row in projects::list_rows(&home).unwrap() {
        assert_eq!(row["archived"], false, "{row}");
    }
    assert_eq!(projects::stale_sources(&home).unwrap().len(), 1);
    assert_eq!(projects::task_projects(&home).unwrap()["t001"], "zulu");

    // `zulu` ranks first, so its bonus is the larger one.
    let day = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
    assert_eq!(priorities::rank(&home, day).unwrap()[0]["score"], 9.0);
    let open = project_priority::summary(&home)
        .unwrap()
        .into_iter()
        .map(|row| (row["name"].clone(), row["open_tasks"].clone()))
        .collect::<Vec<_>>();
    assert_eq!(
        open,
        [(json!("zulu"), json!(1)), (json!("alpha"), json!(0))]
    );
    std::fs::remove_dir_all(&home).unwrap();
}
