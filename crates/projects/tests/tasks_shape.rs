//! A tasks file of an unexpected shape stops the writer, which names the line
//! and leaves the file (#3063). A reader sees no tasks and works on. One test:
//! `CAREERBREW_HOME` is process-wide.
use careerbrew_projects::priorities;
use serde_json::json;

#[test]
fn a_tasks_file_of_another_shape_is_left_as_it_is() {
    let home = std::env::temp_dir().join(format!("careerbrew-shape-{}", std::process::id()));
    std::fs::create_dir_all(home.join("work")).unwrap();
    std::env::set_var("CAREERBREW_HOME", &home);
    std::fs::write(home.join(".plaintext"), "").unwrap();
    let path = home.join("work/tasks.yaml");

    for (text, expected) in [
        (
            "# mine\ntask:\n- {id: t001, title: Synthetic}\n",
            "line 2: has no tasks: key",
        ),
        (
            "note: x\ntasks:\n  t001: Synthetic\n",
            "line 2: key tasks is not a list",
        ),
        (
            "- {id: t001, title: Synthetic}\n",
            "line 1: has no tasks: key",
        ),
    ] {
        std::fs::write(&path, text).unwrap();
        let error = priorities::insert_task(&home, json!({"title": "New"})).unwrap_err();
        assert!(error.message.contains(expected), "{}", error.message);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        assert!(priorities::load(&home).unwrap().is_empty(), "{text:?}");
    }

    // No rows yet is not another shape.
    for text in ["", "{}\n", "tasks:\n", "tasks: []\n"] {
        std::fs::write(&path, text).unwrap();
        let task = priorities::insert_task(&home, json!({"title": "New"})).unwrap();
        assert_eq!(task["id"], "t001", "{text:?}");
    }
    std::fs::remove_dir_all(&home).unwrap();
}
