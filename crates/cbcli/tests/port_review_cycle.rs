//! The review pass cases of `tests/unit/test_review_github_inventory.py`
//! (#1812), with no Python. Synthetic data only; `gh` and `cargo` are stubs.
mod port_home;
use port_home::Home;
use serde_json::{json, Value};
use std::os::unix::fs::PermissionsExt;

const NOW: &str = "2026-11-04T15:00:00+00:00";

fn program(home: &Home, path: &str, body: &str) {
    let path = home.base.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A home whose one watched step lists pull requests with `command`.
fn home(command: &str) -> Home {
    let settings = format!(
        "timezone: Etc/UTC\nnotify_events: false\nwork_steps:\n  - step: /review-prs\n    review_ask_cycle: {command}\n"
    );
    let home = Home::new(&[("settings.yaml", &settings)]);
    program(&home, "bin/gh", "exit 1");
    home
}

/// One watch pass: the step results, then the open questions.
fn pass(home: &Home) -> Vec<Value> {
    pass_from(home, None)
}

fn pass_from(home: &Home, checkout: Option<&std::path::Path>) -> Vec<Value> {
    let path = format!("{}/bin:/usr/bin:/bin", home.base.display());
    let python = home.base.join("repo/venv/bin/stub");
    let mut envs = vec![
        ("PATH", path.as_str()),
        ("CAREERBREW_NATIVE_PYTHON", python.to_str().unwrap()),
    ];
    if let Some(checkout) = checkout {
        envs.push(("CAREERBREW_NATIVE_REPO", checkout.to_str().unwrap()));
    }
    // The live feed has no source here, so the pass itself exits 1.
    let (_, out, err) = home.run_with(NOW, &envs, &["day", "loop", "pass", "--json"]);
    let out: Value = serde_json::from_str(&out).unwrap_or_else(|_| panic!("{out}{err}"));
    let steps = out["steps"].as_array().unwrap();
    assert!(
        steps
            .iter()
            .any(|s| s["step"] == "/review-prs" && s["result"] == "ok"),
        "{out}"
    );
    let day = std::fs::read_to_string(home.data.join("day/work-2026-11-04.json"));
    let day: Value = serde_json::from_str(&day.unwrap_or_else(|_| "{}".into())).unwrap();
    day["questions"].as_array().cloned().unwrap_or_default()
}

#[test]
fn a_setting_with_the_retired_script_runs_the_rust_program() {
    let home = home("python3 /synthetic/scripts/review-github-inventory.py example/review-demo");
    let seen = home.base.join("seen");
    let body = format!(
        "printf '%s\\n' \"$PWD\" \"$@\" > {}\necho '{{\"complete\": true, \"pull_requests\": []}}'",
        seen.display()
    );
    program(&home, "bin/cargo", &body);
    let checkout = home.base.join("native-only");
    std::fs::create_dir(&checkout).unwrap();
    pass_from(&home, Some(&checkout));
    let seen = std::fs::read_to_string(seen).unwrap();
    let mut want = vec![checkout.to_str().unwrap()];
    want.extend("run --quiet --locked --release -p careerbrew-cli".split(' '));
    want.extend("--bin review-github-inventory -- example/review-demo".split(' '));
    assert_eq!(seen.lines().collect::<Vec<_>>(), want);
}

#[test]
fn a_script_of_that_name_which_exists_stays_the_owners_command() {
    let home = home("OWN");
    let own = home.base.join("review-github-inventory.py");
    let seen = home.base.join("seen");
    std::fs::write(
        &own,
        format!(
            "echo own > {}\necho '{{\"complete\": true, \"pull_requests\": []}}'\n",
            seen.display()
        ),
    )
    .unwrap();
    let command = format!("/bin/sh {}", own.display());
    let settings = home.read("settings.yaml").replace("OWN", &command);
    home.write("settings.yaml", &settings);
    pass(&home);
    assert_eq!(std::fs::read_to_string(seen).unwrap(), "own\n");
}

#[test]
fn a_pass_offers_one_review_only_for_a_listed_pull_request() {
    let home = home("/bin/sh -c 'cat \"$CAREERBREW_HOME/inventory.json\"'");
    let url = "https://github.com/example/review-demo/pull/41";
    home.write(
        "inventory.json",
        r#"{"complete": true, "pull_requests": []}"#,
    );
    assert_eq!(pass(&home), Vec::<Value>::new());
    let row = json!({"url": url, "owned": true, "open": true, "draft": false,
        "checks_green": true, "mergeable": true, "threads_resolved": true,
        "reviewer_requested": false, "review_submitted": false});
    home.write(
        "inventory.json",
        &json!({"complete": true, "pull_requests": [row]}).to_string(),
    );
    let offers = pass(&home);
    assert_eq!(offers.len(), 1, "{offers:?}");
    assert_eq!(offers[0]["recheck"], format!("careerbrew:review-pr {url}"));
    let again = pass(&home);
    assert_eq!(again.len(), 1, "{again:?}");
    assert_eq!(again[0]["id"], offers[0]["id"]);
}
