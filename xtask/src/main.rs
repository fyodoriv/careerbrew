mod activation_anchors;
mod baseline;
mod baseline_verdict;
mod browser_test_receipts;
mod capture_actions;
#[cfg(not(test))]
mod capture_data;
mod capture_http;
mod catalog_successor;
mod check_docs;
mod check_steps;
mod check_unit_test_map;
mod decide;
mod depvec;
mod exec_map;
mod gen_policy_tables;
mod gen_registry;
mod handover_ledger;
mod hook_checks;
mod hosted_status;
mod input_key;
mod inventory;
mod job_records;
mod learnings_table;
mod measure;
mod metrics;
mod noise_floor;
mod normalize;
mod observer_probe;
mod phase_oracle;
mod push_context;
mod python_growth;
mod repository_checks;
mod resources;
mod rust05;
mod rust06;
mod rust07;
mod rust08;
mod rust09;
mod rust10;
mod rust11;
mod rust12;
mod rust13;
mod rust14;
mod rust15;
mod rust16;
mod rust17;
mod rust18;
mod rust20;
mod rust21;
mod rust22;
mod rust23;
mod rust24;
mod rust25;
mod sites;
mod story_batches;
mod toolchain_identity;
mod trial_plan;
mod vecdriver;
mod verify;

use careerbrew_setup::leak_check;
use std::process::ExitCode;

