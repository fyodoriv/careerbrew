//! Plugin privacy: the cases no other test drives
//! natively. Every home, name and term is made here.
mod common;

use careerbrew_voice::models::{self, Transport, TransportError};
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

const NAME: &str = "SYNTHETIC-PERSON-CANARY";
const EMPLOYER: &str = "SYNTHETIC-EMPLOYER-CANARY";
const PROFILE: &str =
    "name: SYNTHETIC-PERSON-CANARY\nemployer: SYNTHETIC-EMPLOYER-CANARY\ncurrent_level: 3\n";
const MANIFEST: &str = "name: sample\nversion: '1'\nprovides: {evidence_sources: evidence.yaml}\npolicy: {allowed_routes: [local]}\n";

fn home(id: &'static str) -> common::Home {
    common::prepare_setup(&common::Setup {
        id,
        cli: &[],
        files: &[(".plaintext", ""), ("profile.yaml", PROFILE)],
    })
}

/// The native binary in this home: its exit code and both streams.
fn run(home: &common::Home, path: Option<&str>, args: &[&str]) -> (Option<i32>, String) {
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, home);
    if let Some(path) = path {
        cmd.env("PATH", path);
    }
    let ran = cmd.args(args).output().unwrap();
    let said = [ran.stdout, ran.stderr].concat();
    (
        ran.status.code(),
        String::from_utf8_lossy(&said).into_owned(),
    )
}

fn ok(home: &common::Home, path: Option<&str>, args: &[&str]) -> String {
    let (code, said) = run(home, path, args);
    assert_eq!(code, Some(0), "{args:?}: {said}");
    said
}

fn plugin(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join("careerbrew-plugin.yaml"), MANIFEST).unwrap();
    fs::write(
        dir.join("evidence.yaml"),
        "sources:\n  - {kind: command, run: \"sample-tickets\"}\n",
    )
    .unwrap();
}

#[test]
fn a_command_source_needs_allow_exec_and_its_records_are_purged() {
    let home = home("map-plugin-command");
    let source = home.home.join("source");
    plugin(&source);
    let bin = home.home.join("bin");
    fs::create_dir(&bin).unwrap();
    let tool = bin.join("sample-tickets");
    fs::write(
        &tool,
        "#!/bin/sh\necho called >> \"$HOME/source-calls\"\necho '{\"id\": \"PROJ-1\", \"title\": \"feat: launch billing\", \"at\": \"2026-10-01T00:00:00+00:00\", \"tags\": [\"delivery\"]}'\n",
    )
    .unwrap();
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let path = Some(path.as_str());
    let add = ["plugin", "add", source.to_str().unwrap()];
    ok(&home, path, &add);
    // A source that may not run is an error, and the command exits 1.
    let (code, said) = run(&home, path, &["work", "collect"]);
    assert_eq!(code, Some(1), "{said}");
    assert!(
        said.contains("0 new") && said.contains("1 source error(s)"),
        "{said}"
    );
    let calls = home.home.join("source-calls");
    assert!(!calls.exists());
    ok(&home, path, &[add[0], add[1], add[2], "--allow-exec"]);
    let said = ok(&home, path, &["work", "collect"]);
    assert!(
        said.contains("1 new") && said.contains("0 source error(s)"),
        "{said}"
    );
    let evidence = home.data.join("work/evidence.jsonl");
    assert_eq!(fs::read_to_string(calls).unwrap(), "called\n");
    let row: Value = serde_json::from_str(fs::read_to_string(&evidence).unwrap().trim()).unwrap();
    assert_eq!(row["origin"], "plugin:sample", "{row}");
    // A removal that stops at the records leaves the plugin installed, so
    // the same command finishes it (#3073).
    let remove = ["plugin", "remove", "sample", "--purge-data"];
    let work = home.data.join("work");
    fs::set_permissions(&work, fs::Permissions::from_mode(0o555)).unwrap();
    let (code, said) = run(&home, path, &remove);
    fs::set_permissions(&work, fs::Permissions::from_mode(0o755)).unwrap();
    assert_ne!(code, Some(0), "{said}");
    assert!(said.contains("could not finish"), "{said}");
    let said = ok(&home, path, &remove);
    assert!(said.contains("purged 1 record(s)"), "{said}");
    assert_eq!(fs::read_to_string(&evidence).unwrap().trim(), "");
}

#[test]
fn a_derived_file_that_cannot_be_deleted_stops_the_removal() {
    let home = home("map-plugin-derived");
    let source = home.home.join("source");
    plugin(&source);
    ok(&home, None, &["plugin", "add", source.to_str().unwrap()]);
    let remove = ["plugin", "remove", "sample", "--purge-data"];
    let derived = ["out/report.html", "cache/row.json", "jobs/strategy.json"];
    for file in derived {
        let file = home.data.join(file);
        let folder = file.parent().unwrap();
        fs::create_dir_all(folder).unwrap();
        fs::write(&file, "{}").unwrap();
        fs::set_permissions(folder, fs::Permissions::from_mode(0o555)).unwrap();
        let (code, said) = run(&home, None, &remove);
        fs::set_permissions(folder, fs::Permissions::from_mode(0o755)).unwrap();
        assert_ne!(code, Some(0), "{said}");
        assert!(said.contains("could not finish"), "{said}");
        assert!(file.exists());
    }
    ok(&home, None, &remove);
    for file in derived {
        assert!(!home.data.join(file).exists(), "{file}");
    }
}

