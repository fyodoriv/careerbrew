//! Odd saved values in a minimal home. Use the registry census argv and its interpreter traps.
#![cfg(target_os = "linux")]
use super::{common, home, writers, Cases, Command};
use std::{fs, time::SystemTime};

fn settings() -> Vec<String> {
    let (_, effective) = careerbrew_purevec::SETS
        .iter()
        .find(|(set, _)| *set == "settings")
        .unwrap();
    let rows = effective("effective", &serde_json::json!({})).unwrap();
    let mut cases = vec![
        "ladder: synthetic-ladder".into(),
        "selected_team: synthetic-team".into(),
        "role: synthetic-role".into(),
        "target_level: synthetic-level".into(),
        "work_start: 480".into(),
        "selected_team: 3".into(),
    ];
    for row in rows.as_array().unwrap() {
        let fields = &row["v"];
        let key = fields[0][1]["v"].as_str().unwrap();
        let odd = match (key, fields[3][1]["t"].as_str().unwrap()) {
            ("work_start" | "work_end" | "standup_time", _) => "8:00",
            ("timezone" | "pm_email" | "stt_command", _) => "",
            (_, "list") => "sample",
            (_, "bool") => "1",
            (_, "str") => "3",
            (_, "int") => "yes",
            _ => panic!("unclassified setting {key}"),
        };
        cases.push(format!("{key}: {odd}"));
    }
    cases
}

pub(super) fn check(mut commands: Cases) {
    let h = home::snapshot(false);
    fs::remove_dir_all(&h.data).unwrap();
    fs::create_dir_all(&h.data).unwrap();
    common::keep(&h);
    let probe = |name: &str, words: &[String], file: &str, text: &str| {
        writers::restore(&h);
        let path = h.data.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, format!("{text}\n")).unwrap();
        // Force relative-atime mounts to report the next read. Include rewrites and removals.
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(fs::FileTimes::new().set_accessed(SystemTime::UNIX_EPOCH))
            .unwrap();
        let result = home::run(&h, Command::new(common::BIN).args(words), name, "odd");
        if name == "serve" && !matches!(result, "exit-64" | "python-exec") {
            assert_eq!(result, "ok", "serve did not answer for {file} {text}");
        }
        let read =
            fs::metadata(path).and_then(|m| m.accessed()).ok() != Some(SystemTime::UNIX_EPOCH);
        if matches!(name, "open" | "notify.open" | "serve") && file == "settings.yaml" {
            assert_eq!(
                fs::read_to_string(h.data.join(file)).unwrap(),
                format!("{text}\n"),
                "{name} changed the case"
            );
        }
        (matches!(result, "exit-64" | "python-exec"), read)
    };
    for (name, args) in [
        ("start", "start --no-web --no-watch"),
        ("day.watch.once", "day watch once"),
        ("day.send", "day send"),
        ("day.send.email", "day send --via email"),
        ("day.send.slack", "day send --via slack"),
        ("day.send.text", "day send --text sample"),
        ("day.send.again", "day send --again"),
        ("day.send.yes", "day send --yes"),
        ("day.run", "day run"),
        ("day.run.json", "day run --json"),
    ] {
        commands.insert(
            name.into(),
            args.split_whitespace().map(str::to_owned).collect(),
        );
    }
    let cases = settings();
    let mut failures = Vec::new();
    let mut readers = Vec::new();
    let mut skipped = Vec::new();
    for (name, words) in &commands {
        let mut missed = Vec::new();
        let (failed, read) = probe(name, words, "settings.yaml", "synthetic_unknown: 1");
        if failed {
            missed.push("synthetic_unknown".to_owned());
        }
        if read || name == "serve" {
            readers.push(name.as_str());
            for text in &cases {
                if probe(name, words, "settings.yaml", text).0 {
                    missed.push(text.clone());
                }
            }
        } else {
            println!(
                "SKIPPED {name} variations={} reason=settings.yaml was never read",
                cases.len()
            );
            skipped.push(name);
        }
        for file in ["tasks", "sources", "connectors", "team"] {
            let path = format!("work/{file}.yaml");
            if probe(name, words, &path, "synthetic_unknown: 1").0 {
                missed.push(path);
            }
        }
        if !missed.is_empty() {
            println!("MISSED {name} {}", missed.join("|"));
            failures.push((name, missed.len()));
        }
    }
    writers::stop_writers(&h.data);
    println!(
        "CENSUS commands={} readers={} skipped={} variations={} missed={}",
        commands.len(),
        readers.len(),
        skipped.len(),
        cases.len(),
        failures.iter().map(|(_, n)| n).sum::<usize>()
    );
    assert_eq!(skipped.len(), 31, "skipped forms {skipped:?}");
    for name in [
        "serve",
        "open",
        "notify.open",
        "day.plan",
        "day.send",
        "day.run",
        "work.focus",
        "day.pm-grade",
    ] {
        assert!(readers.contains(&name), "{name} did not read settings");
    }
    assert!(failures.is_empty(), "{failures:?}");
}
