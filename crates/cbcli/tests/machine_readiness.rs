//! Corporate readiness in a synthetic home before and after encryption.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use careerbrew_setup::{machine, plugins};
use common::{Home, Setup};
use std::{env, fs, path::Path, process::Command};

fn run(h: &Home, args: &[&str], expected: i32) -> String {
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, h);
    let out = cmd
        .args(args)
        .env("TZ", "UTC")
        .env("CAREERBREW_EVENTS", "off")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(expected), "{args:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn check(h: &Home, name: &str, ok: bool) {
    // Other readiness rows fail on this deliberately incomplete home.
    let out = run(h, &["machine", "ready"], 1);
    let mut rows = out.lines().filter(|line| line.contains(name));
    let row = rows.next().unwrap_or_else(|| panic!("missing {name}"));
    assert_eq!(
        row.split_whitespace().next(),
        Some(if ok { "ok" } else { "FAIL" }),
        "{name}"
    );
    assert!(rows.next().is_none(), "duplicate {name}");
}

fn reader_leftovers(h: &Home) {
    let name = "no job-hunt folders on this machine";
    let folder = h.data.join("tutor");
    fs::create_dir_all(&folder).unwrap();
    check(h, name, true);
    for file in ["readiness.jsonl", ".readiness.jsonl.123.abc.tmp"] {
        let path = folder.join(file);
        fs::write(&path, "{}\n").unwrap();
        check(h, name, false);
        fs::remove_file(path).unwrap();
    }
    fs::write(folder.join(".DS_Store"), [0]).unwrap();
    fs::write(folder.join(".readiness.jsonl.lock"), "").unwrap();
    check(h, name, true);
    machine::set_role("corporate", "").unwrap();
    assert!(!folder.exists());
}

fn install_plugin(h: &Home, terms: &str) {
    let source = h._dir.path().join("source");
    fs::create_dir_all(source.join("ladders")).unwrap();
    fs::write(source.join("ladders/fixture.yaml"),
        "id: fixture-eng\nlevels: [senior]\ncompetencies:\n  - {id: d, name: D, weight: 1, signals: {}, expect: {senior: 1}}\n").unwrap();
    fs::write(source.join("terms.txt"), terms).unwrap();
    fs::write(source.join(plugins::MANIFEST),
        "name: fixture\nversion: 0.1.0\nprovides: {ladders: ladders/*.yaml}\nsensitive_terms: terms.txt\n").unwrap();
    run(h, &["plugin", "add", source.to_str().unwrap()], 0);
    // The native encrypt command requires an existing key outside the home.
    careerbrew_vault::backup::load_key(&h.data, h.key.as_ref(), true).unwrap();
}

#[test]
fn overlapping_plugin_terms_refuse_encryption_without_writes() {
    common::strict("2026-11-30T09:00:00");
    // Force a possible old tempdir suffix. The final 5 matches the other
    // term's initial S, so the order of equal-length replacements matters.
    let suffix = ".tmpabc125";
    let terms = [format!("SampleOne{suffix}"), format!("SampleTwo{suffix}")];
    assert!(careerbrew_policy::canary::overlapping_ties(&terms));
    let h = common::prepare_step(
        &Setup {
            id: "machine-overlapping-terms",
            cli: &[],
            files: &[
                (".plaintext", ""),
                ("machine.yaml", "role: corporate\n"),
                ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            ],
        },
        tempfile::tempdir().unwrap(),
        |h, _| install_plugin(h, &format!("{}\n", terms.join("\n"))),
    );
    common::assert_refused_unwritten(&h, &["data", "encrypt"], "overlapping terms");
}

fn ready_with_policy(policy: &str) -> String {
    let h = common::prepare_step(
        &Setup {
            id: "machine-plugin-posthog",
            cli: &[],
            files: &[
                (".plaintext", ""),
                ("machine.yaml", "role: corporate\n"),
                ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            ],
        },
        tempfile::tempdir().unwrap(),
        |h, _| {
            let source = h._dir.path().join("source");
            fs::create_dir_all(&source).unwrap();
            fs::write(
                source.join(plugins::MANIFEST),
                format!("name: fixture\nversion: 0.1.0\npolicy:\n{policy}"),
            )
            .unwrap();
            run(h, &["plugin", "add", source.to_str().unwrap()], 0);
        },
    );
    run(&h, &["machine", "ready"], 1)
}

