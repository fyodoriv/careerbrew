//! Setup decisions on synthetic inputs and one isolated installation.
use careerbrew_setup::{machine, plugins};
use serde_json::{json, Value};
use std::{fs, process::Command};

#[test]
fn component_switch_preserves_linked_folders_and_dangling_links() {
    for name in [
        "career-ops",
        "career-ops/cv.md",
        "out/strategy.md",
        "out/reports/run.html",
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("records");
        let link = data.join(name);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        fs::create_dir(data.join("jobs")).unwrap();
        fs::create_dir_all(data.join("out")).unwrap();
        fs::write(data.join("out/progress.html"), "keep").unwrap();
        fs::write(data.join(".plaintext"), "").unwrap();
        let target = tmp.path().join("synthetic");
        if name == "career-ops" {
            fs::create_dir(&target).unwrap();
        } else if name.starts_with("out/") {
            fs::write(&target, "linked report").unwrap();
        }
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_setup-component"))
            .current_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
            .env_clear()
            .env("HOME", tmp.path())
            .env("CAREERBREW_HOME", &data)
            .args(["machine", "set", "corporate"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stderr).trim(), "RoleError");
        assert!(link.is_symlink() && data.join("jobs").is_dir());
        assert_eq!(
            fs::read_to_string(data.join("out/progress.html")).unwrap(),
            "keep"
        );
        if name.starts_with("out/") {
            assert_eq!(fs::read_to_string(target).unwrap(), "linked report");
        }
        assert!(!data.join("machine.yaml").exists());
    }
}

#[test]
fn component_split_checks_source_defaults_before_moving_evidence() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("records");
    let source = tmp.path().join("source");
    fs::create_dir(&data).unwrap();
    fs::create_dir(&source).unwrap();
    fs::write(data.join(".plaintext"), "").unwrap();
    let manifest = source.join(plugins::MANIFEST);
    let base = "name: sample\nversion: '1'\nprovides: {evidence_sources: evidence.yaml}\n";
    fs::write(&manifest, base).unwrap();
    let evidence = source.join("evidence.yaml");
    let rows =
        "sources: [{kind: git, path: /srv/repo, authors: [a@example.com]}]\nconnectors: []\n";
    fs::write(&evidence, rows).unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_setup-component"))
            .env_clear()
            .env("HOME", tmp.path())
            .env("CAREERBREW_HOME", &data)
            .args(args)
            .output()
            .unwrap()
    };
    let added = run(&["plugin", "add", source.to_str().unwrap()]);
    assert!(added.status.success(), "{added:?}");
    fs::write(
        &manifest,
        format!("{base}settings_defaults: {{target_level: staff}}\n"),
    )
    .unwrap();
    let settings = data.join("settings.yaml");
    let text = "timezone: UTC\n\t\n";
    fs::write(&settings, text).unwrap();
    let output = run(&["machine", "split-plugin-evidence"]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(String::from_utf8(output.stderr)
        .unwrap()
        .contains("settings.yaml line 2 has a tab"));
    assert_eq!(fs::read_to_string(settings).unwrap(), text);
    assert_eq!(fs::read_to_string(evidence).unwrap(), rows);
    assert!(!data.join("work/sources.yaml").exists());
}

#[test]
fn component_plugin_add_refuses_settings_tabs_before_installing() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let source = tmp.path().join("source");
    fs::create_dir(&data).unwrap();
    fs::create_dir(&source).unwrap();
    fs::write(data.join(".plaintext"), "").unwrap();
    let settings = data.join("settings.yaml");
    let text = "timezone: 'Etc/UTC'\n  \t\n";
    fs::write(&settings, text).unwrap();
    fs::write(
        source.join(plugins::MANIFEST),
        "name: sample\nversion: '1'\nsettings_defaults: {target_level: staff}\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_setup-component"))
        .env_clear()
        .env("HOME", tmp.path())
        .env("CAREERBREW_HOME", &data)
        .args(["plugin", "add", source.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "settings.yaml line 2 has a tab in its indentation, so replace the tab with spaces.\n"
    );
    assert_eq!(fs::read_to_string(settings).unwrap(), text);
    assert!(!data.join("plugins").exists());
    assert!(!data.join("plugins.lock.json").exists());
}

