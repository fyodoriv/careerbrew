//! The one Rust reader for private terms (#1290). The expected list and
//! redacted texts are recorded from `privacy.sensitive_terms()` and
//! `privacy.redact` over the same made-up home. Every term is made up.
mod common;
// This suite records a library answer, so it uses only the record file.
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use careerbrew_setup::redaction::{installed, sensitive_terms, terms_or_reason};
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

/// Separators between letters and look-alike letters.
const TEXTS: &[&str] = &[
    "Q.u.i.l.l.f.e.a.t.h.e.r left",
    "quill-feather left",
    "Qu1llfeather left",
    "Quill\u{200b}feather left",
    "\u{ff31}uill\u{ff46}eather left",
    "Brind lemoss left",
];

const PYTHON: &str = r#"
import json, sys
from careerbrew import privacy
terms = privacy.sensitive_terms()
print(json.dumps({"terms": sorted(terms), "shown": [privacy.redact(t) for t in sys.argv[1:]]}))
"#;

/// What Python answers for `root`: recorded once, replayed after.
fn python(root: &Path) -> Value {
    let key = root.join("absent");
    let mut cmd = Command::new(common::repo().join(".venv/bin/python"));
    cmd.args(["-c", PYTHON])
        .args(TEXTS)
        .current_dir(common::repo())
        .env_clear()
        .env("HOME", root)
        .env("CAREERBREW_HOME", root)
        .env("CAREERBREW_KEY_FILE", &key)
        .env("CAREERBREW_ENCRYPT", "off")
        .env("CAREERBREW_EVENTS", "off");
    let env: Vec<_> = cmd
        .get_envs()
        .map(|(name, value)| {
            (
                name.to_str().unwrap(),
                value
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .replace(root.to_str().unwrap(), "<home>"),
            )
        })
        .collect();
    let files = oracle::snapshot(root, &key, str::to_owned, |_, text| text);
    oracle::answer("reader", json!([PYTHON, TEXTS, env, files]), || {
        let done = cmd.output().unwrap();
        assert!(done.status.success(), "{done:?}");
        serde_json::from_slice(&done.stdout).unwrap()
    })
}

fn plugin(root: &Path, name: &str, term: &str) {
    let dir = root.join("plugins").join(name);
    fs::create_dir_all(&dir).unwrap();
    let manifest = format!("name: {name}\nversion: '1'\nsensitive_terms: terms.txt\n");
    fs::write(dir.join("careerbrew-plugin.yaml"), manifest).unwrap();
    fs::write(dir.join("terms.txt"), format!("{term}\n")).unwrap();
}

/// The LinkedIn block: it must stop before its model step and write nothing.
fn linkedin_stops() -> String {
    let stopped = careerbrew_career::linkedin::compose("", 3, None, &mut |_| {
        panic!("no text may leave without the terms")
    });
    match stopped {
        Ok(_) => panic!("no block without the terms"),
        Err(error) => error.message,
    }
}

