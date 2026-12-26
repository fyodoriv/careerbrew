//! The `leaks` and `public-cards` gate steps with no uv and no Python (#2249):
//! one planted fault of each class is caught by the scripts the gate runs.
//! Every value is synthetic.
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");
const TERM: &str = "zqxlistedterm";
const NAME: &str = "Zqxname Profileson";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct Checkout(tempfile::TempDir);

impl Checkout {
    /// A scratch checkout with the two scripts, a data folder outside it, and
    /// `uv` and Python on PATH that record the call and fail.
    fn new() -> Self {
        let checkout = Self(tempfile::tempdir().unwrap());
        for name in ["native.sh", "leak-check.sh"] {
            let script = fs::read_to_string(repo().join("scripts").join(name)).unwrap();
            checkout.tool(&format!("repo/scripts/{name}"), &script);
        }
        // The built program counts as current: the test names it.
        checkout.tool("repo/scripts/build-native.sh", "#!/bin/sh\nexit 0\n");
        for name in ["uv", "python", "python3"] {
            checkout.tool(
                &format!("bin/{name}"),
                "#!/bin/sh\necho \"$0 $*\" >>\"$HOME/interpreter-calls\"\nexit 99\n",
            );
        }
        checkout.write("home/.keep", "");
        checkout.write("data/sensitive-terms.txt", &format!("{TERM}\n"));
        checkout.write("data/profile.yaml", &format!("name: {NAME}\n"));
        checkout.write("repo/notes.md", "an ordinary line\n");
        checkout.git(&["init", "-q"]);
        checkout.git(&["add", "-f", "."]);
        checkout
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.0.path().join(rel)
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.path(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn tool(&self, rel: &str, text: &str) {
        self.write(rel, text);
        fs::set_permissions(self.path(rel), fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(self.path("repo"))
            .env_clear()
            .env("HOME", self.path("home"))
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.path("bin").display()),
            )
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("CAREERBREW_HOME", self.path("data"))
            .env("CAREERBREW_ENCRYPT", "off")
            .env("CAREERBREW_EVENTS", "off")
            .env("CAREERBREW_NATIVE_BIN", BIN);
        command
    }

    fn git(&self, args: &[&str]) {
        let done = self.command("git").args(args).output().unwrap();
        assert!(done.status.success(), "{args:?}: {done:?}");
    }

    fn scan(&self, args: &[&str]) -> Output {
        self.command("/bin/bash")
            .arg("scripts/leak-check.sh")
            .args(args)
            .output()
            .unwrap()
    }

    /// The scan fails with `why`, prints no term, and started no interpreter.
    fn caught(&self, args: &[&str], why: &str) {
        let done = self.scan(args);
        let text = String::from_utf8_lossy(&done.stdout).to_lowercase();
        assert!(!done.status.success(), "{why}: {done:?}");
        assert!(text.contains(why), "{why}: {done:?}");
        assert!(
            !text.contains(TERM) && !text.contains("zqxname"),
            "{done:?}"
        );
        assert!(!self.path("home/interpreter-calls").exists());
    }
}

#[test]
fn a_clean_checkout_passes() {
    let checkout = Checkout::new();
    let done = checkout.scan(&[]);
    assert!(done.status.success(), "{done:?}");
    assert!(String::from_utf8_lossy(&done.stdout).contains("0 finding(s)"));
    assert!(!checkout.path("home/interpreter-calls").exists());
}

#[test]
fn a_listed_term_is_caught() {
    let checkout = Checkout::new();
    checkout.write("repo/notes.md", &format!("see {TERM}\n"));
    checkout.caught(&[], "leak  notes.md:1: t-");
}

#[test]
fn a_profile_name_is_caught() {
    let checkout = Checkout::new();
    checkout.write("repo/notes.md", &format!("written by {NAME}\n"));
    checkout.caught(&[], "leak  notes.md:1: t-");
}

#[test]
fn a_tracked_private_path_is_caught() {
    let checkout = Checkout::new();
    checkout.write("repo/private/record.yaml", "x: 1\n");
    checkout.git(&["add", "-f", "private/record.yaml"]);
    checkout.caught(&["--staged"], "path-under-private");
}

#[test]
fn a_term_that_is_only_staged_is_caught() {
    let checkout = Checkout::new();
    checkout.write("repo/notes.md", &format!("see {TERM}\n"));
    checkout.git(&["add", "notes.md"]);
    checkout.write("repo/notes.md", "an ordinary line\n");
    checkout.caught(&["--staged"], "leak  notes.md:1: t-");
}

#[test]
fn terms_that_cannot_be_read_never_pass() {
    let checkout = Checkout::new();
    checkout.write("data/profile.yaml", "- not a map\n");
    let done = checkout.scan(&[]);
    assert!(!done.status.success(), "{done:?}");
    assert!(!String::from_utf8_lossy(&done.stdout).contains("0 finding(s)"));
    assert!(!checkout.path("home/interpreter-calls").exists());
}

#[test]
fn a_card_with_a_repeated_id_fails_public_cards() {
    let checkout = Checkout::new();
    fs::create_dir_all(checkout.path("repo/knowledge/companies")).unwrap();
    fs::create_dir_all(checkout.path("repo/knowledge/cards")).unwrap();
    let card = fs::read_dir(repo().join("knowledge/cards"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "yaml"))
        .min()
        .unwrap();
    let run = || {
        checkout
            .command("/bin/bash")
            .args(["scripts/native.sh", "cards", "public-check"])
            .output()
            .unwrap()
    };
    fs::copy(&card, checkout.path("repo/knowledge/cards/a.yaml")).unwrap();
    let clean = run();
    assert!(clean.status.success(), "{clean:?}");
    fs::copy(&card, checkout.path("repo/knowledge/cards/b.yaml")).unwrap();
    let done = run();
    assert_eq!(done.status.code(), Some(1), "{done:?}");
    assert!(String::from_utf8_lossy(&done.stdout).contains("duplicate id"));
    assert!(!checkout.path("home/interpreter-calls").exists());
}

/// The weekly drift job reads a newer career-ops checkout with the built program.
#[test]
fn a_new_upstream_feature_is_drift_without_python() {
    let checkout = Checkout::new();
    checkout.write("career-ops/package.json", r#"{"scripts":{"planted":"x"}}"#);
    for name in ["_onboarding", "planted", "interview/README", "regional/eu"] {
        checkout.write(&format!("career-ops/modes/{name}.md"), "x\n");
    }
    checkout.write("career-ops/modes/zz/.keep", "");
    let done = checkout
        .command(BIN)
        .env("CAREERBREW_NATIVE_REPO", repo())
        .args(["ops", "coverage", "--checkout"])
        .arg(checkout.path("career-ops"))
        .output()
        .unwrap();
    assert_eq!(done.status.code(), Some(1), "{done:?}");
    let out = String::from_utf8_lossy(&done.stdout);
    for feature in ["script:planted", "mode:planted", "lang:zz"] {
        assert!(out.contains(&format!("unmapped  {feature}")), "{out}");
    }
    assert!(!out.contains("mode:_onboarding"), "{out}");
    // A dropped mode would show as stale; a README is no mode.
    for line in out.lines().filter(|line| line.starts_with("stale")) {
        assert!(!line.ends_with("mode:onboarding"), "{out}");
    }
    // `regional/eu` is the mode `eu`, which the map does not hold.
    assert!(
        out.lines().any(|line| line == "  unmapped  mode:eu"),
        "{out}"
    );
    for absent in ["interview/README", "lang:interview", "lang:regional"] {
        assert!(!out.contains(absent), "{out}");
    }
    // As Python: `~` is the home folder, and an empty value is no checkout,
    // also inside one.
    let coverage = |dir: &str| {
        checkout
            .command(BIN)
            .current_dir(checkout.path("career-ops"))
            .env("CAREERBREW_NATIVE_REPO", repo())
            .args(["ops", "coverage", &format!("--checkout={dir}")])
            .output()
            .unwrap()
    };
    let tilde = coverage("~/../career-ops");
    assert_eq!(tilde.status.code(), Some(1), "{tilde:?}");
    assert_eq!(String::from_utf8_lossy(&tilde.stdout), out);
    // `Path` drops a leading `./`, so Python expands this `~` too.
    let dotted = coverage("./~/../career-ops");
    assert_eq!(String::from_utf8_lossy(&dotted.stdout), out, "{dotted:?}");
    let empty = coverage("");
    assert!(
        !String::from_utf8_lossy(&empty.stdout).contains("planted"),
        "{empty:?}"
    );
    assert_ne!(empty.status.code(), Some(64), "{empty:?}");
    assert!(!checkout.path("home/interpreter-calls").exists());
}

/// A company plugin whose term overlaps a term of the same length (#2267
/// review): the scan still runs, finds both, and prints no part of either.
#[test]
fn overlapping_plugin_terms_are_scanned_and_redacted() {
    let checkout = Checkout::new();
    checkout.write("data/sensitive-terms.txt", "zqxabc\n");
    checkout.write(
        "data/plugins.lock.json",
        r#"{"plugins": {"demo": {"origin": "plugin:demo"}}}"#,
    );
    checkout.write(
        "data/plugins/demo/careerbrew-plugin.yaml",
        "name: demo\nversion: '1'\nsensitive_terms: terms.txt\n",
    );
    checkout.write("data/plugins/demo/terms.txt", "abcqzv\n");
    // The name holds both terms; the scan prints it for the leak inside.
    checkout.write("repo/zqxabcqzv.md", "zqxabc\n");
    checkout.write("repo/notes.md", "zqxabc\nabcqzv\n");
    checkout.git(&["add", "zqxabcqzv.md"]);
    let done = checkout.scan(&[]);
    assert_eq!(done.status.code(), Some(1), "{done:?}");
    let out = String::from_utf8_lossy(&done.stdout);
    assert!(out.contains("LEAK  notes.md:1: t-"), "{out}");
    assert!(out.contains("LEAK  notes.md:2: t-"), "{out}");
    assert!(out.contains("LEAK  [REDACTED].md:1: t-"), "{out}");
    assert!(!out.contains("zqx") && !out.contains("qzv"), "{out}");
    assert!(!checkout.path("home/interpreter-calls").exists());
}