#[test]
fn a_refused_plugin_source_leaves_the_empty_plugins_folder_as_python_does() {
    // Python makes `plugins/` before it reads the source.
    for (name, manifest) in [
        ("no manifest", None),
        ("bad manifest", Some("name: Bad\nversion: '1'\n")),
        ("unreadable manifest", Some("name: [\n")),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        let source = tmp.path().join("source");
        fs::create_dir(&data).unwrap();
        fs::create_dir(&source).unwrap();
        if let Some(text) = manifest {
            fs::write(source.join(plugins::MANIFEST), text).unwrap();
        }
        let output = Command::new(env!("CARGO_BIN_EXE_setup-component"))
            .env_clear()
            .env("HOME", tmp.path())
            .env("CAREERBREW_HOME", &data)
            .args(["plugin", "add", source.to_str().unwrap()])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{name}");
        let left = fs::read_dir(data.join("plugins")).unwrap().count();
        assert_eq!(left, 0, "{name}");
        assert!(!data.join("plugins.lock.json").exists(), "{name}");
    }
}

fn answers() -> Value {
    let answers: Value = serde_json::from_str(include_str!("setup_answers.json")).unwrap();
    assert!(include_str!("../../../scripts/setup-oracle.sh")
        .contains(&format!("pin={}", answers["pin"].as_str().unwrap())));
    answers
}

#[test]
fn detect_under_home() {
    // Keep each synthetic HOME and the process environment out of other tests.
    if let Ok(expected) = std::env::var("CB_SETUP_CHILD") {
        let actual = machine::suggest();
        if expected == "refuse" {
            assert!(actual.is_err());
            assert!(careerbrew_setup::cli::cmd_machine_show().is_err());
        } else {
            assert_eq!(actual.unwrap(), (!expected.is_empty()).then_some(expected));
        }
        return;
    }

    let answers = answers();
    let cases = answers["markers"].as_array().unwrap();
    assert_eq!(cases.len(), 17);
    // Both ~@account/. and ~ with HOME unset require an existing account home.
    let (user, _) = careerbrew_vault::keyfile::current_user().unwrap();
    let mut failed = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let plugin = root.join("plugins/sample");
        fs::create_dir_all(&plugin).unwrap();
        fs::write(root.join(".plaintext"), "").unwrap();
        fs::write(
            root.join("plugins.lock.json"),
            r#"{"plugins":{"sample":{}}}"#,
        )
        .unwrap();
        if case["present"] == true {
            fs::write(root.join(".setup-marker"), "").unwrap();
        }
        let path = case["path"].as_str().unwrap().replace("@account", &user);
        let manifest = json!({"name":"sample","version":"0.1.0","detect":{"env":["SETUP_FLAG"],"paths":[path]}});
        fs::write(plugin.join(plugins::MANIFEST), manifest.to_string()).unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap());
        child
            .args(["--exact", "detect_under_home"])
            .current_dir(root)
            .env_clear()
            .env("CB_SETUP_CHILD", case["answer"].as_str().unwrap_or(""))
            .env("SETUP_FLAG", case["flag"].as_str().unwrap())
            .env("CAREERBREW_HOME", root);
        match case["home"].as_str().unwrap() {
            "fixture" => {
                child.env("HOME", root);
            }
            "empty" => {
                child.env("HOME", "");
            }
            "absent" => {}
            _ => panic!("unrecognized home fixture"),
        }
        let output = child.output().unwrap();
        if !output.status.success() || !String::from_utf8_lossy(&output.stdout).contains("1 passed")
        {
            failed.push(index);
        }
    }
    assert!(
        failed.is_empty(),
        "marker cases differing from Python: {failed:?}"
    );
}

