//! What an install does when the Python files leave (#3062): synthetic homes,
//! no Python runs. The fourth point, an old `.venv`, is in `ready_program.rs`.
mod port_home;
use port_home::Home;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

const NOW: &str = "2026-12-28T10:00:00";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

// Intentional difference from Python. A stale checkout must not turn
// a correct solution into a failed attempt. This runs outside oracle replay.
#[test]
fn replay_grades_with_the_path_runner_when_the_checkout_lacks_pytest() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let home = Home::new(&[]);
    let repo = home.base.join("sample");
    let checkout = home.base.join("current");
    let bin = home.base.join("tools");
    for path in [repo.join("tests"), checkout.join(".venv/bin"), bin.clone()] {
        std::fs::create_dir_all(path).unwrap();
    }
    let git = |args: &[&str]| {
        let out = Command::new("/usr/bin/git")
            .env_clear()
            .env("HOME", &home.base)
            .env("PATH", "/usr/bin:/bin")
            .current_dir(&repo)
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=test@example.invalid",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    git(&["init", "-q"]);
    git(&["commit", "--allow-empty", "-qm", "start"]);
    std::fs::write(repo.join("tests/test_add.py"), "").unwrap();
    std::fs::write(repo.join("solution.txt"), "correct").unwrap();
    git(&["add", "tests/test_add.py", "solution.txt"]);
    git(&["commit", "-qm", "exercise (#7)"]);
    symlink("/usr/bin/false", checkout.join(".venv/bin/python")).unwrap();
    symlink("/usr/bin/git", bin.join("git")).unwrap();
    let runner = bin.join("python3");
    std::fs::write(
        &runner,
        r#"#!/bin/sh
[ "$*" = "-m pytest --version" ] && exit 0
[ "$3" = -q ] && [ -f tests/test_add.py ] || exit 2
if [ -f solution.txt ]; then
    echo 'PASSED tests/test_add.py::test_add'
else
    echo 'FAILED tests/test_add.py::test_add'
    exit 1
fi
"#,
    )
    .unwrap();
    std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o755)).unwrap();
    let run = |args: &[&str]| {
        let out = home
            .command(NOW, &[], args)
            .env("CAREERBREW_NATIVE_REPO", &checkout)
            .env("PATH", &bin)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    run(&[
        "learn",
        "replay",
        "start",
        "alpha",
        "7",
        "--repo",
        repo.to_str().unwrap(),
    ]);
    let replay = home.data.join("learn/alpha/replay");
    assert!(!replay.join("7/solution.txt").exists());
    std::fs::write(replay.join("7/solution.txt"), "correct").unwrap();
    run(&["learn", "replay", "check", "alpha", "7"]);
    let attempt: serde_json::Value =
        serde_json::from_slice(&std::fs::read(replay.with_extension("jsonl")).unwrap()).unwrap();
    assert_eq!(attempt["passed"], true);
}

#[test]
fn a_launcher_on_a_checkout_without_python_runs_the_program_or_names_one_step() {
    for mode in [None, Some("--python")] {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let (checkout, bin, fake) = (
            base.join("O'Brien apps"),
            base.join("bin"),
            base.join("fake"),
        );
        std::fs::create_dir_all(checkout.join("target/release")).unwrap();
        std::fs::create_dir_all(&fake).unwrap();
        // The removal keeps the Rust workspace and drops `pyproject.toml`.
        std::fs::write(checkout.join("Cargo.toml"), "[workspace]\n").unwrap();
        // A `uv` that only repeats its words, so a Python start is visible.
        std::os::unix::fs::symlink("/bin/echo", fake.join("uv")).unwrap();
        let path = format!("{}:/usr/bin:/bin", fake.display());
        let command = |program: &Path| {
            let mut command = Command::new(program);
            command
                .env_clear()
                .env("PATH", &path)
                .env("HOME", &base)
                .env("CAREERBREW_BIN_DIR", &bin)
                .env("CAREERBREW_EVENTS", "off");
            command
        };
        let install = || {
            command(Path::new("/bin/bash"))
                .arg(repo().join("scripts/install-launcher.sh"))
                .args(mode)
                .arg(&checkout)
                .output()
                .unwrap()
        };
        let installed = install();
        if mode.is_some() {
            assert_eq!(installed.status.code(), Some(64));
            assert!(!bin.join("careerbrew").exists());
            continue;
        }
        assert_eq!(installed.status.code(), Some(1), "{installed:?}");
        assert!(!bin.join("careerbrew").exists());
        assert!(String::from_utf8_lossy(&installed.stderr).contains("scripts/native-program.sh"));
        let program = checkout.join("target/release/careerbrew-native");
        std::os::unix::fs::symlink("/bin/echo", &program).unwrap();
        assert!(install().status.success());
        std::fs::remove_file(&program).unwrap();
        let run = || {
            command(Path::new("/bin/sh"))
                .arg(bin.join("careerbrew"))
                .arg("status")
                .output()
                .unwrap()
        };

        let missing = run();
        assert_eq!(missing.status.code(), Some(1), "{mode:?} {missing:?}");
        assert!(
            missing.stdout.is_empty(),
            "uv started: {mode:?} {missing:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&missing.stderr),
            "careerbrew-native is missing or not executable. Run scripts/native-program.sh in the checkout and retry.\n",
        );

        std::os::unix::fs::symlink(
            "/bin/echo",
            checkout.join("target/release/careerbrew-native"),
        )
        .unwrap();
        let present = run();
        assert!(present.status.success(), "{mode:?} {present:?}");
        assert_eq!(String::from_utf8_lossy(&present.stdout), "status\n");
    }
}

