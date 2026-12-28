//! The practice guide's commands and the confirmation that saves a grade.
use careerbrew_cli::{args, command_name, registry::Registry};
use careerbrew_tutor::engine;
use careerbrew_voice::{
    shlex,
    voice::{Practice, TutorPractice},
};
use std::{env, fs, process::Command};

fn native(args: &[String]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?} {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn each_part_proposes_then_confirms_one_grade() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("practice");
    fs::create_dir(&root).unwrap();
    fs::write(root.join(".plaintext"), "").unwrap();
    env::set_var("HOME", &home);
    env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    env::set_var("CAREERBREW_KEY_FILE", home.join("synthetic.key"));
    env::set_var("CAREERBREW_NOW", "2026-11-20T09:00:00+00:00");
    env::set_var("CAREERBREW_EVENTS", "off");
    env::set_var("DO_NOT_TRACK", "1");
    env::set_var("TZ", "UTC");
    env::remove_var("CAREERBREW_NATIVE_REPO");
    env::remove_var("CAREERBREW_RUST23_REPO");
    env::remove_var("CAREERBREW_ENCRYPT");

    let items = TutorPractice::open().unwrap().items().unwrap();
    let registry = Registry::load().unwrap();
    let section = include_str!("../../../docs/practice.md")
        .split_once("### A weekly drill block")
        .unwrap()
        .1
        .split("\n## ")
        .next()
        .unwrap();
    let cells = |line: &'static str| {
        line.trim_matches('|')
            .split('|')
            .map(str::trim)
            .collect::<Vec<_>>()
    };
    let mut lines = section
        .lines()
        .filter(|line| line.starts_with('|'))
        .map(cells);
    let header = lines.next().unwrap();
    let column = |name| header.iter().position(|cell| *cell == name).unwrap();
    let mut days = Vec::new();
    for row in lines.skip(1) {
        assert_eq!(row.len(), header.len());
        let day = row[column("Day")];
        days.push(day);
        let command = row[column("Command")]
            .split('`')
            .skip(1)
            .step_by(2)
            .find_map(|text| text.strip_prefix("careerbrew "))
            .unwrap();
        let words = shlex::split(command).unwrap();
        assert_eq!(words[0], "drill");
        let sample: Vec<_> = words
            .iter()
            .map(|w| w.replace("<id>", "x").replace("<file>", "a.wav"))
            .collect();
        let name = command_name(&sample).unwrap();
        assert!(
            args::parse(&registry, name, &sample[2..]).is_some(),
            "day {day}: {words:?}"
        );
        if !matches!(day, "1" | "2" | "3") {
            continue;
        }
        let prefix = row[column("Drill")]
            .split('`')
            .skip(1)
            .step_by(2)
            .find_map(|text| text.strip_suffix('*'))
            .unwrap();
        assert!(
            prefix.ends_with('-') && prefix.chars().all(|c| c == '-' || c.is_ascii_lowercase())
        );
        assert_eq!(words[1], "speak");
        assert_eq!(words[2], format!("{prefix}<id>"));
        let item = items.keys().find(|key| key.starts_with(prefix)).unwrap();
        let before = engine::attempts(&root).unwrap().len();
        let proposal = native(&[
            "drill".into(),
            "speak".into(),
            item.clone(),
            "--text".into(),
            "requirements and tradeoffs".into(),
        ]);
        assert_eq!(engine::attempts(&root).unwrap().len(), before);
        let answer = proposal
            .lines()
            .find_map(|line| line.trim().strip_prefix("careerbrew drill answer "))
            .unwrap();
        let mut confirm = vec!["drill".into(), "answer".into()];
        confirm.extend(shlex::split(answer).unwrap());
        assert_eq!(&confirm[2], item);
        assert_eq!(confirm[3], "--met");
        native(&confirm);
        let attempts = engine::attempts(&root).unwrap();
        assert_eq!(attempts.len(), before + 1);
        assert_eq!(attempts[before]["item"].as_str(), Some(item.as_str()));
    }
    assert_eq!(days, ["1", "2", "3", "4", "5"]);
}
