mod activation_anchors;
mod browser_test_receipts;
mod catalog_successor;
mod check_docs;
mod check_release_additions;
mod check_steps;
mod check_unit_test_map;
mod crate_layers;
mod gen_policy_tables;
mod gen_registry;
mod handover_ledger;
mod hook_checks;
mod hosted_status;
mod input_key;
mod inventory;
mod learnings_table;
mod metrics;
mod push_context;
mod python_growth;
mod release_rules;
mod replay;
mod repository_checks;
mod sites;
mod story_batches;
mod story_exec;

use careerbrew_setup::leak_check;
use std::process::ExitCode;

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
    if args.first().is_some_and(|a| a == "crate-layers") {
        return crate_layers::command(&args[1..]);
    }
    if args == ["python-growth"] {
        return python_growth::command();
    }
    // `scripts/check.sh` asks here, so the rule lives in `project.rs` alone.
    if args == ["python-retired"] {
        return if careerbrew_xtask::project::python_retired(std::path::Path::new(".")) {
            std::process::ExitCode::SUCCESS
        } else {
            std::process::ExitCode::FAILURE
        };
    }
    if args == ["check-release-additions"] {
        return check_release_additions::command();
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
    if let [migration, action, flag, stories @ ..] = args.as_slice() {
        if migration == "migration" && action == "inventory" && flag == "--story-exec-check" {
            return story_exec::command(stories);
        }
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
    if args.first().is_some_and(|a| a == "replay") {
        return replay::command(&args[1..]);
    }
    eprintln!("usage: cargo xtask metrics | proof collect | proof check | proof render");
    eprintln!("       cargo xtask check-activation-anchors [<repo-root>]");
    eprintln!("       cargo xtask handover-ledger [--refusals]");
    eprintln!("       cargo xtask python-need [--write]");
    eprintln!("       cargo xtask python-growth");
    eprintln!("       cargo xtask check-unit-test-map");
    eprintln!("       cargo xtask check-release-additions");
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
    eprintln!("       cargo xtask migration inventory --story-exec-check <story>... | all [i/n]");
    eprintln!("       cargo xtask replay --step <id> --candidate <absolute-path> --out <new-file> [--plant <name>]");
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

/// `catalog-successor [--repo <dir>] (<name> | --rebase [--base <ref>])`: freeze the action
/// catalog under a new name, or rebuild a branch's frozen pair during a
/// merge from main or from `--base`; exit 0, 1 on a refusal, 2 on usage.
fn catalog_successor_command(rest: &[std::ffi::OsString]) -> ExitCode {
    const USAGE: &str =
        "usage: cargo xtask catalog-successor [--repo <dir>] (<name> | --rebase [--base <ref>])";
    let mut repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf();
    let mut name: Option<&str> = None;
    let mut rebase = false;
    let mut base: Option<&str> = None;
    let mut args = rest.iter();
    while let Some(arg) = args.next() {
        match (arg.to_str(), args.len()) {
            (Some("--repo"), 1..) => repo = args.next().unwrap().into(),
            (Some("--rebase"), _) if !rebase => rebase = true,
            (Some("--base"), 1..) if base.is_none() => {
                base = args.next().and_then(|word| word.to_str());
                if base.is_none_or(|word| word.starts_with('-')) {
                    eprintln!("{USAGE}");
                    return ExitCode::from(2);
                }
            }
            (Some(word), _) if name.is_none() && !word.starts_with('-') => name = Some(word),
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    if name.is_some() == rebase || (base.is_some() && !rebase) {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    match catalog_successor::run(&repo, name, rebase, base) {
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
