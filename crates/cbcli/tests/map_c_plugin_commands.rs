//! Native command deployment, with the external Agentbrew process replaced
//! by a script that records calls and never touches an agent's real home.
#[path = "port_home/deadline.rs"]
mod deadline;
mod port_home;

use port_home::Home;
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};

const NOW: &str = "2026-10-20T09:00:00+00:00";

#[test]
fn command_sync_uses_only_selected_installed_files_and_retries_a_failed_removal() {
    let home = Home::new(&[]);
    let bin = home.base.join("bin");
    let source = home.base.join("source");
    let commands = home.base.join("legacy");
    fs::create_dir(&bin).unwrap();
    fs::create_dir(&commands).unwrap();
    fs::create_dir_all(source.join("commands")).unwrap();
    let script = bin.join("agentbrew");
    fs::write(&script, "#!/bin/sh\ntest \"$*\" = 'sync --only commands' && test -f Agentfile.yaml || exit 2\ntest \"$PWD\" = \"$HOME/data/agentbrew\" || exit 3\necho sync >> \"$HOME/calls\"\nif [ -f \"$HOME/refuse\" ]; then echo SYNTH-PRIVATE-DEPLOYER-PAYLOAD; exit 1; fi\n").unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
    let manifest = source.join("careerbrew-plugin.yaml");
    fs::write(
        &manifest,
        "name: map-commands\nversion: '1'\nprovides: {commands: commands/selected.md}\n",
    )
    .unwrap();
    for name in ["selected", "unselected"] {
        fs::write(
            source.join(format!("commands/{name}.md")),
            "# Synthetic command\n",
        )
        .unwrap();
    }
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let env = [
        ("PATH", path.as_str()),
        ("CAREERBREW_COMMANDS_DIR", commands.to_str().unwrap()),
    ];
    let run = |args, expected| {
        let (code, out, err) = home.run_with(NOW, &env, args);
        assert_eq!(code, expected, "{args:?}: {out}{err}");
        assert!(!format!("{out}{err}").contains("SYNTH-PRIVATE-DEPLOYER-PAYLOAD"));
        out
    };
    let add = ["plugin", "add", source.to_str().unwrap()];
    let legacy = commands.join("selected.md");
    fs::write(&legacy, "owner edit").unwrap();
    let refused = run(&add, 2);
    assert!(refused.contains("does not own"), "{refused}");
    assert_eq!(fs::read_to_string(&legacy).unwrap(), "owner edit");
    assert!(!home.data.join("plugins/map-commands").exists());
    fs::remove_file(&legacy).unwrap();
    fs::remove_dir(&commands).unwrap();

    run(&add, 0);
    let fragment = || home.read("agentbrew/Agentfile.yaml");
    let installed = home.data.join("plugins/map-commands");
    let declared = || {
        let yaml = careerbrew_vault::pyyaml_read::read(&fragment()).unwrap();
        let text = careerbrew_vault::json_yaml::json_write(&yaml).unwrap();
        serde_json::from_str::<serde_json::Value>(&text).unwrap()["commands"].clone()
    };
    assert_eq!(
        declared(),
        serde_json::json!([installed.join("commands/selected.md")])
    );
    assert!(!commands.exists());
    assert!(!fragment().contains("unselected"));
    assert!(!legacy.exists());
    fs::write(
        &manifest,
        "name: map-commands\nversion: '1'\nprovides: {commands: commands/new.md}\n",
    )
    .unwrap();
    fs::remove_file(source.join("commands/selected.md")).unwrap();
    fs::write(source.join("commands/new.md"), "# New synthetic command\n").unwrap();
    run(&["plugin", "refresh"], 0);
    assert!(fragment().contains("commands/new.md"));
    assert!(!fragment().contains("commands/selected.md"));
    assert!(!installed.join("commands/selected.md").exists());
    assert!(installed.join("commands/new.md").is_file());

    fs::write(home.base.join("refuse"), "").unwrap();
    let refused = run(&["plugin", "remove", "map-commands"], 2);
    assert!(refused.contains("could not finish removing"), "{refused}");
    let marker = home.data.join("plugin-removal.json");
    assert!(marker.exists());
    fs::remove_file(home.base.join("refuse")).unwrap();
    run(&["plugin", "refresh"], 0);
    assert!(!marker.exists());
    assert!(!home.data.join("plugins/.remove-map-commands").exists());
    assert_eq!(declared(), serde_json::json!([]));
    assert!(!commands.exists());
    assert_eq!(fragment(), "commands: []\n");
    assert!(!installed.exists());
    assert_eq!(
        fs::read_to_string(home.base.join("calls")).unwrap(),
        "sync\nsync\nsync\nsync\n"
    );

    run(&add, 0);
    assert_eq!(
        fs::read_to_string(home.base.join("calls"))
            .unwrap()
            .lines()
            .count(),
        5
    );
    assert!(fragment().contains("commands/new.md"));
    assert_eq!(
        declared(),
        serde_json::json!([installed.join("commands/new.md")])
    );
    assert!(!commands.exists());
    run(&["plugin", "remove", "map-commands"], 0);
    assert!(!commands.exists());
    assert_eq!(fragment(), "commands: []\n");
    assert!(!installed.exists());
    assert_eq!(
        fs::read_to_string(home.base.join("calls"))
            .unwrap()
            .lines()
            .count(),
        6
    );

    // Keep the directory selection and refresh as files appear and disappear.
    fs::write(
        &manifest,
        "name: map-commands\nversion: '1'\nprovides: {commands: commands}\n",
    )
    .unwrap();
    run(&add, 0);
    let added = source.join("commands/extra.md");
    assert!(!fragment().contains("commands/extra.md"));
    fs::write(&added, "# Another synthetic command\n").unwrap();
    run(&["plugin", "refresh"], 0);
    assert!(installed.join("commands/extra.md").is_file());
    assert!(fragment().contains("commands/extra.md"));
    fs::remove_file(&added).unwrap();
    run(&["plugin", "refresh"], 0);
    assert!(!installed.join("commands/extra.md").exists());
    assert!(!fragment().contains("commands/extra.md"));
    assert!(fragment().contains("commands/new.md"));
    assert_eq!(
        fs::read_to_string(home.base.join("calls"))
            .unwrap()
            .lines()
            .count(),
        9
    );
}

