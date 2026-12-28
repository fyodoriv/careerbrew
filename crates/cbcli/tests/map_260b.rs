//! The day-start cases that need real git
//! checkouts (#2088 Part A). The expected values are the ones the Python
//! tests assert. Every repository here is a temporary one with a local bare
//! remote.
mod common;
#[path = "common/day_checkout.rs"]
mod day_checkout;
#[allow(dead_code)]
use common::*;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::Command;

const NOW: &str = "2026-10-28T09:00:00+00:00";
const CANARY: &str = "zebraquartz";

fn home(id: &'static str, settings: &str) -> Home {
    strict(NOW);
    std::env::set_var("CAREERBREW_TEST_ZONE", "UTC");
    let mut h = prepare_setup(&Setup {
        id,
        cli: &[],
        files: &[],
    });
    fs::create_dir_all(&h.data).unwrap();
    fs::write(h.data.join(".plaintext"), "").unwrap();
    fs::write(h.data.join("settings.yaml"), settings).unwrap();
    with_env(&mut h, "GIT_CONFIG_GLOBAL", "/dev/null");
    with_env(&mut h, "GIT_CONFIG_NOSYSTEM", "1");
    with_env(&mut h, "GIT_ALLOW_PROTOCOL", "file");
    h
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=Synthetic",
            "-c",
            "user.email=synthetic@example.com",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn commit(repo: &Path, file: &str) {
    fs::create_dir_all(repo.join(file).parent().unwrap()).unwrap();
    fs::write(repo.join(file), "synthetic\n").unwrap();
    git(repo, &["add", "."]);
    git(repo, &["commit", "-q", "-m", "fixture"]);
}

fn clone(root: &Path, bare: &Path, name: &str) -> std::path::PathBuf {
    git(root, &["clone", "-q", bare.to_str().unwrap(), name]);
    root.join(name)
}

/// (bare remote, a clone with one commit on main that tracks origin/main).
fn remote_with_clone(root: &Path, name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let bare = root.join(format!("{name}.git"));
    git(
        root,
        &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()],
    );
    let local = clone(root, &bare, name);
    git(&local, &["checkout", "-q", "-b", "main"]);
    commit(&local, "README.md");
    git(&local, &["push", "-q", "-u", "origin", "main"]);
    (bare, local)
}

fn ok(h: &Home, args: &[&str]) -> Observed {
    let out = observe_current(h, args, &Side::Native);
    assert_eq!(out.code, Some(0), "{args:?}: {out:?}");
    out
}

fn parsed(text: &str) -> Value {
    serde_json::from_str(text.trim()).unwrap_or_else(|why| panic!("{why}: {text}"))
}

#[test]
fn day_start_leaves_the_source_checkout_at_the_tested_commit() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let (bare, source) = remote_with_clone(&root, "source");
    day_checkout::copy_inputs(&repo(), &source);
    let before = git(&source, &["rev-parse", "HEAD"]);
    let mut h = home("map-260-source", "timezone: Etc/UTC\n");
    day_checkout::isolate(&mut h, &source);

    let other = clone(&root, &bare, "other");
    commit(&other, "later.txt");
    git(&other, &["push", "-q", "origin", "main"]);
    assert_ne!(git(&other, &["rev-parse", "HEAD"]), before);
    let out = ok(&h, &["day", "start"]);
    assert_eq!(git(&source, &["rev-parse", "HEAD"]), before);
    assert!(
        out.stdout
            .contains("1 checkout(s), 0 fast-forwarded, 1 not touched"),
        "{out:?}"
    );
}

#[test]
fn a_behind_checkout_is_fast_forwarded_by_day_start() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let (bare, app) = remote_with_clone(&root, "app");
    let other = clone(&root, &bare, "other");
    commit(&other, "one.txt");
    commit(&other, "two.txt");
    git(&other, &["push", "-q", "origin", "main"]);
    let head = git(&other, &["rev-parse", "HEAD"]);
    let settings = format!("timezone: Etc/UTC\nwork_checkouts: ['{}']\n", app.display());
    let h = home("map-260-ff", &settings);
    let before = parsed(&terminal_current(&h, &["day", "run", "--json"]).stdout);
    let selected = before["start_of_day"]["checkouts"].as_array().unwrap();
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0]["path"], app.to_str().unwrap());
    assert_ne!(git(&app, &["rev-parse", "HEAD"]), head);
    // The web app sends `--yes` with a confirmed action (#2476).
    let out = ok(&h, &["day", "start", "--yes"]);
    assert_eq!(git(&app, &["rev-parse", "HEAD"]), head);
    assert!(out.stdout.contains("fast-forwarded 2 commit(s)"), "{out:?}");
    assert!(
        out.stdout.contains("1 fast-forwarded, 0 not touched"),
        "{out:?}"
    );
    let plan = parsed(&terminal_current(&h, &["day", "run", "--json"]).stdout);
    let start = &plan["start_of_day"];
    let listed = start["checkouts"].as_array().unwrap();
    assert_eq!(
        listed.len(),
        1,
        "careerbrew's own checkout is left out: {start}"
    );
    assert_eq!(listed[0]["path"], app.to_str().unwrap());
    assert_eq!(start["ran_at"], "2026-10-28T09:00:00+00:00");
    assert_eq!(start["refresh"][0]["status"], "fast-forwarded");
    assert_eq!(start["refresh"][0]["after"], head[..12]);
    for row in plan["dashboard"]["rows"].as_array().unwrap() {
        assert_eq!(row["status"], "waiting", "{row}");
    }
}

