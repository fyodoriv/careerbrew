//! The S15 census uses real argv from the step tests and the shipping binary.
mod common;
#[path = "python_need/home.rs"]
mod home;
#[path = "python_need/seeded.rs"]
mod seeded;
#[path = "python_need/settings.rs"]
mod settings;
#[path = "python_need/used.rs"]
mod used;
#[path = "python_need/writers.rs"]
mod writers;

use careerbrew_cli::{args, registry::Registry};
use careerbrew_web::server::{Owner, ROUTES};
use proc_macro2::{Delimiter, TokenStream, TokenTree};
use std::collections::BTreeMap;
use std::fs;
use std::process::Command;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{Expr, Lit, Token};

type Cases = BTreeMap<String, Vec<String>>;

// The step tests use slices and vec! with both borrowed and owned
// strings. Bind their per-test paths and variables to a synthetic value.
fn word(expr: &Expr) -> String {
    match expr {
        Expr::Lit(syn::ExprLit {
            lit: Lit::Str(s), ..
        }) => s.value(),
        Expr::MethodCall(call) if call.method == "into" || call.method == "to_owned" => {
            word(&call.receiver)
        }
        _ => "sample".to_owned(),
    }
}

fn rank(words: &[String]) -> (usize, usize) {
    (
        words
            .iter()
            .filter(|w| w.as_str() == "sample" || w.trim().is_empty())
            .count(),
        words.len(),
    )
}

fn consider(words: Vec<String>, reg: &Registry, cases: &mut Cases) {
    if words.iter().any(|w| {
        w.contains("..") || w.starts_with(['/', '~']) || w.contains("://") || w.contains('\0')
    }) {
        return;
    }
    for n in (1..=words.len().min(3)).rev() {
        let name = words[..n].join(".");
        if let Some(best) = cases.get_mut(&name) {
            if name == "plugin.new" && !words.iter().any(|s| s == "--no-prompt") {
                return;
            }
            if words[..n].iter().all(|word| !word.contains('.'))
                && (best.is_empty() || rank(&words) < rank(best))
                && args::parse(reg, &name, &words[n..]).is_some()
            {
                *best = words;
            }
            break;
        }
    }
}

// Walk token groups instead of matching source text. This skips comments
// and handles both raw and escaped Rust strings.
fn collect(tokens: TokenStream, reg: &Registry, cases: &mut Cases) {
    for token in tokens {
        let TokenTree::Group(group) = token else {
            continue;
        };
        if group.delimiter() == Delimiter::Bracket {
            if let Ok(values) =
                Punctuated::<Expr, Token![,]>::parse_terminated.parse2(group.stream())
            {
                consider(values.iter().map(word).collect(), reg, cases);
            }
        }
        collect(group.stream(), reg, cases);
    }
}

