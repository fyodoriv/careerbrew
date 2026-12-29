//! Schedule the existing stories. A saved result records evidence only.
use crate::input_key;
use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Write},
    os::unix::process::ExitStatusExt,
    path::Path,
    process::{Command, ExitCode, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::Instant,
};

pub fn command(batch: bool) -> ExitCode {
    let result = if batch { schedule() } else { coverage() };
    result.unwrap_or_else(|e| {
        eprintln!("e2e: {e}");
        ExitCode::FAILURE
    })
}

fn coverage() -> io::Result<ExitCode> {
    let text = fs::read_to_string("docs/metrics.md")?;
    let mut seen = BTreeMap::new();
    let (mut passed, mut total) = (0, 0);
    for line in text.lines() {
        let Some((id, row)) = line.strip_prefix("| ").and_then(|s| s.split_once(" |")) else {
            continue;
        };
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let start = row
            .find("tests/e2e/us-")
            .ok_or_else(|| io::Error::other("missing story path"))?;
        let end = row[start..]
            .find(".sh")
            .ok_or_else(|| io::Error::other("invalid story path"))?;
        let file = &row[start..start + end + 3];
        if !file["tests/e2e/".len()..]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err(io::Error::other("invalid story path"));
        }
        let ok = *seen.entry(file).or_insert_with(|| {
            Command::new("bash")
                .arg(file)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        });
        total += 1;
        passed += usize::from(ok);
        let label = if ok { "ok  " } else { "FAIL" };
        println!("{label}  capability {id} ({file})");
    }
    if total == 0 {
        return Ok(ExitCode::FAILURE);
    }
    println!(
        "capability-coverage: ran {} distinct story file(s)",
        seen.len()
    );
    println!("capability-coverage: {passed}/{total}");
    Ok(if passed == total {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

struct Story {
    file: String,
    serial: bool,
    exclusive: bool,
    browser: bool,
    isolated: bool,
    weight: u64,
}

fn stories() -> io::Result<Vec<Story>> {
    let mut tests = Vec::new();
    if !Path::new("tests/e2e").is_dir() {
        return Ok(tests);
    }
    for entry in fs::read_dir("tests/e2e")? {
        let path = entry?.path();
        let file = path.to_string_lossy().into_owned();
        if !file.starts_with("tests/e2e/us-") || !file.ends_with(".sh") {
            continue;
        }
        let body = fs::read_to_string(path)?;
        let weight = body
            .lines()
            .filter_map(|s| s.strip_prefix("# e2e: weight: "))
            .find_map(|s| {
                let digits = s.split(char::is_whitespace).next()?;
                digits
                    .bytes()
                    .all(|b| b.is_ascii_digit())
                    .then(|| digits.parse().ok())
                    .flatten()
            })
            .unwrap_or(10);
        tests.push(Story {
            file,
            weight,
            browser: body.contains("npx playwright"),
            serial: body.lines().any(|s| s.starts_with("# e2e: serial")),
            exclusive: body.lines().any(|s| s.starts_with("# e2e: exclusive")),
            isolated: body.lines().any(|s| s.starts_with("browser_story")),
        });
    }
    tests.sort_by(|a, b| a.file.cmp(&b.file));
    Ok(tests)
}

fn shard(value: &str) -> Option<(usize, usize)> {
    let (i, n) = value.split_once('/')?;
    let number = |s: &str| -> Option<usize> {
        if s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        s.parse().ok()
    };
    let (i, n) = (number(i)?, number(n)?);
    (i <= n).then_some((i, n))
}

fn one(story: &Story, logs: &Path) -> io::Result<i32> {
    let started = Instant::now();
    let log = fs::File::create(logs.join(Path::new(&story.file).file_name().unwrap()))?;
    let status = Command::new("bash")
        .arg(&story.file)
        .env_remove("E2E_SHARD")
        .env_remove("CHECK_STEPS")
        .env_remove("RUST_TEST_GROUP")
        .env("E2E_LOGS", logs)
        .stdout(log.try_clone()?)
        .stderr(log)
        .status()?;
    let code = status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0));
    let label = if code == 0 { "ok" } else { "FAIL" };
    println!(
        "e2e: {label} {} ({} s)",
        story.file,
        started.elapsed().as_secs()
    );
    Ok(code)
}