#[test]
fn day_run_replays_saved_mcp_guidance() {
    let h = home("saved-mcp", "timezone: Etc/UTC\nwork_checkouts: []\n");
    ok(&h, &["day", "start", "--yes"]);
    let path = h.data.join("day/work-2026-10-28.json");
    let mut day = parsed(&fs::read_to_string(&path).unwrap());
    let rows = json!([
        {"check":"shell","value":"zsh","ok":true,"safe":"use an array","status":"warn"},
        {"check":"legacy","value":"old","ok":false,"safe":"legacy guidance"},
        {"check":"mcp synthetic","value":"failed","ok":false,"safe":"repair"}
    ]);
    day["start"]["preflight"] = rows.clone();
    fs::write(path, day.to_string()).unwrap();
    let plan = parsed(&terminal_current(&h, &["day", "run", "--json"]).stdout);
    assert_eq!(plan["start_of_day"]["preflight"], rows);
}

#[test]
fn sign_in_steps_without_a_probe_are_named_and_others_ask_nothing() {
    strict(NOW);
    for (id, step, probe, said) in [
        (
            "map-260-no-probe",
            "{step: /synth-a, uses: [browser:sso]}",
            "",
            "sign-in: no probe set for /synth-a",
        ),
        ("map-260-none-needed", "/synth-a", "", "sign-in none needed"),
        (
            "map-260-probe-unused",
            "/synth-a",
            "false",
            "sign-in none needed",
        ),
    ] {
        let settings = format!(
            "timezone: Etc/UTC\nwork_checkouts: []\nwork_signin_probe: '{probe}'\nwork_steps:\n- {step}\n"
        );
        let h = home(id, &settings);
        let out = ok(&h, &["day", "start"]);
        assert!(out.stdout.contains(said), "{out:?}");
        assert!(out.stdout.contains("0 question(s)"), "{out:?}");
    }
}