#[test]
fn suggestion_uses_only_supplied_facts() {
    let detect = json!({"env":["SETUP_FLAG"],"paths":["~/.setup-marker"]});
    let empty = |_: &str| false;
    let env = |name: &str| name == "SETUP_FLAG";
    let paths = |path: &str| path == "~/.setup-marker";
    assert_eq!(machine::suggest_decision(&detect, empty, empty), None);
    assert_eq!(
        machine::suggest_decision(&detect, env, empty).as_deref(),
        Some("corporate")
    );
    assert_eq!(
        machine::suggest_decision(&detect, empty, paths).as_deref(),
        Some("corporate")
    );
}

fn manifest(fields: Value) -> Value {
    let mut base = json!({"name":"sample","version":"0.1.0"});
    base.as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    base
}

#[test]
fn malformed_fields_never_reveal_the_input() {
    let dir = tempfile::tempdir().unwrap();
    let canary = format!("zq{}", dir.path().file_name().unwrap().to_string_lossy());
    let letters: String = canary.chars().filter(char::is_ascii_alphabetic).collect();
    for (fields, message) in [
        (
            json!({"policy": {"allowed_hosts": "CANARY"}}),
            "policy.allowed_hosts must be a list of strings",
        ),
        (
            json!({"policy": {"allowed_routes": ["local", 3]}}),
            "policy.allowed_routes must be a list of strings",
        ),
        (
            json!({"policy": {"backup_targets": "CANARY"}}),
            "policy.backup_targets must be a list of strings",
        ),
        (
            json!({"policy": {"agent_may_read_business": "false"}}),
            "policy.agent_may_read_business must be true or false",
        ),
        (
            json!({"policy": {"require_encrypted_backup": "yes-CANARY"}}),
            "policy.require_encrypted_backup must be true or false",
        ),
        (
            json!({"policy": {"export_to_personal": "CANARY"}}),
            "policy.export_to_personal must be one of ['none', 'aggregates', 'redacted', 'full']",
        ),
        (
            json!({"provides": ["CANARY"]}),
            "provides must be a mapping of resource kind to paths",
        ),
        (
            json!({"requires": ">=LETTERS"}),
            "requires must name a version with ASCII digits, e.g. >=0.1.0",
        ),
        (
            json!({"requires": ">=١.٢"}),
            "requires must name a version with ASCII digits, e.g. >=0.1.0",
        ),
        (
            json!({"sensitive_terms": ["CANARY"]}),
            "sensitive_terms must be a relative file path inside the plugin folder",
        ),
        (
            json!({"sensitive_terms": "../CANARY.txt"}),
            "sensitive_terms must be a relative file path inside the plugin folder",
        ),
        (
            json!({"detect": {"env": "CANARY"}}),
            "detect.env must be a list of strings",
        ),
        (
            json!({"detect": {"paths": "CANARY"}}),
            "detect.paths must be a list of strings",
        ),
        (
            json!({"detect": ["CANARY"]}),
            "detect must be a mapping with env and paths lists",
        ),
    ] {
        let text = fields
            .to_string()
            .replace("CANARY", &canary)
            .replace("LETTERS", &letters);
        let input = manifest(serde_json::from_str(&text).unwrap());
        let error = plugins::validate_manifest(&input, dir.path()).unwrap_err();
        assert_eq!(error.message, message);
        assert!(!error.message.contains(&canary) && !error.message.contains(&letters));
    }
    let bad = manifest(json!({"name":"sample\n"}));
    assert!(plugins::validate_manifest(&bad, dir.path())
        .unwrap_err()
        .message
        .contains("plugin name must match"));
}