#[test]
fn the_reader_answers_as_python_does_or_stops() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // One test reads the environment in this binary.
    std::env::set_var("CAREERBREW_HOME", root);
    std::env::set_var("CAREERBREW_KEY_FILE", root.join("absent"));
    std::env::set_var("CAREERBREW_ENCRYPT", "off");

    // Line breaks other than `\n`.
    let list = "# note\r\nQuillfeather\rBrindlemoss\u{c}Marrowgate\u{2028}Thistlewick\nab\n";
    fs::write(root.join("sensitive-terms.txt"), list).unwrap();
    // A map-shaped `sensitive`: its text keys are terms.
    let profile = "name: Orla Vantrell\nsensitive:\n  Hollowmere: client\n  Fennimore: null\n  ab: short\n  12345: number\n";
    fs::write(root.join("profile.yaml"), profile).unwrap();
    // Two plugins, each with its own terms file.
    plugin(root, "demo", "Cinderholt");
    plugin(root, "extra", "Ravenscar");
    let lock = json!({"plugins": {
        "demo": {"origin": "plugin:demo", "local_path": "/made/up/demo", "exec_allowed": true},
        "extra": {"origin": "plugin:extra"},
    }})
    .to_string();
    fs::write(root.join("plugins.lock.json"), &lock).unwrap();

    let want = python(root);
    let mut terms = terms_or_reason(root).unwrap();
    let shown: Vec<String> = TEXTS
        .iter()
        .map(|text| careerbrew_policy::redact(text, &terms))
        .collect();
    assert_eq!(json!(shown), want["shown"]);
    terms.sort();
    // Intentional difference (#3253): the two-character word `ab` counts too.
    assert!(terms.iter().any(|term| term == "ab"), "{terms:?}");
    terms.retain(|term| term != "ab");
    assert_eq!(json!(terms), want["terms"]);

    // A terms file that is gone: no list, and both repair commands.
    fs::remove_file(root.join("plugins/demo/terms.txt")).unwrap();
    assert_eq!(sensitive_terms(root, &installed().unwrap()), None);
    let reason = terms_or_reason(root).unwrap_err();
    assert!(
        reason.contains("`careerbrew plugin add /made/up/demo --allow-exec`"),
        "{reason}"
    );
    assert!(
        reason.contains("`careerbrew plugin remove demo`"),
        "{reason}"
    );
    assert_eq!(linkedin_stops(), reason);
    fs::write(root.join("plugins/demo/terms.txt"), "Cinderholt\n").unwrap();

    // A damaged plugin lock: an error, never a shorter list.
    fs::write(root.join("plugins.lock.json"), r#"{"plugins": []}"#).unwrap();
    assert!(named(root, "plugins.lock.json").contains("careerbrew data edit"));
    assert!(linkedin_stops().contains("plugins.lock.json"));
    assert!(!root.join("work").exists(), "nothing is written");
    fs::write(root.join("plugins.lock.json"), &lock).unwrap();

    // Each other input that fails is named.
    let terms = root.join("plugins/demo/terms.txt");
    fs::remove_file(&terms).unwrap();
    fs::create_dir(&terms).unwrap();
    named(root, "the terms file of plugin demo");
    fs::remove_dir(&terms).unwrap();
    fs::write(&terms, "Cinderholt\n").unwrap();
    fs::write(root.join("profile.yaml"), "- Quillfeather\n").unwrap();
    named(root, "profile.yaml");
    fs::write(root.join("profile.yaml"), profile).unwrap();
    fs::remove_file(root.join("sensitive-terms.txt")).unwrap();
    fs::create_dir(root.join("sensitive-terms.txt")).unwrap();
    named(root, "sensitive-terms.txt");
    fs::remove_dir(root.join("sensitive-terms.txt")).unwrap();
    // The plugins come from `CAREERBREW_HOME`, so another root is refused.
    named(&root.join("other"), "CAREERBREW_HOME");

    // An encrypted home whose key is missing.
    std::env::set_var("CAREERBREW_ENCRYPT", "on");
    fs::write(root.join("sensitive-terms.txt"), "CBV1\nsealed\n").unwrap();
    assert_eq!(
        sensitive_terms(root, &installed().unwrap_or_default()),
        None
    );
    named(root, "sensitive-terms.txt is sealed");
    assert!(!root.join("absent").exists(), "a read creates no key");
}

/// The reason names the input and holds no term.
fn named(root: &Path, input: &str) -> String {
    let reason = terms_or_reason(root).unwrap_err();
    assert!(reason.contains(input), "{input}: {reason}");
    for term in ["Quillfeather", "Cinderholt", "Ravenscar", "Hollowmere"] {
        assert!(!reason.contains(term), "{reason}");
    }
    reason
}

fn sources(dir: &Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() && name != "target" && name != "tests" {
            sources(&path, found);
        } else if name.ends_with(".rs") {
            found.push(path);
        }
    }
}

/// The names of the reader's inputs, in the order of the counts below.
const INPUTS: [&str; 5] = [
    "\"sensitive-terms.txt\"",
    "\"sensitive_terms\"",
    "\"sensitive\"",
    "\"plugins.lock.json\"",
    "\"profile.yaml\"",
];