#[test]
fn empty_refresh_saves_before_sync_and_never_queries_client_readiness() {
    const ARGS: &[&str] = &["plugin", "refresh"];
    deadline::in_child(ARGS, |limit| {
        assert_eq!(limit, std::time::Duration::from_secs(120));
        std::time::Duration::from_secs(1)
    });
    for (deployer, message) in [
        (Some("exit 0"), "refreshed 0 plugin(s): none installed"),
        (None, "command source saved, but agentbrew is missing; install agentbrew and run careerbrew plugin refresh"),
        (Some("echo synthetic-deployer-payload; exit 7"), "common command sync failed; source and owner files preserved; inspect agentbrew status, then careerbrew plugin refresh"),
        (Some("exec /bin/sleep 150"), "common command sync unavailable; run careerbrew plugin refresh after repairing agentbrew"),
    ] {
        let home = Home::new(&[]);
        let client = home.base.join(".claude/commands");
        fs::create_dir_all(&client).unwrap();
        let owned = client.join("owner.md");
        fs::write(&owned, "synthetic owner command").unwrap();
        home.write("agentbrew/Agentfile.yaml", "commands: [/synthetic/stale.md]\n");
        if let Some(body) = deployer {
            let tool = home.base.join("agentbrew");
            fs::write(&tool, format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$HOME/calls\"\n[ \"$*\" = 'sync --only commands' ] || exit 99\n[ \"$(/bin/cat Agentfile.yaml)\" = 'commands: []' ] || exit 98\n{body}\n")).unwrap();
            fs::set_permissions(&tool, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let paths = [("PATH", home.base.to_str().unwrap())];
        let (code, out, err) = if deployer == Some("exec /bin/sleep 150") {
            let started = std::time::Instant::now();
            let result = deadline::run(&home, NOW, &paths);
            assert!(started.elapsed() < std::time::Duration::from_secs(10));
            result
        } else {
            home.run_with(NOW, &paths, ARGS)
        };
        let success = deployer == Some("exit 0");
        assert_eq!(code, if success { 0 } else { 2 }, "{message}: {out}{err}");
        let wanted = if success { format!("{message}\n") } else { format!("error: {message}\n") };
        assert_eq!(out, wanted);
        assert!(err.is_empty(), "{err}");
        assert_eq!(home.read("agentbrew/Agentfile.yaml"), "commands: []\n");
        assert_eq!(fs::read_to_string(owned).unwrap(), "synthetic owner command");
        let calls = fs::read_to_string(home.base.join("calls")).ok();
        assert_eq!(calls.as_deref(), deployer.map(|_| "sync --only commands\n"));
    }
}

#[test]
fn a_command_symlink_and_an_outside_pattern_never_reach_deployment() {
    for pattern in ["commands/*.md", "../*.md", "/etc/*", "commands/../../x"] {
        let home = Home::new(&[]);
        let tool = home.base.join("agentbrew");
        fs::write(&tool, "#!/bin/sh\n: > \"$HOME/deployer-called\"\n").unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o700)).unwrap();
        let path = format!("{}:/usr/bin:/bin", home.base.display());
        let source = home.base.join("source");
        fs::create_dir_all(source.join("commands")).unwrap();
        fs::write(source.join("shared.md"), "# Synthetic shared command\n").unwrap();
        if pattern.starts_with("commands/*") {
            symlink("../shared.md", source.join("commands/alias.md")).unwrap();
        }
        fs::write(
            source.join("careerbrew-plugin.yaml"),
            format!("name: map-commands\nversion: '1'\nprovides: {{commands: '{pattern}'}}\n"),
        )
        .unwrap();
        let legacy = home.base.join("legacy");
        let (code, out, err) = home.run_with(
            NOW,
            &[
                ("PATH", &path),
                ("CAREERBREW_COMMANDS_DIR", legacy.to_str().unwrap()),
            ],
            &["plugin", "add", source.to_str().unwrap()],
        );
        assert_eq!(code, 2, "{pattern}: {out}{err}");
        let reason = if pattern == "commands/*.md" {
            "plugin contains a symlink"
        } else {
            "escapes the plugin folder"
        };
        assert!(out.contains(reason), "{pattern}: {out}{err}");
        assert!(!home.base.join("deployer-called").exists());
        assert!(
            !legacy.exists() || fs::read_dir(&legacy).unwrap().next().is_none(),
            "{pattern}"
        );
        assert!(!home.data.join("agentbrew/Agentfile.yaml").exists());
        assert!(!home.data.join("plugins/.staging").exists());
        assert!(!home.data.join("plugins/map-commands").exists());
    }
}