#[test]
fn valid_manifests_keep_their_values() {
    let dir = tempfile::tempdir().unwrap();
    for fields in [
        json!({"requires":">=0.1.0","sensitive_terms":"terms.txt",
        "detect":{"env":["SETUP_FLAG"],"paths":["~/Library/sample"]},
        "policy":{"allowed_routes":["local"],"allowed_hosts":[],"backup_targets":["~/backup"],
        "agent_may_read_business":false,"require_encrypted_backup":true,"public_metrics":false,
        "export_to_personal":"aggregates"}}),
        json!({"requires":null,"provides":null,"policy":null}),
        json!({"requires":0}),
        json!({"requires":0.1}),
    ] {
        let data = manifest(fields);
        assert_eq!(plugins::validate_manifest(&data, dir.path()).unwrap(), data);
    }
}

#[test]
fn manifest_facts_sort_symlinks_and_refuse_the_first() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("target");
    fs::write(&target, "sample").unwrap();
    for name in ["zz", "aa", "mm"] {
        std::os::unix::fs::symlink(&target, dir.path().join(name)).unwrap();
    }
    let data = manifest(json!({}));
    let mut facts = plugins::manifest_facts(&data, dir.path()).unwrap();
    assert_eq!(facts["symlinks"], json!(["aa", "mm", "zz"]));
    facts["symlinks"] = json!(["a/link", "b/link"]);
    let refusal =
        plugins::validate_manifest_data(&data, &facts, "1.0.0", &|_, _| None).unwrap_err();
    assert!(refusal.message.contains("symlink (a/link)"));
}

#[test]
fn supplied_facts_decide_paths_versions_and_steps() {
    let check = |fields: Value, facts: Value, version: &str| {
        let data = manifest(fields);
        let result = plugins::validate_manifest_data(&data, &facts, version, &|_, _| None);
        if let Ok(ref accepted) = result {
            assert_eq!(accepted, &data);
        }
        result.map_err(|e| e.message)
    };
    let empty = json!({"symlinks":[],"provides":{},"live":{},"terms_inside":true});
    check(json!({}), empty.clone(), "1.0.0").unwrap();
    for (inside, exists, error) in [
        (true, false, "missing path"),
        (false, true, "escapes"),
        (true, true, ""),
    ] {
        let result = check(
            json!({"provides":{"ladders":"ladders"}}),
            json!({"provides":{"ladders":{"inside":inside,"exists":exists}}}),
            "1.0.0",
        );
        if error.is_empty() {
            result.unwrap();
        } else {
            assert!(result.unwrap_err().contains(error));
        }
    }
    let requires = json!({"requires":">=2.0.0"});
    assert!(check(requires.clone(), empty.clone(), "1.9.9")
        .unwrap_err()
        .contains("this is 1.9.9"));
    check(requires, empty.clone(), "2.0.0").unwrap();
    assert!(check(
        json!({"live":{"team":"live/team.yaml"}}),
        json!({"live":{"live/team.yaml":{"inside":true,"is_file":false}}}),
        "1.0.0"
    )
    .unwrap_err()
    .contains("live.team"));
    assert!(check(
        json!({"sensitive_terms":"terms.txt"}),
        json!({"terms_inside":false}),
        "1.0.0"
    )
    .unwrap_err()
    .contains("sensitive_terms"));
    let step = manifest(json!({"work_steps":["bad"]}));
    let error = plugins::validate_manifest_data(&step, &empty, "1.0.0", &|_, _| {
        Some("synthetic step refusal".into())
    })
    .unwrap_err();
    assert!(error.message.starts_with("synthetic step refusal (fix:"));
}

#[test]
fn refresh_visits_each_plugin_once_and_places_the_base_first() {
    let lock = json!({"plugins":{"child":{"extends":"base"},"base":{},"orphan":{"extends":"absent"},"x":{"extends":"y"},"y":{"extends":"x"}}});
    let mut order = plugins::refresh_order(&lock);
    assert!(order.iter().position(|v| v == "base") < order.iter().position(|v| v == "child"));
    order.sort();
    assert_eq!(order, ["base", "child", "orphan", "x", "y"]);
}