/// How often each file outside the reader may name each input, and why.
const ALLOWED: &[(&str, [usize; 5], &str)] = &[
    (
        "crates/setup/src/scan.rs",
        [1, 0, 0, 1, 1],
        "asks whether any input exists",
    ),
    (
        "crates/cbcli/src/steps/machine_facts.rs",
        [0, 0, 0, 0, 2],
        "machine checks on the profile",
    ),
    (
        "crates/cbcli/src/steps/mod.rs",
        [0, 0, 0, 3, 0],
        "declares the plugin lock path and checks its presence",
    ),
    (
        "crates/career/src/profession.rs",
        [0, 0, 0, 0, 1],
        "reads the profile skills for the profession page",
    ),
    (
        "crates/career/src/strategy.rs",
        [0, 0, 0, 1, 0],
        "refuses a team plugin",
    ),
    (
        "crates/cbcli/src/steps/plugin_install.rs",
        [0, 1, 0, 2, 0],
        "installs a plugin",
    ),
    (
        "crates/cbcli/src/steps/rust06.rs",
        [0, 0, 0, 1, 0],
        "backup and sync file list",
    ),
    (
        "crates/cbcli/src/steps/rust05.rs",
        [0, 0, 0, 1, 0],
        "asks whether a plugin is installed before it names a broken one",
    ),
    (
        "crates/cbcli/src/steps/rust07.rs",
        [3, 1, 1, 4, 4],
        "init and refresh preconditions, including the raw single-plugin lock entry",
    ),
    (
        "crates/cbcli/src/steps/rust13.rs",
        [0, 0, 0, 1, 0],
        "refuses a home with plugins",
    ),
    (
        "crates/cbcli/src/steps/rust14.rs",
        [0, 0, 0, 4, 1],
        "input preconditions",
    ),
    (
        "crates/cbcli/src/steps/rust15.rs",
        [2, 0, 0, 2, 2],
        "name the files a plan home may hold and the files a day command reads",
    ),
    (
        "crates/cbcli/src/steps/rust15_day_end.rs",
        [0, 0, 0, 1, 0],
        "allow the lock path and plugin files when checking the day-end home",
    ),
    (
        "crates/cbcli/src/steps/rust16.rs",
        [2, 0, 0, 1, 2],
        "list of known data files, and the lock file name",
    ),
    (
        "crates/cbcli/src/steps/rust18.rs",
        [0, 0, 0, 0, 1],
        "asks whether the key can open the profile, and reads no term",
    ),
    (
        "crates/cbcli/src/steps/rust20.rs",
        [0, 0, 0, 1, 1],
        "import preconditions",
    ),
    (
        "crates/cbcli/src/steps/rust20_import.rs",
        [1, 0, 0, 0, 3],
        "appends imported terms",
    ),
    (
        "crates/cbcli/src/steps/rust24.rs",
        [0, 0, 0, 0, 1],
        "reads the name for public cards",
    ),
    (
        "crates/cbcli/src/steps/rust28a_start.rs",
        [1, 0, 0, 0, 2],
        "asks whether the owner edited the example profile or term list",
    ),
    (
        "crates/cbcli/src/steps/rust28absorb.rs",
        [0, 0, 0, 1, 0],
        "refuses a home with plugins",
    ),
    (
        "crates/cbcli/src/steps/rust28b.rs",
        [0, 0, 0, 1, 0],
        "refuses a home with plugins",
    ),
    (
        "crates/cbcli/src/steps/rust28b2.rs",
        [0, 0, 0, 1, 0],
        "refuses a home with plugins",
    ),
    (
        "crates/cbcli/src/steps/rust28b2_collect.rs",
        [1, 0, 0, 0, 1],
        "refuses odd text",
    ),
    (
        "crates/cbcli/src/steps/rust28b_newuser.rs",
        [0, 0, 0, 0, 1],
        "writes a new profile",
    ),
    (
        "crates/cbcli/src/steps/rust28c.rs",
        [1, 0, 0, 5, 1],
        "list of redaction inputs",
    ),
    (
        "crates/cbcli/src/steps/rust28c_plugin.rs",
        [2, 1, 0, 1, 0],
        "check the terms-only manifest and read the raw lock to preserve large integers",
    ),
    (
        "crates/cbcli/src/steps/rust28m_linkedin.rs",
        [1, 0, 0, 0, 0],
        "names the file for rejected terms",
    ),
    (
        "crates/cbcli/src/steps/unowned.rs",
        [1, 0, 0, 1, 3],
        "list of known data files, and the lock file name in the review home check",
    ),
    (
        "crates/day/src/bin/pm-sent-coverage.rs",
        [0, 0, 0, 1, 0],
        "coverage fixture",
    ),
    (
        "crates/day/src/meetings.rs",
        [0, 0, 0, 1, 0],
        "compares the bytes of the calendar inputs before and after a slow read (#2763)",
    ),
    (
        "crates/policy/src/allow.rs",
        [0, 0, 1, 0, 0],
        "filters supplied vector values",
    ),
    (
        "crates/setup/src/cli.rs",
        [0, 0, 0, 0, 1],
        "setup component input",
    ),
    (
        "crates/setup/src/machine.rs",
        [0, 0, 0, 0, 1],
        "machine checks on the profile",
    ),
    (
        "crates/setup/src/plugins.rs",
        [0, 2, 0, 2, 0],
        "loads and validates plugins",
    ),
    (
        "crates/setup/src/team_settings.rs",
        [0, 0, 0, 1, 0],
        "reads plugin team settings",
    ),
    (
        "crates/tutor/src/notion.rs",
        [2, 0, 0, 0, 5],
        "appends imported terms and profile skills",
    ),
    (
        "crates/tutor/src/public.rs",
        [0, 0, 0, 0, 1],
        "adds the name and employer",
    ),
    (
        "crates/vault/src/backup.rs",
        [0, 0, 0, 0, 1],
        "backup file list",
    ),
    (
        "crates/vault/src/store.rs",
        [2, 0, 0, 0, 0],
        "seals the file",
    ),
    (
        "crates/vault/src/synthetic_transfer.rs",
        [0, 0, 0, 1, 5],
        "transfer fixtures",
    ),
    (
        "crates/vault/src/transfer.rs",
        [0, 0, 0, 1, 0],
        "transfer file list",
    ),
    (
        "crates/web/src/acts.rs",
        [0, 0, 0, 1, 0],
        "refuses a home with plugins",
    ),
    (
        "crates/web/src/day_views.rs",
        [0, 0, 0, 2, 0],
        "refuses a home with plugins",
    ),
    (
        "crates/web/src/goals_act.rs",
        [0, 0, 0, 1, 0],
        "refuses queue changes in a home with plugins",
    ),
    (
        "crates/web/src/jobs_views.rs",
        [0, 0, 0, 1, 0],
        "refuses a home with plugins",
    ),
    (
        "crates/web/src/pm_send.rs",
        [0, 0, 0, 1, 0],
        "refuses a home with plugins",
    ),
    (
        "crates/cbcli/src/steps/data_edit.rs",
        [0, 0, 0, 0, 1],
        "takes the profile's write lock when that file is edited; reads no term",
    ),
    (
        "crates/cbcli/src/steps/watch_damage.rs",
        [1, 0, 0, 0, 1],
        "lists the files a refused watch turn checks for damage",
    ),
    (
        "crates/cbcli/src/steps/watch_loop.rs",
        [1, 0, 0, 0, 1],
        "its unit test writes made-up term files and reads them with say_terms",
    ),
    (
        "crates/cbcli/src/steps/work_brief.rs",
        [0, 0, 0, 1, 1],
        "names the damaged file after a failed day plan",
    ),
    (
        "crates/web/src/profession/cli.rs",
        [0, 0, 0, 0, 1],
        "checks the shape of the profile skills before the native command answers",
    ),
    (
        "crates/web/src/profession/mod.rs",
        [0, 0, 0, 0, 1],
        "reads the profile for the profession page's own inputs",
    ),
    (
        "crates/web/src/version.rs",
        [0, 0, 0, 4, 0],
        "watches plugin lock metadata in three places and writes a test fixture",
    ),
    (
        "crates/web/src/views.rs",
        [0, 0, 0, 2, 0],
        "refuses a home with plugins",
    ),
    (
        "crates/web/src/watch_input.rs",
        [0, 0, 0, 2, 0],
        "checks the plugin list, then asks whether a plugin is installed",
    ),
    (
        "crates/web/src/work_views.rs",
        [0, 0, 0, 2, 0],
        "refuses a home with plugins",
    ),
    (
        "crates/workexec/src/gate.rs",
        [0, 0, 0, 1, 0],
        "gate checks the plugin lock",
    ),
    (
        "xtask/src/bin/release-tree/words.rs",
        [0, 0, 0, 0, 1],
        "asks the CLI whether the data folder has a profile",
    ),
    (
        "crates/cbcli/tests/rows_issue_373.rs",
        [0, 0, 0, 0, 1],
        "writes a made-up profile level into a test home",
    ),
    (
        "crates/cbcli/tests/step_map_b.rs",
        [3, 0, 0, 1, 9],
        "writes a made-up profile, term list and plugin lock into test homes",
    ),
];

