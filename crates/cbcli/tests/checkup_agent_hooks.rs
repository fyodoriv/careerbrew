//! The checkup row for the agent hooks `Agentfile.yaml` declares (#1353).
//! Synthetic homes and checkouts only; the row reads and never writes.

use std::path::Path;
use std::process::Command;

const HOOK: &str = "bash hooks/block-local-tests.sh";

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn settings(command: &str) -> String {
    serde_json::json!({"hooks": {"PreToolUse": [
        {"matcher": "Bash", "hooks": [{"type": "command", "command": command}]}
    ]}})
    .to_string()
}

struct Machine {
    home: tempfile::TempDir,
    checkout: tempfile::TempDir,
}

/// A checkout that declares one hook, and a home that holds agentbrew.
fn machine() -> Machine {
    let machine = Machine {
        home: tempfile::tempdir().unwrap(),
        checkout: tempfile::tempdir().unwrap(),
    };
    put(
        &machine.checkout.path().join("Agentfile.yaml"),
        &format!("hooks:\n  - event: PreToolUse\n    matcher: Bash\n    command: '{HOOK}'\n"),
    );
    std::fs::create_dir_all(machine.home.path().join(".config/agentbrew")).unwrap();
    machine
}

impl Machine {
    fn put(&self, name: &str, text: &str) {
        put(&self.home.path().join(name), text);
    }

    fn row(&self) -> (String, i32) {
        let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
            .arg("__agent-hooks")
            .arg(self.checkout.path())
            .env_clear()
            .env("HOME", self.home.path())
            .env("PATH", "")
            .output()
            .unwrap();
        (
            String::from_utf8(out.stdout).unwrap(),
            out.status.code().unwrap(),
        )
    }
}

