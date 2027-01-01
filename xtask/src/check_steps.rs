//! Opt-in gate orchestration. Keep native cache entries separate from shell runs.
use crate::input_key;
use serde_json::json;
use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    time::Instant,
};

fn inputs(name: &str) -> &'static [&'static str] {
    match name {
        "format" | "lint" | "types" | "registry" | "public-cards" | "card-code" | "exercises"
        | "e2e" => &[
            ":(exclude)TASKS.md",
            ":(exclude)RECURRING.md",
            ":(exclude)docs/learnings/",
        ],
        web if web.starts_with("web-") => inputs("format"),
        _ => &[],
    }
}

fn text(tool: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(tool)
        .args(args)
        .env_remove("CHECK_STEPS")
        .env_remove("RUST_TEST_GROUP")
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim_end().to_owned())
}

fn run(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .env_remove("CHECK_STEPS")
        .env_remove("RUST_TEST_GROUP")
        .status()
        .is_ok_and(|s| s.success())
}

fn check_result(result: io::Result<ExitCode>) -> bool {
    match result {
        Ok(code) => code == ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Error: {error:?}");
            false
        }
    }
}

fn env_is_one(key: &str) -> bool {
    env::var(key).as_deref() == Ok("1")
}

fn hash(spec: &[&str]) -> Option<String> {
    input_key::key(&input_key::Args {
        repo: ".".into(),
        pathspecs: spec.iter().map(OsString::from).collect(),
    })
}

struct Gate {
    requested: Vec<String>,
    seen: Vec<&'static str>,
    all: Option<String>,
    subset: Option<Option<String>>,
}