#[test]
fn the_list_and_the_checkup_name_each_plugin_file_that_uses_the_python_form() {
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
    let plugin = home.base.join("demo-source");
    std::fs::create_dir_all(plugin.join("commands")).unwrap();
    for (name, text) in [
        (
            "careerbrew-plugin.yaml",
            "name: demo\nversion: 1.0.0\nrequires: '>=0.1.0'\ndescription: Synthetic plugin.\n\
             sources: [{kind: command, run: 'python3 collect.py'}]\n\
             checkup: [{name: history, run: [python3, -m, careerbrew.checkup_runs, last, demo, .]}]\n",
        ),
        ("collect.py", "if __name__ == \"__main__\": import careerbrew.paths\n"),
        (
            "commands/draft.md",
            "Then run:\n\npython3 -m careerbrew.work.drafts save\n",
        ),
        ("commands/watch.py", "import careerbrew.day.watch\n"),
        ("commands/stop.py", "from careerbrew.day.watch import stop\nstop()\n"),
        ("commands/stop_comment.py", "from careerbrew.day.watch import (\n    status,  # status()\n    stop,\n)\n"),
        ("commands/stop_many.py", "from careerbrew.day.watch import (\n    status,  # local\n    stop,\n)\nstop()\n"),
        ("commands/stop_tight.py", "from careerbrew.day.watch import(stop); stop()\n"),
        ("commands/list.py", "import os, careerbrew\n"),
        ("commands/inline.md", "python -c \"if True: import careerbrew\"\n"),
        ("commands/quoted.md", "python -c \"if '#': import careerbrew\"\n"),
        // The command itself, and another package, are not the Python form.
        (
            "commands/fine.md",
            "import os # unrelated, careerbrew\ncareerbrew plugin list\nimport careerbrewing\npython3 -m careerbrewing\npython -c \"import careerbrewing\"\n",
        ),
    ] {
        std::fs::write(plugin.join(name), text).unwrap();
    }
    home.ok(NOW, &["plugin", "add", plugin.to_str().unwrap()]);

    let listed = home.ok(NOW, &["plugin", "list"]);
    let env = [("CAREERBREW_PYTHON_INVENTORY", "1")];
    let (_, checked, _) = home.run_with(NOW, &env, &["plugin", "list"]);
    assert_eq!(checked, format!("python inventory v1\n{listed}"));
    let found: Vec<&str> = listed
        .lines()
        .filter(|line| line.starts_with("python form:"))
        .collect();
    assert_eq!(
        found,
        [
            "python form: demo/careerbrew-plugin.yaml -> use `careerbrew checkup-runs`",
            "python form: demo/collect.py -> use `the careerbrew command (docs/plugins.md)`",
            "python form: demo/commands/draft.md -> use `careerbrew draft`",
            "python form: demo/commands/inline.md -> use `the careerbrew command (docs/plugins.md)`",
            "python form: demo/commands/list.py -> use `the careerbrew command (docs/plugins.md)`",
            "python form: demo/commands/quoted.md -> use `the careerbrew command (docs/plugins.md)`",
            "python form: demo/commands/stop.py -> use `careerbrew day watch off`",
            "python form: demo/commands/stop_comment.py -> use `careerbrew day watch off`",
            "python form: demo/commands/stop_many.py -> use `careerbrew day watch off`",
            "python form: demo/commands/stop_tight.py -> use `careerbrew day watch off`",
            "python form: demo/commands/watch.py -> use `careerbrew day watch on`",
        ],
        "{listed}"
    );

    let (code, out, err) = home.run(NOW, &["checkup"]);
    assert!(code == 0 || code == 1, "exit {code}: {out}{err}");
    let report = home.read("out/reports/latest.json");
    assert!(
        report.contains("11 plugin file(s) use the Python form"),
        "{report}"
    );
    assert!(report.contains("demo/commands/draft.md"), "{report}");
}