fn commands() -> Cases {
    let reg = Registry::load().unwrap();
    let mut cases: Cases = common::routes()
        .into_iter()
        .filter(|(_, route)| route == "native")
        .map(|(name, _)| (name, vec![]))
        .collect();
    let repo = common::repo();
    let files = Command::new("git")
        .current_dir(&repo)
        .args(["ls-files", "--", "crates/cbcli/tests/step_*.rs"])
        .output()
        .unwrap();
    assert!(files.status.success());
    for path in String::from_utf8(files.stdout).unwrap().lines() {
        collect(
            fs::read_to_string(repo.join(path))
                .unwrap()
                .parse()
                .unwrap(),
            &reg,
            &mut cases,
        );
    }
    // These bare routes come from the parity loop, not from literal argv.
    for name in careerbrew_cli::routed::COMMANDS {
        if let Some(words) = cases.get_mut(*name) {
            *words = common::argv(name).into_iter().map(String::from).collect();
        }
    }
    // cli.rs exercises actions. step_rust04::scan pushes each file
    // separately. In step_rust15 /synth-missing names a step, not a path.
    for (name, args) in [
        ("actions", &["actions"][..]),
        // study_coach.rs exercises these through a shared command helper.
        ("study.next", &["study", "next", "--json"]),
        (
            "study.answer",
            &[
                "study",
                "answer",
                "s1",
                "--correct",
                "yes",
                "--confidence",
                "3",
                "--json",
            ],
        ),
        ("study.stats", &["study", "stats", "--json"]),
        // The start itself, not a saved run page or an unknown id.
        ("open", &["open"]),
        ("notify.open", &["notify", "open"]),
        // The census pings the port it chose.
        ("serve", &["serve"]),
        ("privacy.scan", &["privacy", "scan", "--file", "sample"]),
        // A new short step fixture must not make the census run a solution.
        ("exercises.check", &["exercises", "check"]),
        (
            "exercises.submit",
            &["exercises", "submit", "two-sum", "no-such-answer.py"],
        ),
        // The `watcher` row measures a whole cycle. This row asks for status,
        // also when a step test runs `day watch once`.
        ("day.watch", &["day", "watch", "status"]),
        // The sign-in itself waits for a person in the browser (#414).
        (
            "jobs.levels-sign-in",
            &["jobs", "levels-sign-in", "--revoke"],
        ),
        (
            "day.question.add",
            &["day", "question", "add", "/synth-missing", "q"],
        ),
    ] {
        if let Some(words) = cases.get_mut(name) {
            *words = args.iter().map(|s| s.to_string()).collect();
        }
    }
    assert!(!cases.is_empty(), "no native routes");
    for (name, words) in &cases {
        assert!(!words.is_empty(), "missing step argv for {name}");
        if name != "actions" {
            assert_eq!(
                careerbrew_cli::command_name(words),
                Some(name.as_str()),
                "invalid step argv for {name}"
            );
        }
    }
    cases
}

const TABLE: &str = "config/python-need.csv";

fn row(table: &mut String, command: &str, home: &str, reason: &str) -> usize {
    let needs = matches!(reason, "exit-64" | "python-exec" | "forwarded");
    let result = if needs { "python" } else { "native" };
    // Domain errors (for example, an absent record) are still native.
    // Their exit status can differ between platforms and installations.
    let reason = match reason {
        "ok" | "exit-2" | "native-error" => "handled",
        other => other,
    };
    table.push_str(&format!("{command},{home},{result},{reason}\n"));
    usize::from(needs)
}