impl Gate {
    fn key(&mut self, name: &str) -> Option<String> {
        let all = self.all.as_ref()?;
        match name {
            "python-growth" | "crate-layers" | "unit-test-map" | "release-additions" | "format"
            | "lint" | "types" | "registry" | "unit" | "exercises" | "web-types" | "e2e"
            | "merges" | "leaks" | "rust-fmt" | "rust-clippy" | "rust-test" | "rust-inventory"
            | "gate-tests" | "evals" | "native-evals" => None,
            // Optional knowledge may be ignored by Git. Never reuse a pass
            // for it. Base citations also change age at local midnight.
            "sources" if env::var("CAREERBREW_EXTRA_KNOWLEDGE").as_deref() != Ok("0") => None,
            "sources" => Some(format!("{all}-base-{}", chrono::Local::now().date_naive())),
            "secrets" => Some(format!("{all}-{}", text("git", &["rev-parse", "HEAD"])?)),
            _ if inputs(name).is_empty() => Some(all.clone()),
            _ => self
                .subset
                .get_or_insert_with(|| hash(inputs(name)))
                .clone(),
        }
    }
    fn step(&mut self, name: &'static str, action: impl FnOnce() -> bool) -> io::Result<()> {
        if !self.requested.contains(&name.to_owned()) {
            return Ok(());
        }
        self.seen.push(name);
        let path = Path::new(".metrics/native-cache").join(name);
        let key = self.key(name);
        let hit = key
            .as_ref()
            .is_some_and(|k| fs::read_to_string(&path).is_ok_and(|s| s.trim_end() == k));
        let start = Instant::now();
        let ok = hit || action();
        let seconds = start.elapsed().as_secs();
        let ts = text("date", &["-u", "+%Y-%m-%dT%H:%M:%SZ"])
            .ok_or_else(|| io::Error::other("cannot read UTC time"))?;
        let mut event = json!({"ts":ts,"event":"check.step","name":name,"seconds":seconds,"ok":ok});
        if hit {
            event["cached"] = true.into();
            println!("check.sh: {name} cached (inputs unchanged)");
        }
        writeln!(
            fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(".metrics/events.jsonl")?,
            "{event}"
        )?;
        if !ok {
            return Err(io::Error::other(format!("step '{name}' failed")));
        }
        if let Some(k) = key.filter(|_| !hit) {
            fs::write(path, format!("{k}\n"))?
        }
        Ok(())
    }
    fn cmd(&mut self, name: &'static str, program: &str, args: &[&str]) -> io::Result<()> {
        self.step(name, || run(program, args))
    }
    fn execute(&mut self, fast: bool) -> io::Result<()> {
        self.step("docs", || {
            crate::check_docs_command(&["--repo".into(), ".".into()]) == ExitCode::SUCCESS
        })?;
        self.step("python-growth", || {
            crate::python_growth::command() == ExitCode::SUCCESS
        })?;
        self.step("unit-test-map", || {
            crate::check_unit_test_map::command() == ExitCode::SUCCESS
        })?;
        self.step("release-additions", || {
            crate::check_release_additions::command() == ExitCode::SUCCESS
        })?;
        self.step("activation-anchors", || {
            crate::activation_anchors::command(&[]) == ExitCode::SUCCESS
        })?;
        self.step("learnings", || {
            crate::learnings_table_command(&["--repo".into(), ".".into(), "--check".into()])
                == ExitCode::SUCCESS
        })?;
        self.step("leaks", || {
            crate::leak_check_command(&["--configured".into(), "--repo".into(), ".".into()])
                == ExitCode::SUCCESS
        })?;
        self.step("sources", || {
            check_result(careerbrew_xtask::sources::check())
        })?;
        self.step("handbook", || {
            careerbrew_xtask::handbook::command(&[]) == ExitCode::SUCCESS
        })?;
        self.step("ai-coverage", || {
            careerbrew_xtask::ai_coverage::command(Path::new(".")) == ExitCode::SUCCESS
        })?;
        self.step("stories", || {
            check_result(careerbrew_xtask::stories::check())
        })?;
        self.step("crate-layers", || {
            crate::crate_layers::command(&[]) == ExitCode::SUCCESS
        })?;
        if env::split_paths(&env::var_os("PATH").unwrap_or_default())
            .any(|d| d.join("gitleaks").is_file())
            && text("git", &["rev-parse", "-q", "--verify", "HEAD"]).is_some()
        {
            self.cmd(
                "secrets",
                "gitleaks",
                &[
                    "git",
                    "--no-banner",
                    "--redact",
                    "-l",
                    "warn",
                    "--log-opts=-20",
                ],
            )?;
        }
        self.step("tasks",||{
            if !Path::new("TASKS.md").exists(){return true}
            println!("TASKS.md found: tasks live in GitHub issues (label tasks.md). Move each task to an issue, then delete the file (AGENTS.md, Task Management)");
            false
        })?;
        self.step("merges", check_merges)?;
        if Path::new("package.json").is_file() {
            let pm = if Path::new("pnpm-lock.yaml").is_file() {
                "pnpm"
            } else {
                "npm"
            };
            self.cmd("lint", pm, &["run", "--if-present", "lint"])?;
            self.cmd("types", pm, &["run", "--if-present", "typecheck"])?;
            self.cmd("unit", pm, &["test"])?;
        }
        if Path::new("pyproject.toml").is_file() {
            self.cmd("format", "uv", &["run", "ruff", "format", "--check", "."])?;
            self.cmd("lint", "uv", &["run", "ruff", "check", "."])?;
            if self.requested.iter().any(|v| v == "types")
                && text("uv", &["run", "--quiet", "pyright", "--version"]).is_some()
            {
                self.cmd("types", "uv", &["run", "pyright"])?;
            }
        }
        // #304 removed the Python code; the workflows still ask for these names.
        if !Path::new("pyproject.toml").is_file() && Path::new("crates/cbcli/registry").is_dir() {
            let retired = careerbrew_xtask::project::python_retired(Path::new("."));
            for name in ["format", "lint", "types"] {
                self.step(name, || {
                    println!(
                        "{}",
                        if retired {
                            "retired: #304 removed the Python code"
                        } else {
                            "pyproject.toml is gone, but the Python code is not fully removed (xtask/src/project.rs)"
                        }
                    );
                    retired
                })?;
            }
        }
        // These two read no Python, so they stay when pyproject.toml goes (#2462).
        if Path::new("crates/cbcli/Cargo.toml").is_file()
            || Path::new("crates/cbcli/registry").is_dir()
        {
            self.cmd("registry", "cargo", &["xtask", "gen-registry", "--check"])?;
            self.cmd(
                "public-cards",
                "env",
                &[
                    "-u",
                    "CAREERBREW_PUBLIC_CARDS",
                    "scripts/native.sh",
                    "cards",
                    "public-check",
                ],
            )?;
        }
        if Path::new("Cargo.toml").is_file() {
            self.cmd(
                "card-code",
                "cargo",
                &["run", "--locked", "--quiet", "--bin", "check-card-code"],
            )?;
            self.cmd(
                "exercises",
                "cargo",
                &[
                    "run",
                    "--locked",
                    "--quiet",
                    "--bin",
                    "exercise-reference-runner",
                    "--",
                    "--check",
                ],
            )?;
            if Path::new("xtask/tests/gate_parts.rs").is_file() {
                self.step("gate-tests", gate_tests)?;
            }
            self.cmd("rust-fmt", "cargo", &["fmt", "--all", "--check"])?;
            self.cmd(
                "rust-clippy",
                "cargo",
                &["clippy", "--all-targets", "--", "-D", "warnings"],
            )?;
            self.step("rust-test", rust_tests)?;
            self.cmd(
                "rust-inventory",
                "cargo",
                &["xtask", "migration", "inventory", "--check"],
            )?;
            self.step("rust-policy-io", || {
                crate::repository_checks::policy(&[]) == ExitCode::SUCCESS
            })?;
        }
        if Path::new("web/package.json").is_file() {
            for (name, target) in [
                ("web-types", "typecheck"),
                ("web-lint", "lint"),
                ("web-unit", "test"),
                ("web-build", "build"),
            ] {
                self.step(name, || {
                    let mut cmd = Command::new("npm");
                    cmd.current_dir("web")
                        .env_remove("CHECK_STEPS")
                        .env_remove("RUST_TEST_GROUP")
                        .args(["run", "--silent", target]);
                    if target == "build" {
                        cmd.stdout(Stdio::null());
                    }
                    cmd.status().is_ok_and(|s| s.success())
                })?;
            }
        }
        if !fast {
            self.step("e2e", || {
                crate::story_batches::command(true) == ExitCode::SUCCESS
            })?;
        }
        if env_is_one("CHECK_EVALS") {
            if self.requested.iter().any(|name| name == "evals")
                && !Path::new("evals/run.sh").is_file()
            {
                return Err(io::Error::other(
                    "CHECK_EVALS=1 but evals/run.sh is missing",
                ));
            }
            self.cmd("evals", "evals/run.sh", &[])?;
            self.step("native-evals", || check_result(native_evals()))?;
        }
        let missing = self
            .requested
            .iter()
            .filter(|s| !self.seen.contains(&s.as_str()))
            .cloned()
            .collect::<Vec<_>>();
        if !missing.is_empty() {
            return Err(io::Error::other(format!("CHECK_STEPS names step(s) that did not run: {} (a typo, or the step's tool is missing)",missing.join(" "))));
        }
        println!("check.sh: steps {} passed", self.requested.join(" "));
        Ok(())
    }
}