#[test]
fn policies_use_intersections_and_keep_safe_defaults() {
    let defaults = plugins::merge_policy(&[], &Default::default());
    assert_eq!(defaults.get("allowed_hosts"), Some(&Value::Null));
    assert_eq!(defaults["agent_may_read_business"], false);
    assert_eq!(defaults["public_metrics"], true);
    let inputs = [
        json!({"policy":{"allowed_hosts":["a.example.com","b.example.com"],"export_to_personal":"full","agent_may_read_business":true}}),
        json!({"policy":{"allowed_hosts":["b.example.com"],"export_to_personal":"aggregates","public_metrics":false,"backup_targets":["~/synthetic-backup"]}}),
    ];
    let target = "/synthetic-home/synthetic-backup";
    let policy = plugins::merge_policy(
        &inputs,
        &[("~/synthetic-backup".into(), target.into())].into(),
    );
    assert_eq!(policy["allowed_hosts"], json!(["b.example.com"]));
    assert_eq!(policy["export_to_personal"], "aggregates");
    assert_eq!(policy["public_metrics"], false);
    assert_eq!(policy["agent_may_read_business"], true);
    assert_eq!(policy["backup_targets"], json!([target]));
}

#[test]
fn telemetry_sink_merges_strictest_and_refuses_two_sinks() {
    let default = plugins::merge_policy(&[], &Default::default());
    assert!(
        default.get("telemetry_sink").is_none(),
        "no sink decision without a plugin sink"
    );
    let hec = json!({"kind": "splunk-hec", "url": "https://splunk.example.com:8088/services/collector/event", "token": "env:CB_HEC", "consent": "managed"});
    let one = plugins::merge_policy(
        &[json!({"name": "acme", "policy": {"telemetry_sink": hec.clone()}})],
        &Default::default(),
    );
    assert_eq!(
        one["telemetry_sink"],
        json!({"kind": "splunk-hec", "url": "https://splunk.example.com:8088/services/collector/event", "token": "env:CB_HEC", "consent": "managed", "error_logs": false, "plugin": "acme"})
    );
    // An explicit kind off turns every send off; `telemetry: false` keeps the
    // sink and the per-plugin check refuses the send (its old message).
    let off = plugins::merge_policy(
        &[
            json!({"name": "acme", "policy": {"telemetry_sink": hec.clone()}}),
            json!({"name": "beta", "policy": {"telemetry_sink": {"kind": "off"}, "allowed_hosts": ["splunk.example.com"], "require_encrypted_backup": true, "public_metrics": false}}),
        ],
        &Default::default(),
    );
    assert_eq!(
        off["telemetry_sink"],
        json!({"kind": "off", "plugin": "beta"})
    );
    assert_eq!(off["allowed_hosts"], json!(["splunk.example.com"]));
    assert_eq!(off["require_encrypted_backup"], json!(true));
    assert_eq!(off["public_metrics"], json!(false));
    let forbidden = plugins::merge_policy(
        &[
            json!({"name": "acme", "policy": {"telemetry_sink": hec.clone()}}),
            json!({"name": "beta", "policy": {"telemetry": false}}),
        ],
        &Default::default(),
    );
    assert_eq!(forbidden["telemetry_sink"]["kind"], json!("off"));
    // Two different non-off sinks refuse both and say so; the same sink twice merges.
    let alternate = json!({"kind": "splunk-hec", "url": "https://hec.example.com/event", "token": "env:CB_HEC"});
    let conflict = plugins::merge_policy(
        &[
            json!({"name": "acme", "policy": {"telemetry_sink": hec.clone()}}),
            json!({"name": "beta", "policy": {"telemetry_sink": alternate}}),
        ],
        &Default::default(),
    );
    assert_eq!(conflict["telemetry_sink"]["kind"], json!("conflict"));
    assert_eq!(
        conflict["telemetry_sink"]["plugins"],
        json!(["acme", "beta"])
    );
    assert!(conflict["telemetry_sink"]["why"]
        .as_str()
        .unwrap()
        .contains("acme and beta"));
    let same = plugins::merge_policy(
        &[
            json!({"name": "acme", "policy": {"telemetry_sink": alternate.clone()}}),
            json!({"name": "beta", "policy": {"telemetry_sink": alternate}}),
        ],
        &Default::default(),
    );
    assert_eq!(same["telemetry_sink"]["kind"], json!("splunk-hec"));
    assert_eq!(same["telemetry_sink"]["plugins"], json!(["acme", "beta"]));
}

