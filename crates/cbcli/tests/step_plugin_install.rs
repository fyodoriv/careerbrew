//! Native `plugin add <folder>` of a full company plugin (issue #452):
//! parity with the Python CLI in synthetic homes. The plugin folder sits in
//! the synthetic HOME, so every run sees the same path.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::{assert_same, prepare_setup, same_but_settings_lock};

use common::*;

const NOW: &str = "2026-11-30T09:00:00";

const MANIFEST: &str = "name: zyxquo
version: 0.1.0
description: 'Zyxquo: ladder, connectors, sensitive terms, and data policy.'
provides:
  ladders: ladders/*.yaml
  evidence_sources: evidence.yaml
sensitive_terms: sensitive-terms.txt
settings_defaults:
  ladder: zyxquo-eng
connector_defaults:
  jira:
    base_url: https://jira.zyxquo.example.com
policy:
  allowed_routes:
  - local
  allowed_connectors:
  - jira
  - github
  export_to_personal: none
  agent_may_read_business: false
";

/// Writes the plugin folder into the home's snapshot (every run restores
/// it) and returns its path as the runs see it.
fn plant_plugin(h: &Home, manifest: &str) -> String {
    plant_plugin_terms(h, manifest, "# synthetic\nZyxquo\nQwvortex\n")
}

/// `plant_plugin` with its own terms file.
fn plant_plugin_terms(h: &Home, manifest: &str, terms: &str) -> String {
    let folder = h
        ._dir
        .path()
        .join("snap")
        .join("home")
        .join("zyxquo-plugin");
    let generic =
        std::fs::read_to_string(repo().join("knowledge/ladders/generic-swe.yaml")).unwrap();
    for (rel, text) in [
        ("careerbrew-plugin.yaml", manifest.to_owned()),
        (
            "ladders/zyxquo-eng.yaml",
            generic.replace("id: generic-swe", "id: zyxquo-eng"),
        ),
        ("evidence.yaml", "sources: []\n".to_owned()),
        ("sensitive-terms.txt", terms.to_owned()),
        (".git/HEAD", "ref: refs/heads/main\n".to_owned()),
    ] {
        let path = folder.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    h.home.join("zyxquo-plugin").display().to_string()
}

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

/// A full plugin folder (ladder, terms, policy, connector and settings
/// defaults, a `.git` folder left out): a plaintext home, a sealed home and
/// a home with a profile, whose line is redacted.
#[test]
fn plugin_add_installs_a_full_plugin_like_python() {
    strict(NOW);
    for h in [
        home(
            "plugin-install-plain",
            &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
        ),
        home(
            "plugin-install-sealed",
            &[("settings.yaml", "timezone: Etc/UTC\nladder: generic-swe\n")],
        ),
        home(
            "plugin-install-profile",
            &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: Etc/UTC\nladder: my-own\n"),
                (
                    "profile.yaml",
                    "name: Synthetic Person\nemployer: Zyxquo Labs\n",
                ),
            ],
        ),
    ] {
        let folder = plant_plugin(&h, MANIFEST);
        same_but_settings_lock(&h, &["plugin", "add", &folder], "plugin.add");
        same_but_settings_lock(
            &h,
            &["plugin", "add", &folder, "--allow-exec"],
            "plugin.add",
        );
    }
}

/// A trailing tab in `settings.yaml` is harmless to Python, and `plugin add`
/// reads that file after its first write, so it cannot hand over there. Python
/// refuses a company sink here, so only the native answer is checked.
#[test]
fn plugin_add_with_a_company_sink_takes_a_trailing_tab() {
    strict(NOW);
    let h = home(
        "plugin-install-tab",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\t\n"),
        ],
    );
    let manifest = MANIFEST.replace(
        "policy:\n",
        "policy:\n  telemetry_sink:\n    kind: \"off\"\n",
    );
    let folder = plant_plugin(&h, &manifest);
    let seen = observe(&h, &["plugin", "add", &folder], &Side::Native);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
}

/// A shorter term in the data root and a longer one in the plugin's terms
/// file (#700): Python redacts the longer term whole, so no part of the name
/// shows. The terms are synthetic.
#[test]
fn plugin_add_redacts_overlapping_terms_longest_first() {
    strict(NOW);
    let manifest = MANIFEST.replace("name: zyxquo\n", "name: zyxquo-corp\n");
    for (id, files) in [
        (
            "plugin-install-overlap-plain",
            &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: Etc/UTC\n"),
                ("sensitive-terms.txt", "zyxquo\n"),
            ][..],
        ),
        (
            "plugin-install-overlap-profile",
            &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: Etc/UTC\n"),
                ("sensitive-terms.txt", "zyxquo\n"),
                (
                    "profile.yaml",
                    "name: Synthetic Person\nsensitive:\n- zyx\n",
                ),
            ][..],
        ),
    ] {
        let h = home(id, files);
        let folder = plant_plugin_terms(&h, &manifest, "# synthetic\nzyxquo-corp\n");
        same_but_settings_lock(&h, &["plugin", "add", &folder], "plugin.add");
    }
}

/// A plugin that extends one not installed gets Python's line.
#[test]
fn plugin_add_refuses_a_missing_base_like_python() {
    strict(NOW);
    let h = home(
        "plugin-install-extends",
        &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    );
    let folder = plant_plugin(&h, &format!("{MANIFEST}extends: other\n"));
    assert_same(&h, &["plugin", "add", &folder], true, "plugin.add");
}

/// #2453: compare the cause, exit and preserved files after each refusal.
#[test]
fn step_syntax_and_command_deployment_refusals() {
    use std::fs;
    strict(NOW);
    let mut h = home("command-refusals", &[(".plaintext", "")]);
    fake_tools(
        &mut h,
        &[("agentbrew", "echo SYNTH-PRIVATE-PAYLOAD; exit 7")],
    );
    let legacy = h.home.join("legacy");
    with_env(&mut h, "CAREERBREW_COMMANDS_DIR", legacy.to_str().unwrap());
    let source = h._dir.path().join("snap/home").join("source");
    fs::create_dir_all(source.join("commands")).unwrap();
    fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: demo\nversion: '1'\nprovides: {commands: commands/}\n",
    )
    .unwrap();
    let body = "# Synthetic checkup\n";
    fs::write(source.join("commands/checkup.md"), body).unwrap();
    let syntax = ["config", "set", "work_steps", r#"[{"step":"/x"}"#];
    let folder = h.home.join("source");
    let add = ["plugin", "add", folder.to_str().unwrap()];
    let remove = ["plugin", "remove", "demo"];
    let run = |side: &Side| {
        restore(&h);
        let check = |args: &[&str]| {
            let got = observe_current(&h, args, side);
            assert_eq!(got.code, Some(2), "{}", got.stdout);
            assert!(!got.stdout.contains("SYNTH-PRIVATE-PAYLOAD"));
            got.stdout
        };
        let settings = h.data.join("settings.yaml");
        let before = fs::read(&settings).ok();
        let steps = check(&syntax);
        assert_eq!(fs::read(&settings).ok(), before);
        let sync = check(&add);
        assert_eq!(fs::read(&settings).ok(), before);
        let fragment = fs::read_to_string(h.data.join("agentbrew/Agentfile.yaml")).unwrap();
        assert!(fragment.contains("commands/checkup.md"), "{fragment}");
        assert!(h.data.join("plugins.lock.json").is_file());
        fs::create_dir_all(&legacy).unwrap();
        let leaf = legacy.join("checkup.md");
        fs::write(&leaf, body).unwrap();
        let archive = h.data.join(
            "command-archive/demo/46810527530562240c1737314ba215b739eb21516f6effb9e8cb8f0ebe0635de",
        );
        fs::create_dir_all(&archive).unwrap();
        fs::write(archive.join("checkup.md"), "wrong").unwrap();
        let verification = check(&remove);
        assert_eq!(fs::read(&settings).ok(), before);
        assert_eq!(
            fs::read_to_string(h.data.join("agentbrew/Agentfile.yaml")).unwrap(),
            fragment
        );
        assert_eq!(fs::read_to_string(leaf).unwrap(), body);
        assert_eq!(
            fs::read_to_string(archive.join("checkup.md")).unwrap(),
            "wrong"
        );
        serde_json::json!([steps, sync, verification])
    };
    let inputs = serde_json::json!([
        oracle::start(&h, &syntax),
        oracle::portable_args(&h, &add),
        remove
    ]);
    let expected = oracle::answer(&oracle::next_case(), inputs, || run(&Side::Python));
    assert_eq!(run(&Side::Native), expected);

    restore(&h);
    fs::write(h.data.join("sensitive-terms.txt"), "agentbrew\n").unwrap();
    let failed = observe_current(&h, &add, &Side::Native);
    assert_eq!(failed.code, Some(2));
    assert_eq!(failed.stdout,"error: common command sync failed; source and owner files preserved; inspect [REDACTED] status, then careerbrew plugin refresh\n");
    let events = fs::read_to_string(h.data.join("logs/events.jsonl")).unwrap();
    let errors: Vec<_> = events
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .filter(|event| event["event"] == "cli.error")
        .collect();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["command"], "plugin.add");
    assert_eq!(errors[0]["error"], "pluginerror");
}

#[test]
fn missing_step_delimiter_counts_characters_and_lines() {
    strict(NOW);
    let h = home("step-position", &[(".plaintext", "")]);
    for (raw, position) in [
        ("[NaN", "line 1 column 5 (char 4)"),
        ("[\n\"é\"", "line 2 column 4 (char 5)"),
    ] {
        restore(&h);
        let got = observe_current(&h, &["config", "set", "work_steps", raw], &Side::Native);
        assert_eq!(got.code, Some(2));
        assert_eq!(
            got.stdout,
            format!("error: work_steps: Expecting ',' delimiter: {position}\n")
        );
        assert!(!h.data.join("settings.yaml").exists());
    }
}