// Cargo names the actual executables, including for non-default target
// directories. Never fall back to an old binary after a failed build.
fn native_evals() -> io::Result<ExitCode> {
    let output = Command::new("cargo")
        .args([
            "build",
            "--locked",
            "--quiet",
            "--message-format=json-render-diagnostics",
            "-p",
            "careerbrew-cli",
            "-p",
            "careerbrew-voice",
            "--bin",
            "eval-cases",
            "--bin",
            "careerbrew-native",
        ])
        .env_remove("CHECK_STEPS")
        .env_remove("RUST_TEST_GROUP")
        .stderr(Stdio::inherit())
        .output()?;
    if !output.status.success() {
        return Ok(ExitCode::FAILURE);
    }
    let (mut runner, mut cli) = (None, None);
    for line in output
        .stdout
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
    {
        let message: serde_json::Value = serde_json::from_slice(line)?;
        if message["reason"] != "compiler-artifact" || message["target"]["kind"] != json!(["bin"]) {
            continue;
        }
        let slot = match message["target"]["name"].as_str() {
            Some("eval-cases") => &mut runner,
            Some("careerbrew-native") => &mut cli,
            _ => continue,
        };
        let path = message["executable"]
            .as_str()
            .map(PathBuf::from)
            .filter(|p| p.is_absolute() && p.is_file())
            .ok_or_else(|| io::Error::other("missing native eval executable"))?;
        if slot.replace(path).is_some() {
            return Err(io::Error::other("ambiguous native eval executable"));
        }
    }
    let (Some(runner), Some(cli)) = (runner, cli) else {
        return Err(io::Error::other("incomplete native eval build"));
    };
    let status = Command::new(runner)
        .arg("--cli")
        .arg(cli)
        .env_remove("CHECK_STEPS")
        .env_remove("RUST_TEST_GROUP")
        .status()?;
    Ok(ExitCode::from(status.code().unwrap_or(1) as u8))
}