/// Fixture writers: they make the inputs and read no term list.
const SYNTHETIC: &[&str] = &[
    "crates/career/src/synthetic.rs",
    "crates/day/src/synthetic.rs",
    "crates/feed/src/synthetic.rs",
    "crates/learn/src/synthetic.rs",
    "crates/live/src/synthetic.rs",
    "crates/reports/src/synthetic.rs",
    "crates/sessions/src/synthetic.rs",
    "crates/setup/src/synthetic.rs",
    "crates/tutor/src/synthetic.rs",
    "crates/vault/src/synthetic.rs",
    "crates/voice/src/synthetic.rs",
    "crates/workday/src/synthetic.rs",
    "crates/workexec/src/synthetic.rs",
];

/// What one source file does that only the reader may do.
fn second_reader(path: &str, text: &str) -> Vec<String> {
    if path == "crates/setup/src/redaction.rs" || SYNTHETIC.contains(&path) {
        return Vec::new();
    }
    let mut bad = Vec::new();
    if text.contains("fn sensitive_terms(") {
        bad.push(format!("{path}: a second reader"));
    }
    let allowed = ALLOWED
        .iter()
        .find(|(name, _, _)| *name == path)
        .map_or([0; 5], |(_, counts, _)| *counts);
    for (input, allowed) in INPUTS.iter().zip(allowed) {
        let mut found = text.matches(input).count();
        if *input == "\"plugins.lock.json\"" {
            found += text.matches("PLUGIN_LOCK").count();
        }
        if found > allowed {
            bad.push(format!("{path}: {input} {found} times, {allowed} allowed"));
        }
    }
    bad
}