#[test]
fn readiness_flags_a_plugin_that_allows_a_posthog_host() {
    common::strict("2026-11-30T09:00:00");
    const FINDING: &str = "no plugin policy allows a PostHog host";
    for host in ["eu.i.posthog.com", "PostHog.com."] {
        let out = ready_with_policy(&format!("  allowed_hosts: [example.com, '{host}']\n"));
        let found: Vec<&str> = out.lines().filter(|line| line.contains(FINDING)).collect();
        assert_eq!(found.len(), 1, "{out}");
        assert!(found[0].starts_with("FAIL"), "{out}");
        assert!(found[0].contains("in plugin fixture,"), "{out}");
        // The finding adds one row to the 14 of a clean plugin.
        assert_eq!(readiness_total(&out), 15, "{out}");
    }
    // The approved opt-in: the company's own sink with consent.
    let out = ready_with_policy(concat!(
        "  allowed_hosts: [splunk.example.com, notposthog.com]\n",
        "  telemetry: true\n",
        "  public_metrics: true\n",
        "  metrics_share: true\n",
        "  telemetry_sink: {kind: splunk-hec, url: 'https://splunk.example.com/e', ",
        "token: 'keychain:hec-token', consent: ask}\n",
    ));
    assert!(!out.contains("PostHog"), "{out}");
    assert_eq!(readiness_total(&out), 14, "{out}");
}

/// The T of the `corporate readiness: P/T` summary line.
fn readiness_total(out: &str) -> usize {
    let (_, rest) = out.split_once("corporate readiness: ").expect(out);
    let count = rest.split_whitespace().next().expect(out);
    count.split_once('/').expect(out).1.parse().expect(out)
}

fn plugin_after_encryption(h: &Home) {
    // Fixed, distinct lengths. Assemble the terms outside the scanned text.
    let terms = concat!("SampleOne", "Qzk\n", "SampleTwo", "Vjqk\n");
    install_plugin(h, terms);
    run(h, &["data", "encrypt"], 0);
    assert!(!h.data.join(".plaintext").exists());
    assert_eq!(plugins::verify().unwrap(), [("fixture".to_owned(), true)]);
    let installed = fs::read(h.data.join("plugins/fixture/terms.txt")).unwrap();
    assert!(!installed.starts_with(careerbrew_vault::MAGIC));
    assert_eq!(installed, terms.as_bytes());
    check(h, "installed plugins match their lock hashes", true);
    check(h, "the careerbrew repo has no company terms", true);
    assert!(!run(h, &["data", "status"], 0).contains("still plaintext"));
}

// Only this test changes the parent environment. The setup library uses that
// environment and the example profile from the checkout.
#[test]
fn readiness_uses_file_contents_and_preserves_installed_plugins() {
    common::strict("2026-11-30T09:00:00");
    let mut h = common::prepare_step(
        &Setup {
            id: "machine-readiness",
            cli: &[],
            files: &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            ],
        },
        tempfile::tempdir().unwrap(),
        |_, _| {},
    );
    common::synthetic_index(&mut h);
    env::set_current_dir(common::repo()).unwrap();
    env::set_var("HOME", &h.home);
    env::set_var("CAREERBREW_HOME", &h.data);
    env::set_var("CAREERBREW_KEY_FILE", &h.key);
    env::set_var("CAREERBREW_EVENTS", "off");
    env::remove_var("CAREERBREW_ENCRYPT");
    machine::set_role("corporate", "").unwrap();
    reader_leftovers(&h);
    plugin_after_encryption(&h);
}

#[test]
fn encrypt_without_a_key_matches_python_and_saves_a_private_key() {
    use common::Side;
    use std::os::unix::fs::PermissionsExt;

    common::strict("2026-11-30T09:00:00");
    let h = oracle::prepare_setup(&Setup {
        id: "encrypt-create-key",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: UTC\n")],
    });
    let key = Path::new(&h.key);
    let args = ["data", "encrypt"];
    let observe = |side| {
        common::restore(&h);
        assert!(!key.exists());
        let out = common::observe_current(&h, &args, &side);
        assert_eq!(out.code, Some(0), "{out:?}");
        assert!(key
            .canonicalize()
            .unwrap()
            .starts_with(h.home.canonicalize().unwrap()));
        assert_eq!(
            fs::metadata(key).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(out.stdout.contains("Keep the key"));
        assert!(out.stdout.contains("in your password manager"));
        assert!(!h.data.join(".plaintext").exists());
        let saved = fs::read_to_string(key).unwrap();
        let sealed = fs::read(h.data.join("settings.yaml")).unwrap();
        assert_eq!(
            careerbrew_vault::open(Some(saved.trim()), &sealed).unwrap(),
            b"timezone: UTC\n"
        );
        out
    };
    let want = oracle::answer("encrypt-key", oracle::start(&h, &args), || {
        oracle::result(&observe(Side::Python))
    });
    assert_eq!(oracle::result(&observe(Side::Native)), want);
}