// Python program still ships, goes with step 12. Mirror scripts/check.sh.
const PACKAGE_TESTS: &[(&str, &str)] = &[
    (
        "browser_fixtures",
        "server_is_ready_only_when_listening_even_if_web_build_is_missing",
    ),
    (
        "browser_fixtures",
        "occupied_port_never_announces_readiness",
    ),
    ("gen_registry", "the_policy_tables_keep_the_recorded_bytes"),
    (
        "repo_controls",
        "feedback_destination_matches_the_live_package_and_author",
    ),
    (
        "rust_layout",
        "the_console_script_prints_its_checkout_from_another_directory",
    ),
];

fn gate_tests() -> bool {
    let mut args = vec!["test", "--locked", "-p", "careerbrew-xtask"];
    for &(suite, _) in PACKAGE_TESTS {
        if !args.contains(&suite) {
            args.extend(["--test", suite]);
        }
    }
    args.extend(["--", "--exact"]);
    args.extend(PACKAGE_TESTS.iter().map(|&(_, name)| name));
    run(
        "cargo",
        &[
            "test",
            "--quiet",
            "--locked",
            "-p",
            "careerbrew-xtask",
            "--test",
            "gate_inputs",
            "--test",
            "gate_parts",
        ],
    ) && run("cargo", &args)
}

// The workspace build can relink the same filenames with other dependency
// features. Keep the exact locked replay build in this Linux job's scratch.
fn components(save: bool) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let dir = PathBuf::from(
        env::var_os("RUNNER_TEMP").ok_or_else(|| io::Error::other("missing runner scratch"))?,
    )
    .join("component-bins");
    let sha =
        text("git", &["rev-parse", "HEAD"]).ok_or_else(|| io::Error::other("missing commit"))?;
    if env::var("GITHUB_SHA").as_ref() != Ok(&sha) {
        return Err(io::Error::other("commit mismatch: checkout and runner"));
    }
    if !run(
        "git",
        &[
            "diff",
            "--quiet",
            "HEAD",
            "--",
            "Cargo.lock",
            "Cargo.toml",
            ".cargo",
            "crates",
            "xtask",
        ],
    ) {
        return Err(io::Error::other("component build inputs changed"));
    }
    let spec: serde_json::Value =
        serde_json::from_str(include_str!("../tests/fixtures/component-parity.json"))?;
    let mut names = std::collections::BTreeSet::from(["exercise-fixture-runner"]);
    for entry in spec.as_object().unwrap().values() {
        if let Some(bin) = entry["bin"].as_str() {
            names.insert(bin);
        }
    }
    if save {
        fs::create_dir(&dir)?;
        for line in io::stdin().lines() {
            let artifact: serde_json::Value = serde_json::from_str(&line?)?;
            let Some(name) = artifact["target"]["name"].as_str() else {
                continue;
            };
            if artifact["reason"] == "compiler-artifact"
                && artifact["target"]["kind"] == json!(["bin"])
                && names.contains(name)
            {
                if artifact["features"] != json!([]) || artifact["profile"]["test"] != false {
                    return Err(io::Error::other(format!(
                        "unexpected component build: {name}"
                    )));
                }
                let path = artifact["executable"]
                    .as_str()
                    .ok_or_else(|| io::Error::other("missing Cargo executable"))?;
                fs::copy(path, dir.join(name))
                    .map_err(|e| io::Error::other(format!("cannot save component: {name}: {e}")))?;
            }
        }
    }
    for name in &names {
        let meta = dir
            .join(name)
            .symlink_metadata()
            .map_err(|e| io::Error::other(format!("missing component: {name}: {e}")))?;
        if !meta.is_file() || meta.permissions().mode() & 0o111 == 0 {
            return Err(io::Error::other(format!("invalid component: {name}")));
        }
    }
    let sums = Command::new("sha256sum")
        .current_dir(&dir)
        .args(&names)
        .output()?;
    let manifest = dir.join("manifest");
    let expected = [sha.as_bytes(), b"\n", &sums.stdout].concat();
    if !sums.status.success() {
        return Err(io::Error::other("cannot hash components"));
    }
    if save {
        fs::write(manifest, expected)?;
    } else {
        let saved = fs::read(manifest)?;
        let mut recorded = saved.split_inclusive(|&byte| byte == b'\n');
        let mut current = expected.split_inclusive(|&byte| byte == b'\n');
        if recorded.next() != current.next() {
            return Err(io::Error::other("commit mismatch: replay and checkout"));
        }
        for name in names {
            if recorded.next() != current.next() {
                return Err(io::Error::other(format!("changed component: {name}")));
            }
        }
        if saved != expected {
            return Err(io::Error::other("unexpected component manifest entries"));
        }
    }
    Ok(())
}