#[test]
fn each_step_names_its_source_and_an_agent_sees_a_plugin_folder_as_its_label() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let (bare, folder) = remote_with_clone(&root, &format!("careerbrew-{CANARY}"));
    let (_, tools) = remote_with_clone(&root, &format!("{CANARY}-tools"));
    let uses = format!("uses: ['checkout:{}']", tools.display());
    fs::write(
        folder.join("careerbrew-plugin.yaml"),
        format!("name: start-co\nversion: '1.0.0'\nwork_steps:\n- {{step: /team-sync, scope: team}}\n- {{step: /tidy, {uses}}}\n- {{step: /tidy-too, {uses}}}\nprovides: {{skills: skills}}\n"),
    )
    .unwrap();
    for skill in ["team-sync", "notes"] {
        let file = folder.join("skills").join(skill).join("SKILL.md");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, format!("---\nname: {skill}\n---\n")).unwrap();
    }
    git(&folder, &["add", "."]);
    git(&folder, &["commit", "-q", "-m", "plugin"]);
    git(&folder, &["push", "-q"]);
    let managed = clone(&root, &bare, "managed-clone");
    let mut h = home(
        "map-260-sources",
        &format!(
            "timezone: Etc/UTC\nwork_checkouts: [careerbrew, '{}']\nwork_steps: [/notes]\n",
            tools.display()
        ),
    );
    let start_repo = day_checkout::isolate(&mut h, &repo());
    let skills = h.home.join(".claude/skills");
    fs::create_dir_all(&skills).unwrap();
    std::os::unix::fs::symlink(managed.join("skills/notes"), skills.join("notes")).unwrap();
    ok(&h, &["plugin", "add", folder.to_str().unwrap()]);

    let plan = parsed(&terminal_current(&h, &["day", "run", "--json"]).stdout);
    let step = |name: &str| {
        plan["steps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["step"] == name)
            .unwrap_or_else(|| panic!("no step {name}: {plan}"))
            .clone()
    };
    let head = git(&folder, &["rev-parse", "--short=12", "HEAD"]);
    let repo = repo();
    let own_commit = git(&repo, &["rev-parse", "--short=12", "HEAD"]);
    assert!(!own_commit.is_empty());
    assert_eq!(step("/careerbrew")["source"]["commit"], own_commit);
    assert_eq!(
        step("/team-sync")["source"],
        json!({"path": folder.to_str().unwrap(), "commit": head}),
        "the plugin's folder, not the installed copy"
    );
    assert_eq!(
        step("/notes")["source"]["path"],
        managed.to_str().unwrap(),
        "the clone a linked skill points into"
    );
    let start = &plan["start_of_day"];
    let checkout = |path: &Path| {
        start["checkouts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["path"] == path.to_str().unwrap())
            .unwrap_or_else(|| panic!("no checkout {path:?}: {start}"))
            .clone()
    };
    assert_eq!(
        checkout(&folder)["for"],
        json!([
            "plugin:start-co",
            "step:/team-sync",
            "step:/tidy",
            "step:/tidy-too"
        ])
    );
    assert_eq!(checkout(&managed)["for"], json!(["step:/notes"]));
    assert_eq!(checkout(&managed)["duplicate_of"], folder.to_str().unwrap());
    assert_eq!(checkout(&folder)["commit"], head);
    assert_eq!(checkout(&managed)["commit"], head);
    let watched = start["watch"].as_array().unwrap();
    assert!(watched.contains(&json!(folder.to_str().unwrap())));
    assert!(!watched.contains(&json!(managed.to_str().unwrap())));
    assert!(
        !plan.to_string().contains(bare.to_str().unwrap()),
        "no remote URL"
    );

    for args in [
        &["day", "run", "--json"][..],
        &["day", "start"],
        &["day", "start", "--json"],
    ] {
        let out = ok(&h, args);
        assert!(
            !out.stdout.to_lowercase().contains(CANARY),
            "{args:?}: {}",
            out.stdout
        );
        assert!(out.stdout.contains("plugin:start-co"), "{args:?}");
        assert!(out.stdout.contains("setting"), "{args:?}");
        let expected = if args[1] == "start" {
            &start_repo
        } else {
            &repo
        };
        assert!(out.stdout.contains(expected.to_str().unwrap()), "{args:?}");
    }
}

#[test]
fn the_web_app_reads_a_started_day_with_ordinary_settings_natively() {
    // `day start` reads a fixed list of settings; the views accept more.
    let started = "timezone: Etc/UTC\npm_slack: '#synthetic'\npm_report_title: Weekly\nwork_checkouts: []\nwork_wrap_minutes: 20\n";
    let h = home("map-2476-web", started);
    fs::create_dir_all(h.data.join("day")).unwrap();
    let pr = json!({"id":"pr:acme/shop#1","kind":"pr","at":"2026-10-28T08:00:00Z","origin":"user","source":"evidence","repo":"acme/shop","title":"Build the error card (#1)","url":"https://example.com/acme/shop/pull/1"});
    fs::write(h.data.join("day/2026-10-28.jsonl"), format!("{pr}\n")).unwrap();
    ok(&h, &["day", "start", "--yes"]);
    let web =
        "serve_port: 8765\nweb_tab_cache: false\nstart_watch: false\nfirst_run_checklist: false\n";
    fs::write(h.data.join("settings.yaml"), format!("{started}{web}")).unwrap();
    let log = ok(&h, &["__web-daylog"]);
    assert!(log.stdout.contains("\"markdown\""), "{log:?}");
    ok(&h, &["day", "inbox"]);
    // A sent update leaves its copy and the edit history; the view reads past both.
    let sent = h.home.join("sent.md");
    fs::write(&sent, "Weekly\n\n- shipped a synthetic thing\n").unwrap();
    ok(&h, &["day", "pm-sent", sent.to_str().unwrap()]);
    assert!(h.data.join("day/pm-edits.jsonl").exists());
    // Two days that renamed the label teach the draft to use the new one.
    let line = "shop: build the error card (1 PR).";
    let history = ["2026-10-26", "2026-10-27"]
        .map(|day| {
            let body = line.replace("shop:", "Store:");
            format!(
                "{}\n",
                json!({"day":day,"draft":line,"shown":line,"body":body})
            )
        })
        .concat();
    fs::write(h.data.join("day/pm-edits.jsonl"), history).unwrap();
    let pm = &parsed(&ok(&h, &["__web-daylog"]).stdout)["pm"];
    assert_eq!(pm["subject"], "Weekly 2026-10-28", "{pm}");
    assert_eq!(pm["draft"], "Store: build the error card (1 PR).", "{pm}");
}