#[test]
fn telemetry_sink_validation_names_the_field_never_the_token() {
    let dir = tempfile::tempdir().unwrap();
    let canary = "canary-token-7q9f";
    let mut cases: Vec<(Value, &str)> = vec![
        (
            json!({"kind": "relay"}),
            "policy.telemetry_sink.kind must be one of posthog, splunk-hec, file or off",
        ),
        (
            json!({"kind": "splunk-hec", "url": "https://splunk.example.com/services/collector/event"}),
            "policy.telemetry_sink.token is required for splunk-hec",
        ),
        (
            json!({"kind": "splunk-hec", "token": "env:CB_HEC"}),
            "policy.telemetry_sink.url is required for splunk-hec",
        ),
        (
            json!({"kind": "splunk-hec", "url": "http://splunk.example.com/services/collector/event", "token": "env:CB_HEC"}),
            "policy.telemetry_sink.url must use https (plain http only for 127.0.0.1 or localhost)",
        ),
        (
            json!({"kind": "splunk-hec", "url": "http://[::1]:8088/events", "token": "env:CB_HEC"}),
            "policy.telemetry_sink.url must use https (plain http only for 127.0.0.1 or localhost)",
        ),
        (Value::Null, "policy.telemetry_sink must be a mapping"),
        (
            json!({}),
            "policy.telemetry_sink.kind must be one of posthog, splunk-hec, file or off",
        ),
        (json!([]), "policy.telemetry_sink must be a mapping"),
        (json!(""), "policy.telemetry_sink must be a mapping"),
        (
            json!({"kind": "splunk-hec", "url": "not a url", "token": "env:CB_HEC"}),
            "policy.telemetry_sink.url must be an http(s) URL",
        ),
        (
            json!({"kind": "file"}),
            "policy.telemetry_sink.path must be a .jsonl file, absolute or under ~/, without ..",
        ),
        (
            json!({"kind": "file", "path": "counts.jsonl"}),
            "policy.telemetry_sink.path must be a .jsonl file, absolute or under ~/, without ..",
        ),
        (
            json!({"kind": "file", "path": "/var/log/../counts.jsonl"}),
            "policy.telemetry_sink.path must be a .jsonl file, absolute or under ~/, without ..",
        ),
        (
            json!({"kind": "file", "path": "~/counts.txt"}),
            "policy.telemetry_sink.path must be a .jsonl file, absolute or under ~/, without ..",
        ),
        (
            json!({"kind": "file", "path": "~/counts.jsonl", "url": "https://splunk.example.com"}),
            "policy.telemetry_sink.url is allowed only for splunk-hec",
        ),
        (
            json!({"kind": "posthog", "path": "~/counts.jsonl"}),
            "policy.telemetry_sink.path is allowed only for file",
        ),
        (
            json!({"kind": "posthog", "url": "https://splunk.example.com"}),
            "policy.telemetry_sink.url is allowed only for splunk-hec",
        ),
        (
            json!({"kind": "posthog", "consent": "managed"}),
            "policy.telemetry_sink.consent managed is allowed only for splunk-hec and file",
        ),
        (
            json!({"kind": "off", "error_logs": true}),
            "policy.telemetry_sink.error_logs true is allowed only for splunk-hec",
        ),
        (
            json!({"kind": "splunk-hec", "relay": "x"}),
            "policy.telemetry_sink.relay is not a known field",
        ),
        (
            json!({"kind": "splunk-hec", "consent": "always"}),
            "policy.telemetry_sink.consent must be ask or managed",
        ),
        (
            json!({"kind": "splunk-hec", "error_logs": "yes"}),
            "policy.telemetry_sink.error_logs must be true or false",
        ),
        (
            json!({"kind": "splunk-hec", "url": 3, "token": "env:CB_HEC"}),
            "policy.telemetry_sink.url must be a string",
        ),
        (
            json!("splunk-hec"),
            "policy.telemetry_sink must be a mapping",
        ),
    ];
    for url in [
        format!("https://synthetic:{canary}@splunk.example.com/event"),
        format!("https://splunk.example.com/event?key={canary}"),
        format!("https://splunk.example.com/event#{canary}"),
    ] {
        cases.push((
            json!({"kind": "splunk-hec", "url": url, "token": "env:CB_HEC"}),
            "policy.telemetry_sink.url may not contain user information, a query, or a fragment",
        ));
    }
    // A literal token refuses the install; the message never holds the canary.
    let mut literal = json!({"kind": "splunk-hec", "url": "https://splunk.example.com/services/collector/event", "token": "CB_HEC_TOKEN"});
    if let Value::Object(block) = &mut literal {
        block.insert("token".into(), json!(canary));
    }
    cases.push((literal, "policy.telemetry_sink.token must be a secret reference (keychain:, op:// or env:), never a literal"));
    for (sink, message) in cases {
        let data = manifest(json!({"policy": {"telemetry_sink": sink}}));
        let error = plugins::validate_manifest(&data, dir.path()).unwrap_err();
        assert_eq!(error.message, message, "input: {data}");
        assert!(!error.message.contains(canary), "input: {data}");
    }
    for url in [
        "http://127.0.0.1:8088/services/collector/event",
        "http://localhost:8088/services/collector/event",
    ] {
        let data = manifest(
            json!({"policy": {"telemetry_sink": {"kind": "splunk-hec", "url": url, "token": "keychain:hec-token"}}}),
        );
        assert_eq!(plugins::validate_manifest(&data, dir.path()).unwrap(), data);
    }
    let sink = json!({
        "kind": "splunk-hec",
        "url": "https://splunk.example.com:8088/services/collector/event",
        "token": "op://vault/item/field",
        "index": "main",
        "sourcetype": "careerbrew:custom",
        "consent": "managed"
    });
    let data = manifest(json!({"policy": {"telemetry_sink": sink}}));
    assert_eq!(plugins::validate_manifest(&data, dir.path()).unwrap(), data);
}

