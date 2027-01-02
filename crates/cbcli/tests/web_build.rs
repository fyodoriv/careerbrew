//! The installer and the daily refresh build `web/dist` when `web/` changed (issue #1742).
//! A fake npm "builds" by copying one source line into the page, so nothing is compiled.
#![cfg(unix)]
use serde_json::Value;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};

/// `ci` makes node_modules. `run build` empties the output folder, as Vite does, and writes the
/// page. Marker files beside the checkout make it fail halfway or change the source meanwhile.
const NPM: &str = r#"#!/bin/sh
echo "$1" >>"$FIXTURE/npm.log"
case "$1" in
ci) [ ! -f "$FIXTURE/break-ci" ] || exit 1; rm -rf node_modules; mkdir -p node_modules ;;
run)
    out=dist
    while [ $# -gt 0 ]; do [ "$1" != --outDir ] || out=$2; shift; done
    rm -rf "$out"; mkdir -p "$out/assets"
    cp src/App.tsx "$out/assets/app.js"
    [ ! -f "$FIXTURE/break-build" ] || { echo "synthetic build error"; exit 1; }
    [ ! -f "$FIXTURE/edit-during-build" ] || echo later >>src/App.tsx
    echo page >"$out/index.html" ;;
esac
"#;

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    checkout: PathBuf,
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn tool(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn put(root: &Path, name: &str, text: &str) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

impl Fixture {
    /// An upstream repository with a small web app, and a clone of it.
    fn new() -> Self {
        Self::checkout(true)
    }

    fn checkout(python_project: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let upstream = root.join("upstream");
        for folder in ["upstream", "bin", "home", "records"] {
            fs::create_dir(root.join(folder)).unwrap();
        }
        for name in [
            "build-web.sh",
            "checksum.sh",
            "install-launcher.sh",
            "install.sh",
            "telemetry-install.sh",
        ] {
            let text = fs::read_to_string(repo().join("scripts").join(name)).unwrap();
            put(&upstream, &format!("scripts/{name}"), &text);
        }
        if python_project {
            put(&upstream, "pyproject.toml", "[project]\nname = 'fixture'\n");
        }
        put(&upstream, ".gitignore", "/target/\n");
        put(
            &upstream,
            "skills/careerbrew-work-day/parts/app.md",
            "Synthetic command.\n",
        );
        put(
            &upstream,
            "web/.gitignore",
            "node_modules\ndist\n.dist-build\n",
        );
        put(&upstream, "web/index.html", "<div></div>\n");
        put(&upstream, "web/package.json", "{}\n");
        put(&upstream, "web/package-lock.json", "{}\n");
        put(&upstream, "web/src/App.tsx", "first line\n");
        put(&root, "records/.plaintext", "");
        put(&root, "records/settings.yaml", "timezone: Etc/UTC\n");
        tool(&root.join("bin/npm"), NPM);
        tool(
            &root.join("bin/uv"),
            "#!/bin/sh\ntouch \"$FIXTURE/uv-called\"\nexit 97\n",
        );
        tool(&root.join("bin/careerbrew-stub"), "#!/bin/sh\nexit 0\n");
        // This updater already installed the program. The earlier modeless
        // launcher needs the December installer, which this fixture omits.
        tool(
            &root.join("bin/careerbrew"),
            "#!/bin/sh\n# careerbrew launcher, written by scripts/install-launcher.sh\nmode=native\n",
        );
        let fixture = Self {
            _dir: dir,
            checkout: root.join("checkout"),
            root,
        };
        fixture.git(&upstream, &["init", "-q", "--template=", "-b", "main"]);
        fixture.commit_upstream();
        fixture.git(
            &fixture.root,
            &["clone", "-q", "--template=", "upstream", "checkout"],
        );
        // The launcher probes the installed program even with a legacy manifest.
        let release = fixture.checkout.join("target/release");
        fs::create_dir_all(&release).unwrap();
        tool(&release.join("careerbrew-native"), "#!/bin/sh\nexit 0\n");
        fixture
    }

    fn command(&self, dir: &Path, program: &str) -> Command {
        let mut command = Command::new(program);
        command
            .env_clear()
            .current_dir(dir)
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.root.join("bin").display()),
            )
            .env("HOME", self.root.join("home"))
            .env("FIXTURE", &self.root)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("CAREERBREW_BIN_DIR", self.root.join("bin"))
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(self.root.join("records")),
            )
            .env("CAREERBREW_NATIVE_REPO", &self.checkout)
            .env("CAREERBREW_NOW", "2026-11-20T09:00:00")
            .env("CAREERBREW_EVENTS", "off")
            .env("DO_NOT_TRACK", "1")
            .env("TZ", "UTC");
        command
    }

    fn git(&self, dir: &Path, args: &[&str]) {
        let out = self
            .command(dir, "git")
            .args(["-c", "user.name=Example"])
            .args(["-c", "user.email=example@example.com"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
    }

    fn commit_upstream(&self) {
        let upstream = self.root.join("upstream");
        self.git(&upstream, &["add", "."]);
        self.git(&upstream, &["commit", "-q", "-m", "fixture"]);
    }

    fn script(&self, args: &[&str]) -> Output {
        self.command(&self.checkout, "bash")
            .arg("scripts/build-web.sh")
            .args(args)
            .output()
            .unwrap()
    }

    fn build(&self) {
        let out = self.script(&[]);
        assert!(out.status.success(), "{out:?}");
    }

    fn current(&self) -> bool {
        self.script(&["--check"]).status.success()
    }

    fn builds(&self) -> usize {
        fs::read_to_string(self.root.join("npm.log"))
            .unwrap_or_default()
            .lines()
            .filter(|line| *line == "run")
            .count()
    }

    fn page(&self) -> String {
        fs::read_to_string(self.checkout.join("web/dist/assets/app.js")).unwrap_or_default()
    }

    fn mark(&self, name: &str) {
        fs::write(self.root.join(name), "").unwrap();
    }

    fn stamp(&self) -> PathBuf {
        self.root.join("records/work/update-success.json")
    }

    /// `day start --update-only --json` by the native program.
    fn refresh(&self, force: bool) -> Value {
        let mut command = self.command(&self.checkout, env!("CARGO_BIN_EXE_careerbrew-native"));
        command.args(["day", "start", "--update-only", "--json"]);
        if force {
            command.arg("--force");
        }
        let out = command.output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    }
}

fn pages_row(report: &Value) -> &Value {
    report["repairs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["check"] == "web pages")
        .unwrap_or_else(|| panic!("no web pages repair: {report}"))
}

/// The measurement of the issue: one changed line is in the page after one refresh, and the
/// next refresh builds nothing.
#[test]
fn native_refresh_serves_the_new_line_and_builds_once() {
    let f = Fixture::new();
    let first = f.refresh(false);
    assert_eq!(pages_row(&first)["ok"], true);
    assert_eq!(
        first["repairs"],
        serde_json::json!([
            {"check":"web pages","ok":true},
            {"check":"launcher","ok":true},
            {"check":"plugins","ok":true}
        ])
    );
    assert_eq!(f.page(), "first line\n");
    put(&f.root.join("upstream"), "web/src/App.tsx", "new line\n");
    f.commit_upstream();
    let report = f.refresh(true);
    assert_eq!(report["updated"], true, "{report}");
    assert_eq!(f.page(), "new line\n");
    assert_eq!(f.builds(), 2);
    f.refresh(true);
    assert_eq!(f.builds(), 2, "the same content is not built twice");
    assert!(!f.root.join("uv-called").exists());
}

/// A failed build is reported, keeps the old pages and is not a recent success.
#[test]
fn native_refresh_keeps_the_old_pages_when_the_build_fails() {
    let f = Fixture::new();
    f.build();
    f.mark("break-build");
    // The change arrives by the pull: a local edit would make the refresh refuse the checkout.
    put(&f.root.join("upstream"), "web/src/App.tsx", "new line\n");
    f.commit_upstream();
    let report = f.refresh(false);
    assert_eq!(report["ok"], true, "{report}");
    let row = pages_row(&report);
    assert_eq!(row["ok"], false, "{report}");
    assert!(
        row["detail"].as_str().unwrap().contains("old pages stay"),
        "{report}"
    );
    let checks = report["repairs"].as_array().unwrap();
    assert!(
        checks.iter().any(|r| r["check"] == "plugins"),
        "the later repairs still run: {report}"
    );
    assert_eq!(f.page(), "first line\n");
    assert!(!f.stamp().exists(), "the next start tries again");
}

/// A recent success is not reused while the pages are gone.
#[test]
fn native_refresh_rebuilds_missing_pages_inside_the_fresh_window() {
    let f = Fixture::checkout(false);
    let report = f.refresh(false);
    assert_eq!(report["ok"], true, "{report}");
    let launcher = fs::read_to_string(f.root.join("bin/careerbrew")).unwrap();
    assert!(launcher.lines().any(|line| line == "mode=native"));
    assert!(launcher.contains(r#"exec "$program" "$@""#));
    assert!(f.stamp().exists());
    assert!(f.refresh(false)["skipped_minutes_ago"].is_number());
    fs::remove_dir_all(f.checkout.join("web/dist")).unwrap();
    let report = f.refresh(false);
    assert!(report.get("skipped_minutes_ago").is_none(), "{report}");
    assert_eq!(f.page(), "first line\n");
}

#[cfg(target_os = "linux")]
#[test]
fn web_build_and_check_need_only_sha256sum() {
    let fixture = Fixture::new();
    let bin = fixture.root.join("bin");
    for tool in [
        "bash",
        "dirname",
        "find",
        "sort",
        "xargs",
        "sha256sum",
        "cat",
        "touch",
        "mkdir",
        "cp",
        "mv",
        "rm",
    ] {
        std::os::unix::fs::symlink(Path::new("/usr/bin").join(tool), bin.join(tool)).unwrap();
    }
    let run = |args: &[&str]| {
        let out = fixture
            .command(&fixture.checkout, "/bin/bash")
            .env("PATH", &bin)
            .arg("scripts/build-web.sh")
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert!(fixture.checkout.join("web/dist/index.html").is_file());
    };
    run(&[]);
    run(&["--check"]);
    // Existing SHA-1 stamps remain usable when the tool changes.
    std::os::unix::fs::symlink("/usr/bin/shasum", bin.join("shasum")).unwrap();
    run(&[]);
    for file in ["web/dist/.build-key", "web/node_modules/.careerbrew-lock"] {
        let key = fs::read_to_string(fixture.checkout.join(file)).unwrap();
        assert!(key
            .lines()
            .all(|line| line.split_whitespace().next().unwrap().len() == 40));
    }
    fs::remove_file(bin.join("shasum")).unwrap();
    std::os::unix::fs::symlink("/usr/bin/sha1sum", bin.join("sha1sum")).unwrap();
    fs::remove_file(bin.join("sha256sum")).unwrap();
    run(&["--check"]);
    // Force a build to reach the dependency check. Any npm ci now fails.
    fixture.mark("break-ci");
    put(&fixture.checkout, "web/src/App.tsx", "changed\n");
    run(&[]);
    assert_eq!(fixture.page(), "changed\n");
    run(&["--check"]);
}

#[test]
fn only_a_change_of_what_is_built_starts_a_build() {
    let f = Fixture::new();
    assert!(!f.current(), "no pages yet");
    f.build();
    assert!(f.current());
    for name in [
        "web/src/App.test.tsx",
        "web/src/api.test.ts",
        "web/src/test-setup.ts",
        "web/visual/home.png",
        "web/e2e/home.spec.ts",
    ] {
        put(&f.checkout, name, "not part of the pages\n");
    }
    f.build();
    assert_eq!(f.builds(), 1);
    for (at, name) in [
        "web/index.html",
        "web/package.json",
        "web/package-lock.json",
        "web/vite.config.ts",
        "web/tsconfig.app.json",
        "web/public/icon.svg",
        "web/src/logo.png",
        "web/.env.local",
    ]
    .into_iter()
    .enumerate()
    {
        put(&f.checkout, name, "changed\n");
        assert!(!f.current(), "{name}");
        f.build();
        assert_eq!(f.builds(), at + 2, "{name}");
        assert!(f.current(), "{name}");
    }
}

#[test]
fn missing_or_half_written_pages_are_built_again() {
    let f = Fixture::new();
    f.build();
    for name in ["web/dist/index.html", "web/dist/assets/app.js"] {
        fs::remove_file(f.checkout.join(name)).unwrap();
        assert!(!f.current(), "{name} is missing");
        f.build();
    }
    put(&f.checkout, "web/dist/assets/app.js", "half");
    assert!(!f.current(), "a cut file");
    f.build();
    assert_eq!(f.page(), "first line\n");
    // A swap stopped between its two renames leaves the old pages aside.
    fs::create_dir_all(f.checkout.join("web/.dist-build")).unwrap();
    fs::rename(
        f.checkout.join("web/dist"),
        f.checkout.join("web/.dist-build/old"),
    )
    .unwrap();
    f.mark("break-build");
    put(&f.checkout, "web/src/App.tsx", "new line\n");
    assert!(!f.script(&[]).status.success());
    assert_eq!(f.page(), "first line\n", "the old pages are back");
    // A stop between the two renames: the pages are back before the script ends.
    fs::remove_file(f.root.join("break-build")).unwrap();
    tool(
        &f.root.join("bin/mv"),
        "#!/bin/sh\n/bin/mv \"$@\" || exit 1\n[ \"$2\" != web/.dist-build/old ] || kill -TERM \"$PPID\"\n",
    );
    assert_eq!(f.script(&[]).status.code(), Some(143));
    assert_eq!(f.page(), "first line\n", "the old pages serve at once");
    fs::remove_file(f.root.join("bin/mv")).unwrap();
    f.build();
    assert_eq!(f.page(), "new line\n");
}

#[test]
fn a_failed_install_of_dependencies_or_build_records_no_success() {
    let f = Fixture::new();
    f.build();
    put(&f.checkout, "web/package-lock.json", "{\"new\": 1}\n");
    f.mark("break-ci");
    assert!(!f.script(&[]).status.success());
    assert_eq!(f.page(), "first line\n");
    assert!(!f.current());
    fs::remove_file(f.root.join("break-ci")).unwrap();
    f.mark("edit-during-build");
    let out = f.script(&[]);
    assert!(!out.status.success(), "{out:?}");
    assert_eq!(f.page(), "first line\n", "a mixed build is not published");
    fs::remove_file(f.root.join("edit-during-build")).unwrap();
    f.build();
    assert!(f.current());
    let leftovers = fs::read_dir(f.checkout.join("web/.dist-build"))
        .unwrap()
        .count();
    assert_eq!(leftovers, 0, "no staging folder is left");
}

#[test]
fn the_installer_builds_the_pages_and_finishes_when_the_build_fails() {
    for broken in [false, true] {
        let f = Fixture::new();
        if broken {
            f.mark("break-build");
        }
        let out = f
            .command(&f.checkout, "bash")
            .args(["scripts/install.sh", "--role", "personal"])
            .env("CAREERBREW_BIN", f.root.join("bin/careerbrew-stub"))
            .env("HW_ARCH", "x86_64")
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(f.current(), !broken);
        let text = String::from_utf8(out.stdout).unwrap();
        assert_eq!(text.contains("run scripts/build-web.sh"), broken, "{text}");
    }
}