fn rust_tests() -> bool {
    rust_group(&env::var("RUST_TEST_GROUP").unwrap_or_default())
}

fn rust_group(group: &str) -> bool {
    if matches!(
        group,
        "" | "new-user" | "workspace-rest" | "cli-nextest" | "broken-inputs"
    ) && text("cargo", &["nextest", "--version"]).is_none()
    {
        eprintln!("Install nextest with cargo install --locked cargo-nextest --version 0.9.154");
        return false;
    }
    match group {
        "xtask-new-user" => {
            // Both run, so one Mac night lists every failure (#2004).
            let xtask = rust_group("xtask");
            rust_group("new-user") && xtask
        }
        "" => {
            run("cargo", &["build", "--workspace", "--bins"])
                && run(
                    "cargo",
                    &["test", "--workspace", "--exclude", "careerbrew-cli"],
                )
                && run(
                    "cargo",
                    &["nextest", "run", "-p", "careerbrew-cli", "--no-fail-fast"],
                )
                && run("cargo", &["test", "--doc", "-p", "careerbrew-cli"])
        }
        "xtask" => {
            let mut args = vec![
                "test",
                "-p",
                "careerbrew-xtask",
                "--no-fail-fast",
                "--",
                "--exact",
            ];
            for &(_, name) in PACKAGE_TESTS {
                args.extend(["--skip", name]);
            }
            run("cargo", &["build", "--workspace", "--bins"]) && run("cargo", &args)
        }
        "xtask-nextest" => {
            let excluded = PACKAGE_TESTS
                .iter()
                .map(|(suite, name)| format!("(binary(={suite}) and test(={name}))"))
                .collect::<Vec<_>>()
                .join(" or ");
            let mut nextest = Command::new("cargo");
            nextest
                .env_remove("CHECK_STEPS")
                .env_remove("RUST_TEST_GROUP")
                .env_remove("CB_COMPONENT_BINS");
            if hosted_components() {
                if let Err(error) = components(false) {
                    eprintln!("component replay: {error}");
                    return false;
                }
                nextest.env(
                    "CB_COMPONENT_BINS",
                    PathBuf::from(env::var_os("RUNNER_TEMP").unwrap()).join("component-bins"),
                );
            }
            run("cargo", &["build", "--locked", "--workspace", "--bins"])
                && nextest
                    .args([
                        "nextest",
                        "run",
                        "-p",
                        "careerbrew-xtask",
                        "--no-fail-fast",
                        "-E",
                        &format!("not ({excluded})"),
                    ])
                    .status()
                    .is_ok_and(|s| s.success())
                && run("cargo", &["test", "--doc", "-p", "careerbrew-xtask"])
        }
        "cli-nextest" => {
            run(
                "cargo",
                &["nextest", "run", "-p", "careerbrew-cli", "--no-fail-fast"],
            ) && run("cargo", &["test", "--doc", "-p", "careerbrew-cli"])
        }
        "broken-inputs" => run(
            "cargo",
            &[
                "nextest",
                "run",
                "-p",
                "careerbrew-cli",
                "--no-fail-fast",
                "--test",
                "broken_inputs",
                "--run-ignored",
                "all",
            ],
        ),
        "workspace-libs" => {
            run("cargo", &["build", "-p", "careerbrew-xtask", "--bins"])
                && run(
                    "cargo",
                    &[
                        "build",
                        "-p",
                        "careerbrew-cli",
                        "--bin",
                        "careerbrew-native",
                    ],
                )
                && run(
                    "cargo",
                    &[
                        "test",
                        "--workspace",
                        "--exclude",
                        "careerbrew-xtask",
                        "--exclude",
                        "careerbrew-cli",
                        "--no-fail-fast",
                    ],
                )
        }
        group @ ("new-user" | "workspace-rest") => {
            let mut args = vec![
                "test",
                "--workspace",
                "--exclude",
                "careerbrew-xtask",
                "--exclude",
                "careerbrew-cli",
                "--no-fail-fast",
                "--",
            ];
            let mut docs = vec!["test", "--doc", "-p", "careerbrew-cli", "--"];
            let (filter, expression): (&[&str], _) = if group == "workspace-rest" {
                (&["--skip", "new_user"], "not test(~new_user)")
            } else {
                (&["new_user"], "test(~new_user)")
            };
            args.extend_from_slice(filter);
            docs.extend_from_slice(filter);
            run("cargo", &["build", "-p", "careerbrew-xtask", "--bins"])
                && run(
                    "cargo",
                    &[
                        "build",
                        "-p",
                        "careerbrew-cli",
                        "--bin",
                        "careerbrew-native",
                    ],
                )
                && run("cargo", &args)
                && run(
                    "cargo",
                    &[
                        "nextest",
                        "run",
                        "-p",
                        "careerbrew-cli",
                        "--no-fail-fast",
                        "-E",
                        expression,
                    ],
                )
                && run("cargo", &docs)
        }
        _ => {
            eprintln!("Unknown RUST_TEST_GROUP");
            false
        }
    }
}