/// A second reader has to name one of the reader's inputs, whatever its
/// function is called.
#[test]
fn no_second_reader_appears() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    sources(&repo.join("crates"), &mut files);
    sources(&repo.join("xtask/src"), &mut files);
    assert!(files.len() > 100, "the walk found the sources");
    let mut bad = Vec::new();
    for path in files {
        let name = path.strip_prefix(&repo).unwrap().to_str().unwrap();
        bad.extend(second_reader(name, &fs::read_to_string(&path).unwrap()));
    }
    assert!(
        bad.is_empty(),
        "read terms with careerbrew_setup::redaction, or add a reason: {bad:#?}"
    );
}

/// One planted reader for each rule.
#[test]
fn a_planted_reader_is_found() {
    let new = "crates/demo/src/lib.rs";
    for input in INPUTS {
        let planted = format!("read(root.join({input}))");
        assert_eq!(second_reader(new, &planted).len(), 1, "{input}");
    }
    assert_eq!(second_reader(new, "fn sensitive_terms() {}").len(), 1);
    let by_constant = "read(root.join(super::PLUGIN_LOCK))";
    assert_eq!(second_reader(new, by_constant).len(), 1);
    let scaffold = "crates/cbcli/src/steps/rust28c_plugin.rs";
    assert!(second_reader(scaffold, by_constant).is_empty());
    assert_eq!(second_reader(scaffold, &by_constant.repeat(2)).len(), 1);
    let watcher = "crates/web/src/version.rs";
    assert!(second_reader(watcher, &by_constant.repeat(4)).is_empty());
    assert_eq!(second_reader(watcher, &by_constant.repeat(5)).len(), 1);
    // A second use in a file that may name the input once.
    let once = "profile.get(\"sensitive\")";
    let allow = "crates/policy/src/allow.rs";
    assert!(second_reader(allow, once).is_empty());
    assert_eq!(second_reader(allow, &once.repeat(2)).len(), 1);
    // A `synthetic.rs` that is not on the list.
    let planted = "read(\"sensitive-terms.txt\")";
    assert_eq!(
        second_reader("crates/demo/src/synthetic.rs", planted).len(),
        1
    );
    assert!(second_reader(SYNTHETIC[0], planted).is_empty());
}