#[test]
fn a_missing_hook_is_named_with_the_command_that_installs_it() {
    let machine = machine();
    machine.put(".claude/settings.json", r#"{"hooks": {}}"#);
    let (row, code) = machine.row();
    assert_eq!(
        row,
        "FAIL  agent hooks: not installed for claude: PreToolUse Bash block-local-tests.sh \
         -> fix: run `agentbrew sync` in the main careerbrew checkout\n"
    );
    assert_eq!(code, 1);
}

#[test]
fn installed_hooks_give_no_finding() {
    let machine = machine();
    machine.put(".claude/settings.json", &settings(HOOK));
    assert_eq!(
        machine.row().0,
        "ok    agent hooks: 1 declared, installed for claude; codex is not set up here\n"
    );
    // A wrapper in front of the command still runs the hook.
    machine.put(".codex/hooks.json", &settings(&format!("wrap.sh {HOOK}")));
    let (row, code) = machine.row();
    assert_eq!(
        row,
        "ok    agent hooks: 1 declared, installed for claude, codex\n"
    );
    assert_eq!(code, 0);
}

#[test]
fn an_agent_agentbrew_did_not_detect_is_not_checked_for_hooks() {
    let machine = machine();
    machine.put(".claude/settings.json", &settings(HOOK));
    std::fs::create_dir_all(machine.home.path().join(".codex")).unwrap();
    machine.put(
        ".config/agentbrew/state.yaml",
        "agents:\n  - name: codex\n    detected: false\n",
    );
    let (row, code) = machine.row();
    assert_eq!(
        row,
        "ok    agent hooks: 1 declared, installed for claude; codex is not set up here\n"
    );
    assert_eq!(code, 0);
}

#[test]
fn an_agent_with_its_own_config_folder_is_checked() {
    let machine = machine();
    machine.put(
        ".config/agentbrew/state.yaml",
        "agents:\n  - name: claude-code\n    detected: true\n    skillsDir: ~/own/skills\n",
    );
    machine.put("own/settings.json", r#"{"hooks": {}}"#);
    let (row, code) = machine.row();
    assert!(row.contains("not installed for claude"), "{row}");
    assert_eq!(code, 1);
    machine.put("own/settings.json", &settings(HOOK));
    assert_eq!(machine.row().1, 0);
}

#[test]
fn an_unreadable_agentbrew_state_is_not_checked_never_ok() {
    let machine = machine();
    machine.put(".claude/settings.json", &settings(HOOK));
    machine.put(".config/agentbrew/state.yaml", "agents: [\n");
    let (row, code) = machine.row();
    assert!(
        row.starts_with("FAIL  agent hooks: could not check"),
        "{row}"
    );
    assert_eq!(code, 1);
}

#[test]
fn text_that_does_not_run_the_command_is_not_installed() {
    let machine = machine();
    let prompt = serde_json::json!({"hooks": {"PreToolUse": [
        {"matcher": "Bash", "hooks": [{"type": "prompt", "prompt": HOOK}]}
    ]}})
    .to_string();
    for text in [
        prompt,
        settings(&format!("echo {HOOK}")),
        settings(&format!("true # {HOOK}")),
        settings(&format!("wrap.sh; echo {HOOK}")),
    ] {
        machine.put(".claude/settings.json", &text);
        let (row, code) = machine.row();
        assert!(row.contains("not installed for claude"), "{text}: {row}");
        assert_eq!(code, 1);
    }
    machine.put(
        ".claude/settings.json",
        &settings(&format!("bash /opt/wrap.sh {HOOK}")),
    );
    assert_eq!(machine.row().1, 0);
}

#[test]
fn the_row_hides_the_text_and_lists_a_repeated_hook_once() {
    let machine = machine();
    let hook = "  - event: PreToolUse\n    matcher: Bash\n    \
                command: 'notify --token invented-private-value /invented/folder'\n";
    put(
        &machine.checkout.path().join("Agentfile.yaml"),
        &format!("hooks:\n{hook}{hook}"),
    );
    machine.put(".claude/settings.json", r#"{"hooks": {}}"#);
    assert_eq!(
        machine.row().0,
        "FAIL  agent hooks: not installed for claude: PreToolUse Bash command \
         -> fix: run `agentbrew sync` in the main careerbrew checkout\n"
    );
}

#[test]
fn another_matcher_is_not_the_declared_hook() {
    let machine = machine();
    machine.put(
        ".claude/settings.json",
        &settings(HOOK).replace("\"Bash\"", "\"Edit\""),
    );
    let (row, code) = machine.row();
    assert!(row.contains("not installed for claude"), "{row}");
    assert_eq!(code, 1);
}

#[test]
fn a_missing_or_unreadable_settings_file_is_not_checked_never_ok() {
    let machine = machine();
    machine.put(".claude/settings.json", &settings(HOOK));
    std::fs::create_dir_all(machine.home.path().join(".codex")).unwrap();
    let (row, code) = machine.row();
    assert_eq!(
        row,
        "FAIL  agent hooks: could not check codex (~/.codex/hooks.json is missing) \
         -> fix: run `agentbrew sync` in the main careerbrew checkout\n"
    );
    assert_eq!(code, 1);

    machine.put(".codex/hooks.json", "not json");
    let (row, code) = machine.row();
    assert!(
        row.starts_with(
            "FAIL  agent hooks: could not check codex (~/.codex/hooks.json cannot be read)"
        ),
        "{row}"
    );
    assert!(row.contains("repair the file"), "{row}");
    assert_eq!(code, 1);
}

#[test]
fn an_unreadable_agentfile_is_not_checked() {
    let machine = machine();
    machine.put(".claude/settings.json", &settings(HOOK));
    put(
        &machine.checkout.path().join("Agentfile.yaml"),
        "hooks: [\n",
    );
    let (row, code) = machine.row();
    assert!(
        row.starts_with("FAIL  agent hooks: could not check: Agentfile.yaml cannot be read"),
        "{row}"
    );
    assert_eq!(code, 1);
}

#[test]
fn a_machine_without_agentbrew_or_an_agent_is_not_a_failure() {
    let machine = machine();
    let (row, code) = machine.row();
    assert_eq!(
        row,
        "note  agent hooks: not checked: neither Claude Code nor Codex is set up here\n"
    );
    assert_eq!(code, 0);

    machine.put(".claude/settings.json", "{}");
    std::fs::remove_dir_all(machine.home.path().join(".config")).unwrap();
    let (row, code) = machine.row();
    assert_eq!(
        row,
        "note  agent hooks: not checked: agentbrew is not installed here\n"
    );
    assert_eq!(code, 0);
}

/// The doctor block between its markers, with a stand-in for the program.
#[test]
fn the_doctor_counts_a_failing_row_and_never_reads_silence_as_ok() {
    let doctor = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/doctor.sh"),
    )
    .unwrap();
    let block = doctor
        .split("# Declared agent hooks")
        .nth(1)
        .and_then(|rest| rest.split("# End declared agent hooks").next())
        .expect("the doctor has the agent hooks block");
    let block = block.split_once('\n').unwrap().1;
    for (stub, want, fails) in [
        ("echo 'ok    agent hooks: x'", "ok    agent hooks: x", "0"),
        (
            "echo 'FAIL  agent hooks: x -> fix: y'; return 1",
            "FAIL  agent hooks: x -> fix: y",
            "1",
        ),
        (
            "return 64",
            "note  agent hooks: not checked: this careerbrew program has no answer \
             -> fix: scripts/native-program.sh",
            "0",
        ),
    ] {
        let script = format!("fails=0; native=/bin/sh; cb() {{ {stub}; }}\n{block}echo \"$fails\"");
        let out = Command::new("bash").arg("-c").arg(script).output().unwrap();
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            format!("{want}\n{fails}\n")
        );
    }
}