fn jobs_folder(home: &Home) -> PathBuf {
    let base = &home.base;
    base.join("Library/LaunchAgents")
}

fn inventory_home() -> Home {
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
    let plugin = home.base.join("demo-source");
    std::fs::create_dir(&plugin).unwrap();
    std::fs::write(
        plugin.join("careerbrew-plugin.yaml"),
        "name: demo\nversion: 1.0.0\nrequires: '>=0.1.0'\ndescription: Synthetic plugin.\n",
    )
    .unwrap();
    home.ok(NOW, &["plugin", "add", plugin.to_str().unwrap()]);
    home
}

// Intentional difference from the Python answers. Silence cannot prove readiness.
#[test]
fn inventory_distinguishes_a_finished_read_from_no_check() {
    let home = Home::new(&[]);
    let listed = home.ok(NOW, &["plugin", "list"]);
    assert!(listed.contains("python inventory v2: ready, plugins=0 files=0 skipped=0"));
    let check = home.json(NOW, &["plugin", "list", "--json"]);
    assert_eq!(check["version"], 2);
    assert_eq!(check["complete"], true);
    assert_eq!(check["ready"], true);
}

#[test]
fn names_all_twelve_uses_and_none_of_ten_harmless_files() {
    let home = inventory_home();
    let uses = [
        (
            "one.json",
            r#"{"command":"python3","args":["-m","careerbrew","day","list"]}"#,
        ),
        (
            "many.json",
            "{\n\"hooks\":[{\"args\":[\n\"-m\",\n\"careerbrew\"],\n\"command\":\"python\"}]}",
        ),
        (
            "flow.yaml",
            "server: {command: python3, args: ['-m', careerbrew]}",
        ),
        (
            "block.yml",
            "command: python\nargs:\n  - -m\n  - careerbrew",
        ),
        (
            "inline.toml",
            "hook = { command = 'python3', args = ['-m', 'careerbrew'] }",
        ),
        (
            "server.toml",
            "[servers.demo]\ncommand = 'bin/python3'\nargs = [\n'-m',\n'careerbrew.day.watch'\n]",
        ),
        ("if.py", "if enabled: import careerbrew"),
        ("try.py", "try: from careerbrew import day"),
        (
            "load.py",
            "pkg = importlib.import_module(\"careerbrew.work.drafts\")",
        ),
        ("run.py", "runpy.run_module('careerbrew')"),
        (
            "shell.sh",
            "python -c 'if enabled: runpy.run_module(\"careerbrew\")'",
        ),
        ("partial.json", "{\npython3 -m careerbrew day"),
    ];
    let harmless = [
        (
            "other.json",
            r#"{"command":"python","args":["-m","careerbrewing"]}"#,
        ),
        (
            "split.json",
            r#"[{"command":"python","args":["-m"]},{"command":"careerbrew"}]"#,
        ),
        ("echo.yml", "command: echo\nargs: ['-m', careerbrew_tools]"),
        ("text.toml", "command = 'careerbrew'"),
        ("comment.py", "# try: import careerbrew"),
        ("neighbor.py", "if enabled: import careerbrewing"),
        ("other.py", "runpy.run_module('careerbrewing')"),
        (
            "string.py",
            "print(\"importlib.import_module('careerbrew-tools')\")",
        ),
        ("comment.sh", "  # python -m careerbrew"),
        ("native.sh", "careerbrew day list"),
    ];
    for (file, text) in uses.into_iter().chain(harmless) {
        home.write(&format!("plugins/demo/{file}"), text);
    }
    let check = home.json(NOW, &["plugin", "list", "--json"]);
    let hits = check["uses"].as_array().unwrap();
    assert_eq!(hits.len(), 12, "{check}");
    for (file, _) in uses {
        assert!(
            hits.iter().any(|hit| hit["file"] == format!("demo/{file}")),
            "{file}"
        );
    }
    assert_eq!(check["files"], 23);
    // Five scripts plus malformed JSON, and six harmless scripts.
    assert_eq!(check["by_lines"], 12);
    assert_eq!(check["ready"], false);
}