#[test]
fn a_plugin_installs_from_a_git_url() {
    let home = home("map-plugin-git");
    let source = home.home.join("source");
    plugin(&source);
    let git = |args: &[&str]| {
        let ran = Command::new("/usr/bin/git")
            .env_clear()
            .env("HOME", &home.home)
            .current_dir(&source)
            .args(["-c", "user.email=test@example.com", "-c", "user.name=Test"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(ran.status.success(), "{ran:?}");
    };
    git(&["init", "-q", "-b", "main", "--template="]);
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "init"]);
    let url = format!("file://{}", source.display());
    ok(&home, None, &["plugin", "add", &url]);
    let lock: Value =
        serde_json::from_slice(&fs::read(home.data.join("plugins.lock.json")).unwrap()).unwrap();
    assert_eq!(lock["plugins"]["sample"]["source"], json!(url));
}

/// Records each address and answers that no model is there.
struct Offline(Vec<String>);

impl Transport for Offline {
    fn call(&mut self, _: &Value, url: &str) -> Result<Value, TransportError> {
        self.0.push(url.to_owned());
        Err(TransportError::Url {
            reason: "offline".into(),
            timeout: false,
        })
    }
}

/// The only test of this program that reads the process environment.
#[test]
fn private_data_never_reaches_a_public_route_and_a_plugin_narrows_the_routes() {
    let home = home("map-plugin-routes");
    let routes = "routes:\n- {name: local, provider: ollama, base_url: 'http://localhost:11434/v1', model: m, private_data: true}\n- {name: hosted, provider: openai, base_url: 'https://api.example.com/v1', model: m, private_data: false}\n";
    fs::create_dir(home.data.join("config")).unwrap();
    fs::write(home.data.join("config/models.yaml"), routes).unwrap();
    std::env::set_var("CAREERBREW_HOME", &home.data);
    std::env::remove_var("CAREERBREW_LLM");
    models::set_config_dir(Some(home.data.join("config")));
    let fallback = || "fb".to_owned();

    let mut sent = Offline(Vec::new());
    let (text, route) =
        models::complete("summarize my evidence", "business", &fallback, &mut sent).unwrap();
    assert_eq!((text, route.as_str()), (json!("fb"), "fallback"));
    assert_eq!(sent.0, ["http://localhost:11434/v1/chat/completions"]);

    // A public prompt that holds a term stops before the hosted route.
    sent.0.clear();
    let prompt = format!("note about {EMPLOYER}");
    let refused = models::complete(&prompt, "public", &fallback, &mut sent).unwrap_err();
    assert!(!refused.message.contains(EMPLOYER), "{refused:?}");
    assert_eq!(sent.0, ["http://localhost:11434/v1/chat/completions"]);

    let names = || -> Vec<String> {
        let routes = models::allowed_routes("public").unwrap();
        routes.into_iter().map(|route| route.name).collect()
    };
    assert_eq!(names(), ["local", "hosted"]);
    let source = home.home.join("source");
    plugin(&source);
    ok(&home, None, &["plugin", "add", source.to_str().unwrap()]);
    assert_eq!(names(), ["local"]);
}

#[test]
fn a_redacted_text_holds_no_term_in_any_case() {
    let terms = [NAME.to_owned(), EMPLOYER.to_owned()];
    let text = format!("Hello {NAME} at {}", EMPLOYER.to_lowercase());
    let clean = careerbrew_policy::redact(&text, &terms);
    assert!(clean.starts_with("Hello "), "{clean}");
    assert!(!clean.to_lowercase().contains("synthetic"), "{clean}");
}

#[test]
fn the_repo_scan_names_only_the_private_path_and_the_leaking_file() {
    let home = home("map-plugin-scan");
    let repo = home.home.join("repo");
    fs::create_dir_all(repo.join("private")).unwrap();
    fs::write(repo.join("ok.md"), "nothing here").unwrap();
    fs::write(repo.join("leak.md"), format!("met {EMPLOYER} today")).unwrap();
    fs::write(repo.join("private/x.yaml"), "a: 1").unwrap();
    for args in [&["init", "-q", "--template="][..], &["add", "-f", "."]] {
        let ran = Command::new("/usr/bin/git")
            .env_clear()
            .env("HOME", &home.home)
            .current_dir(&repo)
            .args(args)
            .output()
            .unwrap();
        assert!(ran.status.success(), "{ran:?}");
    }
    let (code, said) = run(
        &home,
        None,
        &["privacy", "scan", "--repo", repo.to_str().unwrap()],
    );
    assert_eq!(code, Some(1), "{said}");
    assert!(
        said.contains("leak.md") && said.contains("private/x.yaml"),
        "{said}"
    );
    assert!(
        !said.contains("ok.md") && !said.contains(EMPLOYER),
        "{said}"
    );
}

#[test]
fn a_piped_promo_show_refuses_business_content() {
    let home = home("map-plugin-promo");
    fs::create_dir(home.data.join("work")).unwrap();
    fs::write(
        home.data.join("work/evidence.jsonl"),
        "{\"id\": \"a\", \"title\": \"feat: shipped a synthetic secret\", \"at\": \"2026-10-01T00:00:00+00:00\", \"tags\": [\"delivery\"], \"origin\": \"user\"}\n",
    )
    .unwrap();
    let (code, said) = run(&home, None, &["work", "promo", "--show"]);
    assert_eq!(code, Some(3), "{said}");
    assert!(!said.contains("shipped a synthetic secret"), "{said}");
}

#[test]
fn init_prints_no_name_from_the_profile() {
    let home = home("map-plugin-init");
    let said = ok(&home, None, &["init"]);
    assert!(!said.contains(NAME), "{said}");
}