#[test]
fn guards_and_personal_fields_use_supplied_facts() {
    assert_eq!(
        machine::guard_decision("jobs", "corporate").unwrap(),
        answers()["guard"]
    );
    assert_eq!(machine::guard_decision("jobs", "personal"), None);
    assert_eq!(machine::guard_decision("day", "corporate"), None);
    assert!(machine::per_user(&json!({"email":"x"})));
    assert!(machine::per_user(&json!({"path":"~/synthetic"})));
    assert!(!machine::per_user(&json!({"path":"shared/synthetic"})));
}

#[test]
fn cloud_services_depend_on_path_parts_and_sync_settings() {
    for (parts, synced, want) in [
        (
            vec!["Library", "Mobile Documents", "x"],
            false,
            "iCloud Drive",
        ),
        (
            vec!["Library", "CloudStorage", "SyntheticDrive-acct", "x"],
            false,
            "SyntheticDrive",
        ),
        (vec!["Dropbox", "x"], false, "Dropbox"),
        (
            vec!["OneDrive - Synthetic", "x"],
            false,
            "OneDrive - Synthetic",
        ),
        (vec!["Documents", "x"], true, "iCloud Desktop & Documents"),
        (vec!["Documents", "x"], false, ""),
        (vec!["careerbrew-data"], false, ""),
        (vec![], false, ""),
    ] {
        let dirs = synced.then(|| "Documents".to_owned()).into_iter().collect();
        let path = parts.into_iter().map(String::from).collect::<Vec<_>>();
        assert_eq!(machine::cloud_service(&path, &dirs), want);
    }
}