#[test]
fn a_successful_deployer_exit_alone_does_not_prove_command_readiness() {
    use serde_json::json;

    for failure in [
        "ready",
        "kept",
        "missing-target",
        "missing-source",
        "invalid-report",
        "boolean-version",
        "numeric-path",
        "relative-path",
        "same-content",
        "same-content-unready",
        "clash",
    ] {
        let home = Home::new(&[]);
        let source = home.base.join("source");
        for dir in [
            &source,
            &home.base.join(".claude"),
            &home.base.join(".codex"),
        ] {
            fs::create_dir(dir).unwrap();
        }
        fs::write(
            source.join("careerbrew-plugin.yaml"),
            "name: map-ready\nversion: '1'\nprovides: {commands: sample-ready.md}\n",
        )
        .unwrap();
        fs::write(source.join("sample-ready.md"), "# Synthetic command\n").unwrap();
        let tool = home.base.join("agentbrew");
        fs::write(&tool,
            "#!/bin/sh\n[ \"$*\" != 'sync --only commands' ] || exit 0\n[ \"$*\" = 'commands list --json' ] || exit 2\necho queried > \"$HOME/queried\"\ncat \"$HOME/report\"\n",
        ).unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o700)).unwrap();
        let installed = home.data.join("plugins/map-ready/sample-ready.md");
        let mut report = json!({
            "version":1,"commands":[{"filename":"sample-ready.md","sourcePath":installed,
                "targets":[
                    {"agent":"claude-code","ready":true,"status":"ready","path":"/synthetic/claude"},
                    {"agent":"codex","ready":true,"status":"ready","path":"/synthetic/codex"}
                ]
            }],
        });
        let targets = &mut report["commands"][0]["targets"];
        match failure {
            "kept" => {
                targets[1]["ready"] = json!(false);
                targets[1]["status"] = json!("kept");
            }
            "missing-target" => {
                targets.as_array_mut().unwrap().pop();
            }
            "missing-source" => report["commands"] = json!([]),
            "boolean-version" => report["version"] = json!(true),
            "numeric-path" => targets[1]["path"] = json!(123),
            "relative-path" => targets[1]["path"] = json!("relative/target"),
            // #46: agentbrew reports the command from another source.
            "same-content" | "same-content-unready" | "clash" => {
                if failure == "same-content-unready" {
                    targets[1]["ready"] = json!(false);
                }
                let other = home.base.join("other/commands");
                fs::create_dir_all(&other).unwrap();
                let body = if failure == "clash" {
                    "# Other synthetic command\n"
                } else {
                    "# Synthetic command\n"
                };
                fs::write(other.join("sample-ready.md"), body).unwrap();
                report["commands"][0]["sourcePath"] = json!(other.join("sample-ready.md"));
            }
            _ => {}
        }
        let answer = if failure == "invalid-report" {
            "SYNTH-DEPLOYER-RESPONSE".to_owned()
        } else {
            report.to_string()
        };
        fs::write(home.base.join("report"), answer).unwrap();
        let path = format!("{}:/usr/bin:/bin", home.base.display());
        let (code, out, err) = home.run_with(
            NOW,
            &[("PATH", &path)],
            &["plugin", "add", source.to_str().unwrap()],
        );
        assert_eq!(
            code,
            if matches!(failure, "ready" | "same-content") {
                0
            } else {
                2
            },
            "{failure}: {out}{err}"
        );
        if !matches!(failure, "ready" | "same-content" | "clash") {
            assert!(
                format!("{out}{err}").contains("readiness"),
                "{failure}: {out}{err}"
            );
        }
        assert!(home.base.join("queried").is_file(), "{failure}: {out}{err}");
        assert!(!format!("{out}{err}").contains("SYNTH-DEPLOYER-RESPONSE"));
        if failure == "same-content-unready" {
            assert!(!out.contains("two sources"), "{out}{err}");
        }
        if failure == "clash" {
            assert!(
                out.contains("command sample-ready.md comes from two sources")
                    && out.contains("plugin map-ready")
                    && out.contains("source in folder other"),
                "{out}{err}"
            );
            assert!(!out.contains(home.base.to_str().unwrap()), "{out}");
        }
    }
}

