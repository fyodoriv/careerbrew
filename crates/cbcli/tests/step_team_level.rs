//! `tests/unit/test_team_settings.py`: the level a person set stays through a
//! plugin refresh and a plugin removal. No Python runs.
mod port_home;
use port_home::Home;

const NOW: &str = "2026-10-20T09:00:00";

/// The `config show` line of one setting.
fn shown(home: &Home, key: &str) -> String {
    let out = home.ok(NOW, &["config", "show"]);
    let line = out
        .lines()
        .find(|line| line.split_whitespace().next() == Some(key));
    line.unwrap_or_else(|| panic!("no {key} in {out}"))
        .to_owned()
}

#[test]
fn a_saved_level_stays_through_a_refresh_and_a_removal() {
    let home = Home::new(&[("settings.yaml", "target_level: senior\n")]);
    let source = home.base.join("example-plugin");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: example-plugin\nversion: '1'\nteam_settings: teams.yaml\n\
         settings_defaults: {ladder: example, target_level: principal}\n",
    )
    .unwrap();
    std::fs::write(source.join("teams.yaml"), "team-a: {target_level: staff}\n").unwrap();
    home.ok(NOW, &["plugin", "add", source.to_str().unwrap()]);
    home.ok(NOW, &["settings", "team", "team-a"]);
    home.ok(NOW, &["plugin", "refresh"]);
    let level = shown(&home, "target_level");
    assert!(level.contains("senior"), "{level}");
    assert!(shown(&home, "ladder").contains("example"));

    let saved = home.read("settings.yaml");
    assert!(saved.contains("target_level: senior"), "{saved}");
    home.write(
        "settings.yaml",
        &saved.replace("target_level: senior\n", ""),
    );
    let level = shown(&home, "target_level");
    assert!(level.contains("staff"), "{level}");

    home.ok(NOW, &["plugin", "remove", "example-plugin"]);
    let level = shown(&home, "target_level");
    assert!(
        level.contains("senior") && level.contains("default"),
        "{level}"
    );
    assert!(shown(&home, "ladder").contains("generic-swe"));
}

#[test]
fn teams_switch_the_schedule_under_a_saved_setting() {
    let home = Home::new(&[]);
    let source = home.base.join("example-plugin");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: example-plugin\nversion: '1'\nteam_settings: teams.yaml\n\
         settings_defaults: {work_start: '08:00'}\n",
    )
    .unwrap();
    std::fs::write(
        source.join("teams.yaml"),
        "team-a: {work_start: '07:30'}\nteam-b: {work_start: '10:30'}\n",
    )
    .unwrap();
    let start = |time: &str| {
        let line = shown(&home, "work_start");
        assert!(line.contains(time), "want {time}: {line}");
    };
    start("09:00");
    home.ok(NOW, &["plugin", "add", source.to_str().unwrap()]);
    start("08:00");
    home.ok(NOW, &["settings", "team", "team-a"]);
    start("07:30");
    home.ok(NOW, &["config", "set", "work_start", "09:00"]);
    home.ok(NOW, &["settings", "team", "team-b"]);
    start("09:00");
    home.ok(NOW, &["config", "unset", "work_start"]);
    let (code, out, err) = home.run(NOW, &["settings", "team", "missing"]);
    assert_eq!(code, 2, "{out}{err}");
    assert!((out + &err).contains("fix:"));
    start("10:30");
}
