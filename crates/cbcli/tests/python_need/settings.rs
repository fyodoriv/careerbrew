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
    h
}

fn probe(h: &common::Home, name: &str, words: &[String], file: &str, text: &str) -> (bool, bool) {
    writers::restore(h);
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
    if name == "serve" && !matches!(result, "exit-64" | "python-exec") {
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
    (matches!(result, "exit-64" | "python-exec"), read)
}

pub(super) fn check(mut commands: Cases) {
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
    let unknown = super::parallel(&homes, &forms, |h, &(name, words)| {
        probe(h, name, words, "settings.yaml", "synthetic_unknown: 1")
    });
    let mut readers = Vec::new();
    let mut skipped = Vec::new();
    let mut failures = std::collections::BTreeMap::<&str, Vec<&str>>::new();
    let unknown_count = unknown.len();
    for (&(name, _), (failed, read)) in forms.iter().zip(unknown) {
        if failed {
            failures.entry(name).or_default().push("synthetic_unknown");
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
            probes.push((name, "settings.yaml", text.as_str(), text.as_str()));
        }
    }
    for file in [
        "work/tasks.yaml",
        "work/sources.yaml",
        "work/connectors.yaml",
        "work/team.yaml",
    ] {
        for &(name, _) in &forms {
            probes.push((name.as_str(), file, "synthetic_unknown: 1", file));
        }
    }
    let sample: Vec<_> = (0..500).map(|i| probes[i * probes.len() / 500]).collect();
    println!("BENCH readers={} skipped={} commands={} variations={} total={} sample={} fake_web={} serve={}", readers.len(),skipped.len(),commands.len(), cases.len(),unknown_count+probes.len(),sample.len(),sample.iter().filter(|s|matches!(s.0,"open"|"notify.open")).count(),sample.iter().filter(|s|s.0=="serve").count());
    let mut reference = None;
    for shm in [false, true] {
        for workers in [1, 4] {
            let mut homes: Vec<_> = (0..workers).map(|_| empty_home()).collect();
            // Keep executable traps outside noexec tmpfs. Only live and snap move.
            let mut dirs = Vec::new();
            for h in &mut homes {
                if shm {
                    let dir = tempfile::tempdir_in("/dev/shm").unwrap();
                    common::copy_tree(&h._dir.path().join("snap"), &dir.path().join("snap"));
                    let live = dir.path().join("live");
                    fs::create_dir(&live).unwrap();
                    h.home = live.join("home");
                    h.data = live.join("records");
                    h.key = h.home.join("key").display().to_string();
                    h.env.push(("TMPDIR".into(), "/dev/shm".into()));
                    dirs.push(dir);
                }
                let (_, read) = probe(
                    h,
                    "day.plan",
                    &commands["day.plan"],
                    "settings.yaml",
                    "synthetic_unknown: 1",
                );
                assert!(read, "atime on shm={shm}");
            }
            let before = cpu();
            let start = std::time::Instant::now();
            let got = super::parallel(&homes, &sample, |h, &(name, file, text, _)| {
                probe(h, name, &commands[name], file, text)
            });
            let wall = start.elapsed().as_secs_f64();
            let after = cpu();
            println!("BENCH shm={shm} workers={workers} probes={} wall={wall:.3} user={:.3} sys={:.3} misses={} reads={}",got.len(),after.0-before.0,after.1-before.1,got.iter().filter(|r|r.0).count(),got.iter().filter(|r|r.1).count());
            if let Some(old) = &reference {
                assert_eq!(old, &got);
            } else {
                reference = Some(got);
            }
        }
    }
}

fn cpu() -> (f64, f64) {
    let mut out = (0.0, 0.0);
    let seconds = |v: libc::timeval| v.tv_sec as f64 + v.tv_usec as f64 / 1e6;
    for who in [libc::RUSAGE_SELF, libc::RUSAGE_CHILDREN] {
        // SAFETY: getrusage fills an aligned rusage buffer on success.
        let usage = unsafe {
            let mut data = std::mem::MaybeUninit::<libc::rusage>::uninit();
            assert_eq!(libc::getrusage(who, data.as_mut_ptr()), 0);
            data.assume_init()
        };
        out.0 += seconds(usage.ru_utime);
        out.1 += seconds(usage.ru_stime);
    }
    out
}