/// A plugin home with one command, a deployer stub and an old command folder.
/// The data is encrypted, as on a real machine.
fn legacy_home() -> (Home, String, std::path::PathBuf) {
    let home = Home::new(&[]);
    let tool = home.base.join("agentbrew");
    fs::write(&tool, "#!/bin/sh\nif [ -f \"$HOME/refuse\" ]; then echo SYNTH-PRIVATE-PAYLOAD; exit 1; fi\n[ \"$*\" = 'sync --only commands' ]\n").unwrap();
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o700)).unwrap();
    let source = home.base.join("source");
    fs::create_dir_all(source.join("commands")).unwrap();
    fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: acme\nversion: '1'\nprovides: {commands: commands/}\n",
    )
    .unwrap();
    fs::write(
        source.join("commands/acme-checkup.md"),
        "# Synthetic checkup\n",
    )
    .unwrap();
    fs::remove_file(home.data.join(".plaintext")).unwrap();
    home.ok(NOW, &["data", "encrypt"]);
    let legacy = home.base.join("legacy");
    fs::create_dir(&legacy).unwrap();
    let path = format!("{}:/usr/bin:/bin", home.base.display());
    (home, path, legacy.join("acme-checkup.md"))
}

#[test]
fn a_deployer_that_fails_is_not_a_success_of_the_plugin() {
    let (home, path, _) = legacy_home();
    fs::write(home.base.join("refuse"), "").unwrap();
    let source = home.base.join("source");
    let add = ["plugin", "add", source.to_str().unwrap()];
    let (code, out, err) = home.run_with(NOW, &[("PATH", path.as_str())], &add);
    assert_eq!(code, 2, "{out}{err}");
    assert!(out.contains("common command sync failed"), "{out}{err}");
    assert!(!format!("{out}{err}").contains("SYNTH-PRIVATE-PAYLOAD"));
}