#[test]
fn a_private_import_module_alias_still_loads_the_package() {
    assert!(careerbrew_setup::plugins::uses_python_program(
        "from importlib import import_module as _import_module\n_import_module(\"careerbrew\")"
    ));
}

#[test]
fn only_declared_loader_aliases_count_as_imports() {
    use careerbrew_setup::plugins::uses_python_program;
    for code in [
        "from runpy import run_module as _run_module\n_run_module(\"careerbrew\")",
        "from importlib import import_module as load_it\nload_it('careerbrew.work')",
        "from builtins import __import__ as fetch\nprint(fetch('careerbrew'))",
        "from runpy import (run_path, run_module as launch)\nlaunch('careerbrew')",
        "from importlib import import_module as import_profile; import_profile('careerbrew')",
    ] {
        assert!(uses_python_program(code), "{code}");
    }
    for code in [
        "from runpy import run_module as launch\nimport_profile('careerbrew')",
        "from runpy import run_module as launch; import_profile('careerbrew')",
        "from profiles import load as import_profile\nimport_profile('careerbrew')",
        "from runpy import run_module as launch\nlaunch('careerbrewing')",
        "launch('careerbrew')",
    ] {
        assert!(!uses_python_program(code), "{code}");
    }
}

#[test]
fn activated_exec_and_unrelated_import_helpers() {
    use careerbrew_setup::plugins::uses_python_program;
    assert_eq!(
        [
            "source .venv/bin/activate\nexec careerbrew day",
            "source .venv/bin/activate && exec careerbrew day",
            r#"import_profile("careerbrew")"#,
        ]
        .map(uses_python_program),
        [true, true, false]
    );
}