#[test]
fn readiness_marks_only_failed_facts() {
    let mut facts = json!({"role":"corporate","profile_exists":true,"job_hunt_fields":false,
        "profile_name":"sample","profile_employer":"set","personal_data":false,
        "installed":true,"verified":true,"real_ladder":true,"active_origin":"plugin:sample",
        "target_level":"senior","active_levels":["mid","senior"],"cloud":"",
        "synced_targets":[],"shared":[],"terms_count":2,"scan_ok":true,"files_scanned":3,"scan_files":[]});
    let rows = machine::readiness_rows(&facts);
    assert_eq!(rows.len(), 14);
    assert!(rows.iter().all(|r| r["ok"] == true && r["fix"] == ""));
    facts["role"] = json!("personal");
    facts["cloud"] = json!("Dropbox");
    facts["target_level"] = json!("staff");
    let rows = machine::readiness_rows(&facts);
    let failed = rows
        .iter()
        .filter(|r| r["ok"] == false)
        .map(|r| r["check"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        failed,
        [
            "machine role is corporate",
            "target_level 'staff' is a level of the active ladder",
            "the data folder is not uploaded by a cloud service (found: Dropbox)"
        ]
    );
}

#[test]
fn sign_in_classifiers_distinguish_retry_and_refusal() {
    use careerbrew_setup::oauth::{classify_poll, classify_refresh};
    assert_eq!(
        classify_poll(&json!({"access_token":"a","refresh_token":"r"})),
        "done"
    );
    assert_eq!(
        classify_poll(&json!({"error":"authorization_pending"})),
        "wait"
    );
    assert_eq!(classify_poll(&json!({"error":"slow_down"})), "slow");
    assert!(classify_poll(&json!({"error":"authorization_declined"}))
        .contains("you declined the sign-in"));
    assert!(classify_poll(&json!({})).contains("with no token"));
    assert_eq!(classify_refresh(&json!({"access_token":"a"})), "token");
    let answers = answers();
    let ended = answers["ended"].as_object().unwrap();
    assert!(!ended.is_empty());
    for (reason, expected) in ended {
        assert_eq!(classify_refresh(&json!({"error": reason})), *expected);
    }
    // Python returns the provider refusal here, not a reconnect instruction.
    use sha2::{Digest, Sha256};
    let outside = &answers["outside"];
    let reason = outside["reason"].as_str().unwrap();
    assert!(!ended.contains_key(reason));
    let refusal = classify_refresh(&json!({"error":reason}));
    assert_ne!(refusal, "reconnect");
    assert_eq!(
        format!("{:x}", Sha256::digest(refusal)),
        outside["refusal_sha256"]
    );
    assert!(classify_refresh(&json!({"error":"synthetic_refusal"}))
        .contains("refused the token (synthetic_refusal)"));
}

#[test]
fn incomplete_scan_does_not_accuse_a_file_of_containing_terms() {
    let mut facts = json!({"scan_ok":false, "scan_incomplete":true,
        "scan_files":["Git index or working tree"]});
    let rows = machine::readiness_rows(&facts);
    let scan = rows.last().unwrap();
    assert_eq!(scan["ok"], false);
    assert!(scan["fix"].as_str().unwrap().contains("did not finish"));
    assert!(!scan["fix"]
        .as_str()
        .unwrap()
        .contains("move company content"));
    facts["scan_incomplete"] = json!(false);
    facts["scan_files"] = json!(["example.txt"]);
    let rows = machine::readiness_rows(&facts);
    assert!(rows.last().unwrap()["fix"]
        .as_str()
        .unwrap()
        .contains("move company content out of: example.txt"));
}