/// #141: the reason agentbrew gives is shown, with names and revisions only.
#[test]
fn a_stopped_sync_shows_the_reason_without_paths_or_rule_text() {
    let (home, path, _) = legacy_home();
    let said = [
        "SYNTH-RULE-TEXT never do this",
        "✗ Sync stopped: these items no longer match agentbrew.lock",
        "  ✗ synth-owner/synth-repo — locked 1111aaaa, now 2222bbbb",
        "  ✗ https://token@example.com/synth-owner/synth-url.git — locked 3333cccc, now 4444dddd",
        "  ✗ /synthetic/private/folder — locked 5555eeee, now 6666ffff",
        "  ✗ SYNTH-OTHER-FAILURE /synthetic/private/file",
        "  Run `agentbrew sync --pull` to re-lock sources. SYNTH-TAIL /synthetic/My Private folder",
        // Private text inside lines that have a known start.
        "✗ Sync stopped: \"/synthetic/My Private folder\" changed",
        "  ✗ https://user:SYNTH-SECRET@host.invalid/synth-single — locked 7777aaaa, now 8888bbbb",
        "  ✗ SYNTH private words — locked 9999aaaa, now aaaa9999",
        "  ✗ plugin synth-plugin — locked bbbb1111, now cccc2222",
        "  ✗ https://host.invalid/synth-repo?next=/SYNTH-QUERY/two — locked dddd3333, now eeee4444",
        "  ✗ https://host.invalid/synth-repo#/SYNTH-FRAGMENT/two — locked ffff5555, now aaaa6666",
    ]
    .join("\n");
    fs::write(home.base.join("said"), said).unwrap();
    fs::write(
        home.base.join("agentbrew"),
        "#!/bin/sh\ncat \"$HOME/said\" >&2\nexit 1\n",
    )
    .unwrap();
    let source = home.base.join("source");
    let add = ["plugin", "add", source.to_str().unwrap()];
    let (code, out, err) = home.run_with(NOW, &[("PATH", path.as_str())], &add);
    assert_eq!(code, 2, "{out}{err}");
    for shown in [
        "common command sync failed",
        "✗ Sync stopped: these items no longer match agentbrew.lock",
        "✗ synth-owner/synth-repo — locked 1111aaaa, now 2222bbbb",
        "✗ synth-owner/synth-url — locked 3333cccc, now 4444dddd",
        "✗ a local source — locked 5555eeee, now 6666ffff",
        "✗ a source — locked 7777aaaa, now 8888bbbb",
        "✗ a source — locked 9999aaaa, now aaaa9999",
        "✗ plugin synth-plugin — locked bbbb1111, now cccc2222",
        "✗ a source — locked dddd3333, now eeee4444",
        "✗ a source — locked ffff5555, now aaaa6666",
        "Run `agentbrew sync --pull` to re-lock sources, or `agentbrew plugin update` / `plugin rollback` to re-pin a plugin.",
    ] {
        assert!(out.contains(shown), "{shown}: {out}{err}");
    }
    for hidden in [
        "SYNTH-RULE-TEXT",
        "SYNTH-OTHER",
        "SYNTH-TAIL",
        "SYNTH-SECRET",
        "SYNTH-QUERY",
        "SYNTH-FRAGMENT",
        "SYNTH private",
        "Private folder",
        "host.invalid",
        "/synthetic",
        "token@",
    ] {
        assert!(
            !format!("{out}{err}").contains(hidden),
            "{hidden}: {out}{err}"
        );
    }
}

/// #141: `plugin refresh` shows the same reason as `plugin add`.
#[test]
fn a_stopped_refresh_shows_the_reason() {
    let (home, path, _) = legacy_home();
    let source = home.base.join("source");
    let env = [("PATH", path.as_str())];
    let add = ["plugin", "add", source.to_str().unwrap()];
    let (code, out, err) = home.run_with(NOW, &env, &add);
    assert_eq!(code, 0, "{out}{err}");
    fs::write(
        home.base.join("agentbrew"),
        "#!/bin/sh\necho '✗ synth-owner/synth-repo — locked 1111aaaa, now 2222bbbb' >&2\nexit 1\n",
    )
    .unwrap();
    let (code, out, err) = home.run_with(NOW, &env, &["plugin", "refresh"]);
    assert_ne!(code, 0, "{out}{err}");
    assert!(
        out.contains("✗ synth-owner/synth-repo — locked 1111aaaa, now 2222bbbb"),
        "{out}{err}"
    );
}

/// A command file that is a sealed record of other text: the plain archive is
/// written as it is, reads back as the other text, and the old copy stays.
#[test]
fn a_failed_read_back_of_a_new_archive_keeps_the_old_command_copy() {
    let (home, path, legacy) = legacy_home();
    fs::write(home.data.join(".plaintext"), "").unwrap();
    let source = home.base.join("source");
    let key =
        careerbrew_vault::synthetic::key_for_data(&home.data, &home.base.join("backup.key"), true)
            .unwrap();
    let body = careerbrew_vault::seal(&key, b"# Other synthetic text\n").unwrap();
    let body = String::from_utf8(body).unwrap();
    fs::write(source.join("commands/acme-checkup.md"), &body).unwrap();
    let env = [
        ("PATH", path.as_str()),
        (
            "CAREERBREW_COMMANDS_DIR",
            legacy.parent().unwrap().to_str().unwrap(),
        ),
    ];
    let add = ["plugin", "add", source.to_str().unwrap()];
    let (code, out, err) = home.run_with(NOW, &env, &add);
    assert_eq!(code, 0, "{out}{err}");
    fs::write(&legacy, &body).unwrap();
    let (code, out, err) = home.run_with(NOW, &env, &["plugin", "remove", "acme"]);
    assert_ne!(code, 0, "{out}{err}");
    assert!(
        format!("{out}{err}").contains("archive verification failed; original preserved"),
        "{out}{err}"
    );
    // The new archive has no receipt, which is written only after the read-back.
    let saved: Vec<_> = fs::read_dir(home.data.join("command-archive/acme"))
        .unwrap()
        .flat_map(|digest| fs::read_dir(digest.unwrap().path()).unwrap())
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(saved, ["acme-checkup.md"], "{out}{err}");
    assert_eq!(fs::read_to_string(&legacy).unwrap(), body);
}