/// A row of a `.csv` table is one record. True when the branch already holds
/// every row edit of the incoming side: then its whole table dropped nothing.
fn table_has_edits(branch: &str, incoming: &str, path: &OsStr) -> bool {
    use std::os::unix::ffi::OsStrExt;
    if !path.as_bytes().ends_with(b".csv") {
        return false;
    }
    let Some(base) = text("git", &["merge-base", branch, incoming]) else {
        return false;
    };
    let rows = |rev: &str| -> Option<Vec<Vec<u8>>> {
        let mut object = OsString::from(format!("{rev}:"));
        object.push(path);
        let out = Command::new("git").arg("show").arg(object).output().ok()?;
        out.status.success().then(|| {
            let end = out.stdout.strip_suffix(b"\n").unwrap_or(&out.stdout);
            let mut rows: Vec<Vec<u8>> = end.split(|b| *b == b'\n').map(<[u8]>::to_vec).collect();
            // The header is compared without case.
            if let Some(header) = rows.first_mut() {
                header.make_ascii_lowercase();
            }
            rows
        })
    };
    let (Some(old), Some(new), Some(now)) = (rows(&base), rows(incoming), rows(branch)) else {
        return false;
    };
    let (added, removed) = (rows_left(&new, &old), rows_left(&old, &new));
    !(added.is_empty() && removed.is_empty())
        // The branch holds at least as many copies of each added row as the incoming side.
        && {
            let came: Vec<_> = new.iter().filter(|row| added.contains(row)).cloned().collect();
            rows_left(&came, &now).is_empty()
        }
        && !removed.iter().any(|row| now.contains(row))
}

/// The rows of `a` that `b` does not hold, with their number of copies.
fn rows_left(a: &[Vec<u8>], b: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut copies = std::collections::HashMap::new();
    for row in b {
        *copies.entry(row.as_slice()).or_insert(0usize) += 1;
    }
    let left = a.iter().filter(|row| match copies.get_mut(row.as_slice()) {
        Some(n) if *n > 0 => {
            *n -= 1;
            false
        }
        _ => true,
    });
    left.cloned().collect()
}

