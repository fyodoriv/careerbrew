//! The plugin commands in a home `init` made, with a profile and terms
//! that the printed lines must redact (issue #1279).
mod common;
use common::{assert_same, copy_tree, observe, observe_current, restore, Home, Scenario, Side};

/// A synthetic employer name the profile marks as sensitive.
const TERM: &str = "zyxquo-works";

/// Runs `args` on the saved home and saves what they left.
fn prepare(h: &Home, args: &[&str]) {
    restore(h);
    let done = observe_current(h, args, &Side::Native);
    assert_eq!(done.code, Some(0), "{}", done.stdout);
    let live = h.home.parent().unwrap();
    let saved = live.with_file_name("snap");
    std::fs::remove_dir_all(&saved).unwrap();
    copy_tree(live, &saved);
}

fn home() -> Home {
    common::prepare(&Scenario {
        id: "plugin-init",
        cli: &[&["init"]],
        files: &[("sensitive-terms.txt", "zyxquo-works\n")],
        serves: &[],
        must_refuse: false,
        odd_key_path: false,
    })
}

#[test]
fn missing_source_prints_the_clone_error() {
    let h = home();
    assert_same(&h, &["plugin", "add", "no-such-folder"], true, "plugin.add");
    assert_same(&h, &["plugin", "add", TERM], true, "plugin.add");
}

#[test]
fn absent_plugin_errors_match() {
    let h = home();
    for name in ["sample", TERM] {
        assert_same(&h, &["plugin", "remove", name], true, "plugin.remove");
        assert_same(&h, &["plugin", "update", name, "v2"], true, "plugin.update");
        assert_same(&h, &["settings", "team", name], true, "settings");
    }
    let shown = observe(&h, &["plugin", "remove", TERM], &Side::Native);
    assert!(!shown.stdout.contains(TERM), "{}", shown.stdout);
}

#[test]
fn installed_plugin_is_removed_and_a_team_selected() {
    let h = home();
    let folder = h._dir.path().join("snap").join("home").join("acme");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("careerbrew-plugin.yaml"),
        "name: acme\nversion: '1'\nteam_settings: teams.yaml\n",
    )
    .unwrap();
    std::fs::write(folder.join("teams.yaml"), "crew: {}\n").unwrap();
    let source = h.home.join("acme").to_str().unwrap().to_owned();
    prepare(&h, &["plugin", "add", &source]);
    assert_same(&h, &["settings", "team", "crew"], true, "settings");
    assert_same(
        &h,
        &["plugin", "update", "acme", "v2"],
        true,
        "plugin.update",
    );
    let out = h._dir.path().join("snap/records/out");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("doc.md"), "synthetic\n").unwrap();
    assert_same(&h, &["plugin", "remove", "acme"], true, "plugin.remove");
}
