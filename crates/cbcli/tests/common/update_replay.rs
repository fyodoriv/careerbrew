//! Compare the remaining update repairs with the pinned release (#2767).
use super::{common::*, oracle};
use std::fs;

pub fn check(home: &Home, args: &[&str], label: &str) -> Observed {
    let mut expected = if oracle::recording() {
        let answer = observe(home, args, &Side::Python);
        oracle::record(
            &oracle::next_case(),
            serde_json::json!({
                "start":oracle::start(home,args), "args":oracle::portable_args(home,args),
                "label":label, "served":true, "python":oracle::result(&answer)
            }),
        );
        answer
    } else {
        oracle::observed(oracle::replay_case(home, args, label)["python"].take())
    };
    // Exercise the same failure on the first remaining mandatory repair.
    // A blocked stamp must also be planted during a repair, after cache lookup.
    let failure = matches!(label, "failed repair output" | "rust28b-update-uv-fails");
    let hook = if failure {
        fs::read_to_string(home._dir.path().join("fake-bin/uv")).unwrap()
    } else if label.starts_with("local plugin refresh saves once") {
        "/bin/mkdir -p \"$CAREERBREW_HOME/work/update-success.json\"".into()
    } else {
        String::new()
    };
    restore(home);
    let mut actual = observe_configured(home, args, &Side::Native, |cmd| {
        if hook.is_empty() {
            return;
        }
        let dir = home._dir.path().join("repair");
        fs::create_dir_all(&dir).unwrap();
        let source = dir.join("fixture");
        fs::write(
            &source,
            format!("#!/bin/sh\n[ \"$1\" = scripts/install-launcher.sh ] || exit 0\n{hook}\n"),
        )
        .unwrap();
        assert!(std::process::Command::new("/usr/bin/install")
            .args(["-m", "755"])
            .arg(source)
            .arg(dir.join("bash"))
            .status()
            .unwrap()
            .success());
        cmd.env("PATH", format!("{}:{}", dir.display(), home.path));
    });
    expected.stdout = if failure {
        expected.stdout.replace(r#"{"check": "dependencies","#,r#"{"check": "native program", "ok": true}, {"check": "web pages", "ok": true}, {"check": "launcher","#)
            .replace("  dependencies: failed","  native program: ok\n  web pages: ok\n  launcher: failed")
    } else {
        expected
            .stdout
            .replace(r#"{"check": "dependencies", "ok": true}, "#, "")
            .replace("  dependencies: ok\n", "")
            .replace("  [REDACTED]: ok\n", "")
    };
    // The old stand-in did not emit the successful plugin refresh event.
    if !label.starts_with("local plugin refresh") && expected.stdout.contains("plugins") {
        let row = actual.events.first().expect("plugin refresh");
        assert!(
            row.contains("plugin.refresh") && row.contains("\"ok\""),
            "{label}: {row}"
        );
        actual.events.remove(0);
    }
    if let Some(line) = expected.files.iter_mut().find(|f| f.starts_with("calls ")) {
        let calls = fs::read_to_string(home.data.join("calls")).unwrap();
        let mut order = vec!["bash scripts/build-web.sh --check"];
        if expected.stdout.contains("native program") {
            order.extend([
                "bash scripts/build-native.sh --check",
                "bash scripts/build-native.sh",
                "bash scripts/build-web.sh --check",
                "bash scripts/build-web.sh",
                "bash scripts/install-launcher.sh",
            ]);
        }
        if expected.stdout.contains("agent commands") {
            order.push("agentbrew sync");
        }
        assert_eq!(calls.lines().collect::<Vec<_>>(), order, "{label}");
        *line = file_line("calls", calls.as_bytes());
    }
    assert_eq!(actual, expected, "{label}");
    actual
}