fn check_merges() -> bool {
    use std::os::unix::ffi::OsStrExt;
    let main = "refs/remotes/origin/main";
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .output()
            .is_ok_and(|o| o.status.success())
    };
    if !git(&["rev-parse", "--verify", "--quiet", main])
        || !git(&["rev-parse", "--verify", "--quiet", "HEAD"])
    {
        return true;
    }
    let Some(merges) = text("git", &["rev-list", "--merges", &format!("{main}..HEAD")]) else {
        eprintln!("check.sh: cannot list merges against {main}");
        return false;
    };
    let mut ok = true;
    for merge in merges.lines() {
        let Some(parents) = text("git", &["rev-list", "--parents", "-n", "1", merge]) else {
            return false;
        };
        let parts = parents.split_whitespace().collect::<Vec<_>>();
        if parts.len() != 3 {
            continue;
        }
        let (mut branch, mut incoming) = (parts[1], parts[2]);
        if git(&["merge-base", "--is-ancestor", branch, main])
            && !git(&["merge-base", "--is-ancestor", incoming, main])
        {
            std::mem::swap(&mut branch, &mut incoming);
        }
        if !git(&["merge-base", branch, incoming]) {
            continue;
        }
        let Ok(replay) = Command::new("git")
            .args(["merge-tree", "--write-tree", "-X", "ours", branch, incoming])
            .output()
        else {
            return false;
        };
        let stdout = String::from_utf8_lossy(&replay.stdout);
        let tree = stdout.lines().next().unwrap_or_default();
        if !matches!(replay.status.code(), Some(0 | 1)) || tree.is_empty() {
            eprintln!("check.sh: cannot replay merge {merge} (git merge-tree failed)");
            return false;
        }
        let Ok(diff) = Command::new("git")
            .args(["diff", "--name-only", "-z", "--no-ext-diff", tree, merge])
            .output()
        else {
            return false;
        };
        if !diff.status.success() {
            return false;
        }
        for raw in diff.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()) {
            let path = OsStr::from_bytes(raw);
            let mut object = OsString::from(format!("{branch}:"));
            object.push(path);
            if !Command::new("git")
                .args(["rev-parse", "--verify", "--quiet"])
                .arg(object)
                .output()
                .is_ok_and(|o| o.status.success())
            {
                continue;
            }
            let Ok(result) = Command::new("git")
                .args([
                    "--literal-pathspecs",
                    "diff",
                    "--quiet",
                    "--no-ext-diff",
                    branch,
                    merge,
                    "--",
                ])
                .arg(path)
                .status()
            else {
                return false;
            };
            if result.success() {
                if table_has_edits(branch, incoming, path) {
                    continue;
                }
                eprintln!("check.sh: merge {} resolved {} as a whole file, dropping incoming edits git could merge cleanly",&merge[..12],path.to_string_lossy());
                ok = false;
            } else if result.code() != Some(1) {
                return false;
            }
        }
    }
    ok
}

fn selected(fast: bool) -> io::Result<()> {
    let requested = env::var("CHECK_STEPS")
        .unwrap_or_default()
        .replace(',', " ")
        .split_whitespace()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if requested.is_empty() {
        return Err(io::Error::other(
            "set CHECK_STEPS to select at least one gate step",
        ));
    }
    let vars = text("git", &["rev-parse", "--local-env-vars"])
        .ok_or_else(|| io::Error::other("cannot list git variables"))?;
    // Single-threaded entry point. A hook must not redirect child Git commands.
    for name in vars.lines() {
        env::remove_var(name);
    }
    if requested
        .iter()
        .any(|s| matches!(s.as_str(), "docs" | "leaks" | "native-evals"))
        && text(
            "git",
            &["rev-parse", "--is-inside-work-tree", "--show-prefix"],
        )
        .as_deref()
            != Some("true")
    {
        return Err(io::Error::other(
            "run selected checks from the worktree root",
        ));
    }
    fs::create_dir_all(".metrics/native-cache")?;
    if requested != ["native-evals"]
        && Path::new("web/package.json").is_file()
        && !Path::new("web/node_modules").is_dir()
    {
        return Err(io::Error::other("web/node_modules is missing -> fix: scripts/setup.sh (or: cd web && npm ci && npm run build)"));
    }
    let all = if env_is_one("NO_CACHE") {
        None
    } else {
        hash(&[])
    };
    Gate {
        requested,
        seen: vec![],
        all,
        subset: None,
    }
    .execute(fast)
}

fn hosted_components() -> bool {
    env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
        && env::var("RUNNER_OS").as_deref() == Ok("Linux")
        && env::var_os("GITHUB_WORKSPACE")
            .is_some_and(|root| env::current_dir().is_ok_and(|cwd| cwd == Path::new(&root)))
}

pub fn command(args: &[OsString]) -> ExitCode {
    if hosted_components() && (args == ["save-components"] || args == ["verify-components"]) {
        return match components(args == ["save-components"]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("component replay: {error}");
                ExitCode::FAILURE
            }
        };
    }
    if args.first().is_some_and(|a| a == "inputs") {
        for name in &args[1..] {
            let name = name.to_string_lossy();
            println!("{name}\t{}", inputs(&name).join(" "));
        }
        return ExitCode::SUCCESS;
    }
    if !args.is_empty() && args != ["fast"] && args != ["full"] {
        eprintln!("usage: cargo xtask gate-steps [fast|full|inputs STEP ...]");
        return ExitCode::from(2);
    }
    if let Err(error) = selected(args == ["fast"]) {
        eprintln!("check.sh: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
