//! #2148: a refused input says what is wrong and what to do next. On a
//! made-up home whose files are lists, each refusal of a
//! direct run prints the ledger sentences of its command before the
//! machine-read line.
mod common;

use std::process::Command;

/// Commands that refuse such a home.
const COMMANDS: &str = "actions,checklist,config show,cards stats,cards review,goals show,\
drill list,library list,teach next,work collect,work gaps,work plan,work standup,work focus,\
work project list,day log,day inbox,day end,day wrap,day suggestions,indie review,indie scan,\
peer export,report latest,report list,ladder list,privacy scan,mail scan,jobs strategy,review";

/// Files that each hold a list where the commands read a map.
const DAMAGED: &str = "settings.yaml,machine.yaml,profile.yaml,goals.yaml,plugins.lock.json,\
work/connectors.yaml,work/sources.yaml,work/projects.yaml,work/goals.yaml,work/tasks.yaml,\
jobs/strategy.yaml,indie/projects.yaml,indie/bets.yaml";

#[test]
fn twenty_refused_commands_print_their_sentence() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    for file in DAMAGED.split(',') {
        let path = data.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "[]\n").unwrap();
    }
    std::fs::write(data.join(".plaintext"), "").unwrap();
    let ledger = include_str!("../../../config/handover-ledger.csv");
    let mut refused = Vec::new();
    for command in COMMANDS.split(',') {
        let output = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
            .args(command.split(' '))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", dir.path())
            .env("CAREERBREW_HOME", &data)
            .env("CAREERBREW_KEY_FILE", dir.path().join("backup.key"))
            .env("CAREERBREW_LLM", "off")
            .env("CAREERBREW_NOTIFY", "off")
            .env("DO_NOT_TRACK", "1")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        if output.status.code() != Some(64) {
            continue;
        }
        let stderr = String::from_utf8(output.stderr).unwrap();
        let name = command.replace(' ', ".");
        let (sentences, last) = stderr.trim_end().rsplit_once('\n').unwrap_or(("", &stderr));
        assert!(last.starts_with("native: unsupported "), "{name}: {stderr}");
        assert!(!sentences.is_empty(), "{name}: no sentence");
        for line in sentences.lines() {
            let text = line.strip_prefix("refused: ").expect("a sentence line");
            let text = text
                .strip_prefix("- ")
                .or_else(|| text.strip_prefix("known cause: "))
                .unwrap_or(text);
            assert!(
                text == "this input is not supported."
                    || text == "known causes:"
                    || ledger.contains(text)
                    || ledger.contains(&text.replace('"', "\"\"")),
                "{name}: {text}"
            );
        }
        refused.push(name);
    }
    assert!(refused.len() >= 20, "only {}: {refused:?}", refused.len());
}