#[test]
fn python_program_mentions_in_plugin_text() {
    let home = inventory_home();
    let cases = [
        // Looking at the first executable missed wrappers, shell syntax and prose.
        ("python3 -m careerbrew.work.drafts save \\\n  draft", true),
        ("python3 -m \\\n  careerbrew day", true),
        ("CAREERBREW_HOME=/x uv run careerbrew day", true),
        ("timeout 60 python3 -m careerbrew day", true),
        ("nohup uv run careerbrew &", true),
        ("zsh -lc \"cd x; uv run careerbrew\"", true),
        ("(cd x && uv run careerbrew)", true),
        ("out=$(python3 -m careerbrew day)", true),
        ("if python3 -m careerbrew day; then", true),
        ("Run `python3 -m careerbrew day`", true),
        ("- Run: uv run careerbrew day", true),
        ("cycle: python -m careerbrew work feed cycle", true),
        ("verify: python3 -m careerbrew x", true),
        ("review_ask_cycle: uvx careerbrew day", true),
        // Separate argv checks missed compact flags, tool installs and quoted arrays.
        ("python3 -mcareerbrew day", true),
        ("python3 -Im careerbrew day", true),
        ("python3 -um careerbrew day", true),
        ("uv --project x run careerbrew", true),
        (
            r#"subprocess.run(["uv", "run", "--project", root,
"careerbrew", "day", "list"])"#,
            true,
        ),
        ("uv run pytest && careerbrew day list", false),
        ("uv run pytest; careerbrew day list", false),
        ("uv run pytest | careerbrew day list", false),
        ("cd tools && uv run --project . careerbrew day", true),
        ("uv tool run careerbrew", true),
        ("uv tool install careerbrew", true),
        ("pipx run careerbrew", true),
        ("pipx install careerbrew", true),
        ("/x/.venv/bin/careerbrew day", true),
        (r#"["python3", "-u", "-m", "careerbrew"]"#, true),
        ("python -m other # python -m careerbrew", true),
        ("command: echo\nargs: ['-m', careerbrew]", true),
        (
            r#"[{"command":"python"},{"command":"echo","args":["-m","careerbrew"]}]"#,
            true,
        ),
        ("#!/x/venv/bin/careerbrew", true),
        // Splitting at -c lost quoted imports with trailing text or a path containing -c.
        (r#"python3 -c "import careerbrew" && echo ok"#, true),
        ("python3 -c 'import careerbrew' || exit 1", true),
        (
            r#"if python -c "import careerbrew" 2>/dev/null; then"#,
            true,
        ),
        (r#"Run `python -c "import careerbrew"` first"#, true),
        (r#""command": "python3 -c 'import careerbrew'","#, true),
        (r#"/x/my-code/bin/python -c "import careerbrew""#, true),
        ("python -Ic 'import x, careerbrew; print(1)'", true),
        ("python -uc 'from careerbrew import day'", true),
        ("python -c 'import careerbrew, sys'", true),
        ("python -c 'import careerbrew-tools'", false),
        (
            r#"subprocess.run([sys.executable, "-c", "import careerbrew"], check=True)"#,
            true,
        ),
        (r#"[sys.executable, "-m", "careerbrew"]"#, true),
        (r#"[sys.executable, "-c", "import json"]"#, false),
        // Per-line matching missed argument lists split across lines.
        (
            r#"subprocess.run([
    sys.executable,
    "-c",
    "import careerbrew",
], check=True)"#,
            true,
        ),
        (
            r#"subprocess.run([
    sys.executable,
    "-m",
    "careerbrew",
], check=True)"#,
            true,
        ),
        ("[\"pipx\",\n \"run\",\n \"careerbrew\"]", true),
        (
            "[\"uv\",\n \"tool\",\n \"install\",\n \"careerbrew\"]",
            true,
        ),
        ("[\"uvx\",\n \"careerbrew\"]", true),
        // Quoted imports count even when no interpreter is named.
        ("print(\"importlib.import_module('careerbrew')\")", true),
        ("import_module(\"careerbrew\")", true),
        ("run_module(\"careerbrew\")", true),
        ("you can import careerbrew-tools", false),
        ("Reads the plan from careerbrew and shows it.", false),
        ("Get the list from careerbrew.", false),
        ("from careerbrew.day import plan", true),
        ("from . import careerbrew", true),
        // Skill prose can mention the native command without running Python.
        ("activate the plugin first.\ncareerbrew day list", false),
        ("import a profile with careerbrew profile import", false),
        ("import your notes, then careerbrew day start", false),
        ("from the plan of today careerbrew shows three items", false),
        // An alias and a custom import call need the same package check.
        ("import os as operating_system, careerbrew", true),
        (r#"__import__("careerbrew")"#, true),
        (r#"__import__("careerbrewing")"#, false),
        // Raw lines miss folded YAML and escaped line breaks inside JSON strings.
        (
            "name: demo\nversion: 1.0.0\ncycle: >-\n  python3 -m\n  careerbrew work feed cycle\n",
            true,
        ),
        (
            r#"{"command":"python3","args":["-c","import sys\nimport careerbrew"]}"#,
            true,
        ),
        (r#"{"args":["import sys\nimport careerbrew"]}"#, true),
        (r#"{"hook":"uv run\ncareerbrew day"}"#, true),
        (r#"{"hook":"python3 -m\ncareerbrew day"}"#, true),
        ("hook: |-\n  python3 -m\n  careerbrew day", true),
        // A regex word boundary alone admitted hyphenated filenames.
        ("uv run yamllint careerbrew-plugin.yaml", false),
        ("uv run careerbrew_tools", false),
        ("uv run careerbrew/x", false),
        ("uv run careerbrew2", false),
        ("uv run careerbrewing", false),
        ("python3 -m careerbrew-plugin", false),
        ("pipx install careerbrew==1.2", true),
        ("uv tool install careerbrew[web]", true),
        ("uvx careerbrew@git...", true),
        // A space-only separator missed lists of quoted words.
        (r#"subprocess.run(["pipx", "run", "careerbrew"])"#, true),
        (r#"["uv", "tool", "install", "careerbrew"]"#, true),
        // Joining a comment continuation swallowed the following command.
        ("# note \\\nuv run careerbrew day", true),
        // Activation can select Python without a direct launcher path.
        ("source .venv/bin/activate && careerbrew day", true),
        ("source .venv/bin/activate\ncareerbrew day", true),
        (". venv/bin/activate; careerbrew", true),
        ("source .venv/bin/activate && careerbrew-plugin", false),
        // Only script comments, paths, unrelated packages and native calls are harmless here.
        ("# python3 -m careerbrew day", false),
        ("python3 other.py", false),
        ("uv run pytest", false),
        ("uv run --project /x/careerbrew pytest", false),
        ("python3 -m careerbrew_tools", false),
        ("careerbrew day list", false),
        ("/folder/careerbrew/", false),
        ("/x/venv/bin/careerbrew-tool", false),
        ("uv run pytest\ncareerbrew day", false),
    ];
    let file = |i: usize, text: &str| match text {
        "activate the plugin first.\ncareerbrew day list"
        | "import a profile with careerbrew profile import"
        | "import your notes, then careerbrew day start"
        | "from the plan of today careerbrew shows three items"
        | "you can import careerbrew-tools"
        | "Reads the plan from careerbrew and shows it."
        | "Get the list from careerbrew."
        | "from careerbrew.day import plan" => format!("demo/{i}.md"),
        s if s.starts_with("subprocess.run(")
            || s.starts_with("import ")
            || s.starts_with("from . ")
            || s.starts_with("__import__") =>
        {
            format!("demo/{i}.py")
        }
        s if s.starts_with("name: demo") => "demo/careerbrew-plugin.yaml".to_owned(),
        s if s.starts_with("hook:") => format!("demo/{i}.yaml"),
        s if s.starts_with('{') => format!("demo/{i}.json"),
        _ => format!("demo/{i}.sh"),
    };
    for (i, (text, _)) in cases.iter().enumerate() {
        home.write(&format!("plugins/{}", file(i, text)), text);
    }
    home.write("plugins/demo/skill.md", "# Run python3 -m careerbrew day");
    home.write("plugins/demo/comment.yml", "  # uv run careerbrew");
    let check = home.json(NOW, &["plugin", "list", "--json"]);
    let found = |file: &str| {
        check["uses"]
            .as_array()
            .unwrap()
            .iter()
            .any(|hit| hit["file"] == file)
    };
    for (i, (text, expected)) in cases.iter().enumerate() {
        assert_eq!(found(&file(i, text)), *expected, "{text}");
    }
    assert!(found("demo/skill.md"));
    assert!(!found("demo/comment.yml"));
}

#[test]
fn binary_assets_and_bytecode_do_not_hide_a_finished_scan() {
    let home = inventory_home();
    home.write("plugins/demo/__pycache__/cache.pyc", "");
    for ext in ["png", "jpg", "pdf", "pyc", "zip"] {
        std::fs::write(home.data.join(format!("plugins/demo/asset.{ext}")), [0xff]).unwrap();
    }
    let check = home.json(NOW, &["plugin", "list", "--json"]);
    assert_eq!(check["binaries"], 5);
    assert_eq!(check["caches"], 1);
    assert_eq!(check["ready"], true);
}

#[test]
fn clean_jobs_have_a_count_and_unread_jobs_have_names() {
    use std::os::unix::fs::symlink;
    let home = inventory_home();
    let folder = jobs_folder(&home);
    // Missing directories used to add an extra row to recorded macOS runs.
    home.run(NOW, &["checkup", "--offline"]);
    assert!(!home
        .read("out/reports/latest.json")
        .contains("LaunchAgents:"));
    std::fs::create_dir_all(&folder).unwrap();
    let mut job = plist::Dictionary::new();
    job.insert("Program".into(), "bin/careerbrew".into());
    plist::Value::Dictionary(job)
        .to_file_xml(folder.join("clean.plist"))
        .unwrap();
    // Run pages put the individual checks in the saved report.
    home.run(NOW, &["checkup", "--offline"]);
    let saved: serde_json::Value =
        serde_json::from_str(&home.read("out/reports/latest.json")).unwrap();
    assert!(saved["done"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["label"] == "LaunchAgents: 1 files read"));
    symlink("clean.plist", folder.join("link.plist")).unwrap();
    std::fs::write(folder.join("broken.plist"), "invalid").unwrap();
    let report = checkup_blockers(&home);
    assert!(report.contains("broken.plist") && report.contains("link.plist"));
    std::fs::rename(&folder, home.base.join("elsewhere")).unwrap();
    symlink("../elsewhere", &folder).unwrap();
    assert!(checkup_blockers(&home).contains("LaunchAgents is a link"));
}

#[test]
fn a_link_does_not_disable_an_allowed_plugin_step() {
    let home = inventory_home();
    let plugin = home.base.join("demo-source");
    std::fs::write(
        plugin.join("careerbrew-plugin.yaml"),
        "name: demo\nversion: 1.0.0\ncheckup: [{name: sample, run: ['true']}]\n",
    )
    .unwrap();
    home.ok(
        NOW,
        &["plugin", "add", plugin.to_str().unwrap(), "--allow-exec"],
    );
    std::os::unix::fs::symlink("target", home.data.join("plugins/demo/link")).unwrap();
    let scan = home.json(NOW, &["plugin", "list", "--json"]);
    assert_eq!(scan["examples"], serde_json::json!(["demo/link"]));
    assert!(checkup_blockers(&home).contains("Python inventory not complete"));
    let report: serde_json::Value =
        serde_json::from_str(&home.read("out/reports/latest.json")).unwrap();
    assert!(report["done"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["label"] == "demo: sample"));
}

#[test]
fn inventory_errors_stay_native_and_jobs_are_checked_before_handoff() {
    let home = Home::new(&[
        (".plaintext", ""),
        ("settings.yaml", "timezone: Etc/UTC\n"),
        ("work/sources.yaml", "sources:\n"),
    ]);
    let folder = jobs_folder(&home);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("broken.plist"), "invalid").unwrap();
    let (_, out, err) = home.run(NOW, &["checkup"]);
    assert!(err.contains("broken.plist") || out.contains("broken.plist"));
    home.write("plugins.lock.json", "{");
    let (code, _, err) = home.run(NOW, &["plugin", "list", "--json"]);
    assert_eq!(code, 2);
    assert!(err.contains("Python inventory not checked"));
}

fn checkup_blockers(home: &Home) -> String {
    let (code, _, _) = home.run(NOW, &["checkup"]);
    assert_eq!(code, 1);
    let report: serde_json::Value =
        serde_json::from_str(&home.read("out/reports/latest.json")).unwrap();
    report["blockers"].to_string()
}

#[test]
fn skips_are_counted_and_never_signal_ready() {
    use std::os::unix::fs::PermissionsExt;
    let home = inventory_home();
    home.write("plugins/demo/large", &"a".repeat((1 << 20) + 1));
    home.write("plugins/demo/node_modules/a", "");
    home.write("plugins/demo/__pycache__/a", "");
    home.write("plugins/demo/denied", "");
    let denied = home.data.join("plugins/demo/denied");
    std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o000)).unwrap();
    let check = home.json(NOW, &["plugin", "list", "--json"]);
    assert_eq!(check["complete"], false);
    assert_eq!(check["ready"], false);
    assert_eq!(check["skipped"], 3);
    assert_eq!(check["caches"], 1);
    assert_eq!(
        check["examples"],
        serde_json::json!(["demo/denied", "demo/large", "demo/node_modules"])
    );
    let text = home.ok(NOW, &["plugin", "list"]);
    assert!(text.contains("not complete") && !text.contains("ready"));
    assert!(checkup_blockers(&home).contains("not complete"));
}

#[test]
fn checkup_warns_even_when_every_plugin_file_was_read() {
    let home = inventory_home();
    home.write("plugins/demo/script.py", "import careerbrew");
    assert!(checkup_blockers(&home).contains("demo/script.py"));
}

#[test]
fn checkup_names_only_the_affected_user_jobs_and_the_repair() {
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
    let jobs = jobs_folder(&home);
    std::fs::create_dir_all(&jobs).unwrap();
    for (name, words) in [
        ("module", "demo/.venv/bin/python -m careerbrew"),
        ("entry", "demo/.venv/bin/careerbrew"),
        ("project", "uv run --project demo careerbrew"),
        ("other", "demo/.venv/bin/python -m careerbrewing"),
        ("native", "bin/careerbrew"),
        ("wrapped", "timeout 60 uv run careerbrew"),
    ] {
        let args: String = words
            .split_whitespace()
            .map(|word| format!("<string>{word}</string>"))
            .collect();
        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>Label</key><string>demo.{name}</string>
<key>ProgramArguments</key><array>{args}<string>CANARY_ARG</string></array>
<key>WorkingDirectory</key><string>CANARY_VALUE</string></dict></plist>"#
        );
        let path = jobs.join(format!("{name}.plist"));
        std::fs::write(&path, xml).unwrap();
        if name == "entry" {
            plist::Value::from_file(&path)
                .unwrap()
                .to_file_binary(path)
                .unwrap();
        }
    }
    let (code, out, err) = home.run(NOW, &["checkup"]);
    assert_eq!(code, 1);
    let report = home.read("out/reports/latest.json");
    for text in [&out, &err, &report] {
        assert!(!text.contains("CANARY_") && !text.contains(".venv/bin"));
    }
    for name in [
        "demo.module",
        "demo.entry",
        "demo.project",
        "demo.wrapped",
        "reload",
    ] {
        assert!(report.contains(name), "{name}");
    }
    for name in ["demo.native", "demo.other"] {
        assert!(!report.contains(name));
    }
}

/// The process that holds the watcher's two locks, as a live watcher does,
/// and the native loop that may replace it. Both end with the test.
struct Watcher(Child, PathBuf);

impl Watcher {
    /// `name` is its first command word: only a Python one is replaced. The
    /// shell never starts a file with that name.
    fn start(home: &Home, name: &str) -> Self {
        Self::start_with(home, name, "trap 'exit 0' TERM")
    }

    /// `on_term` is what it does when asked to stop.
    fn start_with(home: &Home, name: &str, on_term: &str) -> Self {
        let day = home.data.join("day");
        std::fs::create_dir_all(&day).unwrap();
        let held = |file: &str| {
            let lock = std::fs::File::create(day.join(file)).unwrap();
            lock.lock().unwrap();
            lock
        };
        let (watch, turn) = (held("watch.lock"), held("watch.loop.lock"));
        // The child shares both locks and keeps them until it ends.
        let child = Command::new("/bin/sh")
            .arg0(name)
            .args([
                "-c",
                &format!(
                    "{on_term}; trap '' USR1; while :; do sleep 1 </dev/null >/dev/null 2>&1; done"
                ),
                "-m",
                "careerbrew.day.watch",
            ])
            .stdin(Stdio::from(watch))
            .stdout(Stdio::from(turn))
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        std::fs::write(day.join("watch.loop.lock"), pid.to_string()).unwrap();
        home.write(
            "day/watch.json",
            &format!("{{\"state\": \"on\", \"pid\": {pid}}}"),
        );
        Watcher(child, day.join("watch.loop.lock"))
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        let loop_pid = std::fs::read_to_string(&self.1)
            .ok()
            .and_then(|text| text.trim().parse::<u32>().ok());
        if let Some(pid) = loop_pid.filter(|pid| *pid != self.0.id() && *pid > 1) {
            let _ = Command::new("/bin/kill").arg(pid.to_string()).status();
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn watch_on_replaces_a_python_watcher_and_keeps_any_other() {
    for (name, replaced) in [("stand-in-python", true), ("stand-in", false)] {
        let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
        let mut watcher = Watcher::start(&home, name);
        let said = home.ok(NOW, &["day", "watch", "on"]);
        assert_eq!(
            said.contains("already running"),
            !replaced,
            "{name}: {said}"
        );
        assert_eq!(watcher.0.try_wait().unwrap().is_some(), replaced, "{name}");
        // A replacement is a new process that holds the loop lock.
        let mut holder = None;
        careerbrew_workexec::watch::signal_loop(&home.data, |pid| holder = Some(i64::from(pid)));
        let holder = holder.expect("no process holds the loop lock");
        assert_eq!(holder != i64::from(watcher.0.id()), replaced, "{name}");
    }
}

#[test]
fn start_does_not_call_the_watcher_on_while_a_python_one_still_runs() {
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
    // This one ignores the request to stop.
    let _watcher = Watcher::start_with(&home, "stand-in-python", "trap '' TERM");
    let (_, out, err) = home.run(NOW, &["start", "--no-web", "--no-refresh"]);
    let report = home.read("out/reports/latest.json");
    let report: serde_json::Value = serde_json::from_str(&report).unwrap();
    let has = |list: &str| {
        report[list]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == "watch")
    };
    assert!(has("blockers"), "{out}{err}{report}");
    assert!(!has("done"), "{report}");
    assert!(out.contains("1 blocker(s)"), "{out}{err}");
}
