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

fn empty_home() -> common::Home {
    let h = home::snapshot(false);
    fs::remove_dir_all(&h.data).unwrap();
    fs::create_dir_all(&h.data).unwrap();
    common::keep(&h);
    // Exercise the reset before counting readers. Include deletions and extra files.
    fs::remove_file(h.home.join("sample")).unwrap();
    fs::write(h.data.join("extra"), "synthetic").unwrap();
    restore(&h);
    assert_eq!(fs::read(h.home.join("sample")).unwrap(), b"synthetic\n");
    assert!(!h.data.join("extra").exists());
    h
}

// Avoid launching cp for every probe. The settings snapshot contains only
// synthetic directories and regular files. Never share a writable inode.
fn copy_snapshot(from: &std::path::Path, to: &std::path::Path) {
    fs::create_dir(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let dest = to.join(entry.file_name());
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            copy_snapshot(&entry.path(), &dest);
        } else {
            assert!(kind.is_file(), "unexpected settings fixture");
            fs::copy(entry.path(), &dest).unwrap();
            fs::File::open(dest)
                .unwrap()
                .set_modified(entry.metadata().unwrap().modified().unwrap())
                .unwrap();
        }
    }
    let meta = fs::metadata(from).unwrap();
    fs::set_permissions(to, meta.permissions()).unwrap();
    fs::File::open(to)
        .unwrap()
        .set_modified(meta.modified().unwrap())
        .unwrap();
}

fn restore(h: &common::Home) {
    writers::stop_writers(&h.data);
    let live = h.home.parent().unwrap();
    fs::remove_dir_all(live).unwrap();
    copy_snapshot(&live.with_file_name("snap"), live);
}

fn probe(h: &common::Home, name: &str, words: &[String], file: &str, text: &str) -> (bool, bool) {
    restore(h);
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
    let result = home::run(h, Command::new(common::BIN).args(words), name, "odd");
    let missed = matches!(result, "exit-64" | "python-exec");
    if missed {
        // Report from the worker so a panic in any later probe cannot hide a miss.
        eprintln!("MISSED {name} {file} {text} ({result})");
    }
    if name == "serve" && !missed {
        assert_eq!(result, "ok", "serve did not answer for {file} {text}");
    }
    let read = fs::metadata(path).and_then(|m| m.accessed()).ok() != Some(SystemTime::UNIX_EPOCH);
    if matches!(name, "open" | "notify.open" | "serve") && file == "settings.yaml" {
        assert_eq!(
            fs::read_to_string(h.data.join(file)).unwrap(),
            format!("{text}\n"),
            "{name} changed the case"
        );
    }
    (missed, read)
}

pub(super) fn check(mut commands: Cases) {
    use std::io::Write;
    let start = std::time::Instant::now();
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
    let homes: Vec<_> = (0..4).map(|_| empty_home()).collect();
    let forms: Vec<_> = commands.iter().collect();
    let setup = start.elapsed();
    let unknown = super::parallel(&homes, &forms, |h, &(name, words)| {
        probe(h, name, words, "settings.yaml", "synthetic_unknown: 1")
    });
    let mut readers = Vec::new();
    let discovery = start.elapsed();
    let mut skipped = Vec::new();
    let mut failures = std::collections::BTreeMap::<&str, usize>::new();
    let total = unknown.len();
    for (&(name, _), (failed, read)) in forms.iter().zip(unknown) {
        if failed {
            *failures.entry(name).or_default() += 1;
        }
        if read || name == "serve" {
            readers.push(name.as_str());
        } else {
            println!(
                "SKIPPED {name} variations={} reason=settings.yaml was never read",
                cases.len()
            );
            skipped.push(name);
        }
    }
    // Interleave commands so even slow readers share their variations across workers.
    let mut probes = Vec::new();
    for text in &cases {
        for &name in &readers {
            probes.push((name, "settings.yaml", text.as_str()));
        }
    }
    for file in [
        "work/tasks.yaml",
        "work/sources.yaml",
        "work/connectors.yaml",
        "work/team.yaml",
    ] {
        for &(name, _) in &forms {
            probes.push((name.as_str(), file, "synthetic_unknown: 1"));
        }
    }
    let missed = super::parallel(&homes, &probes, |h, &(name, file, text)| {
        probe(h, name, &commands[name], file, text).0
    });
    let total = total + missed.len();
    assert_eq!(total, 5 * commands.len() + cases.len() * readers.len());
    writeln!(
        std::io::stderr(),
        "CENSUS probes={total} setup={setup:?} discovery={:?} variations_and_work={:?}",
        discovery - setup,
        start.elapsed() - discovery
    )
    .unwrap();
    for ((name, _, _), failed) in probes.into_iter().zip(missed) {
        if failed {
            *failures.entry(name).or_default() += 1;
        }
    }
    println!(
        "CENSUS commands={} readers={} skipped={} variations={} missed={}",
        commands.len(),
        readers.len(),
        skipped.len(),
        cases.len(),
        failures.values().sum::<usize>()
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
