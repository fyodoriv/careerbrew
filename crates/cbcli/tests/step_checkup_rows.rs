//! Checkup cases for the rows that depend on the machine: the
//! pull-only clone, the offline collect and a plugin step. No Python runs.
mod port_home;
use port_home::Home;

const NOW: &str = "2026-10-20T09:00:00";
const SETTINGS: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");

fn git(repo: &std::path::Path, args: &[&str]) {
    let done = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .unwrap();
    assert!(done.status.success(), "{args:?}: {done:?}");
}

#[test]
fn a_corporate_clone_passes_only_when_it_cannot_push() {
    let home = Home::new(&[SETTINGS, ("machine.yaml", "role: corporate\nlabel: ''\n")]);
    let repo = home.base.join("clone");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["remote", "add", "origin", "DISABLED"]);
    let folder = home.base.display().to_string();
    for (url, mark) in [
        ("DISABLED", "pass"),
        ("no-push-from-corporate", "pass"),
        (folder.as_str(), "FAIL"),
        ("git@github.com:o/r.git", "FAIL"),
        ("https://github.com/o/r", "FAIL"),
    ] {
        git(&repo, &["remote", "set-url", "--push", "origin", url]);
        let env = [("CAREERBREW_REPO_DIR", repo.to_str().unwrap())];
        let (code, out, err) = home.run_with(NOW, &env, &["checkup", "--offline"]);
        let row = format!("{mark}  pull-only clone (push to origin disabled)");
        assert!(out.contains(&row), "{url}: exit {code}: {out}{err}");
    }
}

#[test]
fn offline_skips_the_collect_that_fails_online() {
    let home = Home::new(&[
        ("settings.yaml", "timezone: Etc/UTC\nrun_pages: true\n"),
        (
            "work/sources.yaml",
            "sources:\n- {kind: github, api: 'https://127.0.0.1:9', token: 'env:SYNTH_TOKEN'}\n",
        ),
    ]);
    let env = [("SYNTH_TOKEN", "synthetic")];
    let (code, out, err) = home.run_with(NOW, &env, &["checkup"]);
    assert_eq!(code, 1, "{out}{err}");
    let latest = || home.read("out/reports/latest.json");
    let online = latest();
    assert!(online.contains("1 source error(s)"), "{online}");
    let (_, out, _) = home.run_with(NOW, &env, &["checkup", "--offline"]);
    assert!(!out.contains("source error"), "{out}");
    let offline = latest();
    assert!(
        offline.contains("evidence collect (skipped: --offline)"),
        "{offline}"
    );
    assert!(!offline.contains("source error"), "{offline}");
}

#[test]
fn a_plugin_step_runs_only_with_allow_exec() {
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\nrun_pages: true\n")]);
    let dir = home.base.join("acme-plugin");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(
        dir.join("careerbrew-plugin.yaml"),
        "name: acme\nversion: 0.1.0\ncheckup: [{name: vpn, run: [\"true\"]}]\n",
    )
    .unwrap();
    let path = dir.to_str().unwrap();
    home.ok(NOW, &["plugin", "add", path]);
    let (_, out, err) = home.run(NOW, &["checkup", "--offline"]);
    let done = || {
        let report: serde_json::Value =
            serde_json::from_str(&home.read("out/reports/latest.json")).unwrap();
        report["done"].as_array().unwrap().clone()
    };
    assert!(
        done().iter().any(|row| row["label"]
            .as_str()
            .unwrap()
            .starts_with("acme: vpn (skipped")),
        "{out}{err}"
    );
    home.ok(NOW, &["plugin", "add", path, "--allow-exec"]);
    let (_, out, err) = home.run(NOW, &["checkup", "--offline"]);
    let rows = done();
    assert!(
        rows.iter().any(|row| row["label"] == "acme: vpn"),
        "{out}{err} {rows:?}"
    );
    assert!(
        rows.iter().all(|row| !row["label"]
            .as_str()
            .unwrap()
            .starts_with("acme: vpn (skipped")),
        "{rows:?}"
    );
}

#[test]
fn a_rebuilt_web_app_clears_the_fix_message() {
    use std::time::{Duration, UNIX_EPOCH};
    let home = Home::new(&[SETTINGS]);
    let repo = home.base.join("clone");
    let web = repo.join("web");
    std::fs::create_dir_all(web.join("src")).unwrap();
    std::fs::create_dir(web.join("dist")).unwrap();
    git(&repo, &["init", "-q"]);
    let stamp = |path: &str, seconds| {
        std::fs::File::create(web.join(path))
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
            .unwrap();
    };
    for path in ["index.html", "package.json", "package-lock.json"] {
        stamp(path, 20);
    }
    let env = [("CAREERBREW_NATIVE_REPO", repo.to_str().unwrap())];
    let web_row = || {
        let (code, out, err) = home.run_with(NOW, &env, &["checkup", "--offline"]);
        out.lines()
            .find(|line| line.contains("web app built (web/dist)"))
            .unwrap_or_else(|| panic!("checkup exit {code}: {out}{err}"))
            .to_owned()
    };
    stamp("dist/index.html", 10);
    assert_eq!(
        web_row(),
        "FAIL  web app built (web/dist)  -> cd web && npm ci && npm run build"
    );
    stamp("dist/index.html", 20);
    assert_eq!(web_row(), "pass  web app built (web/dist)");
}
