//! Checkup of stored projects and goals against recorded Python answers.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::*;
use oracle::{assert_same, checkup_fixture, compare_live, control, prepare_setup};

const FRESH: &str = "projects:
  sample:
    sources:
    - {kind: repo, ref: sample, checked_at: '2026-11-23T09:00:00+00:00'}
    - {kind: url, ref: 'https://example.org/', reference: true}
  retired:
    archived_at: '2026-10-01'
    sources: [{kind: doc, ref: old}]
";
const GOALS: &str = "long_term: [{text: Improve technical leadership}]
queue: [{title: Practice, id: one, kind: learning, date: '2026-12-10'}]
";
const STALE: &str = "projects:
  sample:
    sources:
    - {kind: repo, ref: checked, checked_at: '2026-10-01T00:00:00+00:00'}
    - {kind: doc, ref: unseen}
";

fn home(files: &'static [(&'static str, &'static str)]) -> Home {
    let mut h = prepare_setup(&Setup {
        id: "checkup-records",
        cli: &[],
        files,
    });
    checkup_fixture(&mut h);
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    h
}

#[test]
fn stored_projects_and_goals_match_the_python_report() {
    strict("2026-11-30T09:00:00");
    const SETTINGS: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
    const PLAIN: (&str, &str) = (".plaintext", "");
    const PROJECT: (&str, &str) = ("work/projects.yaml", FRESH);
    const GOAL: (&str, &str) = ("goals.yaml", GOALS);
    for h in [
        home(&[PLAIN, SETTINGS, PROJECT]),
        home(&[PLAIN, SETTINGS, GOAL]),
        home(&[PLAIN, SETTINGS, PROJECT, GOAL]),
    ] {
        assert_same(&h, &["checkup"], true, "coverage");
    }
    let h = home(&[
        PLAIN,
        SETTINGS,
        GOAL,
        ("work/.evidence.jsonl.lock/entry", ""),
    ]);
    let (out, _) = compare_live(&h, &["checkup"], true, "lock is a folder");
    assert!(out.stdout.contains("FAIL  collect  -> IsADirectoryError"));
    let h = home(&[PLAIN, SETTINGS, ("work/projects.yaml", STALE)]);
    // Outside a terminal Python reads no source: it marks each one and says so.
    let (out, _) = compare_live(&h, &["checkup"], true, "sources not read");
    assert!(out
        .stdout
        .contains("unseen; refreshed 0, proposed 0 new source(s))"));
    let (out, _) = compare_live(&h, &["checkup", "--offline"], true, "oldest source");
    assert!(out.stdout.contains("2 stale; stalest: sample doc unseen"));
    let h = home(&[
        PLAIN,
        SETTINGS,
        (
            "work/projects.yaml",
            "projects: {sample: {sources: [], memory: notes/MEMORY.md}}",
        ),
    ]);
    assert_same(&h, &["checkup", "--offline"], true, "index as notes");
    let h = home(&[
        PLAIN,
        SETTINGS,
        (
            "work/projects.yaml",
            "projects: {sample: {sources: [{kind: chat, ref: '#C0123'}]}}",
        ),
    ]);
    compare_live(&h, &["checkup"], true, "the refresh repairs this ref");
    let h = home(&[
        PLAIN,
        SETTINGS,
        (
            "work/projects.yaml",
            "projects: {sample: {sources: [{kind: memory, ref: 'notes.md '}]}}",
        ),
    ]);
    // Project memory sync is on by default, so this source is Python's.
    assert_refused_unwritten(&h, &["checkup"], "a synced memory source");
    // Encryption on (no `.plaintext`): Python seals the file as it marks it.
    let h = home(&[SETTINGS, ("work/projects.yaml", STALE)]);
    assert_refused_unwritten(&h, &["checkup"], "a plaintext file Python seals");
    let h = home(&[PLAIN, SETTINGS, ("goals.yaml", "long_term: [broken]")]);
    assert_refused_unwritten(&h, &["checkup"], "bad goal");
}

#[test]
fn an_unchecked_repository_with_an_agent_reader_is_left_to_the_agent() {
    strict("2026-11-30T09:00:00");
    let mut h = prepare_setup(&Setup {
        id: "checkup-agent-reader",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-policy-1249"]],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            (
                "work/projects.yaml",
                "projects: {garden: {sources: [{kind: repo, ref: sample/site}]}}\n",
            ),
        ],
    });
    checkup_fixture(&mut h);
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    let args = ["checkup", "--offline"];
    let (out, _) = compare_live(&h, &args, true, "plugin handles the stale repository");
    assert!(out.stdout.contains(
        "pass  project sources fresh (0 stale; 1 more the agent reads itself (agent_reads))"
    ));
}

#[test]
fn a_half_tenth_age_leaves_the_stalest_source_to_python() {
    strict("2026-11-30T09:00:00");
    let h = home(&[
        (".plaintext", ""),
        ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
        (
            "work/projects.yaml",
            "projects:
  garden:
    sources:
    - {kind: repo, ref: first, checked_at: '2026-11-23T04:12:00+00:00'}
    - {kind: repo, ref: second, checked_at: '2026-11-23T03:00:00+00:00'}
",
        ),
    ]);
    let args = ["checkup", "--offline"];
    assert_refused_unwritten(&h, &args, "age on a rounding boundary");
    // Python rounds both 7.20 and 7.25 to 7.2 and keeps the file order.
    let out = control(&h, &args);
    assert!(out.stdout.contains("2 stale; stalest: garden repo first"));
}

const POLICY: &str = "name: test-policy\nversion: 1.0.0\nrequires: '>=0.1.0'\ndescription: Synthetic policy.\npolicy:\n  allowed_hosts: [example.org]\n";

/// Installs a synthetic plugin from the home folder. The recording keeps the
/// lock Python writes; both sides then start from the same two files.
fn install_policy_plugin(h: &Home) {
    let source = h.home.join("policy-plugin");
    let lock = h.data.join("plugins.lock.json");
    let at = h.home.display().to_string();
    let saved = oracle::answer("host-policy-lock", serde_json::json!([POLICY]), || {
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(source.join("careerbrew-plugin.yaml"), POLICY).unwrap();
        let done = python(h, &["plugin", "add", source.to_str().unwrap()])
            .env("CAREERBREW_NATIVE", "off")
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
        let text = std::fs::read_to_string(&lock)
            .unwrap()
            .replace(&at, "<home>");
        restore(h);
        serde_json::json!(text)
    });
    let installed = h.data.join("plugins/test-policy");
    std::fs::create_dir_all(&installed).unwrap();
    std::fs::write(installed.join("careerbrew-plugin.yaml"), POLICY).unwrap();
    std::fs::write(&lock, saved.as_str().unwrap().replace("<home>", &at)).unwrap();
    keep(h);
}

#[test]
fn an_unchecked_url_outside_allowed_hosts_is_a_reference() {
    strict("2026-11-30T09:00:00");
    let mut h = prepare_setup(&Setup {
        id: "checkup-host-policy",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            (
                "work/projects.yaml",
                "projects: {garden: {sources: [{kind: url, ref: 'https://example.net/doc'}]}}\n",
            ),
        ],
    });
    install_policy_plugin(&h);
    checkup_fixture(&mut h);
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    let args = ["checkup", "--offline"];
    let (out, _) = compare_live(&h, &args, true, "URL subject to host policy");
    assert!(out.stdout.contains("pass  project sources fresh (0 stale)"));
}