/// `day watch on`, then the loop's first turn: the loop runs on after the
/// command returns, so its Python starts are read once that turn ended.
/// The loop counts as native only after a whole cycle of its own, and is
/// turned off before the next home.
fn watcher(h: &common::Home, kind: &str) -> &'static str {
    let status = || {
        let mut cmd = Command::new(common::BIN);
        common::base(&mut cmd, h);
        let out = cmd.args(["day", "watch", "status"]).output().unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    let cycle = |text: &str| {
        text.lines()
            .find(|l| l.starts_with("last cycle: 2"))
            .map(str::to_owned)
    };
    let before = cycle(&status());
    let on = ["day", "watch", "on", "--interval", "1"];
    let reason = home::run(h, Command::new(common::BIN).args(on), "watcher", kind);
    if reason != "ok" && reason != "python-exec" {
        return reason;
    }
    let marker = std::path::Path::new(&h.path).join("attempt");
    let mut python = reason == "python-exec";
    let mut ran = false;
    for _ in 0..300 {
        let now = cycle(&status());
        ran = now.is_some() && now != before;
        python |= marker.exists();
        if python || ran {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    turn_off(h);
    let _ = fs::remove_file(marker);
    assert!(python || ran, "{kind}: the watcher ran no cycle in 30 s");
    if python {
        "python-exec"
    } else {
        "ok"
    }
}

/// `day watch off` without its signal, which needs Python: save the state
/// and wait for the loop to free its lock. No process id is signalled.
fn turn_off(h: &common::Home) {
    let day = h.data.join("day");
    {
        let state = fs::File::options()
            .append(true)
            .create(true)
            .open(day.join("watch.state.lock"))
            .unwrap();
        state.lock().unwrap();
        fs::write(day.join("watch.json"), r#"{"state": "off"}"#).unwrap();
    }
    let lock = fs::File::open(day.join("watch.lock")).unwrap();
    for _ in 0..600 {
        if lock.try_lock().is_ok() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("the watcher did not stop");
}

/// Give each part its own snapshot, interpreter traps and output buffer.
/// Join in input order. A worker panic or a missing result fails the census.
fn parallel<T: Sync, R: Send>(
    homes: &[common::Home],
    cases: &[T],
    run: impl Fn(&common::Home, &T) -> R + Sync,
) -> Vec<R> {
    let size = cases.len().div_ceil(homes.len()).max(1);
    let run = &run;
    std::thread::scope(|scope| {
        let parts: Vec<_> = homes
            .iter()
            .zip(cases.chunks(size))
            .map(|(h, part)| {
                scope.spawn(move || {
                    let result: Vec<_> = part.iter().map(|case| run(h, case)).collect();
                    writers::stop_writers(&h.data);
                    result
                })
            })
            .collect();
        let mut results = Vec::with_capacity(cases.len());
        for part in parts {
            results.extend(part.join().unwrap());
        }
        assert_eq!(results.len(), cases.len());
        results
    })
}

/// The rows of one home, without the header.
fn measure(cases: &Cases, kind: &str) -> String {
    let mut table = String::new();
    // The seed and used records embed absolute paths. Build each snapshot
    // at its own location. The watcher checks still run once per kind.
    let workers = if matches!(kind, "plugin" | "seeded" | "used") {
        2
    } else {
        1
    };
    let homes: Vec<_> = (0..workers)
        .map(|_| {
            let mut h = home::snapshot(kind == "plugin");
            match kind {
                "used" => used::fill(&h),
                "seeded" => seeded::fill(&mut h),
                _ => {}
            }
            h
        })
        .collect();
    let h = &homes[0];
    if kind == "seeded" {
        // The seed itself ran a cycle before connecting Slack. Check
        // the completed home too, independently of the loop below.
        writers::restore(h);
        let mut once = Command::new(common::BIN);
        once.args(["day", "watch", "once"]);
        assert_eq!(
            home::run(h, &mut once, "day.watch", kind),
            "ok",
            "seeded watch once"
        );
    }
    let mut cli = 0;
    let mut usage = Vec::new();
    let mut errors = Vec::new();
    let commands: Vec<_> = cases.iter().collect();
    let reasons = parallel(&homes, &commands, |home, &(name, words)| {
        writers::restore(home);
        let reason = home::run(home, Command::new(common::BIN).args(words), name, kind);
        if kind == "used" && name == "cards.publish" {
            assert_eq!(reason, "ok", "publish the used home's empty batch");
            let deck = home.home.join("public-cards");
            assert!(
                deck.is_dir() && !deck.join("census-empty.yaml").exists(),
                "publish must remove the empty topic from the scratch deck"
            );
        }
        reason
    });
    for ((name, words), reason) in commands.into_iter().zip(reasons) {
        // A refusal would count as native too: these must start (#1952).
        if matches!(name.as_str(), "open" | "notify.open" | "serve")
            || (kind == "seeded" && name == "start")
        {
            assert_eq!(reason, "ok", "{name} must start natively in {kind}");
        }
        if kind == "seeded" && name == "cards.explain-queue" {
            // The seeded deck is valid. A native error is also a regression.
            assert_eq!(
                reason, "ok",
                "seeded cards explain-queue must succeed in Rust"
            );
        }
        match reason {
            "exit-2" => usage.push(name.as_str()),
            "native-error" => errors.push(name.as_str()),
            _ => {}
        }
        let needs = row(&mut table, name, kind, reason);
        if needs == 1 {
            println!("{kind} needs Python: {name} {words:?}");
        }
        cli += needs;
    }
    let mut web = 0;
    for route in ROUTES {
        let command = format!(
            "{} {}{}",
            route.method,
            route.path,
            if route.prefix { "*" } else { "" }
        );
        let reason = match route.owner {
            Owner::Python(_) => "forwarded",
            Owner::Ported(_) => "ported",
            Owner::Native => "native-route",
        };
        web += row(&mut table, &command, kind, reason);
    }
    // The day.watch row asks for status. Starting the separate
    // loop is the operation in us-23-day-watch.sh.
    writers::restore(h);
    let reason = watcher(h, kind);
    if kind == "seeded" {
        assert_eq!(
            reason, "ok",
            "the seeded watcher must complete a native cycle"
        );
    }
    let reason = if kind == "plugin" && reason == "ok" {
        // The row stays native only if a saved goal needs no Python too.
        writers::restore(h);
        fs::write(
            h.data.join("goals.yaml"),
            "queue:\n- {id: g, kind: interview, title: Synthetic loop}\n",
        )
        .unwrap();
        watcher(h, kind)
    } else {
        reason
    };
    if reason == "exit-2" {
        usage.push("watcher");
    }
    println!("{kind} exit 2 ({}): {}", usage.len(), usage.join(", "));
    println!(
        "{kind} native errors ({}): {}",
        errors.len(),
        errors.join(", ")
    );
    let watcher = row(&mut table, "watcher", kind, reason);
    println!(
        "{kind}: {cli}/{} CLI + {web}/{} web + {watcher} watcher = {} need Python",
        cases.len(),
        ROUTES.len(),
        cli + web + watcher
    );
    table
}

type Rows<'a> = BTreeMap<(&'a str, &'a str), bool>;

fn rows(table: &str) -> Result<Rows<'_>, String> {
    let mut out = Rows::new();
    for line in table
        .strip_prefix(HEADER)
        .ok_or("invalid census header")?
        .lines()
    {
        let fields: Vec<_> = line.split(',').collect();
        let [command, home, result, reason] = fields.as_slice() else {
            return Err("invalid census row".into());
        };
        if command.is_empty()
            || home.is_empty()
            || reason.is_empty()
            || !matches!(*result, "native" | "python")
        {
            return Err("invalid census row".into());
        }
        if out.insert((*command, *home), *result == "python").is_some() {
            return Err(format!("duplicate row for {command} in {home}"));
        }
    }
    Ok(out)
}

enum Baseline {
    Checkout,
    History,
}

fn check(previous: &str, current: &str, baseline: Baseline) -> Result<Vec<String>, String> {
    let old = rows(previous)?;
    let new = rows(current)?;
    let mut notices = Vec::new();
    let mut errors = Vec::new();
    for (&(command, home), &needs) in &new {
        match old.get(&(command, home)) {
            None if matches!(baseline, Baseline::Checkout) => {
                errors.push(format!("missing row for {command} in {home}"))
            }
            None | Some(false) if needs => {
                errors.push(format!("new Python dependency: {command} in {home}"))
            }
            Some(true) if !needs => notices.push(format!(
                "improved: {command} in {home}, run cargo xtask python-need --write"
            )),
            _ => {}
        }
    }
    if matches!(baseline, Baseline::Checkout) {
        for &(command, home) in old.keys() {
            if !new.contains_key(&(command, home)) {
                errors.push(format!("unmeasured row for {command} in {home}"));
            }
        }
    }
    if errors.is_empty() {
        Ok(notices)
    } else {
        Err(errors.join("\n"))
    }
}

const SERVER: &str = "crates/web/src/server.rs";

/// Rows of a home the base table does not measure yet. Its first count is
/// the baseline; later changes may only lower it. An empty table adds none.
fn first_count(previous: &str, current: &str) -> Result<String, String> {
    let listed = rows(previous)?;
    let known: std::collections::BTreeSet<_> = listed.keys().map(|&(_, home)| home).collect();
    let mut first = String::new();
    for line in current
        .strip_prefix(HEADER)
        .ok_or("invalid census header")?
        .lines()
    {
        let home = line.split(',').nth(1).ok_or("invalid census row")?;
        if !known.is_empty() && !known.contains(home) {
            first.push_str(line);
            first.push('\n');
        }
    }
    Ok(first)
}

/// Rows for web routes that the base already sends to Python but does not
/// list. Two PRs that merge together can leave main in this state, and the
/// next PR must be able to add the rows. A route that is new, or that the
/// base serves natively, gets no row here and still fails.
fn late_rows(previous: &str, current: &str, server: &str) -> Result<String, String> {
    let listed = rows(previous)?;
    let mut late = String::new();
    for (&(command, home), &needs) in &rows(current)? {
        let Some((method, path)) = command.split_once(' ') else {
            continue;
        };
        let (path, kind) = match path.strip_suffix('*') {
            Some(path) => (path, "_prefix"),
            None => (path, ""),
        };
        let route = format!("{}{kind}(\"{path}\", Python(", method.to_lowercase());
        if needs
            && !listed.contains_key(&(command, home))
            && server.lines().any(|line| line.trim().starts_with(&route))
        {
            row(&mut late, command, home, "forwarded");
        }
    }
    Ok(late)
}

fn check_base(current: &str) {
    // A PR cannot raise the limit by editing its own table. The hosted
    // checkout has full history. The first census has no table on main.
    if std::env::var("GITHUB_BASE_REF").is_ok_and(|s| !s.is_empty()) {
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .current_dir(common::repo())
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "cannot read census base");
            String::from_utf8(out.stdout).unwrap()
        };
        let base = git(&["merge-base", "HEAD", "origin/main"]);
        if !git(&["ls-tree", "--name-only", base.trim(), "--", TABLE]).is_empty() {
            let mut previous = git(&["show", &format!("{}:{TABLE}", base.trim())]);
            let server = git(&["show", &format!("{}:{SERVER}", base.trim())]);
            let late = late_rows(&previous, current, &server).unwrap();
            previous.push_str(&late);
            previous.push_str(&first_count(&previous, current).unwrap());
            check(&previous, current, Baseline::History).unwrap();
        }
    }
}

fn refresh(path: &std::path::Path, current: &str) -> Result<(), String> {
    match fs::read_to_string(path) {
        Ok(mut previous) => {
            previous.push_str(&first_count(&previous, current)?);
            check(&previous, current, Baseline::History)?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.to_string()),
    }
    fs::write(path, current).map_err(|e| e.to_string())
}

/// The home of the #2168 census: `init` and one task in hand-written YAML.
/// `unknown` adds a file that no command reads to each folder. `real` adds
/// the files that other features write in daily use.
fn unread_home(extra: &str) -> common::Home {
    let h = home::snapshot(false);
    let put = |rel: &str, text: &str| {
        let path = h.data.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    put(
        "work/tasks.yaml",
        "tasks:\n  - {id: t1, title: Synthetic, project: alpha, effort_hours: 1, impact: 4, urgency: 3}\n",
    );
    if extra == "unknown" {
        for folder in [
            "",
            "day/",
            "work/",
            "logs/",
            "jobs/",
            "out/",
            "out/reports/",
            "prep/",
            "tutor/",
            "teach/",
            "career/",
            "changes/",
        ] {
            put(&format!("{folder}zz-unknown.txt"), "x\n");
        }
    }
    if extra == "real" {
        for words in [
            &["cards", "add", "q", "a"][..],
            &["approvals", "request", "Synthetic"],
            &["prep", "story", "Synthetic"],
            &["jobs", "log", "Acme", "target", "applied"],
            &["jobs", "search-start"],
            &["jobs", "hours", "2"],
            &["teach", "feedback", "Synthetic"],
            &["work", "standup"],
            &["metrics", "weekly"],
            &["metrics", "time-saved"],
        ] {
            let name = words[..2].join(".");
            home::run(&h, Command::new(common::BIN).args(words), &name, "init");
        }
        put("out/standup.html", "<p>synthetic</p>\n");
        // A writer that fails must not leave its file untested.
        for rel in [
            "tutor/decks/mine.yaml",
            "approvals.json",
            "prep/stories.yaml",
            "jobs/applications.jsonl",
            "jobs/search.json",
            "jobs/search-hours.jsonl",
            "teach/feedback.jsonl",
            "review.jsonl",
            "metrics-share.json",
            "out/time-saved.json",
        ] {
            assert!(h.data.join(rel).is_file(), "no writer made {rel}");
        }
    }
    common::keep(&h);
    h
}

/// A file that a command does not read never sends it to Python (#2168).
#[test]
fn a_file_that_no_command_reads_sends_no_command_to_python() {
    let cases = commands();
    // These start a web app or take minutes. None of them walks the folder.
    let skipped = ["checkup", "exercises.check", "notify.open", "open", "serve"];
    let needs_python = |extra: &str| -> Vec<String> {
        let h = unread_home(extra);
        cases
            .iter()
            .filter(|(name, _)| !skipped.contains(&name.as_str()))
            .filter(|(name, words)| {
                writers::restore(&h);
                let reason = home::run(&h, Command::new(common::BIN).args(*words), name, "init");
                matches!(reason, "exit-64" | "python-exec")
            })
            .map(|(name, _)| name.clone())
            .collect()
    };
    let (plain, unknown, real) = std::thread::scope(|scope| {
        let plain = scope.spawn(|| needs_python(""));
        let unknown = scope.spawn(|| needs_python("unknown"));
        let real = scope.spawn(|| needs_python("real"));
        (
            plain.join().unwrap(),
            unknown.join().unwrap(),
            real.join().unwrap(),
        )
    });
    // The comparison below cannot see a command that already needs Python
    // with one task, so name the ones that it leaves out.
    eprintln!("left out: {skipped:?} and, with one task, {plain:?}");
    // One task in hand-written YAML, next to the `mail.yaml` of `init`.
    for name in [
        "checklist",
        "day.next",
        "day.plan",
        "day.pm-grade",
        "work.done",
        "work.impact",
        "work.priority.set",
        "work.priority.show",
        "work.task",
        "work.task-set",
    ] {
        assert!(
            !plain.iter().any(|n| n == name),
            "{name} needs Python with one task"
        );
    }
    for (label, list) in [("unknown", unknown), ("real", real)] {
        let new: Vec<&str> = list
            .iter()
            .filter(|n| !plain.contains(n))
            .map(String::as_str)
            .collect();
        assert!(
            new.is_empty(),
            "{label} files send these to Python: {new:?}"
        );
    }
}

/// A detached child keeps writing into a home after its command returned
/// (#1946). `restore` must stop it first.
#[cfg(target_os = "linux")]
#[test]
fn a_leftover_writer_is_stopped() {
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("records");
    fs::create_dir(&data).unwrap();
    let mut writer = Command::new("/bin/sh")
        .args(["-c", r#"while :; do : > "$CAREERBREW_HOME/late"; done"#])
        .env("CAREERBREW_HOME", &data)
        .process_group(0)
        .spawn()
        .unwrap();
    let late = data.join("late");
    for _ in 0..500 {
        if late.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(late.exists(), "the writer did not start");
    writers::stop_writers(&data);
    assert_eq!(writer.wait().unwrap().signal(), Some(libc::SIGKILL));
    fs::remove_dir_all(&data).unwrap();
}

const HOMES: [&str; 5] = ["init", "plugin", "tty", "used", "seeded"];

fn writing() -> bool {
    std::env::var("CAREERBREW_WRITE_PYTHON_NEED").as_deref() == Ok("1")
}

/// The header and the rows of one home.
fn home_table(table: &str, kind: &str) -> String {
    let mut out = HEADER.to_owned();
    for line in table
        .lines()
        .skip(1)
        .filter(|line| line.split(',').nth(1) == Some(kind))
    {
        out.push_str(line);
        out.push('\n');
    }
    out
}

// One test for each home: nextest spreads them over the two CLI shares.
fn census(kind: &str) {
    if writing() {
        return; // `census_write` measures every home.
    }
    let start = std::time::Instant::now();
    let cases = commands();
    let current = format!("{HEADER}{}", measure(&cases, kind));
    println!(
        "{} commands in the {kind} home in {:.1}s",
        cases.len(),
        start.elapsed().as_secs_f64()
    );
    check_base(&current);
    let expected = fs::read_to_string(common::repo().join(TABLE)).unwrap();
    match check(&home_table(&expected, kind), &current, Baseline::Checkout) {
        Ok(notices) => notices.iter().for_each(|notice| println!("{notice}")),
        Err(errors) => panic!("{errors}\nmeasured rows:\n{current}"),
    }
}

#[test]
fn census_init() {
    census("init");
}

#[test]
#[cfg(target_os = "linux")]
fn census_settings() {
    settings::check(commands());
}

#[test]
fn census_plugin() {
    census("plugin");
}

#[test]
fn census_tty() {
    census("tty");
}

#[test]
fn census_used() {
    census("used");
}

#[test]
fn census_seeded() {
    census("seeded");
}

/// `cargo xtask python-need --write`: the whole table in one run.
#[test]
fn census_write() {
    if !writing() {
        return;
    }
    assert!(
        std::env::var_os("GITHUB_ACTIONS").is_none(),
        "CI must check the committed table"
    );
    let cases = commands();
    let mut current = HEADER.to_owned();
    for kind in HOMES {
        current.push_str(&measure(&cases, kind));
    }
    check_base(&current);
    refresh(&common::repo().join(TABLE), &current).unwrap();
}

/// A row of a home that no test measures would stay unchecked.
#[test]
fn the_table_lists_the_measured_homes_and_no_other() {
    let table = fs::read_to_string(common::repo().join(TABLE)).unwrap();
    let listed: std::collections::BTreeSet<_> = rows(&table)
        .unwrap()
        .keys()
        .map(|&(_, home)| home)
        .collect();
    assert_eq!(listed, std::collections::BTreeSet::from(HOMES));
}

const HEADER: &str = "command,home,result,reason\n";

#[test]
fn improvement_passes_with_a_refresh_notice() {
    let before = format!("{HEADER}init,init,python,exit-64\n");
    let after = format!("{HEADER}init,init,native,handled\n");
    assert_eq!(
        check(&before, &after, Baseline::Checkout).unwrap(),
        ["improved: init in init, run cargo xtask python-need --write"]
    );
}

#[test]
fn new_refusal_fails() {
    let before = format!("{HEADER}init,init,native,handled\n");
    let after = format!("{HEADER}init,init,python,python-exec\n");
    assert!(check(&before, &after, Baseline::Checkout)
        .unwrap_err()
        .contains("init"));
}

#[test]
fn missing_coverage_fails_in_both_directions() {
    let table = format!("{HEADER}init,plugin,native,handled\n");
    assert!(check(&table, HEADER, Baseline::Checkout).is_err());
    assert!(check(HEADER, &table, Baseline::Checkout).is_err());
    assert!(check(
        &table,
        &format!("{table}init,plugin,native,handled\n"),
        Baseline::Checkout
    )
    .is_err());
}

#[test]
fn history_and_refresh_allow_only_native_additions_and_removals() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("table.csv");
    let native = format!("{HEADER}init,init,native,handled\n");
    let python = format!("{HEADER}init,init,python,exit-64\n");
    for (old, new, allowed) in [
        (HEADER, native.as_str(), true),
        (HEADER, python.as_str(), false),
        (native.as_str(), HEADER, true),
        (python.as_str(), HEADER, true),
        (native.as_str(), python.as_str(), false),
    ] {
        assert_eq!(check(old, new, Baseline::History).is_ok(), allowed);
        fs::write(&path, old).unwrap();
        assert_eq!(refresh(&path, new).is_ok(), allowed);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            if allowed { new } else { old }
        );
    }
}

#[test]
fn only_a_route_the_base_sends_to_python_can_be_listed_late() {
    let server = concat!(
        "    get(\"/api/late\", Python(\"rust-19\")),\n",
        "    post_prefix(\"/api/late/\", Python(\"rust-19\")),\n",
        "    get(\"/api/ported\", Ported(\"rust-19\")),\n",
        "    get(\"/api/listed\", Python(\"rust-19\")),\n",
        "    // get(\"/api/comment\", Python(\"rust-19\")),\n",
    );
    let before = format!("{HEADER}GET /api/listed,init,native,ported\n");
    for (command, allowed) in [
        ("GET /api/late", true),
        ("POST /api/late/*", true),
        ("POST /api/late", false),
        ("GET /api/late/*", false),
        ("GET /api/ported", false),
        ("GET /api/listed", false),
        ("GET /api/comment", false),
        ("GET /api/new", false),
        ("jobs.new", false),
    ] {
        let after = format!("{HEADER}{command},init,python,forwarded\n");
        let late = late_rows(&before, &after, server).unwrap();
        let base = format!("{before}{late}");
        assert_eq!(
            check(&base, &after, Baseline::History).is_ok(),
            allowed,
            "{command}"
        );
    }
}

#[test]
fn planted_refusal_fails_even_if_another_disappears() {
    let mut baseline = HEADER.to_owned();
    row(&mut baseline, "actions", "init", "ok");
    row(&mut baseline, "init", "init", "exit-64");
    let mut planted = HEADER.to_owned();
    let h = home::snapshot(false);
    let refusal = home::run(
        &h,
        Command::new("/bin/sh").args(["-c", "exit 64"]),
        "actions",
        "init",
    );
    row(&mut planted, "actions", "init", refusal);
    row(&mut planted, "init", "init", "ok");
    assert!(check(&baseline, &planted, Baseline::Checkout)
        .unwrap_err()
        .contains("actions"));
}

#[test]
fn successful_parent_cannot_hide_python() {
    let h = home::snapshot(false);
    for script in [
        "python3; exit 0",
        r#""$CAREERBREW_NATIVE_PYTHON" || exit 0"#,
    ] {
        let mut cmd = Command::new("/bin/sh");
        let reason = home::run(&h, cmd.args(["-c", script]), "actions", "init");
        assert_eq!(reason, "python-exec");
        assert_eq!(row(&mut String::new(), "actions", "init", reason), 1);
    }
}

#[test]
fn the_census_never_executes_a_catalog_solution_or_review() {
    let h = home::snapshot(false);
    for (name, script, want) in [
        (
            "exercises.check",
            "exec python3 -I -c 'pass'",
            "python-exec",
        ),
        (
            "exercises.submit",
            "python3 -I -m ruff; exit 0",
            "python-exec",
        ),
        (
            "exercises.check",
            "python3 -m careerbrew; exit 0",
            "python-exec",
        ),
        ("actions", "python3 -I -c 'pass'; exit 0", "python-exec"),
    ] {
        let mut cmd = Command::new("/bin/sh");
        let reason = home::run(&h, cmd.args(["-c", script]), name, "init");
        assert_eq!(reason, want, "{name}: {script}");
    }
}

#[test]
fn only_a_new_home_takes_a_first_count() {
    let before = format!("{HEADER}init,init,native,handled\n");
    let after = format!("{before}init,used,python,exit-64\n");
    let first = first_count(&before, &after).unwrap();
    assert_eq!(first, "init,used,python,exit-64\n");
    assert!(check(&format!("{before}{first}"), &after, Baseline::History).is_ok());
    // A home the base already measures keeps its limit.
    let worse = format!("{HEADER}init,init,python,exit-64\n");
    assert_eq!(first_count(&before, &worse).unwrap(), "");
    assert_eq!(first_count(HEADER, &after).unwrap(), "");
}

/// A shorter list would hide the hand-overs it stopped measuring.
#[test]
fn the_used_home_keeps_its_kinds_of_data() {
    let files = used::files();
    let listed: Vec<&str> = include_str!("python_need/used-files.txt").lines().collect();
    let held: Vec<&str> = files.keys().map(String::as_str).collect();
    assert_eq!(held, listed, "used.json and used-files.txt differ");
    for (rel, text) in &files {
        assert!(!text.is_empty() || rel.ends_with(".lock"), "{rel}");
    }
    assert!(files["work/sessions.json"].contains("\"resource\": \"file:sample\""));
}