/// Exit 0: every in-checkout exec target is assigned; 1: an unassigned
/// target; 2: refused input.
fn exec_check_command(
    trace: &std::ffi::OsStr,
    root: &std::ffi::OsStr,
    story_trace: bool,
) -> ExitCode {
    let Some(root) = root.to_str() else {
        eprintln!("migration inventory: cannot read the trace root");
        return ExitCode::from(2);
    };
    if !root.starts_with('/') || root.trim_end_matches('/').is_empty() {
        eprintln!("migration inventory: --root must be an absolute folder, not /");
        return ExitCode::from(2);
    }
    let inventory = match inventory::assigned_paths() {
        Ok(paths) => paths,
        Err(reason) => {
            eprintln!("migration inventory: {reason}");
            return ExitCode::from(2);
        }
    };
    let report = if story_trace {
        use observer_probe::parser::{story_exec_targets, STORY_TRACE_LIMIT};
        use std::io::Read;

        let mut text = String::new();
        let targets = std::fs::File::open(trace)
            .and_then(|file| {
                file.take(STORY_TRACE_LIMIT as u64 + 1)
                    .read_to_string(&mut text)
            })
            .map_err(|_| "cannot read the story trace".to_owned())
            .and_then(|_| story_exec_targets(&text));
        match targets {
            Ok(targets) => {
                exec_map::compare_targets(targets.iter().map(String::as_str), root, &inventory)
            }
            Err(reason) => {
                eprintln!("migration inventory: {reason}");
                return ExitCode::from(2);
            }
        }
    } else {
        let Ok(text) = std::fs::read_to_string(trace) else {
            eprintln!("migration inventory: cannot read the trace file");
            return ExitCode::from(2);
        };
        exec_map::compare(&text, root, &inventory)
    };
    for path in &report.unassigned {
        println!("unassigned exec target: {path}");
    }
    println!(
        "migration inventory: {} assigned exec targets, {} external, {} unassigned",
        report.assigned,
        report.external,
        report.unassigned.len()
    );
    if report.unassigned.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn main() -> ExitCode {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if args == ["handover-ledger"] || args == ["handover-ledger", "--refusals"] {
        return handover_ledger::command(args.len() == 2);
    }
    // Keep the CLI, registry and web route table out of unrelated xtask
    // builds. Cargo supplies the matching native binary to the test.
    if args == ["python-need"] || args == ["python-need", "--write"] {
        let mut cargo = std::process::Command::new("cargo");
        cargo.args([
            "test",
            "--locked",
            "--offline",
            "-p",
            "careerbrew-cli",
            "--test",
            "python_need",
            "--",
            "--nocapture",
        ]);
        cargo.env(
            "CAREERBREW_WRITE_PYTHON_NEED",
            if args.len() == 2 { "1" } else { "0" },
        );
        return if cargo.status().is_ok_and(|s| s.success()) {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if args == ["e2e"] || args == ["capability-coverage"] {
        return story_batches::command(args[0] == "e2e");
    }
    if args == ["migration", "self-test"] {
        let passed = baseline_verdict::controls::run()
            + trial_plan::controls::run()
            + decide::controls::run()
            + depvec::controls::run()
            + vecdriver::controls::run();
        println!("migration self-test: {passed} controls passed");
        return ExitCode::SUCCESS;
    }
    if args.first().is_some_and(|a| a == "browser-test-receipts") {
        return browser_test_receipts::command(&args[1..]);
    }
    if args
        .first()
        .is_some_and(|a| a == "check-activation-anchors")
    {
        return activation_anchors::command(&args[1..]);
    }
    if args == ["check-sources"] || args == ["check-stories"] {
        let result = if args == ["check-sources"] {
            careerbrew_xtask::sources::check()
        } else {
            careerbrew_xtask::stories::check()
        };
        return result.unwrap_or_else(|error| {
            eprintln!("Error: {error:?}");
            ExitCode::FAILURE
        });
    }
    if args.first().is_some_and(|a| a == "mutate-exercises") {
        return careerbrew_xtask::mutate_exercises::command(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "import-research") {
        return careerbrew_xtask::import_research::command(&args[1..]);
    }
    if args == ["ai-coverage"] {
        return careerbrew_xtask::ai_coverage::command(std::path::Path::new("."));
    }
    if args.first().is_some_and(|a| a == "handbook") {
        let rest = args[1..]
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        return careerbrew_xtask::handbook::command(&rest);
    }
    if args == ["check-xtask-sources"] {
        return repository_checks::ignored();
    }
    if args.first().is_some_and(|a| a == "policy-no-io") {
        return repository_checks::policy(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "check-docs") {
        return check_docs_command(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "hook") {
        return hook_checks::command(&args[1..]);
    }
    if args == ["hosted-gate"] {
        return hosted_status::gate();
    }
    if args == ["open-prs"] {
        return hosted_status::prs();
    }
    if args.first().is_some_and(|a| a == "input-key") {
        return input_key_command(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "gate-steps") {
        return check_steps::command(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "catalog-successor") {
        return catalog_successor_command(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "gen-registry") {
        return gen_registry::command(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "gen-policy-tables") {
        return gen_policy_tables::command(&args[1..]);
    }
    if args == ["python-growth"] {
        return python_growth::command();
    }
    if args == ["check-unit-test-map"] {
        return check_unit_test_map::command();
    }
    if args.first().is_some_and(|a| a == "learnings-table") {
        return learnings_table_command(&args[1..]);
    }
    if args == ["metrics"]
        || args == ["proof", "render"]
        || args == ["proof", "collect"]
        || args == ["proof", "check"]
    {
        return metrics::command(&args);
    }
    if args.first().is_some_and(|a| a == "leak-check") {
        return leak_check_command(&args[1..]);
    }
    if args == ["migration", "inventory", "--check"] {
        return match inventory::check().and_then(|count| Ok((count, sites::check()?))) {
            Ok((count, sites)) => {
                println!("migration inventory: {count} assigned paths, 0 unassigned direct paths");
                println!("migration inventory: {sites} assigned embedded sites and entry points, 0 unassigned");
                ExitCode::SUCCESS
            }
            Err(reason) => {
                eprintln!("migration inventory: {reason}");
                ExitCode::FAILURE
            }
        };
    }
    if args == ["migration", "inventory", "--sites-check"] {
        return match sites::check() {
            Ok(count) => {
                println!("migration inventory: {count} assigned embedded sites and entry points, 0 unassigned");
                ExitCode::SUCCESS
            }
            Err(reason) => {
                eprintln!("migration inventory: {reason}");
                ExitCode::FAILURE
            }
        };
    }
    if args == ["migration", "inventory", "--sites-list"] {
        return match sites::list() {
            Ok(_) => ExitCode::SUCCESS,
            Err(reason) => {
                eprintln!("migration inventory: {reason}");
                ExitCode::FAILURE
            }
        };
    }
    if let [migration, action, flag, trace, root_flag, root] = args.as_slice() {
        if migration == "migration"
            && action == "inventory"
            && (flag == "--exec-check" || flag == "--story-exec-check")
            && root_flag == "--root"
        {
            return exec_check_command(trace, root, flag == "--story-exec-check");
        }
    }
    if args == ["migration", "inventory", "--embedded-check"] {
        return match inventory::check_embedded() {
            Ok(count) => {
                println!("migration inventory: {count} reviewed embedded anchors verified");
                ExitCode::SUCCESS
            }
            Err(reason) => {
                eprintln!("migration inventory: {reason}");
                ExitCode::FAILURE
            }
        };
    }
    if let [migration, action, flag, command, rest @ ..] = args.as_slice() {
        if migration == "migration" && action == "resources" && flag == "--cmd" {
            let program = std::path::Path::new(command);
            if !program.is_absolute() {
                eprintln!("migration resources: --cmd must be an absolute path");
                return ExitCode::from(2);
            }
            return match resources::measure(program, rest) {
                Ok(usage) => {
                    println!("{}", usage.to_json());
                    if usage.passed() {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::FAILURE
                    }
                }
                Err(reason) => {
                    // Exit 3 is a measurement error, never the child's exit code.
                    println!("{}", serde_json::json!({"error": reason, "pass": false}));
                    ExitCode::from(3)
                }
            };
        }
    }
    if args.len() >= 2 && args[0] == "migration" && args[1] == "records" {
        return job_records::command(&args[2..]);
    }
    if args.len() >= 2 && args[0] == "migration" && args[1] == "baseline" {
        return baseline_command(&args[2..]);
    }
    if args.len() >= 2 && args[0] == "migration" && args[1] == "decide" {
        return decide_command(&args[2..]);
    }
    if let [migration, action, flag, file] = args.as_slice() {
        if migration == "migration" && action == "noise-floor" && flag == "--baseline" {
            return match noise_floor::measure(std::path::Path::new(file)) {
                Ok(record) => {
                    println!("{record}");
                    ExitCode::SUCCESS
                }
                Err(reason) => {
                    eprintln!("migration noise-floor: {reason}");
                    ExitCode::from(2)
                }
            };
        }
    }
    if args.len() >= 2 && args[0] == "migration" && args[1] == "measure" {
        return measure_command(&args[2..]);
    }
    if args.len() >= 2 && args[0] == "migration" && args[1] == "vector-check" {
        return vector_check_command(&args[2..]);
    }
    if args.len() >= 2 && args[0] == "migration" && args[1] == "verify" {
        return verify_command(&args[2..]);
    }
    if let [migration, action, flag, compiler] = args.as_slice() {
        if migration == "migration" && action == "toolchain-identity" && flag == "--rustc" {
            return match toolchain_identity::run(std::path::Path::new(compiler)) {
                Ok(identity) => {
                    println!("migration toolchain identity: {identity}");
                    ExitCode::SUCCESS
                }
                Err(reason) => {
                    eprintln!("migration toolchain identity: {reason}");
                    ExitCode::FAILURE
                }
            };
        }
    }
    if let [migration, action, python_flag, python, output_flag, output] = args.as_slice() {
        if migration == "migration"
            && action == "capture-actions"
            && python_flag == "--python"
            && output_flag == "--out"
        {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap();
            return match capture_actions::run(
                root,
                std::path::Path::new(python),
                std::path::Path::new(output),
            ) {
                Ok(()) => {
                    println!("action contract: two fresh Python executions agree");
                    ExitCode::SUCCESS
                }
                Err(reason) => {
                    eprintln!("action contract: {reason}");
                    ExitCode::FAILURE
                }
            };
        }
    }
    if let [migration, action, python_flag, python, output_flag, output] = args.as_slice() {
        if migration == "migration"
            && action == "capture-http"
            && python_flag == "--python"
            && output_flag == "--out"
        {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap();
            return match capture_http::run(
                root,
                std::path::Path::new(python),
                std::path::Path::new(output),
            ) {
                Ok(()) => {
                    println!(
                        "HTTP contract: two fresh handler observations match the frozen reference"
                    );
                    ExitCode::SUCCESS
                }
                Err(reason) => {
                    eprintln!("HTTP candidate: {reason}");
                    ExitCode::FAILURE
                }
            };
        }
    }
    #[cfg(not(test))]
    if let [migration, action, python_flag, python, output_flag, output] = args.as_slice() {
        if migration == "migration"
            && action == "capture-data"
            && python_flag == "--python"
            && output_flag == "--out"
        {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap();
            return match capture_data::run(
                root,
                std::path::Path::new(python),
                std::path::Path::new(output),
            ) {
                Ok(()) => {
                    println!("DATA contract: two bounded observations match the frozen reference");
                    ExitCode::SUCCESS
                }
                Err(reason) => {
                    eprintln!("DATA candidate: {reason}");
                    ExitCode::FAILURE
                }
            };
        }
    }
    if let [host, endpoint, action, request] = args.as_slice() {
        if host == "--host"
            && endpoint.to_string_lossy().starts_with("unix:///")
            && action == "observer-fault-client"
        {
            return match observer_probe::fault_client(
                std::path::Path::new(request),
                &endpoint.to_string_lossy(),
            ) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("fault client: {error}");
                    ExitCode::FAILURE
                }
            };
        }
    }
    if args.len() >= 4
        && args[0] == "migration"
        && args[1] == "observer-probe"
        && args[2] == "--image"
    {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        let parsed = match args.as_slice() {
            [_, _, _, image] => {
                let nonce = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos();
                Some((
                    image,
                    root.join(format!(".metrics/rust-linux-observer/run-{nonce}")),
                    false,
                    false,
                ))
            }
            [_, _, _, image, out_flag, out] if out_flag == "--out" => {
                Some((image, std::path::PathBuf::from(out), false, false))
            }
            [_, _, _, image, out_flag, out, mode]
                if out_flag == "--out"
                    && (mode == "--freeze-only" || mode == "--fault-controls-only") =>
            {
                Some((
                    image,
                    std::path::PathBuf::from(out),
                    mode == "--freeze-only",
                    mode == "--fault-controls-only",
                ))
            }
            _ => None,
        };
        if let Some((image, out, freeze, faults)) = parsed {
            return match observer_probe::run(root, &image.to_string_lossy(), &out, freeze, faults) {
                Ok(()) => {
                    println!("observer probe receipt: {}", out.display());
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("observer probe: {error}; receipt: {}", out.display());
                    ExitCode::FAILURE
                }
            };
        }
    }
    eprintln!("usage: cargo xtask migration self-test");
    eprintln!("       cargo xtask metrics | proof collect | proof check | proof render");
    eprintln!("       cargo xtask check-activation-anchors [<repo-root>]");
    eprintln!("       cargo xtask handover-ledger [--refusals]");
    eprintln!("       cargo xtask python-need [--write]");
    eprintln!("       cargo xtask python-growth");
    eprintln!("       cargo xtask check-unit-test-map");
    eprintln!("       cargo xtask check-sources | check-stories | ai-coverage | handbook [--gaps | manifest | generate [--ref SHA] [--check]]");
    eprintln!("       cargo xtask check-docs [--repo <dir>]");
    eprintln!("       cargo xtask mutate-exercises [--root <dir>] [exercise-id ...]");
    eprintln!("       cargo xtask import-research [--root <dir>]");
    eprintln!("       cargo xtask e2e | capability-coverage");
    eprintln!("       cargo xtask input-key [--repo <dir>] [--] [pathspec...]");
    eprintln!("       cargo xtask leak-check [--staged] [--repo <dir>] (--terms-file <file> | --configured)");
    eprintln!("       cargo xtask learnings-table [--repo <dir>] [--check]");
    eprintln!("       cargo xtask catalog-successor [--repo <dir>] (<name> | --rebase)");
    eprintln!("       cargo xtask migration inventory --check");
    eprintln!("       cargo xtask hosted-gate | open-prs");
    eprintln!("       cargo xtask migration inventory --embedded-check");
    eprintln!("       cargo xtask hook pre-commit | pre-push");
    eprintln!("       cargo xtask check-xtask-sources | policy-no-io [<crate-dir>]");
    eprintln!("       cargo xtask migration inventory --sites-check");
    eprintln!("       cargo xtask gate-steps [fast|full|inputs STEP ...]");
    eprintln!("       cargo xtask migration inventory --sites-list");
    eprintln!("       cargo xtask migration inventory --exec-check <trace-file> --root <dir>");
    eprintln!(
        "       cargo xtask migration inventory --story-exec-check <strace-file> --root <dir>"
    );
    eprintln!("       cargo xtask migration baseline --step <id> --python <absolute-path> --out <new-file> [--runs <n>] [--test-allow-few-runs]");
    eprintln!("       cargo xtask migration measure --step <id> --python <absolute-path> --out <new-file> [--pairs <n>] [--test-allow-few-pairs] [--test-candidate <absolute-path>]");
    eprintln!("       cargo xtask migration decide --step <id> --baseline <file> --verify <file> --measure <file> --out <new-file> [--test-noise-floor <absolute-file>]");
    eprintln!("       cargo xtask migration noise-floor --baseline <absolute-file>");
    eprintln!("       cargo xtask migration vector-check [--python <absolute-path> --generator <repo-path> --driver <repo-path>] (--candidate <absolute-path> | --test-candidate-script <repo-path>) --out <new-file> [--test-plant <remove-case|change-byte|unicode-mismatch>]");
    eprintln!("       cargo xtask migration verify --step <id> [--python <absolute-path>] --out <new-file> [--test-candidate <absolute-path>] [--test-oracle <absolute-path>] [--test-wrong-vector <set>] [--test-plant-home-write <file-name>] [--test-scope <full|allow-python>]");
    eprintln!("       cargo xtask migration toolchain-identity --rustc <absolute-path>");
    eprintln!(
        "       cargo xtask migration capture-actions --python <absolute-path> --out <new-file>"
    );
    eprintln!(
        "       cargo xtask migration capture-http --python <absolute-path> --out <new-file>"
    );
    eprintln!(
        "       cargo xtask migration capture-data --python <absolute-path> --out <new-file>"
    );
    eprintln!("       cargo xtask migration observer-probe --image <immutable-id> [--out <new-directory> [--freeze-only|--fault-controls-only]]");
    ExitCode::from(2)
}

/// `check-docs [--repo <dir>]`: the docs drift check of
/// `scripts/check-docs.sh`; exit 0 when docs match, 1 on drift, 2 on usage.
fn check_docs_command(rest: &[std::ffi::OsString]) -> ExitCode {
    let mut repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf();
    match rest {
        [] => {}
        [flag, dir] if flag == "--repo" => repo = dir.into(),
        _ => {
            eprintln!("usage: cargo xtask check-docs [--repo <dir>]");
            return ExitCode::from(2);
        }
    }
    let (lines, ok) = check_docs::check(&repo);
    for line in lines {
        println!("{line}");
    }
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// `catalog-successor [--repo <dir>] (<name> | --rebase)`: freeze the action
/// catalog under a new name, or rebuild a branch's frozen pair during a
/// merge from main; exit 0, 1 on a refusal, 2 on usage.
fn catalog_successor_command(rest: &[std::ffi::OsString]) -> ExitCode {
    const USAGE: &str = "usage: cargo xtask catalog-successor [--repo <dir>] (<name> | --rebase)";
    let mut repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf();
    let mut name: Option<&str> = None;
    let mut rebase = false;
    let mut args = rest.iter();
    while let Some(arg) = args.next() {
        match (arg.to_str(), args.len()) {
            (Some("--repo"), 1..) => repo = args.next().unwrap().into(),
            (Some("--rebase"), _) if !rebase => rebase = true,
            (Some(word), _) if name.is_none() && !word.starts_with('-') => name = Some(word),
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    if name.is_some() == rebase {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    match catalog_successor::run(&repo, name, rebase) {
        Ok(line) => {
            print!("{line}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("catalog-successor: {error}");
            ExitCode::FAILURE
        }
    }
}

/// `learnings-table [--repo <dir>] [--check]`: the table or the format
/// check of the retired `scripts/learnings-table.py` (no `--split`); exit 0, 1 on a
/// problem, 2 on usage.
fn learnings_table_command(rest: &[std::ffi::OsString]) -> ExitCode {
    let mut repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf();
    let mut check = false;
    let mut args = rest.iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--check") if !check => check = true,
            Some("--repo") => match args.next() {
                Some(dir) => repo = dir.into(),
                None => {
                    eprintln!("usage: cargo xtask learnings-table [--repo <dir>] [--check]");
                    return ExitCode::from(2);
                }
            },
            _ => {
                eprintln!("usage: cargo xtask learnings-table [--repo <dir>] [--check]");
                return ExitCode::from(2);
            }
        }
    }
    let run = learnings_table::run(&repo, check);
    use std::io::Write;
    let _ = std::io::stdout().write_all(run.stdout.as_bytes());
    let _ = std::io::stderr().write_all(run.stderr.as_bytes());
    ExitCode::from(run.code)
}

/// `input-key [--repo <dir>] [--] [pathspec...]`: the 16-hex gate cache key
/// of `scripts/input-key.sh`; exit 1 with no output on any git error.
fn input_key_command(rest: &[std::ffi::OsString]) -> ExitCode {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    let Some(args) = input_key::parse(rest, root) else {
        eprintln!("usage: cargo xtask input-key [--repo <dir>] [--] [pathspec...]");
        return ExitCode::from(2);
    };
    match input_key::key(&args) {
        Some(key) => {
            println!("{key}");
            ExitCode::SUCCESS
        }
        None => ExitCode::FAILURE,
    }
}

// Refuse a missing key before any encrypted store reads.
fn configured_terms() -> Option<Vec<String>> {
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    if !context.root.is_absolute()
        || !context.root.is_dir()
        || context.store().encryption_enabled() && !context.key_file.is_file()
    {
        return None;
    }
    let plugins = careerbrew_setup::redaction::installed()?;
    careerbrew_setup::redaction::sensitive_terms(&context.root, &plugins)
}

/// `leak-check [--staged] [--repo <dir>] (--terms-file <file> | --configured)`: exit 0 clean,
/// 1 on a finding, 2 on a usage or terms-file error.
fn leak_check_command(rest: &[std::ffi::OsString]) -> ExitCode {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    let Some(rest) = rest
        .iter()
        .map(|a| a.to_str().map(str::to_string))
        .collect::<Option<Vec<_>>>()
    else {
        eprintln!("leak-check: arguments must be UTF-8");
        return ExitCode::from(2);
    };
    let Some(args) = leak_check::parse(&rest, root) else {
        eprintln!("usage: cargo xtask leak-check [--staged] [--repo <dir>] (--terms-file <file> | --configured)");
        return ExitCode::from(2);
    };
    let source = match args.terms_file {
        Some(file) => leak_check::read_terms(&file),
        None => configured_terms().ok_or("cannot read configured terms"),
    };
    let terms = match source {
        Ok(terms) => terms,
        Err(reason) => {
            eprintln!("leak-check: {reason}");
            return ExitCode::from(2);
        }
    };
    let report = leak_check::scan_repo(&args.repo, args.staged, &terms);
    for line in report.lines() {
        println!("{line}");
    }
    if report.findings.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// `migration baseline --step <id> --python <path> --out <new-file> [--runs <n>]`.
fn baseline_command(rest: &[std::ffi::OsString]) -> ExitCode {
    let (mut step, mut python, mut output, mut runs) = (None, None, None, None);
    // Test-only: allow fewer runs than the protocol minimum.
    let allow_few_runs = rest.iter().any(|arg| arg == "--test-allow-few-runs");
    let rest = rest
        .iter()
        .filter(|arg| *arg != "--test-allow-few-runs")
        .cloned()
        .collect::<Vec<_>>();
    for pair in rest.chunks(2) {
        let [flag, value] = pair else {
            eprintln!("migration baseline: every flag needs a value");
            return ExitCode::from(2);
        };
        let slot = match flag.to_str() {
            Some("--step") => &mut step,
            Some("--python") => &mut python,
            Some("--out") => &mut output,
            Some("--runs") => &mut runs,
            _ => {
                eprintln!("migration baseline: unknown flag");
                return ExitCode::from(2);
            }
        };
        if slot.replace(value.clone()).is_some() {
            eprintln!("migration baseline: a flag is repeated");
            return ExitCode::from(2);
        }
    }
    let (Some(step), Some(python), Some(output)) = (step, python, output) else {
        eprintln!("migration baseline: --step, --python and --out are required");
        return ExitCode::from(2);
    };
    let runs = match runs.map(|value| value.to_string_lossy().parse::<usize>()) {
        None => baseline::DEFAULT_RUNS,
        Some(Ok(runs)) => runs,
        Some(Err(_)) => {
            eprintln!("migration baseline: --runs must be a number");
            return ExitCode::from(2);
        }
    };
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    match baseline::run(
        root,
        &step.to_string_lossy(),
        std::path::Path::new(&python),
        runs,
        allow_few_runs,
        std::path::Path::new(&output),
    ) {
        Ok(record) => {
            let summary = &record["summary"];
            println!(
                "migration baseline: step={} os={} runs={} cpu_us_p50={} cpu_us_p95={} tree_max_rss_bytes_p50={} tree_max_rss_bytes_p95={}",
                record["step"].as_str().unwrap_or(""),
                record["os"].as_str().unwrap_or(""),
                record["runs"],
                summary["cpu_us_p50"],
                summary["cpu_us_p95"],
                summary["tree_max_rss_bytes_p50"],
                summary["tree_max_rss_bytes_p95"],
            );
            ExitCode::SUCCESS
        }
        Err(reason) => {
            eprintln!("migration baseline: {reason}");
            ExitCode::FAILURE
        }
    }
}

/// `migration decide --step <id> --baseline <f> --verify <f> --measure <f> --out <new-file>`.
/// Exit 0: activate. Exit 1: keep-python (verdict written). Exit 2: usage or
/// refused input (nothing written).
fn decide_command(rest: &[std::ffi::OsString]) -> ExitCode {
    let mut slots: [Option<std::ffi::OsString>; 6] = Default::default();
    for pair in rest.chunks(2) {
        let [flag, value] = pair else {
            eprintln!("migration decide: every flag needs a value");
            return ExitCode::from(2);
        };
        let index = match flag.to_str() {
            Some("--step") => 0,
            Some("--baseline") => 1,
            Some("--verify") => 2,
            Some("--measure") => 3,
            Some("--out") => 4,
            // Test-only: a noise floor in place of the registry entry.
            Some("--test-noise-floor") => 5,
            _ => {
                eprintln!("migration decide: unknown flag");
                return ExitCode::from(2);
            }
        };
        if slots[index].replace(value.clone()).is_some() {
            eprintln!("migration decide: a flag is repeated");
            return ExitCode::from(2);
        }
    }
    let [Some(step), Some(base), Some(verify), Some(measure), Some(output), test_floor] = slots
    else {
        eprintln!(
            "migration decide: --step, --baseline, --verify, --measure and --out are required"
        );
        return ExitCode::from(2);
    };
    let path = std::path::Path::new;
    match decide::run(
        &step.to_string_lossy(),
        path(&base),
        path(&verify),
        path(&measure),
        test_floor.as_deref().map(std::path::Path::new),
        path(&output),
    ) {
        Ok(record) => {
            let decision = record["decision"].as_str().unwrap_or("");
            let reasons = record["reasons"]
                .as_array()
                .map(|reasons| {
                    reasons
                        .iter()
                        .filter_map(|reason| reason.as_str())
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .unwrap_or_default();
            println!(
                "migration decide: step={} decision={decision} reasons={reasons}",
                record["step"].as_str().unwrap_or("")
            );
            if decision == "activate" {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(reason) => {
            eprintln!("migration decide: {reason}");
            ExitCode::from(2)
        }
    }
}

/// `migration measure --step <id> --python <path> --out <new-file> [--pairs <n>]`.
fn measure_command(rest: &[std::ffi::OsString]) -> ExitCode {
    let (mut step, mut python, mut output, mut pairs, mut candidate) =
        (None, None, None, None, None);
    // Test-only: allow fewer pairs than the protocol minimum.
    let allow_few_pairs = rest.iter().any(|arg| arg == "--test-allow-few-pairs");
    let rest = rest
        .iter()
        .filter(|arg| *arg != "--test-allow-few-pairs")
        .cloned()
        .collect::<Vec<_>>();
    for pair in rest.chunks(2) {
        let [flag, value] = pair else {
            eprintln!("migration measure: every flag needs a value");
            return ExitCode::from(2);
        };
        let slot = match flag.to_str() {
            Some("--step") => &mut step,
            Some("--python") => &mut python,
            Some("--out") => &mut output,
            Some("--pairs") => &mut pairs,
            // Test-only: measure this executable instead of the registered candidate.
            Some("--test-candidate") => &mut candidate,
            Some("--runs") => {
                eprintln!("migration measure: --runs is replaced by --pairs");
                return ExitCode::from(2);
            }
            _ => {
                eprintln!("migration measure: unknown flag");
                return ExitCode::from(2);
            }
        };
        if slot.replace(value.clone()).is_some() {
            eprintln!("migration measure: a flag is repeated");
            return ExitCode::from(2);
        }
    }
    let (Some(step), Some(python), Some(output)) = (step, python, output) else {
        eprintln!("migration measure: --step, --python and --out are required");
        return ExitCode::from(2);
    };
    let pairs = match pairs.map(|value| value.to_string_lossy().parse::<usize>()) {
        None => measure::DEFAULT_PAIRS,
        Some(Ok(pairs)) => pairs,
        Some(Err(_)) => {
            eprintln!("migration measure: --pairs must be a number");
            return ExitCode::from(2);
        }
    };
    let source = match &candidate {
        Some(path) => measure::Source::TestOverride(std::path::Path::new(path)),
        None => measure::Source::Registered,
    };
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    match measure::run(
        root,
        &step.to_string_lossy(),
        std::path::Path::new(&python),
        &source,
        pairs,
        allow_few_pairs,
        std::path::Path::new(&output),
    ) {
        Ok(record) => {
            let mut line = format!(
                "migration measure: step={} os={} pairs={}",
                record["step"].as_str().unwrap_or(""),
                record["os"].as_str().unwrap_or(""),
                record["pairs"],
            );
            for regime in record["regimes"].as_array().into_iter().flatten() {
                let state = regime["cache_state"].as_str().unwrap_or("");
                for side in ["oracle", "candidate"] {
                    let summary = &regime["summary"][side];
                    line.push_str(&format!(
                        " {state}_{side}_cpu_us_p95={} {state}_{side}_tree_max_rss_bytes_p95={}",
                        summary["cpu_us_p95"], summary["tree_max_rss_bytes_p95"],
                    ));
                }
            }
            println!("{line}");
            ExitCode::SUCCESS
        }
        Err(reason) => {
            eprintln!("migration measure: {reason}");
            ExitCode::FAILURE
        }
    }
}

/// `migration verify --step <id> --python <path> --out <new-file> [--test-candidate <path>]`.
/// Exit 0 when every case matches; 1 on a refusal or a failed case.
fn verify_command(rest: &[std::ffi::OsString]) -> ExitCode {
    let (mut step, mut python, mut output, mut candidate, mut oracle, mut wrong, mut plant) =
        (None, None, None, None, None, None, None);
    let mut scope = None;
    for pair in rest.chunks(2) {
        let [flag, value] = pair else {
            eprintln!("migration verify: every flag needs a value");
            return ExitCode::from(2);
        };
        let slot = match flag.to_str() {
            Some("--step") => &mut step,
            Some("--python") => &mut python,
            Some("--out") => &mut output,
            // Test-only: point at a candidate binary before a port registers one.
            Some("--test-candidate") => &mut candidate,
            // Test-only: a script in place of the Python oracle.
            Some("--test-oracle") => &mut oracle,
            // Test-only: plant a wrong vector in this vector set.
            Some("--test-wrong-vector") => &mut wrong,
            // Test-only: write this file into CAREERBREW_HOME during verify
            // (a step that counts home writes must count it).
            Some("--test-plant-home-write") => &mut plant,
            // Test-only: `full` or `allow-python` (see `verify::Plants`).
            Some("--test-scope") => &mut scope,
            _ => {
                eprintln!("migration verify: unknown flag");
                return ExitCode::from(2);
            }
        };
        if slot.replace(value.clone()).is_some() {
            eprintln!("migration verify: a flag is repeated");
            return ExitCode::from(2);
        }
    }
    let (Some(step), Some(output)) = (step, output) else {
        eprintln!("migration verify: --step and --out are required");
        return ExitCode::from(2);
    };
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    match verify::run(
        root,
        &step.to_string_lossy(),
        python.as_deref().map(std::path::Path::new),
        candidate.as_deref().map(std::path::Path::new),
        oracle.as_deref().map(std::path::Path::new),
        verify::Plants {
            wrong: wrong.as_deref().and_then(std::ffi::OsStr::to_str),
            home_write: plant.as_deref().and_then(std::ffi::OsStr::to_str),
            scope: scope.as_deref().and_then(std::ffi::OsStr::to_str),
        },
        std::path::Path::new(&output),
    ) {
        Ok(record) => {
            let failed = record["failed_cases"]
                .as_array()
                .map(|cases| {
                    cases
                        .iter()
                        .filter_map(|case| case.as_str())
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .unwrap_or_default();
            println!(
                "migration verify: step={} cases={} passed={} failed={}",
                record["step"].as_str().unwrap_or(""),
                record["case_count"],
                record["passed_count"],
                if failed.is_empty() { "none" } else { &failed },
            );
            if record["passed"] == true {
                ExitCode::SUCCESS
            } else {
                eprintln!("migration verify: case(s) differ from the oracle: {failed}");
                ExitCode::FAILURE
            }
        }
        Err(reason) => {
            eprintln!("migration verify: {reason}");
            ExitCode::FAILURE
        }
    }
}

/// `migration vector-check`: the vector-driver kind (`rust-04a`). One
/// generated vector file feeds the Python and the Rust driver. Exit 0 when
/// every case matches, 1 when a case fails, 2 on a refusal.
fn vector_check_command(rest: &[std::ffi::OsString]) -> ExitCode {
    let mut slots: [Option<std::ffi::OsString>; 7] = Default::default();
    for pair in rest.chunks(2) {
        let [flag, value] = pair else {
            eprintln!("migration vector-check: every flag needs a value");
            return ExitCode::from(2);
        };
        let index = match flag.to_str() {
            Some("--python") => 0,
            Some("--generator") => 1,
            Some("--driver") => 2,
            Some("--candidate") => 3,
            // Test-only: run a Python script as the Rust side.
            Some("--test-candidate-script") => 4,
            Some("--out") => 5,
            // Test-only: plant a defect in the Rust answer.
            Some("--test-plant") => 6,
            _ => {
                eprintln!("migration vector-check: unknown flag");
                return ExitCode::from(2);
            }
        };
        if slots[index].replace(value.clone()).is_some() {
            eprintln!("migration vector-check: a flag is repeated");
            return ExitCode::from(2);
        }
    }
    let [python, generator, driver, binary, script, Some(output), plant] = slots else {
        eprintln!("migration vector-check: --out is required");
        return ExitCode::from(2);
    };
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    let output = std::path::PathBuf::from(output);
    if let Err(reason) = vecdriver::check_out(&output) {
        eprintln!("migration vector-check: {reason}");
        return ExitCode::from(2);
    }
    let script = script.map(std::path::PathBuf::from);
    let candidate = match (&binary, &script) {
        (Some(binary), None) => vecdriver::Candidate::Binary(std::path::Path::new(binary)),
        (None, Some(script)) => vecdriver::Candidate::PythonScript(script),
        _ => {
            eprintln!("migration vector-check: give one of --candidate or --test-candidate-script");
            return ExitCode::from(2);
        }
    };
    let plant = match vecdriver::Plant::parse(plant.as_deref().and_then(std::ffi::OsStr::to_str)) {
        Ok(plant) => plant,
        Err(reason) => {
            eprintln!("migration vector-check: {reason}");
            return ExitCode::from(2);
        }
    };
    let (generator, driver) = match (generator, driver) {
        (Some(g), Some(d)) => (g, d),
        (None, None) if python.is_none() => (
            vecdriver::RUST_04.generator.into(),
            vecdriver::RUST_04.driver.into(),
        ),
        _ => {
            eprintln!("migration vector-check: provide both --generator and --driver");
            return ExitCode::from(2);
        }
    };
    let result = vecdriver::record(
        root,
        python.as_deref().map(std::path::Path::new),
        std::path::Path::new(&generator),
        std::path::Path::new(&driver),
        candidate,
        plant,
        vecdriver::Scope::default(),
    )
    .and_then(|record| vecdriver::write_new(&output, &record).map(|()| record));
    match result {
        Ok(record) => {
            let failed = record["failed_cases"]
                .as_array()
                .map(|cases| {
                    cases
                        .iter()
                        .filter_map(|case| case.as_str())
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .unwrap_or_default();
            println!(
                "migration vector-check: cases={} passed={} failed={}",
                record["case_count"],
                record["passed_count"],
                if failed.is_empty() { "none" } else { &failed },
            );
            if record["passed"] == true {
                ExitCode::SUCCESS
            } else {
                eprintln!("migration vector-check: case(s) differ: {failed}");
                ExitCode::FAILURE
            }
        }
        Err(reason) => {
            eprintln!("migration vector-check: {reason}");
            ExitCode::from(2)
        }
    }
}