#[test]
fn an_old_command_copy_is_archived_only_when_its_source_proves_it() {
    let (home, path, legacy) = legacy_home();
    let env = [
        ("PATH", path.as_str()),
        (
            "CAREERBREW_COMMANDS_DIR",
            legacy.parent().unwrap().to_str().unwrap(),
        ),
    ];
    let run = |args: &[&str], words: &str| {
        let (code, out, err) = home.run_with(NOW, &env, args);
        let want = if words.is_empty() { 0 } else { 2 };
        assert_eq!(code, want, "{args:?}: {out}{err}");
        assert!(out.contains(words), "{args:?}: {out}{err}");
        assert!(!format!("{out}{err}").contains("SYNTH-PRIVATE-PAYLOAD"));
    };
    let source = home.base.join("source");
    let add = ["plugin", "add", source.to_str().unwrap()];
    let refresh = ["plugin", "refresh"];
    let remove = ["plugin", "remove", "acme"];

    run(&add, "");

    let installed = home.data.join("plugins/acme/commands/acme-checkup.md");
    let original = fs::read(&installed).unwrap();
    fs::write(&legacy, "owner addition").unwrap();
    run(&refresh, "legacy command edited");
    assert_eq!(fs::read_to_string(&legacy).unwrap(), "owner addition");

    fs::write(&legacy, &original).unwrap();
    fs::remove_file(&installed).unwrap();
    run(&refresh, "prior source unavailable");
    assert_eq!(fs::read(&legacy).unwrap(), original);

    // Another fault does not get the words of an edited copy.
    let broken = |manifest: &std::path::Path, text: &str| {
        let saved = fs::read(manifest).unwrap();
        fs::write(manifest, text).unwrap();
        let (code, out, err) = home.run_with(NOW, &env, &refresh);
        assert_ne!(code, 0, "{out}{err}");
        assert!(!out.contains("legacy command edited"), "{out}{err}");
        fs::write(manifest, saved).unwrap();
    };
    broken(
        &source.join("careerbrew-plugin.yaml"),
        "name: BAD\nversion: '1'\nprovides: {commands: commands/}\n",
    );
    broken(
        &home.data.join("plugins/acme/careerbrew-plugin.yaml"),
        "name: [\n",
    );
    assert_eq!(fs::read(&legacy).unwrap(), original);
    fs::write(&installed, &original).unwrap();

    run(&refresh, "");
    assert!(!legacy.exists());
    let versions = fs::read_dir(home.data.join("command-archive/acme"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    assert_eq!(versions.len(), 1);
    // The sha256 of "# Synthetic checkup\n", the old copy.
    assert!(
        versions[0].ends_with("46810527530562240c1737314ba215b739eb21516f6effb9e8cb8f0ebe0635de")
    );
    let archive = versions[0].join("acme-checkup.md");
    let sealed = fs::read(&archive).unwrap();
    assert!(sealed.starts_with(careerbrew_vault::MAGIC));
    assert!(!sealed.windows(original.len()).any(|part| part == original));
    // `front` points this process at the synthetic home.
    let _ = home.front(NOW);
    let vault = careerbrew_vault::transfer::Context::from_env().unwrap();
    let text = vault.store().read_text(&archive, None, true).unwrap();
    assert_eq!(text.unwrap().as_bytes(), original);
    run(&refresh, "");
    assert_eq!(fs::read(&archive).unwrap(), sealed);

    // An archive that does not match the old copy keeps the copy.
    vault.store().write_text(&archive, "wrong").unwrap();
    fs::write(&legacy, &original).unwrap();
    run(
        &remove,
        "archive verification failed; existing archive preserved",
    );
    assert_eq!(fs::read(&legacy).unwrap(), original);
}
