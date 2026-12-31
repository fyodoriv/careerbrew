//! The leak check's own program, `careerbrew-scan`, answers as
//! `careerbrew-native` does (#3179): one synthetic encrypted home with a term
//! from each source, read by both. Every value is made up.
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const NATIVE: &str = env!("CARGO_BIN_EXE_careerbrew-native");
/// The exit code that hands a scan to the whole program.
const FULL: i32 = 75;
/// One line each: the terms file, the profile's name, employer, email and
/// `sensitive` list, and a company plugin's terms file.
const LINES: [&str; 6] = [
    "zqxlistedterm",
    "Zqxname Profileson",
    "Zqxemployerco",
    "zqxmail@example.test",
    "zqxsecretcode",
    "zqxplugterm",
];

/// The small program, built here: `cargo test -p careerbrew-cli` builds no
/// program of another crate.
fn scanner() -> PathBuf {
    let built = Command::new(env!("CARGO"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["build", "--quiet", "--locked", "--message-format=json"])
        .args(["-p", "careerbrew-setup", "--bin", "careerbrew-scan"])
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    String::from_utf8_lossy(&built.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .find_map(|line| line["executable"].as_str().map(PathBuf::from))
        .expect("cargo names the program")
}

struct Home(tempfile::TempDir);

impl Home {
    fn new() -> Self {
        let home = Self(tempfile::tempdir().unwrap());
        let [listed, name, employer, email, secret, plugin] = LINES;
        home.write("data/sensitive-terms.txt", &format!("{listed}\n"));
        home.write(
            "data/profile.yaml",
            &format!(
                "name: {name}\nemployer: {employer}\nemail: {email}\nsensitive:\n  - {secret}\n"
            ),
        );
        home.write(
            "data/plugins.lock.json",
            r#"{"plugins": {"demo": {"origin": "plugin:demo"}}}"#,
        );
        home.write(
            "data/plugins/demo/careerbrew-plugin.yaml",
            "name: demo\nversion: '1'\nsensitive_terms: terms.txt\n",
        );
        home.write("data/plugins/demo/terms.txt", &format!("{plugin}\n"));
        for draft in DRAFTS {
            home.write(draft, &(LINES.join("\n") + "\n"));
        }
        home.write("clean.md", "an ordinary line\n");
        home.write("repo/notes.md", &(LINES.join("\n") + "\n"));
        let git = |args: &[&str]| {
            let done = home.command("git").args(args).output().unwrap();
            assert!(done.status.success(), "{args:?}: {done:?}");
        };
        git(&["init", "-q"]);
        git(&["add", "notes.md"]);
        let sealed = home.run(NATIVE, &["data", "encrypt"]);
        assert!(sealed.status.success(), "{sealed:?}");
        let profile = fs::read(home.path("data/profile.yaml")).unwrap();
        assert!(!String::from_utf8_lossy(&profile).contains(name));
        home
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.0.path().join(rel)
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.path(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(self.path("repo"))
            .env_clear()
            .env("HOME", self.0.path())
            .env("PATH", "/usr/bin:/bin")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(self.path("data")),
            )
            .env("CAREERBREW_KEY_FILE", self.path("synthetic.key"))
            .env("CAREERBREW_NATIVE_REPO", self.path("repo"))
            .env("CAREERBREW_LLM", "off")
            .env("DO_NOT_TRACK", "1")
            .env("TZ", "UTC");
        command
    }

    fn run(&self, program: impl AsRef<std::ffi::OsStr>, args: &[&str]) -> Output {
        self.command(program).args(args).output().unwrap()
    }

    /// The number of event rows, and the last one without its time and length.
    fn event(&self) -> (usize, serde_json::Value) {
        let rows = fs::read_to_string(self.path("data/logs/events.jsonl")).unwrap();
        let mut row: serde_json::Value =
            serde_json::from_str(rows.lines().last().unwrap()).unwrap();
        let fields = row.as_object_mut().unwrap();
        fields.remove("ts");
        fields.remove("ms");
        (rows.lines().count(), row)
    }

    /// Both programs give one answer.
    fn same(&self, scanner: &PathBuf, args: &[&str], code: i32) -> String {
        let args = [&["privacy", "scan"], args].concat();
        let whole = self.run(NATIVE, &args);
        let (count, row) = self.event();
        let small = self.run(scanner, &args);
        assert_eq!(whole.status.code(), Some(code), "{args:?}: {whole:?}");
        assert_eq!(small.status.code(), Some(code), "{args:?}: {small:?}");
        let out = String::from_utf8_lossy(&small.stdout).into_owned();
        assert_eq!(out, String::from_utf8_lossy(&whole.stdout), "{args:?}");
        assert_eq!(small.stderr, whole.stderr, "{args:?}");
        // A new row, the same as the whole program's.
        assert_eq!(self.event(), (count + 1, row), "{args:?}");
        out
    }

    /// The small program prints nothing and hands over; the whole one fails.
    fn handed_over(&self, scanner: &PathBuf, args: &[&str]) {
        let args = [&["privacy", "scan"], args].concat();
        let small = self.run(scanner, &args);
        assert_eq!(small.status.code(), Some(FULL), "{args:?}: {small:?}");
        assert!(
            small.stdout.is_empty() && small.stderr.is_empty(),
            "{small:?}"
        );
    }
}

const DRAFTS: [&str; 2] = ["neutral/draft.md", "zqx-folder/draft.md"];

/// Each finding prints the path once. Check everything after it, including
/// any second copy of the path, plus the full summary and hint.
fn hides_terms(out: &str, path: &str) -> bool {
    let prefix = format!("LEAK  {path}:");
    out.lines().all(|row| {
        let message = if row.starts_with("LEAK  ") {
            row.strip_prefix(&prefix).expect("unexpected finding path")
        } else {
            row
        };
        !message.to_lowercase().contains("zqx")
    })
}

#[test]
fn a_term_in_the_message_is_always_detected() {
    for path in DRAFTS {
        let row = format!("LEAK  {path}:1: ");
        assert!(hides_terms(&row, path));
        for term in LINES {
            assert!(!hides_terms(&format!("{row}{term}"), path));
        }
        assert!(!hides_terms(&format!("{row}{}", DRAFTS[1]), path));
    }
}

#[test]
fn both_programs_give_one_answer_on_one_home() {
    let scanner = scanner();
    let home = Home::new();
    let [draft, collision] = DRAFTS.map(|path| home.path(path).display().to_string());
    let clean = home.path("clean.md").display().to_string();
    let repo = home.path("repo").display().to_string();
    for (args, name) in [
        (vec!["--file", draft.as_str()], draft.as_str()),
        (vec!["--file", collision.as_str()], collision.as_str()),
        (vec!["--repo", repo.as_str()], "notes.md"),
        (vec!["--staged"], "notes.md"),
    ] {
        let out = home.same(&scanner, &args, 1);
        assert!(hides_terms(&out, name), "a term is printed for {args:?}");
        for line in 1..=LINES.len() {
            let prefix = format!("LEAK  {name}:{line}: ");
            assert!(
                out.lines().any(|row| row.starts_with(&prefix)),
                "{args:?}: {out}"
            );
        }
    }
    let out = home.same(&scanner, &["--file", &clean], 0);
    assert!(hides_terms(&out, &clean));
    assert!(out.contains("0 finding(s)"), "{out}");
    assert_eq!(
        home.run(&scanner, &["--version"]).stdout,
        home.run(NATIVE, &["--version"]).stdout
    );
}

#[test]
fn a_scan_that_cannot_finish_is_handed_over_and_fails() {
    let scanner = scanner();
    let home = Home::new();
    for args in [&["--help"][..], &["--bogus"], &["--file"]] {
        home.handed_over(&scanner, args);
    }
    let missing = home.path("absent.md").display().to_string();
    home.handed_over(&scanner, &["--file", &missing]);
    // The whole program alone prints a matched text, so it starts no scan
    // that the small one has partly printed.
    let draft = home.path(DRAFTS[0]).display().to_string();
    home.handed_over(&scanner, &["--show"]);
    home.handed_over(&scanner, &["--show", "--file", &draft]);
    let whole = home.run(NATIVE, &["privacy", "scan", "--file", &missing]);
    assert!(!whole.status.success(), "{whole:?}");
    // A source of terms that cannot be read is never an empty list of terms.
    fs::remove_file(home.path("data/plugins/demo/terms.txt")).unwrap();
    home.handed_over(&scanner, &[]);
    let whole = home.run(NATIVE, &["privacy", "scan"]);
    assert!(!whole.status.success(), "{whole:?}");
}
