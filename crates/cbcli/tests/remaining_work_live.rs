//! Work input cases that no recording can hold, checked against fixed facts
//! (`common/facts.rs`, #2247): one reads a file from the account's home under
//! a random name, and one runs from a checkout that the test builds.
mod common;
#[path = "common/facts.rs"]
mod facts;

use common::{strict, Setup};
use std::fs;

const NOW: &str = "2026-11-20T09:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const PLAIN: (&str, &str) = (".plaintext", "");

#[test]
fn project_import_resolves_a_csv_in_a_named_unix_home() {
    use std::io::Write;

    strict(NOW);
    let user = std::process::Command::new("/usr/bin/id")
        .arg("-un")
        .output()
        .unwrap();
    assert!(user.status.success());
    let user = std::str::from_utf8(&user.stdout).unwrap().trim();
    let named = format!("~{user}");
    let account_home =
        careerbrew_vault::keyfile::expand_user(&named, std::path::Path::new("")).unwrap();
    let mut sheet = tempfile::Builder::new()
        .prefix(".careerbrew-project-import-")
        .suffix(".csv")
        .tempfile_in(account_home)
        .unwrap();
    sheet
        .write_all(b"name,title\nalpha,Synthetic goal\n")
        .unwrap();
    let file = sheet.path().file_name().unwrap().to_str().unwrap();
    let path = format!("{named}/{file}");
    let mut home = facts::prepare(&Setup {
        id: "project-import-named-home",
        cli: &[&["work", "project", "add", "alpha"]],
        files: &[ZONE, PLAIN],
    });
    // The account and the file name differ per run.
    home.aliases.push((file.to_owned(), "<sheet>.csv"));
    home.aliases.push((named.clone(), "~<user>"));
    let args = ["work", "project", "import", &path];
    let seen = facts::check_run(
        &home,
        "use the home of a named account",
        || common::observe(&home, &args, &common::Side::Native),
        // The project record holds a random id.
        |got| {
            for line in &mut got.files {
                if line.starts_with("work/projects.yaml ") {
                    line.truncate("work/projects.yaml".len());
                }
            }
        },
    );
    assert_eq!(seen.code, Some(0));
    let saved = fs::read_to_string(home.data.join("work/projects.yaml")).unwrap();
    assert!(
        saved.contains("alpha") && saved.contains("Synthetic goal"),
        "{saved}"
    );
}

#[test]
fn linkedin_uses_the_policy_approved_remote_route_and_matches_its_unavailability() {
    strict(NOW);
    let mut home = common::prepare_step(
        &Setup {
            id: "linkedin-approved-remote-model",
            cli: &[],
            files: &[
                ZONE, PLAIN,
                ("machine.yaml", "role: personal\n"),
                ("work/evidence.jsonl", "{\"id\":\"n1\",\"kind\":\"note\",\"title\":\"Improved synthetic search quality\",\"tags\":[\"quality\"],\"at\":\"2026-11-19\"}\n"),
            ],
        },
        tempfile::tempdir().unwrap(),
        |home, _| {
            let plugin = home.home.join("sample-model-policy");
            fs::create_dir(&plugin).unwrap();
            fs::write(plugin.join("careerbrew-plugin.yaml"), concat!(
                "name: sample-model-policy\nversion: '1'\npolicy:\n",
                "  allowed_routes: [sample-model]\n  allowed_hosts: [model.example.com]\n",
                "  agent_may_read_business: true\n",
            )).unwrap();
            facts::run_setup(home, &["plugin", "add", plugin.to_str().unwrap()]);
        },
    );
    facts::portable_home(&mut home);
    let checkout = home._dir.path().join("model-checkout");
    fs::create_dir_all(checkout.join("config")).unwrap();
    fs::create_dir_all(checkout.join("src")).unwrap();
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    common::copy_tree(
        &repo.join("src/careerbrew"),
        &checkout.join("src/careerbrew"),
    );
    fs::copy(repo.join("pyproject.toml"), checkout.join("pyproject.toml")).unwrap();
    for folder in ["crates", "knowledge"] {
        std::os::unix::fs::symlink(repo.join(folder), checkout.join(folder)).unwrap();
    }
    for file in ["Cargo.toml", "config/native-routes.txt"] {
        fs::copy(repo.join(file), checkout.join(file)).unwrap();
    }
    fs::write(
        checkout.join("config/models.yaml"),
        concat!(
            "routes:\n- name: sample-model\n  provider: ollama\n  private_data: true\n",
            "  model: synthetic:1b\n  base_url: https://model.example.com/v1\n",
        ),
    )
    .unwrap();
    common::with_env(
        &mut home,
        "CAREERBREW_NATIVE_REPO",
        checkout.to_str().unwrap(),
    );
    common::with_env(
        &mut home,
        "PYTHONPATH",
        checkout.join("src").to_str().unwrap(),
    );
    common::with_env(&mut home, "CAREERBREW_MODEL_SERVERS", "");
    common::with_env(&mut home, "CAREERBREW_LLM", "on");
    let seen = facts::check(
        &home,
        &["work", "linkedin", "--show"],
        "configured HTTPS model allowed by the plugin",
    );
    assert_eq!(seen.code, Some(0));
    assert!(seen
        .events
        .iter()
        .any(|event| event.contains("llm.unavailable") && event.contains("sample-model")));
}