fn schedule() -> io::Result<ExitCode> {
    let key = || {
        input_key::key(&input_key::Args {
            repo: ".".into(),
            pathspecs: vec![],
        })
    };
    let share = env::var("E2E_SHARD").unwrap_or_default();
    let before = if share.is_empty() { key() } else { None };
    let mut tests = stories()?;
    if tests.is_empty() {
        return Err(io::Error::other("no tests/e2e/us-*.sh yet"));
    }
    if !share.is_empty() {
        let Some((i, n)) = shard(&share) else {
            eprintln!("e2e: E2E_SHARD must be i/n with 1 <= i <= n (got: {share})");
            return Ok(ExitCode::from(2));
        };
        tests.sort_by_key(|s| std::cmp::Reverse(s.weight));
        let mut loads = vec![0u128; n.min(tests.len())];
        tests.retain(|s| {
            let (index, load) = loads
                .iter_mut()
                .enumerate()
                .min_by_key(|(_, v)| **v)
                .unwrap();
            *load += u128::from(s.weight);
            index + 1 == i
        });
        println!("e2e: share {i} of {n}: {} file(s)", tests.len());
    }
    for t in &tests {
        if t.browser && !t.isolated {
            return Err(io::Error::other(format!("{} runs Playwright without browser_story, so it would share a port and web/test-results with the others (fix: call browser_story after sourcing lib.sh)",t.file)));
        }
    }
    let logs = tempfile::tempdir()?;
    // Each entry is one turn of a worker. The exclusive stories are one turn.
    let (exclusive, mut rest): (Vec<_>, Vec<_>) = tests
        .iter()
        .filter(|s| !s.serial)
        .partition(|s| s.exclusive);
    rest.sort_by_key(|s| !s.browser);
    let mut parallel = Vec::new();
    if !exclusive.is_empty() {
        parallel.push(exclusive);
    }
    parallel.extend(rest.into_iter().map(|s| vec![s]));
    let jobs = env::var("E2E_JOBS")
        .ok()
        .filter(|s| !s.is_empty())
        .map_or_else(
            || Ok(thread::available_parallelism().map_or(4, usize::from)),
            |s| {
                s.parse::<usize>()
                    .map_err(|_| io::Error::other("invalid E2E_JOBS"))
            },
        )?;
    let next = AtomicUsize::new(0);
    let mut results = BTreeMap::new();
    let workers = if jobs == 0 {
        parallel.len()
    } else {
        jobs.min(parallel.len())
    };
    thread::scope(|scope| -> io::Result<()> {
        let mut handles = Vec::new();
        for _ in 0..workers {
            handles.push(scope.spawn(|| {
                let mut done = Vec::new();
                while let Some(turn) = parallel.get(next.fetch_add(1, Ordering::Relaxed)) {
                    for t in turn {
                        done.push((&t.file, one(t, logs.path())));
                    }
                }
                done
            }));
        }
        for h in handles {
            for (file, status) in h.join().expect("story worker") {
                results.insert(file, status?);
            }
        }
        Ok(())
    })?;
    for t in tests.iter().filter(|s| s.serial) {
        results.insert(&t.file, one(t, logs.path())?);
    }
    if let Some(hash) = before.filter(|old| key().as_ref() == Some(old)) {
        fs::create_dir_all(".metrics")?;
        let mut saved = tempfile::NamedTempFile::new_in(".metrics")?;
        let states: BTreeMap<_, _> = results
            .iter()
            .map(|(name, code)| (name, if *code == 0 { "ok" } else { "fail" }))
            .collect();
        writeln!(
            saved,
            "{}",
            serde_json::json!({"key":hash,"results":states})
        )?;
        saved.persist(".metrics/e2e-results.json")?;
    }
    let mut failed = vec![];
    for t in &tests {
        let code = results[&t.file];
        if code == 0 {
            continue;
        }
        failed.push(t.file.as_str());
        eprintln!("---- log of {}\nstory exit status: {code}", t.file);
        let mut log = fs::File::open(logs.path().join(Path::new(&t.file).file_name().unwrap()))?;
        io::copy(&mut log, &mut io::stderr())?;
    }
    if failed.is_empty() {
        println!("e2e: {} file(s) passed", tests.len());
        Ok(ExitCode::SUCCESS)
    } else {
        eprintln!(
            "e2e: {} of {} file(s) failed: {}",
            failed.len(),
            tests.len(),
            failed.join(" ")
        );
        Ok(ExitCode::FAILURE)
    }
}
