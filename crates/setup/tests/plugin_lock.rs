//! The installed plugin reader fails closed on a damaged lock.
use careerbrew_setup::plugins::installed_in;
use careerbrew_vault::transfer::Context;

#[test]
fn installed_plugins_reject_a_damaged_lock() {
    let temp = tempfile::tempdir().unwrap();
    std::env::set_var("CAREERBREW_HOME", temp.path());
    let ctx = Context::from_env().unwrap();
    std::fs::write(ctx.root.join(".plaintext"), "").unwrap();
    let lock = ctx.root.join("plugins.lock.json");
    assert!(installed_in(&ctx, true).unwrap().is_empty());
    std::fs::write(&lock, r#"{"plugins": {}}"#).unwrap();
    assert!(installed_in(&ctx, true).unwrap().is_empty());

    let mut accepted = Vec::new();
    for text in [
        "{}",
        r#"{"plugins": null}"#,
        r#"{"plugins": []}"#,
        r#"{"plugins": {"x": 5}}"#,
    ] {
        std::fs::write(&lock, text).unwrap();
        for check in [true, false] {
            if installed_in(&ctx, check).is_ok() {
                accepted.push((text, check));
            }
        }
    }
    assert!(accepted.is_empty(), "accepted damaged locks: {accepted:?}");
}

#[test]
fn installed_manifests_are_rechecked_but_removal_still_works() {
    use careerbrew_setup::plugins;
    use serde_json::json;
    use std::{fs, process::Command};

    // Isolate remove(), which reads the process home and updates plugin metadata.
    if std::env::var_os("CB_PLUGIN_LOCK_CHILD").is_none() {
        let root = tempfile::tempdir().unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "installed_manifests_are_rechecked_but_removal_still_works",
            ])
            .current_dir(root.path())
            .env_clear()
            .env("CB_PLUGIN_LOCK_CHILD", "1")
            .env("HOME", root.path())
            .env("CAREERBREW_HOME", root.path())
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let scratch = tempfile::tempdir().unwrap();
    std::env::set_var("HOME", scratch.path());
    std::env::set_var("CAREERBREW_HOME", scratch.path());
    let ctx = Context::from_env().unwrap();
    fs::write(ctx.root.join(".plaintext"), "").unwrap();
    let id = "sample-plugin";
    let folder = plugins::plugins_dir(&ctx).unwrap().join(id);
    let plant = |manifest: serde_json::Value| {
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(plugins::MANIFEST), manifest.to_string()).unwrap();
        let lock = json!({"plugins": {(id): {"name": id, "version": "0.1.0", "origin": "plugin:sample-plugin",
            "source": "local-folder", "tree_sha256": "", "exec_allowed": false}}});
        fs::write(ctx.root.join("plugins.lock.json"), lock.to_string()).unwrap();
    };
    plant(json!({"name": id, "version": "0.1.0", "provides": {"ladders": "missing-folder"}}));
    let message = plugins::installed().unwrap_err().message;
    assert!(
        message.contains("installed plugin sample-plugin has an invalid manifest:")
            && message.contains("missing path"),
        "{message}"
    );
    plant(json!({"name": "Not A Name", "version": "0.1.0"}));
    assert!(plugins::installed()
        .unwrap_err()
        .message
        .contains("invalid manifest"));
    plugins::remove(id, false).unwrap();
    assert!(plugins::installed().unwrap().is_empty());
    plant(json!({"name": id, "version": "0.1.0"}));
    let loaded = plugins::installed().unwrap();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].name, id);
}

#[test]
fn mcp_rows_survive_a_round_trip_without_probing_again() {
    use careerbrew_setup::preflight::{check_rows, probe_facts};
    use serde_json::{json, Value};
    let servers = json!({
        "a-empty": {"url": "https://mcp.example.com/x", "headers": {"X-Key": "${SYNTH_KEY}"}},
        "b-port": {"url": "http://localhost:47001/mcp"},
        "c-cmd": {"command": "synthetic-missing-tool"},
        "d-ok": {"command": "synthetic-present-tool"}
    });
    let mut calls = Vec::new();
    let facts = probe_facts(
        &servers,
        |key| match key {
            "SYNTH_KEY" => Some(String::new()),
            "PATH" => Some("/usr/bin".to_owned()),
            _ => panic!("unexpected environment probe"),
        },
        |host, port| {
            assert_eq!((host, port), ("localhost", 47001));
            false
        },
        |command, path| {
            assert_eq!(path, "/usr/bin");
            calls.push(command.to_owned());
            command == "synthetic-present-tool"
        },
    );
    assert_eq!(calls, ["synthetic-missing-tool", "synthetic-present-tool"]);
    let probed = check_rows(&servers, &facts, "");
    let mut recorded: Value = serde_json::from_str(&facts.to_string()).unwrap();
    assert_eq!(check_rows(&servers, &recorded, ""), probed);
    assert_eq!(
        probed
            .iter()
            .map(|row| row["value"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "empty launchd var",
            "port 47001 closed",
            "command not on launchd PATH"
        ]
    );
    // The invented commands are absent. Supplied successes must win over the host.
    recorded["servers"]["b-port"]["port_open"] = json!(true);
    recorded["servers"]["c-cmd"]["command_found"] = json!(true);
    let rows = check_rows(&servers, &recorded, "");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["check"], "mcp a-empty");
    assert_eq!(
        check_rows(&json!({"d-ok": servers["d-ok"]}), &recorded, ""),
        vec![json!({
            "check": "mcp", "value": "1 servers", "ok": true,
            "safe": "every MCP server resolves in the desktop app's launchd env"
        })]
    );
}

#[test]
fn preflight_never_records_nonempty_values_or_probes_a_disabled_endpoint() {
    use careerbrew_setup::preflight::probe_facts;
    use serde_json::json;
    let servers = json!({
        "skip": {"url": "https://localhost", "headers": {"X-Missing": "${EMPTY}"}},
        "local": {"url": "https://[::1]", "headers": {"X-Set": "${SET}"}},
        "tool": {"command": "/synthetic/tool"},
    });
    let facts = probe_facts(
        &servers,
        |key| match key {
            "EMPTY" => Some(String::new()),
            "SET" => Some("not-for-replay".to_owned()),
            _ => None,
        },
        |host, port| {
            assert_eq!((host, port), ("::1", 443));
            true
        },
        |command, path| {
            assert_eq!(command, "/synthetic/tool");
            assert_eq!(path, "/usr/bin:/bin:/usr/sbin:/sbin");
            true
        },
    );
    assert_eq!(
        facts["servers"],
        json!({
            "skip": {"vars": {"EMPTY": ""}},
            "local": {"vars": {"SET": "set"}, "port_open": true},
            "tool": {"vars": {}, "command_found": true},
        })
    );
}
