//! Unit test map rows for policy and work settings (#2088): corporate exits,
//! corporate readiness, the `/work` mode and grader findings. The native
//! program runs on a made-up home. No Python runs.
mod port_home;

use careerbrew_vault::synthetic_transfer::write_legacy_fixture;
use careerbrew_web::http::Request;
use careerbrew_web::server::Outcome;
use port_home::Home;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const NOW: &str = "2026-12-02T10:00+00:00";
const QUIET: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
const CORPORATE: (&str, &str) = ("machine.yaml", "role: corporate\nlabel: synthetic\n");
const OWNER: [(&str, &str); 1] = [("CAREERBREW_TEST_OWNER", "1")];

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn text(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The exit code and everything printed.
fn said(home: &Home, envs: &[(&str, &str)], args: &[&str]) -> (i32, String) {
    let (code, out, err) = home.run_with(NOW, envs, args);
    (code, format!("{out}{err}"))
}

/// The command ends with an error that holds `want`. A hand-over is no refusal.
fn refused(home: &Home, envs: &[(&str, &str)], args: &[&str], want: &str) {
    let (code, out) = said(home, envs, args);
    assert!(code != 0 && code != 64, "{args:?}: {code} {out}");
    assert!(out.contains(want), "{args:?}: {out}");
}

/// A refusal the hand-over ledger decides as `refuse`. It prints exit 64 and
/// its sentence, so each caller also checks that nothing was written.
fn ledger_refused(home: &Home, envs: &[(&str, &str)], args: &[&str], want: &str) {
    let (code, out) = said(home, envs, args);
    assert!(code != 0, "{args:?}: {out}");
    assert!(out.contains(want), "{args:?}: {out}");
}

/// A plugin source folder outside the data folder.
fn plugin(home: &Home, name: &str, extra: &str) -> String {
    let folder = home.base.join(format!("source-{name}"));
    std::fs::create_dir_all(&folder).unwrap();
    let manifest = format!("name: {name}\nversion: 1.0.0\n{extra}");
    std::fs::write(folder.join("careerbrew-plugin.yaml"), manifest).unwrap();
    folder.display().to_string()
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn fixture_plugin(home: &Home, name: &str) -> PathBuf {
    let folder = home.base.join(name);
    copy(&repo().join("tests/fixtures").join(name), &folder);
    folder
}

fn yaml(home: &Home, name: &str) -> Value {
    careerbrew_setup::value::yaml_read(&home.read(name)).unwrap()
}

#[test]
fn corporate_exits_refuse_the_bundle_the_cloud_targets_and_a_cloud_data_folder() {
    let home = Home::new(&[QUIET]);
    let desktop = "Library/Mobile Documents/com~apple~CloudDocs/Documents";
    std::fs::create_dir_all(home.base.join(desktop)).unwrap();
    home.ok(NOW, &["pair", "init"]);
    home.write(CORPORATE.0, CORPORATE.1);

    home.write(
        "work/evidence.jsonl",
        "{\"id\":\"e1\",\"title\":\"synthetic delivery\"}\n",
    );
    let bundle = home.base.join("bundle.cbs");
    let export = ["sync", "export", bundle.to_str().unwrap()];
    refused(&home, &[], &export, "corporate");
    assert!(!bundle.exists());

    for folder in [
        "Library/CloudStorage/OneDrive-Personal/cb",
        "Library/Mobile Documents/com~apple~CloudDocs/cb",
        "Dropbox/cb",
        "Documents/cb",
    ] {
        let target = home.base.join(folder).display().to_string();
        let dirs = [("CAREERBREW_BACKUP_DIRS", target.as_str())];
        refused(&home, &dirs, &["backup", "create"], "cloud-synced");
        assert!(!Path::new(&target).exists(), "{folder}");
    }

    // The data folder itself in a synced folder fails one readiness check.
    let data = home.base.join("Documents/careerbrew");
    std::fs::create_dir_all(&data).unwrap();
    for (name, body) in [QUIET, CORPORATE, (".plaintext", "")] {
        std::fs::write(data.join(name), body).unwrap();
    }
    let moved = [("CAREERBREW_HOME", data.to_str().unwrap())];
    let (_, out) = said(&home, &moved, &["machine", "ready"]);
    let row = out
        .lines()
        .find(|line| line.contains("data folder is not uploaded"));
    let row = row.unwrap_or_else(|| panic!("{out}"));
    assert!(row.starts_with("FAIL") && row.contains("iCloud"), "{out}");
}

#[test]
fn a_corporate_checkup_fails_the_cloud_step_on_a_synced_backup_target() {
    let check = |home: &Home, envs: &[(&str, &str)]| {
        let (code, out, err) = home.run_with(NOW, envs, &["checkup", "--offline"]);
        assert_eq!(code, 1, "{out}{err}");
        let row = out
            .lines()
            .find(|line| line.contains("no cloud-synced data or backups"))
            .unwrap_or_else(|| panic!("{out}"));
        assert!(
            row.starts_with("FAIL") && row.contains("(Dropbox)"),
            "{row}"
        );
    };
    let settings = "timezone: Etc/UTC\nrun_pages: false\nbackup_targets: ['~/Dropbox/synthetic']\n";
    check(&Home::new(&[("settings.yaml", settings), CORPORATE]), &[]);

    let home = Home::new(&[QUIET, CORPORATE]);
    let target = home.base.join("Dropbox/cb");
    check(
        &home,
        &[("CAREERBREW_BACKUP_DIRS", target.to_str().unwrap())],
    );
}

#[test]
fn a_hosted_route_marked_private_is_not_used_on_corporate() {
    let routes = "routes:\n- {name: paid, provider: anthropic, base_url: 'https://api.example.com/v1', model: m, private_data: true}\n- {name: local, provider: ollama, base_url: 'http://localhost:11434/v1', model: m, private_data: true}\n";
    let home = Home::new(&[CORPORATE, ("config/models.yaml", routes)]);
    // No other test of this program reads the process environment.
    std::env::set_var("CAREERBREW_HOME", &home.data);
    careerbrew_voice::models::set_config_dir(Some(home.data.join("config")));
    let allowed = || -> Vec<String> {
        let routes = careerbrew_voice::models::allowed_routes("business").unwrap();
        routes.into_iter().map(|route| route.name).collect()
    };
    assert_eq!(allowed(), ["local"]);
    home.write("machine.yaml", "role: personal\n");
    assert_eq!(allowed(), ["paid", "local"]);
}

#[test]
fn a_corporate_plugin_new_exports_nothing_and_pair_init_says_so() {
    let home = Home::new(&[QUIET, CORPORATE]);
    let folder = home.base.join("globex");
    let dir = folder.to_str().unwrap();
    home.ok(
        NOW,
        &["plugin", "new", "Globex", "--dir", dir, "--no-prompt"],
    );
    let manifest = text(&folder.join("careerbrew-plugin.yaml"));
    let parsed = careerbrew_setup::value::yaml_read(&manifest).unwrap();
    assert_eq!(parsed["policy"]["export_to_personal"], "none");
    let out = home.ok(NOW, &["pair", "init"]);
    assert!(out.contains("export level: none"), "{out}");
}

#[test]
fn settings_alone_cross_to_corporate_and_a_new_key_stops_the_old_bundle() {
    let personal = Home::new(&[
        (
            "settings.yaml",
            "ladder: generic-swe\ntarget_level: staff\nbackup_targets: [/tmp/evil]\n",
        ),
        ("jobs/ratings.jsonl", "{\"id\": \"x\", \"rating\": 5}\n"),
    ]);
    let key = personal.base.join("pair.key").display().to_string();
    let bundle = personal.base.join("b.cbs").display().to_string();
    let shared = [("CAREERBREW_PAIR_KEY_FILE", key.as_str())];
    for args in [&["pair", "init"][..], &["sync", "export", &bundle]] {
        let (code, out) = said(&personal, &shared, args);
        assert_eq!(code, 0, "{out}");
    }
    let corporate = Home::new(&[QUIET, CORPORATE]);
    let import = ["sync", "import", bundle.as_str()];
    let (code, out) = said(&corporate, &shared, &import);
    assert!(code == 0 && out.contains("2 new record(s)"), "{out}");
    assert!(!corporate.data.join("jobs").exists());
    let settings = yaml(&corporate, "settings.yaml");
    assert_eq!(settings["ladder"], "generic-swe");
    assert_eq!(settings["target_level"], "staff");
    assert!(settings.get("backup_targets").is_none());
    assert_eq!(said(&corporate, &shared, &["pair", "init"]).0, 0);
    refused(&corporate, &shared, &import, "does not decrypt");
}

// Each token below is a Fernet token of a `json.dumps` bundle, made with this
// key by the `cryptography` package.
const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

/// Personal bundles and how many of their settings corporate takes: unknown
/// keys, a ladder that is no text, unknown ladders and levels.
const CRAFTED: &[(&str, u64)] = &[
    ("gAAAAABrLxpZosbfnmIePChet74_2_hUCeJvm387H-KPgUY5EJVRMk5c4JX3qXsgZHkA9-CzGyje88IiWfC4c2SvXPEMxmMVK9UpQ42-re_1-UtbBfqNimFZ86Xa2W8_qVRzXI-EeKGQqTqe2RoVtv1gh0CrqnITXtE33uLfF9oVFtSl-EcTP5qn6ebduXu3HBaUqr_q1SkmZjoub9fnyoUjDa5gJXR9fQ==", 1),
    ("gAAAAABrLxpZA3GZXbVhqXGusrbdRmdxNzBIW7JrovxKXOqEw5kKG04nfbo9gV2P8FJkQG83GCqckWsUG7A1zKy24cANxhYBYyRIGA4a4x9-wsNimfuVBsSIFE9oWhU7nAtjrw8UwmVWAXDYJE39Dxj-rANdwJ27jX-C2mododwYHYgO_Dd9sBYWLCnq1j57P9fPc53dLu2FmXUPPwfGSsC8XHsleTj1mg==", 1),
    ("gAAAAABrLxpZO8O6iCQ7lJxRusNvanTs4zvlxaRRuvtQIpVMA8gY0_lZAwBiemrqBX31tPAfSpJMSVZ_r4KAA47e99Qv0oHGq4uOc1MCS3w6ORjyw0X1nz_tsE9__nkYyWMNRaH6PghZ3S5yNfYLnQ8LpGnKqqnxJGoVItC2KoF9FgnKrxltiEv3lTOUMfs_nO4UuIAu3qia0pBrbVPvEhf0Vg8ZzVi12A==", 0),
    ("gAAAAABrLxpZegn_n4WwFSv-i_UtzF52xpi1gNA33MsYJt9faxshNnjIsKHDKteOl6tAFzq-6GCL_evEVsAbAm7MCXqly2EjDrqWWM0EZF3o29wmL8401m5y03yRN5vpAqdQFhuZp6XbrgNl2gPgjrMhHHzFAjsYMOmHsDVNCIHEv-gICPy5qtuFHPNyJYXjdwUejKWlqaRDe4dPUxtS32oB91uL96t5zw==", 2),
    ("gAAAAABrLxpZlcThKoVAX6VHaBERlrSffeliYqqP-BeNB3UfoYnmiHshYvsoINRcPPy2Mj-grXUwS1Kd_xAWS_iWbBmyW-WMJofV1uxx-PqG7IcQYfyH57kjOF7eecO10wQgusS86dZDClOa4_hcqOrLvzviabOwjGCxEkKeEuOTNtALMavNdOWONf7LGnomHax2vOFu7syO", 0),
];

#[test]
fn corporate_takes_only_a_known_ladder_and_a_level_of_it() {
    for (n, (token, added)) in CRAFTED.iter().enumerate() {
        let home = Home::new(&[QUIET, CORPORATE]);
        home.ok(NOW, &["pair", "join", KEY]);
        let bundle = home.base.join("b.cbs");
        std::fs::write(&bundle, token).unwrap();
        let out = home.ok(NOW, &["sync", "import", bundle.to_str().unwrap()]);
        assert!(
            out.contains(&format!("{added} new record(s)")),
            "{n}: {out}"
        );
        let settings = home.read("settings.yaml");
        for word in ["evil", "jobs_mode", "no-such-ladder", "DROP", "wizard"] {
            assert!(!settings.contains(word), "{n}: {settings}");
        }
    }
}

#[test]
fn a_personal_machine_refuses_a_corporate_bundle() {
    let home = Home::new(&[QUIET]);
    home.ok(NOW, &["pair", "join", KEY]);
    let bundle = home.base.join("b.cbs");
    std::fs::write(&bundle, CORPORATE_BUNDLE).unwrap();
    let import = ["sync", "import", bundle.to_str().unwrap()];
    refused(&home, &[], &import, "corporate bundle");
    assert!(!home.data.join("work/evidence.jsonl").exists());
}

const CORPORATE_BUNDLE: &str = "gAAAAABrLxfrvsKvAwDx9tYUx1CYwDRMXBaGzzOdov7HvLfFTi93knKimCDhvgZ9EGFkjtz1eMInWpBVso3zXYHioxvZJoIYRQKDT4fmdkv4mnJ__9XqzFPn0CEDaqJ1hJmBLHKv-qqbtpEYx_0PK2ZjkxMOCFX6H9d6r4ojXXebLwMZIyEX-5FXXVxD40PUvNuZvxcn6pHM";

// Corporate readiness.

#[test]
fn a_refused_corporate_switch_changes_nothing_and_an_untouched_profile_loses_job_fields() {
    let home = Home::new(&[QUIET]);
    home.ok(NOW, &["init"]);
    let example = home.read("profile.yaml");
    assert!(example.contains("180000"), "{example}");

    for edited in [
        example.replace("180000", "123456"),
        "name: Sam Example\n\"remote_preference\": remote\n".to_owned(),
    ] {
        home.write("profile.yaml", &edited);
        let switch = ["machine", "set", "corporate"];
        home.write("jobs/kept.yaml", "kept: true\n");
        refused(&home, &[], &switch, "job-hunt data found in jobs/");
        assert_eq!(home.read("jobs/kept.yaml"), "kept: true\n");
        std::fs::remove_file(home.data.join("jobs/kept.yaml")).unwrap();
        refused(&home, &[], &switch, "profile.yaml has job-hunt fields");
        assert_eq!(home.read("profile.yaml"), edited);
    }

    // Trailing blank lines still count as the untouched example.
    std::fs::remove_dir_all(home.data.join("jobs")).unwrap();
    home.write("profile.yaml", &format!("{example}\n\n"));
    home.ok(NOW, &["machine", "set", "corporate"]);
    let work = home.read("profile.yaml");
    for field in ["target_salary", "remote_preference", "want_to_learn"] {
        assert!(!work.contains(field), "{field}: {work}");
    }
    let profile = yaml(&home, "profile.yaml");
    assert!(profile.get("current_level").is_some() && profile.get("sensitive").is_some());
}

#[test]
fn init_on_a_corporate_root_writes_the_work_profile() {
    let home = Home::new(&[QUIET, CORPORATE]);
    home.ok(NOW, &["init"]);
    let profile = home.read("profile.yaml");
    assert!(!profile.contains("target_salary"), "{profile}");
}

#[test]
fn old_tasks_with_text_impact_or_nan_urgency_still_rank() {
    let task = |id: &str, impact: &str, urgency: &str| {
        format!("- id: {id}\n  title: a\n  impact: {impact}\n  urgency: {urgency}\n  estimate_h: 1\n  competencies: []\n  status: open\n")
    };
    let tasks = format!(
        "tasks:\n{}{}{}",
        task("t001", "high", ".nan"),
        task("t002", "3", "3"),
        task("t003", "' 5 '", "'3'"),
    );
    let home = Home::new(&[QUIET, ("work/tasks.yaml", &tasks)]);
    let out = home.ok(NOW, &["work", "plan"]);
    let score = |id: &str| -> f64 {
        let line = out.lines().find(|line| line.contains(id)).expect(id);
        let after = line.split(" score ").nth(1).expect(line);
        after.split(' ').next().unwrap().parse().expect(line)
    };
    // Text that is no number counts as 3, and text that is one counts as it.
    assert_eq!(score("t001"), score("t002"), "{out}");
    assert_eq!(score("t003"), score("t002") + 2.0, "{out}");
    assert_eq!(home.read("work/tasks.yaml"), tasks);
}

#[test]
fn a_plan_reads_every_number_python_reads_and_ties_go_by_id() {
    let task = |id: &str, impact: &str, estimate: &str| {
        format!("- id: {id}\n  title: a\n  impact: {impact}\n  urgency: 3\n  estimate_h: {estimate}\n  competencies: []\n  status: open\n")
    };
    // Digits of another script, a superscript (no number to `float`), a
    // Python space, a huge value, a text estimate and two equal scores.
    let tasks = format!(
        "tasks:\n{}{}{}{}{}{}",
        task("t006", "'3'", "1"),
        task("t005", "'²'", "1"),
        task("t004", "'４'", "1"),
        task("t003", "\"\\u30005\"", "1"),
        task("t002", "'1e16'", "1"),
        task("t001", "5", "' 4 '"),
    );
    let home = Home::new(&[QUIET, ("work/tasks.yaml", &tasks)]);
    let out = home.ok(NOW, &["work", "plan", "--hours", "20"]);
    let rows: Vec<(&str, &str)> = out
        .lines()
        .filter_map(|line| line.strip_prefix("- "))
        .map(|line| {
            let mut words = line.split(' ');
            let id = words.next().expect(line);
            (id, words.nth(1).expect(line))
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("t002", "1.0000000000000004e+16"),
            ("t003", "8.0"),
            ("t004", "7.0"),
            ("t005", "6.0"),
            ("t006", "6.0"),
            ("t001", "4.0"),
        ],
        "{out}"
    );
    assert_eq!(home.read("work/tasks.yaml"), tasks);
}

#[test]
fn a_score_past_the_largest_number_prints_inf_as_python_does() {
    let task = |id: &str, size: &str| {
        format!("- id: {id}\n  title: a\n  impact: {size}\n  urgency: {size}\n  estimate_h: 1\n  competencies: []\n  status: open\n")
    };
    let tasks = format!(
        "tasks:\n{}{}{}",
        task("t001", "3"),
        task("t002", "'1e308'"),
        task("t003", "'-1e308'"),
    );
    let home = Home::new(&[QUIET, ("work/tasks.yaml", &tasks)]);
    let out = home.ok(NOW, &["work", "plan"]);
    let at = |start: &str| out.find(start).unwrap_or_else(|| panic!("{start}: {out}"));
    let order = [
        at("- t002 score inf "),
        at("- t001 score 6.0 "),
        at("- t003 score -inf "),
    ];
    assert!(order.is_sorted(), "{out}");
}

#[test]
fn a_task_is_done_once_and_one_outlier_is_capped() {
    let home = Home::new(&[QUIET]);
    let task = ["work", "task", "x", "--hours", "0.05", "--why", "made up"];
    home.ok(NOW, &task);
    home.ok(NOW, &["work", "done", "t001", "200"]);
    refused(&home, &[], &["work", "done", "t001", "1"], "already done");
    let rows = home.read("metrics.jsonl");
    assert_eq!(rows.lines().count(), 1, "{rows}");
    let row: Value = serde_json::from_str(rows.trim()).unwrap();
    assert_eq!(row["value"].as_f64(), Some(10.0), "{rows}");
    home.ok(NOW, &["day", "plan"]);
    let plan: Value = serde_json::from_str(&home.read("day/plan-2026-12-02.json")).unwrap();
    assert!(plan["calibration"].as_f64().unwrap() <= 10.0);
}

#[test]
fn a_task_without_an_estimate_still_plans_and_placeholders_are_not_terms() {
    let tasks = "tasks:\n- id: t001\n  title: a\n  impact: 3\n  urgency: 3\n  competencies: []\n  status: open\n";
    let home = Home::new(&[QUIET, ("work/tasks.yaml", tasks)]);
    home.ok(NOW, &["work", "plan"]);

    let fresh = Home::new(&[QUIET]);
    fresh.ok(NOW, &["init"]);
    let draft = fresh.base.join("draft.md");
    std::fs::write(&draft, "Your Name at Your Employer\n").unwrap();
    let scan = ["privacy", "scan", "--file", draft.to_str().unwrap()];
    let out = fresh.ok(NOW, &scan);
    assert!(out.contains("0 finding(s)"), "{out}");
}

/// Like common::synthetic_index, keep Git state in the test home. Scan both
/// the plugin's real fixture terms and a file containing the common word.
fn ready(home: &Home) -> (i32, String) {
    let folder = home.base.join("scan");
    let git = folder.join(".git");
    let root = repo().canonicalize().unwrap();
    let envs = [
        ("GIT_DIR", git.to_str().unwrap()),
        ("GIT_WORK_TREE", root.to_str().unwrap()),
    ];
    if !git.exists() {
        let common_word = "tests/fixtures/plugin-2088-interview/company-orbit.yaml";
        assert!(text(&root.join(common_word)).contains("Test"));
        let command = || {
            let mut cmd = std::process::Command::new("git");
            cmd.env_clear()
                .env("HOME", &home.base)
                .env("PATH", "/usr/bin:/bin");
            cmd
        };
        assert!(command()
            .args(["init", "--quiet", "--template="])
            .arg(&folder)
            .status()
            .unwrap()
            .success());
        assert!(command()
            .current_dir(&root)
            .envs(envs)
            .args([
                "add",
                "--",
                "tests/fixtures/plugin-acme/sensitive-terms.txt",
                common_word
            ])
            .status()
            .unwrap()
            .success());
    }
    said(home, &envs, &["machine", "ready"])
}

fn readiness(home: &Home, check: &str) -> String {
    let (_, out) = ready(home);
    let row = out.lines().find(|line| line.contains(check));
    row.unwrap_or_else(|| panic!("no {check}: {out}"))
        .to_owned()
}

#[test]
fn readiness_needs_a_plugin_and_finds_its_terms_in_the_repo() {
    let home = Home::new(&[QUIET]);
    home.ok(NOW, &["init"]);
    home.ok(NOW, &["machine", "set", "corporate"]);
    assert!(readiness(&home, "a company plugin is installed").starts_with("FAIL"));
    let profile = home.read("profile.yaml");
    home.write("profile.yaml", "name: Sam\n\"remote_preference\": remote\n");
    assert!(readiness(&home, "job-hunt fields").starts_with("FAIL"));
    home.write("profile.yaml", &profile);
    assert!(readiness(&home, "job-hunt fields").starts_with("ok"));
    // A commented field and an empty profile hold no job-hunt field.
    for empty in ["name: Sam\n# target_salary: 1\n", "", "# only a note\n"] {
        home.write("profile.yaml", empty);
        let row = readiness(&home, "job-hunt fields");
        assert!(row.starts_with("ok"), "{empty:?}: {row}");
    }
    home.write("profile.yaml", &profile);
    let (_, out) = ready(&home);
    for row in out.lines().filter(|line| line.starts_with("FAIL")) {
        assert!(
            row.split_once("  -> ")
                .is_some_and(|(_, fix)| !fix.trim().is_empty()),
            "a failed check names its fix: {row}"
        );
    }

    // The terms of this fixture also appear in the tracked fixture files.
    let source = repo().join("tests/fixtures/plugin-acme");
    home.ok(NOW, &["plugin", "add", source.to_str().unwrap()]);
    assert!(readiness(&home, "a company plugin is installed").starts_with("ok"));
    let row = readiness(&home, "repo has no company terms");
    assert!(
        row.contains("2 files scanned") && row.contains("sensitive-terms.txt"),
        "{row}"
    );
    assert!(
        row.starts_with("FAIL") && row.split_once("  -> ").unwrap().1.contains("plugin"),
        "{row}"
    );
}

#[test]
fn a_complete_corporate_setup_passes_and_a_common_word_is_no_term() {
    let home = Home::new(&[QUIET]);
    home.ok(NOW, &["init"]);
    home.ok(NOW, &["machine", "set", "corporate"]);
    let source = fixture_plugin(&home, "plugin-acme");
    let salt = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
    let terms = format!("QQ{salt:X}A\nQQ{salt:X}B\n");
    std::fs::write(source.join("sensitive-terms.txt"), terms).unwrap();
    home.ok(NOW, &["plugin", "add", source.to_str().unwrap()]);
    let profile = home.read("profile.yaml");
    let profile = profile
        .replace("Your Name", &format!("QQ{salt:X}C"))
        .replace("Your Employer", "Test"); // "test" is all over the repo
    home.write("profile.yaml", &profile);
    let settings = format!("{}ladder: acme-eng\ntarget_level: e5\n", QUIET.1);
    home.write("settings.yaml", &settings);
    let row = readiness(&home, "repo has no company terms");
    assert!(row.contains("2 files scanned"), "{row}");
    assert!(row.starts_with("ok"), "{row}");
    let (code, out) = ready(&home);
    assert!(code == 0 && !out.contains("FAIL"), "{code}: {out}");
}

#[test]
fn a_new_plugin_sets_its_ladder_and_its_comments_are_no_terms() {
    let home = Home::new(&[QUIET]);
    home.ok(NOW, &["init"]);
    home.ok(NOW, &["machine", "set", "corporate"]);
    let dir = home.base.join("p").display().to_string();
    home.ok(
        NOW,
        &["plugin", "new", "zzcorp", "--dir", &dir, "--no-prompt"],
    );
    assert_eq!(yaml(&home, "settings.yaml")["ladder"], "zzcorp-eng");
    let terms = readiness(&home, "sensitive terms list the company");
    assert!(terms.starts_with("FAIL"), "{terms}");
    let ladder = readiness(&home, "the active ladder comes from a plugin");
    assert!(ladder.starts_with("ok"), "{ladder}");
}

#[test]
fn a_team_ladder_wins_and_refresh_follows_the_base_then_names_a_moved_folder() {
    let home = Home::new(&[QUIET]);
    let base = fixture_plugin(&home, "plugin-acme");
    let team = fixture_plugin(&home, "plugin-acme-platform");
    let manifest = base.join("careerbrew-plugin.yaml");
    let body = text(&manifest);
    let body = format!("{body}settings_defaults:\n  ladder: acme-eng\n  target_level: e4\n");
    std::fs::write(&manifest, body).unwrap();
    home.ok(NOW, &["plugin", "add", base.to_str().unwrap()]);
    assert_eq!(yaml(&home, "settings.yaml")["ladder"], "acme-eng");
    home.ok(NOW, &["plugin", "add", team.to_str().unwrap()]);
    let settings = yaml(&home, "settings.yaml");
    assert_eq!(settings["ladder"], "acme-platform-eng");
    assert_eq!(settings["target_level"], "e5");

    std::fs::write(base.join("rules.md"), "- edited after install\n").unwrap();
    let out = home.ok(NOW, &["plugin", "refresh"]);
    assert!(
        out.lines()
            .any(|line| line == "refreshed 2 plugin(s): acme, acme-platform"),
        "{out}"
    );
    assert_eq!(
        home.read("plugins/acme/rules.md"),
        "- edited after install\n"
    );
    assert!(!out.contains(home.base.to_str().unwrap()), "{out}");
    let lock: Value = serde_json::from_str(&home.read("plugins.lock.json")).unwrap();
    for name in ["acme", "acme-platform"] {
        assert_eq!(lock["plugins"][name]["source"], json!("local-folder"));
    }

    std::fs::remove_dir_all(&team).unwrap();
    let (code, out) = said(&home, &[], &["plugin", "refresh"]);
    assert!(
        code != 0 && out.contains("moved or deleted"),
        "{code} {out}"
    );
    assert!(!out.contains(home.base.to_str().unwrap()), "{out}");
}

// --- Work tracks ---

/// `day run --json` `mode`, with `/work <argument>`.
fn mode(home: &Home, argument: &str) -> Value {
    let envs = [("CAREERBREW_WORK_ARGS", argument)];
    let (code, out, err) = home.run_with(NOW, &envs, &["day", "run", "--json"]);
    assert_eq!(code, 0, "{argument}: {out}{err}");
    let whole: Value = serde_json::from_str(&out).unwrap();
    whole["mode"].clone()
}

fn names<'a>(rows: &'a Value, key: &str) -> Vec<&'a str> {
    port_home::column(rows, key)
}

/// The tracks, in order, and each other track is skipped with a reason.
fn check(got: &Value, want: &[&str], corporate: bool, case: &str) {
    assert_eq!(names(&got["tracks"], "id"), want, "{case}");
    let mut all = names(&got["tracks"], "id");
    all.extend(names(&got["skipped"], "track"));
    all.sort_unstable();
    {
        let mut every = vec![
            "corporate-setup",
            "work-day",
            "learn",
            "app",
            "checkup",
            "grind",
        ];
        if !corporate {
            every.extend(["job-switch", "indie", "plan"]);
        }
        every.sort_unstable();
        assert_eq!(all, every, "{case}");
    }
    for row in got["tracks"].as_array().unwrap() {
        assert!(!row["why"].as_str().unwrap().is_empty(), "{case}");
    }
    for row in got["skipped"].as_array().unwrap() {
        assert!(!row["why"].as_str().unwrap().is_empty(), "{case}");
    }
    // Only a refusal may name a personal-only word.
    if corporate && got["refused"] == json!("") {
        let printed = got.to_string();
        for word in ["job", "interview", "indie"] {
            assert!(!printed.contains(word), "{case}: {word} in {printed}");
        }
    }
}

#[test]
fn goals_and_the_search_start_turn_the_study_session_on() {
    let goal = |kind: &str, date: &str| {
        format!("queue:\n- {{id: a, kind: {kind}, title: Synthetic, date: '{date}'}}\n")
    };
    let both = ["job-switch", "indie"];
    for args in [
        &["jobs", "search-start"][..],
        &[
            "goals",
            "set",
            "Study",
            "--kind",
            "job-search",
            "--date",
            "2027-03-01",
        ],
    ] {
        let home = Home::new(&[QUIET]);
        std::fs::write(home.base.join(".data.careerbrew-test-owner"), "").unwrap();
        let (code, out) = said(&home, &OWNER, args);
        assert_eq!(code, 0, "{out}");
        check(&mode(&home, ""), &both, false, args[0]);
    }
    for (case, file, body, want) in [
        ("no goal", "goals.yaml", String::new(), &both[1..]),
        (
            "undated search",
            "goals.yaml",
            "queue:\n- {kind: job-search, title: Study}\n".into(),
            &both[..],
        ),
        (
            "job search ahead",
            "goals.yaml",
            goal("job-search", "2027-03-01"),
            &both[..],
        ),
        (
            "job search today",
            "goals.yaml",
            goal("job-search", "2026-12-02"),
            &both[..],
        ),
        (
            "job search yesterday",
            "goals.yaml",
            goal("job-search", "2026-12-01"),
            &both[1..],
        ),
        (
            "job search past",
            "goals.yaml",
            goal("job-search", "2026-11-01"),
            &both[1..],
        ),
        (
            "interview ahead",
            "goals.yaml",
            goal("interview", "2026-12-20"),
            &both[..],
        ),
        (
            "another kind",
            "goals.yaml",
            goal("promotion", "2026-12-20"),
            &both[1..],
        ),
        (
            "search started",
            "jobs/search.json",
            "{\"started\": \"2026-11-30\"}".into(),
            &both[..],
        ),
    ] {
        let home = Home::new(&[QUIET]);
        if !body.is_empty() {
            home.write(file, &body);
        }
        let got = mode(&home, "");
        if case == "job search past" {
            assert_eq!(home.read(file), body);
        }
        check(&got, want, false, case);
        assert_eq!(got["arguments"]["learn"], json!("learn"), "{case}");
        assert_eq!(got["arguments"]["interview"], json!("job-switch"), "{case}");
    }
    let home = Home::new(&[QUIET]);
    for name in ["synthetic", "example"] {
        home.ok(NOW, &["plugin", "add", &plugin(&home, name, "")]);
    }
    check(&mode(&home, ""), &["indie"], false, "personal with plugins");
}

/// `test_corporate_with_a_refused_plugin_and_a_job_goal_still_never_runs_job_switch`:
/// the native program makes no plan, and names the repair of the plugin.
#[test]
fn a_corporate_machine_with_a_refused_plugin_runs_no_job_switch() {
    let home = Home::new(&[
        QUIET,
        CORPORATE,
        (
            "goals.yaml",
            "queue:\n- {title: Onsite, kind: job-search}\n",
        ),
        (
            "plugins.lock.json",
            "{\"plugins\": {\"steps-co\": {\"origin\": \"plugin:steps-co\"}}}",
        ),
        ("plugins/steps-co/careerbrew-plugin.yaml", "name: BAD\n"),
    ]);
    for argv in [&["day", "run", "--json"][..], &["day", "start"][..]] {
        let (code, out) = said(&home, &[], argv);
        assert_eq!(code, 2, "{argv:?}: {out}");
        assert!(out.contains("careerbrew plugin remove"), "{argv:?}: {out}");
        assert!(!out.contains("job-switch"), "{argv:?}: {out}");
    }
}

#[test]
fn a_corporate_machine_never_reads_a_damaged_job_search() {
    for body in ["{", "not json"] {
        let home = Home::new(&[QUIET, CORPORATE, ("jobs/search.json", body)]);
        let file = std::fs::File::open(home.data.join("jobs/search.json")).unwrap();
        let reset = || {
            file.set_times(std::fs::FileTimes::new().set_accessed(std::time::UNIX_EPOCH))
                .unwrap()
        };
        let accessed = || file.metadata().unwrap().accessed().unwrap();
        reset();
        assert_eq!(home.read("jobs/search.json"), body);
        assert_ne!(accessed(), std::time::UNIX_EPOCH, "access times disabled");
        reset();
        check(
            &mode(&home, ""),
            &["corporate-setup", "work-day"],
            true,
            body,
        );
        assert_eq!(accessed(), std::time::UNIX_EPOCH);
        let update = ["day", "update", "/careerbrew", "--status", "running"];
        home.ok(NOW, &update);
        assert_eq!(accessed(), std::time::UNIX_EPOCH);
        assert_eq!(home.read("jobs/search.json"), body);
    }
}

#[test]
fn a_work_word_runs_its_track_alone_and_other_words_keep_the_plan() {
    let home = Home::new(&[QUIET]);
    home.write("jobs/search.json", "{\"started\": \"2026-11-30\"}");
    for (argument, want) in [
        ("indie", "indie"),
        ("learn the payments repo", "learn"),
        ("STUDY", "job-switch"),
        ("plan the revamp", "plan"),
        ("work", "work-day"),
        ("day", "work-day"),
    ] {
        let got = mode(&home, argument);
        assert_eq!(names(&got["tracks"], "id"), [want], "{argument}");
        assert_eq!(got["argument"], json!(argument));
        assert_eq!(got["refused"], json!(""));
    }
    for argument in ["", "   ", "review", "end of day"] {
        let got = mode(&home, argument);
        check(&got, &["job-switch", "indie"], false, argument);
        assert_eq!(got["refused"], json!(""));
        assert_eq!(got["argument"], json!(argument.trim()));
    }
}

#[test]
fn a_corporate_machine_refuses_personal_words_and_never_follows_the_job_search() {
    // A started search: a program that follows it adds the study session.
    let started = ("jobs/search.json", "{\"started\": \"2026-11-30\"}");
    let home = Home::new(&[QUIET, CORPORATE, started]);
    let setup = ["corporate-setup", "work-day"];
    let got = mode(&home, "");
    check(&got, &setup, true, "no plugin");
    for argument in [
        "study",
        "indie",
        "indie my-bet",
        "job",
        "interview prep",
        "plan",
        "indie.",
        "Indie,",
        "job!",
    ] {
        let got = mode(&home, argument);
        check(&got, &setup, true, argument);
        let refusal = got["refused"].as_str().unwrap();
        assert!(refusal.contains("personal-only"), "{argument}: {refusal}");
        let word = argument.split(' ').next().unwrap().to_lowercase();
        let word = word.trim_end_matches(|c: char| !c.is_alphanumeric());
        assert!(refusal.contains(&format!("`{word}")), "{refusal}");
        assert_eq!(got["argument"], json!(""), "{argument}");
        for (_, track) in got["arguments"].as_object().unwrap() {
            assert!(!["job-switch", "indie", "plan"].contains(&track.as_str().unwrap()));
        }
    }
    {
        let (argument, want) = ("learn onboarding", "learn");
        let got = mode(&home, argument);
        assert_eq!(names(&got["tracks"], "id"), [want]);
        assert_eq!(got["argument"], argument);
        assert_eq!(got["refused"], "");
    }

    let source = plugin(&home, "synthetic", "");
    home.ok(NOW, &["plugin", "add", &source]);
    check(&mode(&home, ""), &["work-day"], true, "with a plugin");
    for word in [
        "indie",
        "job",
        "interview prep",
        "plan",
        "indie.",
        "Indie,",
        "job!",
    ] {
        let got = mode(&home, word);
        check(&got, &["work-day"], true, word);
        assert!(got["refused"].as_str().unwrap().contains("personal-only"));
    }
}

#[test]
fn a_track_id_runs_it_and_an_unknown_word_starts_nothing() {
    let home = Home::new(&[QUIET]);
    for id in ["work-day", "job-switch"] {
        let forms = [id.to_owned(), format!("{id}."), format!("--force {id} now")];
        for word in &forms {
            let got = mode(&home, word);
            assert_eq!(names(&got["tracks"], "id"), [id], "{word}");
            assert_eq!(got["refused"], json!(""), "{word}");
        }
    }
    // Words that go to the tracks, and `--force`, keep the machine's tracks.
    for word in ["end of day", "Review.", "teach", "lesson", "--force"] {
        let got = mode(&home, word);
        assert_eq!(names(&got["tracks"], "id"), ["indie"], "{word}");
        assert_eq!(got["refused"], json!(""), "{word}");
    }
    let every = "work-day, job-switch, indie, learn, plan, app, checkup, grind";
    for (word, named) in [
        ("indei", "indei"),
        ("End the day", "end"),
        ("--force ?", "?"),
    ] {
        let got = mode(&home, word);
        assert_eq!(got["tracks"], json!([]), "{word}");
        assert_eq!(
            got["refused"],
            json!(format!("I do not know `{named}`; tracks: {every}")),
            "{word}"
        );
        assert_eq!(got["argument"], json!(""), "{word}");
    }

    home.write(CORPORATE.0, CORPORATE.1);
    let got = mode(&home, "indei");
    assert_eq!(got["tracks"], json!([]));
    assert_eq!(
        got["refused"],
        json!("I do not know `indei`; tracks: work-day, learn, app, checkup, grind")
    );
    let got = mode(&home, "job-switch");
    check(&got, &["corporate-setup", "work-day"], true, "job-switch");
    assert!(got["refused"].as_str().unwrap().contains("personal-only"));
}

#[test]
fn each_track_names_files_that_exist_and_work_is_the_one_command() {
    let home = Home::new(&[QUIET]);
    let work = text(&repo().join("commands/work.md"));
    let tracks = text(&repo().join("skills/careerbrew-work-day/tracks.md"));
    let mut arguments: Vec<String> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for argument in [
        "work", "study", "indie", "learn", "plan", "app", "checkup", "grind",
    ] {
        let got = mode(&home, argument);
        let track = &got["tracks"][0];
        let id = track["id"].as_str().unwrap().to_owned();
        assert!(!track["skills"].as_array().unwrap().is_empty());
        let part = matches!(id.as_str(), "app" | "checkup" | "grind");
        for skill in track["skills"].as_array().unwrap() {
            let skill = skill.as_str().unwrap();
            let file = skill.replace("$(careerbrew where)/", "");

            assert!(repo().join(&file).is_file(), "{id}: {skill} is missing");
            if part {
                assert_eq!(file, format!("skills/careerbrew-work-day/parts/{id}.md"));
                assert!(tracks.contains(&file));
                continue;
            }
            assert!(file.ends_with("/SKILL.md"), "{id}: {skill}");
            let short = file.rsplit("skills/").next().unwrap();
            assert!(work.contains(short), "/work loads {file} for {id}");
        }
        assert_eq!(
            track["start"].as_str().unwrap().split_whitespace().next(),
            Some("careerbrew")
        );
        assert!(!track["done_when"].as_str().unwrap().is_empty(), "{id}");
        if part {
            assert!(work.contains(&format!("/work {id}")));
            assert!(tracks.contains(&format!("| `{id}` |")));
        } else {
            assert!(work.contains(&format!("`{id}`")), "/work names {id}");
            assert!(
                tracks.contains(&format!("## `{id}`")),
                "tracks.md explains {id}"
            );
        }
        for (_, value) in got["arguments"].as_object().unwrap() {
            arguments.push(value.as_str().unwrap().to_owned());
        }
        seen.push(id);
    }
    arguments.sort_unstable();
    arguments.dedup();
    seen.sort_unstable();
    assert_eq!(arguments, seen, "every selectable track has a name");

    for old in ["indie.md", "careerbrew-corporate.md", "careerbrew-learn.md"] {
        assert!(!repo().join("commands").join(old).exists(), "{old}");
    }
    assert!(work.contains("careerbrew day run --json") && work.contains("`mode`"));
    assert!(work.contains("CAREERBREW_WORK_ARGS=") && work.contains("single quotes"));
    assert!(text(&repo().join("docs/agent-hosts.md")).len() <= 7000);
    assert!(work.len() <= 7000, "/work uses {} bytes", work.len());
    assert!(work.contains("skills/careerbrew-work-day/tracks.md"));
}

// Plugin source destinations

#[test]
fn a_plugin_source_inside_the_data_folder_is_refused_and_one_outside_is_made() {
    let home = Home::new(&[QUIET]);
    std::fs::create_dir_all(home.data.join("work")).unwrap();
    let link = home.base.join("linked-work");
    std::os::unix::fs::symlink(home.data.join("work"), &link).unwrap();
    let new = |dest: &str| {
        ["plugin", "new", "Synthetic", "--dir", dest, "--no-prompt"].map(str::to_owned)
    };
    for folder in [home.data.join("work"), link] {
        let dest = folder.join("plugin-source");
        let args = new(dest.to_str().unwrap());
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        for encrypt in ["on", "off"] {
            let envs = [("CAREERBREW_ENCRYPT", encrypt)];
            ledger_refused(&home, &envs, &args, "inside the data folder");
            assert!(!dest.exists(), "{}", dest.display());
            assert!(folder.read_dir().unwrap().next().is_none());
        }
    }
    // Python also allows the folders it never encrypts.
    for location in ["external", "plugins", "out"] {
        let home = Home::new(&[QUIET]);
        let dest = match location {
            "external" => home.base.join("plugin-source"),
            folder => home.data.join(folder).join("plugin-source"),
        };
        let args = new(dest.to_str().unwrap());
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        home.ok(NOW, &args);
        assert!(dest.join("careerbrew-plugin.yaml").is_file(), "{location}");
        assert!(dest.join(".git/HEAD").is_file(), "{location}");
    }
}

// --- Plugin cleanup ---

#[test]
fn removing_a_plugin_with_its_data_clears_derived_outputs_and_the_cache() {
    let home = Home::new(&[QUIET]);
    let source = plugin(&home, "synthetic", "");
    home.ok(NOW, &["plugin", "add", &source]);
    home.write("out/promo-synthetic.md", "synthetic project term\n");
    home.write("cache/a/b.json", "{}\n");
    home.ok(NOW, &["plugin", "remove", "synthetic", "--purge-data"]);
    assert!(!home.data.join("out/promo-synthetic.md").exists());
    let cache = home.data.join("cache");
    // Intentional difference (#3140): a folder may be user-created.
    assert!(cache.join("a").is_dir());
    assert!(!home.data.join("cache/a/b.json").exists());
}

#[test]
fn a_corporate_restore_writes_nothing_into_a_cloud_folder_or_through_a_link() {
    let (from, archive) = backup(&[("work/note.md", "made-up\n")]);
    // Cloud folders count below the home of the machine that restores.
    let corporate = Home::new(&[CORPORATE]);
    let cloud = corporate.base.join("Dropbox/restored");
    let (code, out) = restore_on_corporate(&corporate, &from, &archive, &cloud);
    assert!(code != 0 && out.contains("cloud-synced"), "{code} {out}");
    assert!(!cloud.exists());

    // A link inside a folder that holds files gets nothing.
    let trap = from.base.join("trap");
    std::fs::create_dir(&trap).unwrap();
    std::os::unix::fs::symlink(".", trap.join("work")).unwrap();
    let (code, out) = restore_on_corporate(&corporate, &from, &archive, &trap);
    assert!(code != 0 && out.contains("link"), "{code} {out}");
    assert_eq!(std::fs::read_dir(&trap).unwrap().count(), 1);

    // A linked destination means its real folder.
    let real = from.base.join("real");
    let via = from.base.join("via");
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, &via).unwrap();
    std::os::unix::fs::symlink(".", real.join("work")).unwrap();
    let (code, out) = restore_on_corporate(&corporate, &from, &archive, &via);
    assert!(code != 0 && code != 64 && out.contains("link"), "{out}");
    assert_eq!(std::fs::read_dir(&real).unwrap().count(), 1);
    assert!(real.join("work").is_symlink());
    std::fs::remove_file(real.join("work")).unwrap();
    let (code, out) = restore_on_corporate(&corporate, &from, &archive, &via);
    assert_eq!(code, 0, "{out}");
    let typed = format!("to {}\n", via.display());
    assert!(out.contains(&typed), "{out}");
    assert!(real.join("work/note.md").is_file());
    assert!(via.is_symlink());
}

#[test]
fn a_restore_into_a_folder_with_files_keeps_its_own_role_and_its_other_files() {
    let (from, archive) = backup(&[("work/note.md", "made-up\n")]);
    let corporate = Home::new(&[CORPORATE]);
    // A folder that holds its own role and files.
    let kept = from.base.join("kept");
    std::fs::create_dir_all(kept.join("work")).unwrap();
    let own = "role: corporate\nlabel: its own\n";
    std::fs::write(kept.join("machine.yaml"), own).unwrap();
    std::fs::write(kept.join("other.md"), "stays\n").unwrap();
    std::fs::write(kept.join("work/note.md"), "a longer older note\n").unwrap();
    // A hard link to a file outside the folder keeps its own text.
    let outside = from.base.join("outside.md");
    std::fs::write(&outside, "outside\n").unwrap();
    let (code, out) = restore_on_corporate(&corporate, &from, &archive, &kept);
    assert_eq!(code, 0, "{out}");
    assert_eq!(text(&kept.join("machine.yaml")), own);
    assert_eq!(text(&kept.join("other.md")), "stays\n");
    assert_eq!(text(&kept.join("work/note.md")), "made-up\n");

    std::fs::remove_file(kept.join("work/note.md")).unwrap();
    std::fs::hard_link(&outside, kept.join("work/note.md")).unwrap();
    std::fs::remove_file(kept.join("machine.yaml")).unwrap();
    let (code, out) = restore_on_corporate(&corporate, &from, &archive, &kept);
    assert_eq!(code, 0, "{out}");
    assert_eq!(text(&outside), "outside\n");
    assert_eq!(text(&kept.join("work/note.md")), "made-up\n");
    // With no role of its own, the folder is marked corporate.
    assert!(text(&kept.join("machine.yaml")).contains("role: corporate"));

    // A link to a missing file is no role: the folder is still marked.
    std::fs::remove_file(kept.join("machine.yaml")).unwrap();
    std::os::unix::fs::symlink("nowhere", kept.join("machine.yaml")).unwrap();
    let (code, out) = restore_on_corporate(&corporate, &from, &archive, &kept);
    assert_eq!(code, 0, "{out}");
    let marker = std::fs::symlink_metadata(kept.join("machine.yaml")).unwrap();
    assert!(marker.is_file(), "{marker:?}");
    assert!(text(&kept.join("machine.yaml")).contains("role: corporate"));
    assert!(!kept.join("nowhere").exists());

    // A personal machine writes no role.
    let used = from.base.join("used");
    std::fs::create_dir(&used).unwrap();
    std::fs::write(used.join("other.md"), "stays\n").unwrap();
    let (code, out) = restore_on_corporate(&from, &from, &archive, &used);
    assert_eq!(code, 0, "{out}");
    assert!(used.join("work/note.md").is_file());
    assert!(!used.join("machine.yaml").exists());

    // A refused restore writes nothing into such a folder.
    let (hunting, job) = backup(&[("jobs/seen.yaml", "made: up\n")]);
    let full = hunting.base.join("full");
    std::fs::create_dir(&full).unwrap();
    std::fs::write(full.join("other.md"), "stays\n").unwrap();
    let (code, out) = restore_on_corporate(&corporate, &hunting, &job, &full);
    assert!(code != 0 && out.contains("job-hunt"), "{code} {out}");
    assert_eq!(std::fs::read_dir(&full).unwrap().count(), 1);
}

/// Every name below `folder` with its text.
fn tree(folder: &Path) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(next) = folders.pop() {
        for entry in std::fs::read_dir(next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path.clone());
                found.push((path, String::new()));
            } else {
                let body = text(&path);
                found.push((path, body));
            }
        }
    }
    found.sort();
    found
}

#[test]
fn a_restore_that_fails_leaves_a_used_folder_as_it_was() {
    use std::os::unix::fs::PermissionsExt;
    let (from, archive) = backup(&[
        ("a.md", "new\n"),
        ("new/deep.md", "new\n"),
        ("work/note.md", "new\n"),
    ]);
    let used = from.base.join("used");
    std::fs::create_dir_all(used.join("work")).unwrap();
    std::fs::write(used.join("a.md"), "old\n").unwrap();
    std::fs::write(used.join("work/note.md"), "old\n").unwrap();
    let before = tree(&used);
    let mode = |bits| {
        std::fs::set_permissions(used.join("work"), std::fs::Permissions::from_mode(bits)).unwrap()
    };
    // The last folder takes no new file, so the restore stops part way.
    mode(0o500);
    let (code, out) = restore_on_corporate(&from, &from, &archive, &used);
    mode(0o755);
    assert!(
        code != 0 && out.contains("could not restore"),
        "{code} {out}"
    );
    assert_eq!(tree(&used), before);

    // A file where the backup holds a folder is found before any write.
    std::fs::remove_dir_all(used.join("work")).unwrap();
    std::fs::write(used.join("work"), "a file\n").unwrap();
    let before = tree(&used);
    let (code, out) = restore_on_corporate(&from, &from, &archive, &used);
    assert!(
        code != 0 && out.contains("could not restore"),
        "{code} {out}"
    );
    assert_eq!(tree(&used), before);
}

/// A Mac reads both spellings as the data folder; their text does not match it.
#[cfg(target_os = "macos")]
#[test]
fn a_restore_refuses_another_spelling_of_the_data_folder() {
    let (from, archive) = backup(&[("work/note.md", "made-up\n")]);
    from.write("work/note.md", "live\n");
    let other = format!("/System/Volumes/Data{}", from.data.display());
    for spelling in [from.base.join("DATA"), PathBuf::from(other)] {
        let (code, out) = restore_on_corporate(&from, &from, &archive, &spelling);
        assert!(
            code != 0 && out.contains("outside the active vault"),
            "{spelling:?}: {code} {out}"
        );
        assert_eq!(from.read("work/note.md"), "live\n");
    }
}

#[test]
fn a_restore_never_writes_into_the_active_data_folder() {
    let (from, archive) = backup(&[("work/note.md", "made-up\n")]);
    from.write("work/note.md", "live\n");
    let alias = from.base.join("alias");
    std::os::unix::fs::symlink(&from.data, &alias).unwrap();
    // The folder itself, one inside it, one around it and a link to it.
    for folder in [
        from.data.clone(),
        from.data.join("work"),
        from.base.clone(),
        alias,
    ] {
        let (code, out) = restore_on_corporate(&from, &from, &archive, &folder);
        assert!(
            code != 0 && out.contains("outside the active vault"),
            "{folder:?}: {code} {out}"
        );
        assert_eq!(from.read("work/note.md"), "live\n");
    }
}

#[test]
fn a_restore_takes_a_long_file_name_and_names_what_a_stopped_one_left() {
    let long = format!("work/{}.md", "a".repeat(250));
    let (from, archive) = backup(&[(&long, "made-up\n")]);
    let used = from.base.join("used");
    std::fs::create_dir_all(used.join("work")).unwrap();
    let left = used.join("work/.restore.123.0a1b2c3d.tmp");
    std::fs::write(&left, "half\n").unwrap();
    let (code, out) = restore_on_corporate(&from, &from, &archive, &used);
    assert_eq!(code, 0, "{out}");
    assert_eq!(text(&used.join(&long)), "made-up\n");
    assert!(
        out.contains("temp file of another restore") && out.contains(".restore.123.0a1b2c3d.tmp"),
        "{out}"
    );
    assert_eq!(text(&left), "half\n");
}

/// Only the device and inode comparison sees a bind mount: its text names
/// another folder. A mount needs root, which the hosted runner gives.
#[cfg(target_os = "linux")]
#[test]
fn a_restore_refuses_a_bind_mount_of_the_data_folder() {
    struct Mounted(PathBuf);
    impl Drop for Mounted {
        fn drop(&mut self) {
            let _ = std::process::Command::new("sudo")
                .args(["-n", "umount"])
                .arg(&self.0)
                .status();
        }
    }
    let (from, archive) = backup(&[("work/note.md", "made-up\n")]);
    from.write("work/note.md", "live\n");
    let bound = from.base.join("bound");
    std::fs::create_dir_all(&bound).unwrap();
    let mounted = std::process::Command::new("sudo")
        .args(["-n", "mount", "--bind"])
        .arg(&from.data)
        .arg(&bound)
        .status()
        .is_ok_and(|status| status.success());
    if !mounted {
        assert!(
            std::env::var_os("GITHUB_ACTIONS").is_none(),
            "the runner must allow the bind mount"
        );
        return;
    }
    let _mounted = Mounted(bound.clone());
    for folder in [bound.clone(), bound.join("work")] {
        let (code, out) = restore_on_corporate(&from, &from, &archive, &folder);
        assert!(
            code != 0 && out.contains("outside the active vault"),
            "{folder:?}: {code} {out}"
        );
        assert_eq!(from.read("work/note.md"), "live\n");
    }
}

/// A Mac reads another letter case as the same folder; the notice still shows.
#[cfg(target_os = "macos")]
#[test]
fn a_leftover_is_named_under_another_letter_case() {
    let (from, archive) = backup(&[("work/note.md", "made-up\n")]);
    std::fs::create_dir_all(from.base.join("used/work")).unwrap();
    std::fs::write(
        from.base.join("used/work/.restore.123.0a1b2c3d.tmp"),
        "half\n",
    )
    .unwrap();
    let (code, out) = restore_on_corporate(&from, &from, &archive, &from.base.join("USED"));
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("temp file of another restore"), "{out}");
}

#[test]
fn a_personal_machine_may_back_up_to_a_cloud_folder() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new(&[("work/note.md", "made-up\n")]);
    // Save the exact input list so the CLI must restore and verify it.
    let tool = home.base.join("bin/restic");
    std::fs::create_dir_all(tool.parent().unwrap()).unwrap();
    let script = r#"#!/bin/sh
set -eu
repo=$3
id=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
case "$4" in
  init) /bin/mkdir -p "$repo/snapshots" ;;
  --json)
    case "$5" in
      backup)
        /usr/bin/tar -cf "$repo/pending" --null -T -
        printf '{"message_type":"summary","snapshot_id":"%s"}\n' "$id" ;;
      snapshots) printf '[{"time":"2026-12-02T10:00:00Z","original":"%s","id":"%s"}]\n' "$id" "$id" ;;
      *) exit 1 ;;
    esac ;;
  restore) /bin/mkdir -p "$8"; /usr/bin/tar -xf "$repo/pending" -C "$8" ;;
  tag) /bin/mv "$repo/pending" "$repo/snapshots/$id" ;;
  forget) exit 0 ;;
  *) exit 1 ;;
esac
"#;
    std::fs::write(&tool, script).unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    // A detected cloud folder below HOME: only a corporate machine refuses it.
    let cloud = home.base.join("Dropbox/cb");
    let path = format!("{}:/usr/bin:/bin", tool.parent().unwrap().display());
    let envs = [
        ("CAREERBREW_BACKUP_DIRS", cloud.to_str().unwrap()),
        ("PATH", path.as_str()),
    ];
    let (code, out) = said(&home, &envs, &["backup", "create"]);
    assert_eq!(code, 0, "{out}");
    let snapshot = cloud.join("snapshots").join("a".repeat(64));
    assert!(snapshot.is_file());
    assert!(out.contains("backup written and verified"), "{out}");
    let saved = std::process::Command::new("/usr/bin/tar")
        .arg("-xOf")
        .arg(snapshot)
        .arg("work/note.md")
        .output()
        .unwrap();
    assert!(saved.status.success());
    assert_eq!(saved.stdout, b"made-up\n");
}

#[test]
fn a_restore_keeps_a_two_dot_name_and_two_hard_linked_files() {
    let home = Home::new(&[("..notes.md", "made-up\n")]);
    std::fs::hard_link(home.data.join("..notes.md"), home.data.join("twin.md")).unwrap();
    std::os::unix::fs::symlink("..notes.md", home.data.join("link.md")).unwrap();
    let key = home.base.join("backup.key");
    let archives = home.base.join("archives");
    let written = write_legacy_fixture(&home.data, &key, &[archives], "20261202T100000Z").unwrap();
    let dest = home.base.join("restored");
    let (code, out) = restore_on_corporate(&home, &home, &written[0], &dest);
    assert_eq!(code, 0, "{out}");
    assert_eq!(text(&dest.join("..notes.md")), "made-up\n");
    assert_eq!(text(&dest.join("twin.md")), "made-up\n");
    assert!(dest.join("link.md").symlink_metadata().is_err());
}

#[test]
fn json_outputs_hide_the_owners_terms() {
    let profile =
        "name: Sam Example\ncurrent_level: 3\ntarget_salary: 180000\nskills: {python: 4}\n";
    let home = Home::new(&[QUIET, ("profile.yaml", profile)]);
    copy(
        &repo().join("tests/fixtures/career-ops"),
        &home.data.join("career-ops"),
    );
    let strategy = ["jobs", "strategy", "--json"];
    let open = home.ok(NOW, &strategy).to_lowercase();
    assert!(open.contains("synthetic labs"), "{open}");
    home.write(
        "tutor/gap-items.yaml",
        "items:\n- {id: gap-synthetic, topic: system design, round: coding, rubric: coding, teach: made up, prompt: Design a queue for Synthetic Labs.}\n",
    );
    let drill = ["drill", "next", "--item", "gap-synthetic", "--json"];
    let open = home.ok(NOW, &drill).to_lowercase();
    assert!(open.contains("synthetic labs"), "{open}");
    home.write("sensitive-terms.txt", "Synthetic Labs\n");
    for args in [&strategy[..], &drill] {
        let out = home.ok(NOW, args).to_lowercase();
        assert!(!out.contains("synthetic labs"), "{args:?}: {out}");
    }
}

#[test]
fn a_goals_queue_that_is_not_goals_is_refused() {
    let home = Home::new(&[QUIET, ("goals.yaml", "queue:\n- not a goal\n")]);
    refused(&home, &[], &["day", "run", "--json"], "goals.yaml");
}

// --- Restores and goals ---

#[test]
fn a_plugin_folder_with_a_link_is_refused() {
    let home = Home::new(&[QUIET]);
    let source = plugin(&home, "synthetic", "");
    let secret = home.base.join("outside.txt");
    std::fs::write(&secret, "outside data").unwrap();
    std::os::unix::fs::symlink(&secret, Path::new(&source).join("rules-link.md")).unwrap();
    refused(&home, &[], &["plugin", "add", &source], "symlink");
    assert!(!home.data.join("plugins").exists());
}

#[test]
fn a_corporate_machine_saves_no_job_hunt_goal() {
    let home = Home::new(&[QUIET, CORPORATE]);
    std::fs::write(home.base.join(".data.careerbrew-test-owner"), "").unwrap();
    for kind in ["interview", "job-search"] {
        let set = [
            "goals",
            "set",
            "Made-up loop",
            "--kind",
            kind,
            "--company",
            "Example Co",
            "--date",
            "2031-01-02",
        ];
        ledger_refused(&home, &OWNER, &set, "job-search goals are personal-only");
        assert!(!home.data.join("goals.yaml").exists(), "{kind}");
    }
    let set = ["goals", "set", "Made-up case", "--kind", "promotion"];
    let (code, out) = said(&home, &OWNER, &set);
    assert_eq!(code, 0, "{out}");
    let yaml = careerbrew_vault::json_yaml::yaml_read(&home.read("goals.yaml")).unwrap();
    let saved = careerbrew_setup::value::from_canon(&yaml);
    assert_eq!(saved["queue"][0]["kind"], "promotion");
}

/// `POST /api/goals` writes a goal or a queue. The same body is saved on a
/// personal machine and is not saved on a work machine. No company: a company
/// goal leaves the native front on every machine.
#[test]
fn the_web_saves_no_job_hunt_goal_on_a_work_machine() {
    const PERSONAL: (&str, &str) = ("machine.yaml", "role: personal\nlabel: synthetic\n");
    std::env::set_var("CAREERBREW_TEST_OWNER", "1");
    std::env::set_var("CAREERBREW_EVENTS", "off");
    for (machine, saved) in [(PERSONAL, true), (CORPORATE, false)] {
        for kind in ["interview", "job-search"] {
            for field in ["queue", "upcoming"] {
                let goals = "queue:\n- {id: topic, kind: learn, title: Made-up topic}\n";
                let home = Home::new(&[QUIET, machine, ("goals.yaml", goals)]);
                let before = std::fs::read(home.data.join("goals.yaml")).unwrap();
                std::fs::write(home.base.join(".data.careerbrew-test-owner"), "").unwrap();
                let goal = json!({"kind": kind, "title": "Made-up loop"});
                let value = if field == "queue" {
                    json!([goal])
                } else {
                    goal
                };
                let body = json!({ field: value }).to_string();
                let request = Request {
                    method: "POST".into(),
                    target: "/api/goals".into(),
                    headers: vec![
                        ("Host".into(), "127.0.0.1:4173".into()),
                        ("X-Careerbrew-Token".into(), "synthetic-token".into()),
                        ("Content-Length".into(), body.len().to_string()),
                    ],
                    http09: false,
                };
                let case = format!("{kind} {field} saved={saved}");
                let Outcome::Answer(response) = home.front(NOW).handle(&request, body.as_bytes())
                else {
                    panic!("{case}: handed over");
                };
                let answer = String::from_utf8(response.body).unwrap();
                let after = std::fs::read(home.data.join("goals.yaml")).unwrap();
                if saved {
                    assert_eq!(response.status, 200, "{case}: {answer}");
                    assert_ne!(after, before, "{case}");
                } else {
                    assert_eq!(response.status, 400, "{case}: {answer}");
                    assert!(
                        answer.contains("Set them on your personal machine"),
                        "{case}: {answer}"
                    );
                    assert_eq!(after, before, "{case}");
                    assert!(!home.data.join("day").exists(), "{case}");
                }
            }
        }
    }
}

/// #3079: a Goals page opened before a goal was added elsewhere sends the old
/// list. The save is refused and the file keeps the added goal.
#[test]
fn the_web_refuses_a_save_built_on_an_old_goal_list() {
    std::env::set_var("CAREERBREW_TEST_OWNER", "1");
    std::env::set_var("CAREERBREW_EVENTS", "off");
    let first = json!({"id": "a", "kind": "learn", "title": "Made-up one"});
    let added = json!({"id": "b", "kind": "learn", "title": "Made-up two"});
    let lt = json!({"id": "x", "text": "Made-up aim", "by": null});
    let lt_added = json!({"id": "y", "text": "Made-up second aim", "by": null});
    let goals = "queue:\n- {id: a, kind: learn, title: Made-up one}\n- {id: b, kind: learn, title: Made-up two}\n\
                 long_term:\n- {id: x, text: Made-up aim, by: null}\n- {id: y, text: Made-up second aim, by: null}\n";
    let home = Home::new(&[
        QUIET,
        ("machine.yaml", "role: personal\nlabel: synthetic\n"),
        ("goals.yaml", goals),
    ]);
    std::fs::write(home.base.join(".data.careerbrew-test-owner"), "").unwrap();
    let post = |body: serde_json::Value| {
        let body = body.to_string();
        let request = Request {
            method: "POST".into(),
            target: "/api/goals".into(),
            headers: vec![
                ("Host".into(), "127.0.0.1:4173".into()),
                ("X-Careerbrew-Token".into(), "synthetic-token".into()),
                ("Content-Length".into(), body.len().to_string()),
            ],
            http09: false,
        };
        let Outcome::Answer(response) = home.front(NOW).handle(&request, body.as_bytes()) else {
            panic!("handed over");
        };
        (response.status, String::from_utf8(response.body).unwrap())
    };
    let before = std::fs::read(home.data.join("goals.yaml")).unwrap();
    for body in [
        json!({"queue": [], "seen": {"queue": [first]}}),
        json!({"long_term": [], "seen": {"long_term": [lt]}}),
    ] {
        let (status, answer) = post(body);
        assert_eq!(status, 409, "{answer}");
        assert!(answer.contains("nothing was saved"), "{answer}");
        assert_eq!(std::fs::read(home.data.join("goals.yaml")).unwrap(), before);
    }
    // The list the page sees now is saved, labels or none.
    let mut shown = first.clone();
    shown["kind_label"] = json!("Learning");
    let (status, answer) = post(json!({"queue": [added], "seen": {"queue": [shown, added]}}));
    assert_eq!(status, 200, "{answer}");
    // The removal reached the file: the old two-goal list is refused, the new one is not.
    let (status, answer) = post(json!({"queue": [], "seen": {"queue": [first, added]}}));
    assert_eq!(status, 409, "{answer}");
    let (status, answer) = post(json!({"long_term": [lt], "seen": {"long_term": [lt, lt_added]}}));
    assert_eq!(status, 200, "{answer}");
}

#[test]
fn a_job_hunt_goal_blocks_the_corporate_role_until_its_file_is_gone() {
    let goals = "queue:\n- {id: loop, kind: interview, title: Made-up loop, company: Example Co}\n- {id: topic, kind: learn, title: Made-up topic}\n";
    let home = Home::new(&[QUIET, ("goals.yaml", goals)]);
    std::fs::write(home.base.join(".data.careerbrew-test-owner"), "").unwrap();
    let switch = ["machine", "set", "corporate"];
    refused(&home, &[], &switch, "goals");
    assert!(!home.data.join("machine.yaml").exists());
    let (code, out) = said(&home, &OWNER, &["goals", "remove", "Made-up loop"]);
    assert_eq!(code, 0, "{out}");
    // The removed goal is in the history, and that counts too.
    refused(&home, &[], &switch, "goals");
    std::fs::remove_file(home.data.join("goals.yaml")).unwrap();
    home.ok(NOW, &switch);
}

// Intentional difference from Python (#3253): two-character terms count as words.
#[test]
fn short_names_and_terms_match_only_whole_words() {
    let home = Home::new(&[
        QUIET,
        ("profile.yaml", "sensitive: [Zq]\n"),
        ("sensitive-terms.txt", "Qx\n"),
    ]);
    home.ok(NOW, &["data", "set", "profile.yaml", "--name", "Li"]);
    let file = home.base.join("draft.md");
    let scan = ["privacy", "scan", "--file", file.to_str().unwrap()];
    for draft in ["Li", "(LI).", "Zq", "Qx"] {
        std::fs::write(&file, draft).unwrap();
        let (code, out) = said(&home, &[], &scan);
        assert_eq!(code, 1, "{out}");
        assert!(out.contains("1 finding(s)"), "{out}");
        assert!(
            !out.replace(file.to_str().unwrap(), "").contains(draft),
            "{out}"
        );
    }
    std::fs::write(&file, "link plain Ali li2 _li li_ éli Li文 Zqq Qxx").unwrap();
    assert!(home.ok(NOW, &scan).contains("0 finding(s)"));
}

// Intentional difference from Python (#3253): a CV alone blocks the switch.
#[test]
fn a_cv_keeps_the_machine_personal() {
    let home = Home::new(&[QUIET, ("career-ops/cv.md", "Synthetic CV")]);
    refused(&home, &[], &["machine", "set", "corporate"], "career-ops/");
    assert!(!home.data.join("machine.yaml").exists());
    assert_eq!(home.read("career-ops/cv.md"), "Synthetic CV");
}

#[test]
fn role_switch_distinguishes_an_unsafe_path_from_a_read_failure() {
    let home = Home::new(&[QUIET]);
    let path = home.data.join("machine.yaml");
    let switch = ["machine", "set", "personal"];
    std::fs::create_dir(&path).unwrap();
    refused(&home, &[], &switch, "machine.yaml must be a regular file");
    std::fs::remove_dir(&path).unwrap();
    std::fs::write(&path, [0xff]).unwrap();
    refused(&home, &[], &switch, "cannot read machine.yaml");
    assert_eq!(std::fs::read(path).unwrap(), [0xff]);
}

#[test]
fn role_switch_explains_a_file_in_place_of_a_personal_folder() {
    let home = Home::new(&[QUIET, ("jobs", "keep")]);
    let switch = ["machine", "set", "corporate"];
    refused(&home, &[], &switch, "cannot read jobs/ as a folder");
    assert_eq!(home.read("jobs"), "keep");
    assert!(!home.data.join("machine.yaml").exists());
}

#[test]
fn an_unreadable_empty_folder_is_not_evidence_of_job_data() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new(&[QUIET]);
    let jobs = home.data.join("jobs");
    std::fs::create_dir(&jobs).unwrap();
    std::fs::set_permissions(&jobs, std::fs::Permissions::from_mode(0o100)).unwrap();
    let (code, out) = said(&home, &[], &["machine", "set", "corporate"]);
    std::fs::set_permissions(&jobs, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(code, 2, "{out}");
    assert!(
        out.contains("cannot read jobs/") && !out.contains("job-hunt data found"),
        "{out}"
    );
    assert!(!home.data.join("machine.yaml").exists());
}

#[test]
fn overlapping_plugin_terms_allow_a_native_role_change() {
    let home = Home::new(&[QUIET]);
    let source = plugin(&home, "synthetic", "sensitive_terms: terms.txt\n");
    std::fs::write(Path::new(&source).join("terms.txt"), "alpha\namber\n").unwrap();
    home.ok(NOW, &["plugin", "add", &source]);
    let switch = ["machine", "set", "personal"];
    assert_eq!(home.ok(NOW, &switch), "role set: personal\n");
    assert_eq!(yaml(&home, "machine.yaml")["role"], "personal");

    // Union redaction hides both overlapping parts of the printed role.
    home.write("sensitive-terms.txt", "perso\nsonal\n");
    assert_eq!(home.ok(NOW, &switch), "role set: [REDACTED]\n");
    assert_eq!(yaml(&home, "machine.yaml")["role"], "personal");
}

#[test]
fn unreadable_terms_stop_a_role_change_before_any_write() {
    let home = Home::new(&[QUIET]);
    std::fs::create_dir(home.data.join("sensitive-terms.txt")).unwrap();
    let before = tree(&home.data);
    for role in ["personal", "corporate"] {
        // Intentional difference: never hand over to a writer before redaction works.
        let (code, out) = said(&home, &[], &["machine", "set", role]);
        assert_eq!(code, 2, "{out}");
        assert!(out.contains("private terms"), "{out}");
        assert_eq!(tree(&home.data), before);
    }
}

#[test]
fn a_refusal_with_unreadable_terms_never_blames_machine_settings() {
    let home = Home::new(&[QUIET, ("jobs/kept.yaml", "keep")]);
    std::fs::create_dir(home.data.join("sensitive-terms.txt")).unwrap();
    let (code, out) = said(&home, &[], &["machine", "set", "corporate"]);
    assert_eq!(code, 2, "{out}");
    assert!(
        out.contains("private terms") && !out.contains("machine.yaml"),
        "{out}"
    );
    assert_eq!(home.read("jobs/kept.yaml"), "keep");
}

#[test]
fn a_cv_blocks_the_switch_before_linked_or_damaged_yaml_can_hand_over() {
    for name in ["profile.yaml", "goals.yaml"] {
        let home = Home::new(&[QUIET, ("career-ops/cv.md", "Synthetic CV")]);
        let switch = ["machine", "set", "corporate"];
        let path = home.data.join(name);
        let target = home.base.join("synthetic.yaml");
        std::fs::write(&target, "{}\n").unwrap();
        std::os::unix::fs::symlink(target, &path).unwrap();
        refused(&home, &[], &switch, "error:");
        assert!(path.is_symlink());
        std::fs::remove_file(&path).unwrap();
        home.write(name, "\u{feff}\u{feff}broken: [");
        refused(&home, &[], &switch, "error:");
        assert!(!home.data.join("machine.yaml").exists());
        assert_eq!(home.read("career-ops/cv.md"), "Synthetic CV");
    }
}

#[test]
fn only_after_checking_personal_paths_can_both_commands_hand_over_yaml() {
    for name in ["profile.yaml", "goals.yaml"] {
        let home = Home::new(&[QUIET]);
        let path = home.data.join(name);
        let target = home.base.join("synthetic.yaml");
        std::fs::write(&target, "{}\n").unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        for linked in [true, false] {
            if !linked {
                std::fs::remove_file(&path).unwrap();
                home.write(name, "\u{feff}\u{feff}{}\n");
            }
            let before = tree(&home.data);
            for args in [
                &["machine", "set", "corporate"][..],
                &["machine", "new-user"],
            ] {
                let (code, out) = said(&home, &[], args);
                assert_eq!(code, 64, "{name} {args:?}: {out}");
                assert_eq!(path.is_symlink(), linked);
                assert_eq!(tree(&home.data), before);
            }
        }
    }
}

#[test]
fn new_user_skips_the_switch_on_an_existing_corporate_machine() {
    let home = Home::new(&[QUIET, CORPORATE, ("career-ops/cv.md", "Synthetic CV")]);
    refused(
        &home,
        &[],
        &["machine", "new-user"],
        "install the company plugin first",
    );
    assert_eq!(home.read("machine.yaml"), CORPORATE.1);
    assert_eq!(home.read("career-ops/cv.md"), "Synthetic CV");
}

#[test]
fn the_switch_names_a_link_and_leaves_all_reports_alone() {
    // Intentional difference: name a personal folder link before checking its contents.
    let outputs = ["out/strategy.md", "out/reports/run.html", "out/reports"];
    for name in ["jobs", "tutor"].into_iter().chain(outputs) {
        let home = Home::new(&[QUIET, ("out/progress.html", "keep")]);
        let link = home.data.join(name);
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        let target = home.base.join("synthetic");
        std::fs::write(&target, "linked report").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let (code, out) = said(&home, &[], &["machine", "set", "corporate"]);
        assert_eq!(code, 2, "{out}");
        assert!(
            out.contains(name) && out.contains("this is a link"),
            "{out}"
        );
        assert!(!out.contains("reports folder"), "{out}");
        assert_eq!(std::fs::read_link(link).unwrap(), target);
        assert_eq!(text(&target), "linked report");
        assert_eq!(home.read("out/progress.html"), "keep");
        assert!(!home.data.join("machine.yaml").exists());
    }
}

#[test]
fn new_user_refuses_a_linked_cv_before_plugin_readiness_without_writes() {
    let home = Home::new(&[QUIET]);
    let plugin = home.base.join("plugin");
    home.ok(
        NOW,
        &[
            "plugin",
            "new",
            "Zyxquo",
            "--dir",
            plugin.to_str().unwrap(),
            "--no-prompt",
        ],
    );
    assert!(home.data.join("plugins.lock.json").is_file());
    let cv = home.base.join("synthetic.md");
    std::fs::write(&cv, "Synthetic CV").unwrap();
    let link = home.data.join("career-ops/cv.md");
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&cv, &link).unwrap();
    let before = tree(&home.data);
    let original = tree(&plugin);
    let (code, out) = said(
        &home,
        &[],
        &[
            "machine",
            "new-user",
            "--email",
            "sample@example.com",
            "--name",
            "Synthetic",
        ],
    );
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("career-ops/"), "{out}");
    assert_eq!(std::fs::read_link(link).unwrap(), cv);
    assert_eq!(tree(&home.data), before);
    assert_eq!(tree(&plugin), original);
    assert!(readiness(&home, "no job-hunt folders").starts_with("FAIL"));
}

// Python does not check career-ops, so a hand-over would bypass the guard.
#[test]
fn a_link_in_place_of_the_cv_or_its_folder_blocks_the_switch_natively() {
    for path in ["career-ops", "career-ops/cv.md"] {
        let home = Home::new(&[QUIET]);
        let link = home.data.join(path);
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        let folder = home.base.join("synthetic");
        std::fs::create_dir(&folder).unwrap();
        let cv = folder.join("cv.md");
        std::fs::write(&cv, "Synthetic CV").unwrap();
        let target = if path.ends_with(".md") { &cv } else { &folder };
        std::os::unix::fs::symlink(target, &link).unwrap();
        refused(&home, &[], &["machine", "set", "corporate"], "career-ops/");
        assert!(!home.data.join("machine.yaml").exists());
        assert!(link.is_symlink());
        assert_eq!(std::fs::read_to_string(cv).unwrap(), "Synthetic CV");
    }
}

/// A legacy `.cbk` backup of a personal home with these files.
fn backup(files: &[(&str, &str)]) -> (Home, PathBuf) {
    let home = Home::new(files);
    let key = home.base.join("backup.key");
    let archives = home.base.join("archives");
    let written = write_legacy_fixture(&home.data, &key, &[archives], "20261202T100000Z").unwrap();
    (home, written[0].clone())
}

/// `backup restore` on a corporate machine that holds the backup's key.
fn restore_on_corporate(corporate: &Home, from: &Home, archive: &Path, to: &Path) -> (i32, String) {
    let key = from.base.join("backup.key").display().to_string();
    let envs = [("CAREERBREW_KEY_FILE", key.as_str())];
    let args = [
        "backup",
        "restore",
        archive.to_str().unwrap(),
        to.to_str().unwrap(),
    ];
    said(corporate, &envs, &args)
}

#[test]
fn a_restore_on_a_corporate_machine_refuses_every_form_of_job_hunt_data() {
    for (file, body) in [
        ("profile.yaml", "name: Sam Example\ntarget_salary: 1\n"),
        ("profile.yaml", "name: Sam Example\n\"target_salary\": 1\n"),
        (
            "profile.yaml",
            "{name: Sam Example, want_to_learn: [rust]}\n",
        ),
        ("profile.yaml", "- not\n- a mapping\n"),
        ("profile.yaml", "null\n"),
        ("profile.yaml", "# a note\n~\n"),
        ("profile.yaml", "name: [unclosed\n"),
        ("out/strategy.md", "made-up plan\n"),
        ("out/reports/run-1.html", "<p>made-up</p>\n"),
        ("out/interview-acme.md", "made-up notes\n"),
        ("Jobs/tracker.yaml", "jobs: []\n"),
        ("career-ops/cv.md", "Synthetic CV"),
        ("tutor/attempts.jsonl", "{}\n"),
        (
            "goals.yaml",
            "queue:\n- {id: a, kind: interview, title: Made-up loop, company: Example Co}\n",
        ),
        (
            "goals.yaml",
            "queue: []\nhistory:\n- {id: b, kind: job-search, title: Made-up search}\n",
        ),
        ("goals.yaml", "- not\n- a mapping\n"),
    ] {
        let (from, archive) = backup(&[(file, body)]);
        let to = from.base.join("dest");
        let corporate = Home::new(&[CORPORATE]);
        let (code, out) = restore_on_corporate(&corporate, &from, &archive, &to);
        assert!(code != 0 && code != 64, "{file} {body}: {code} {out}");
        assert!(out.contains("job-hunt data"), "{file} {body}: {out}");
        assert!(!to.exists(), "{file} {body}");
    }
}

#[test]
fn a_work_backup_restores_on_corporate_and_the_new_folder_is_corporate() {
    let (from, archive) = backup(&[
        ("machine.yaml", "role: personal\n"),
        ("profile.yaml", "name: Sam Example\n"),
        ("out/standup.html", "<p>made-up</p>\n"),
    ]);
    let to = from.base.join("fresh");
    let corporate = Home::new(&[CORPORATE]);
    let (code, out) = restore_on_corporate(&corporate, &from, &archive, &to);
    assert_eq!(code, 0, "{out}");
    assert_eq!(text(&to.join("profile.yaml")), "name: Sam Example\n");
    assert_eq!(text(&to.join("out/standup.html")), "<p>made-up</p>\n");
    assert!(text(&to.join("machine.yaml")).contains("corporate"));

    // A personal machine writes no role into the restored folder.
    let plain = from.base.join("plain");
    let args = [
        "backup",
        "restore",
        archive.to_str().unwrap(),
        plain.to_str().unwrap(),
    ];
    from.ok(NOW, &args);
    assert!(plain.join("profile.yaml").is_file());
    assert!(!plain.join("machine.yaml").exists());
}

#[test]
fn a_literal_token_is_named_and_never_shown() {
    let connectors = "connectors:\n  - {kind: slack, token: xoxp-literal}\n";
    let home = Home::new(&[("work/connectors.yaml", connectors)]);
    let (_, first) = said(&home, &[], &["work", "collect"]);
    let (_, report) = said(&home, &[], &["report", "latest", "--run", "work-collect"]);
    let out = format!("{first}{report}");
    assert!(out.contains("never a literal value"), "{out}");
    assert!(!out.contains("xoxp-literal"), "{out}");
    let page = home.data.join("out/reports/latest.html");
    assert!(!text(&page).contains("xoxp-literal"));
}

/// A `restic` stand-in: one snapshot dated 2 December, one more dated a day
/// later when the repository holds `later`, and a note of each pruning.
fn fake_restic(home: &Home) -> String {
    use std::os::unix::fs::PermissionsExt;
    let tool = home.base.join("bin/restic");
    std::fs::create_dir_all(tool.parent().unwrap()).unwrap();
    let script = r#"#!/bin/sh
set -eu
repo=$3
id=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
later=
case "$4" in
  init) /bin/mkdir -p "$repo/snapshots"; : > "$repo/config" ;;
  --json)
    case "$5" in
      backup)
        /usr/bin/tar -cf "$repo/pending" --null -T -
        printf '{"message_type":"summary","snapshot_id":"%s"}\n' "$id" ;;
      snapshots)
        [ ! -e "$repo/later" ] || later=',{"time":"2026-12-03T10:00:00Z","id":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}'
        printf '[{"time":"2026-12-02T10:00:00Z","original":"%s","id":"%s"}%s]\n' "$id" "$id" "$later" ;;
      *) exit 1 ;;
    esac ;;
  restore) /bin/mkdir -p "$8"; /usr/bin/tar -xf "$repo/pending" -C "$8" ;;
  tag) /bin/cp "$repo/pending" "$repo/snapshots/$id" ;;
  forget) : > "$repo/pruned" ;;
  *) exit 1 ;;
esac
"#;
    std::fs::write(&tool, script).unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    format!("{}:/usr/bin:/bin", tool.parent().unwrap().display())
}

/// `backup create` into `<home>/repository` through the stand-in.
fn create_backup(home: &Home) -> (i32, String, PathBuf) {
    let path = fake_restic(home);
    let repository = home.base.join("repository");
    let envs = [
        ("CAREERBREW_BACKUP_DIRS", repository.to_str().unwrap()),
        ("PATH", path.as_str()),
    ];
    let (code, out) = said(home, &envs, &["backup", "create"]);
    (code, out, repository)
}

// #3295: ten backups of an emptied folder pruned every backup that held records.
#[test]
fn a_backup_of_a_folder_with_no_owner_records_is_refused() {
    let home = Home::new(&[("logs/events.jsonl", "{}\n")]);
    let (code, out, repository) = create_backup(&home);
    assert_ne!(code, 0, "{out}");
    assert!(
        out.contains("No owner records found. Check CAREERBREW_HOME. Previous backups kept."),
        "{out}"
    );
    assert!(!out.contains("backup written"), "{out}");
    assert!(!repository.exists(), "a refusal wrote to the repository");

    // Finder files and an unused lock are no records either.
    let finder = Home::new(&[
        (".DS_Store", "x"),
        ("work/.DS_Store", "x"),
        ("work/feed/.lock", ""),
    ]);
    let (code, out, repository) = create_backup(&finder);
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("No owner records found."), "{out}");
    assert!(!repository.exists(), "a refusal wrote to the repository");
}

// #3295: after the clock moved back, pruning removed the backup just written.
#[test]
fn a_backup_dated_before_an_earlier_one_prunes_nothing() {
    let home = Home::new(&[("work/note.md", "made-up\n")]);
    let (code, out, repository) = create_backup(&home);
    assert_eq!(code, 0, "{out}");
    assert!(repository.join("pruned").is_file(), "{out}");
    assert!(!out.contains("Clock moved backward"), "{out}");

    std::fs::remove_file(repository.join("pruned")).unwrap();
    std::fs::write(repository.join("later"), "").unwrap();
    let (code, out, _) = create_backup(&home);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("backup written and verified"), "{out}");
    assert!(
        out.contains("Clock moved backward. New backup kept. Pruning skipped."),
        "{out}"
    );
    assert!(!repository.join("pruned").exists(), "pruned: {out}");
}

// #3309: a snapshot written while the clock ran ahead stayed "the latest".
#[test]
fn backup_verify_passes_over_a_snapshot_dated_in_the_future() {
    let home = Home::new(&[("work/note.md", "made-up\n")]);
    let (code, out, repository) = create_backup(&home);
    assert_eq!(code, 0, "{out}");
    // Every listed snapshot now carries the tags the reader asked for.
    let tool = home.base.join("bin/restic");
    let script = text(&tool).replace(
        "  --json)\n",
        r#"  --json)
    tags=$(printf '"%s"' "$9" | sed 's/,/","/g')
    printf '[{"time":"2999-01-01T00:00:00Z","id":"%064d","tags":[%s]},{"time":"2026-12-02T10:00:00Z","id":"%s","tags":[%s]}]\n' 7 "$tags" "$id" "$tags"
    exit 0
"#,
    );
    std::fs::write(&tool, script).unwrap();
    let path = format!("{}:/usr/bin:/bin", tool.parent().unwrap().display());
    let envs = [
        ("CAREERBREW_BACKUP_DIRS", repository.to_str().unwrap()),
        ("PATH", path.as_str()),
    ];
    let (code, out) = said(&home, &envs, &["backup", "verify"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains(&format!("ok: {}", "a".repeat(64))), "{out}");
}

// #3309: run pages and a stopped write made an empty folder pass for records.
#[test]
fn written_pages_and_temporary_files_are_no_owner_records() {
    let home = Home::new(&[
        ("out/reports/run-1.html", "made-up\n"),
        ("work/.note.md.42.0a1b2c3d.tmp", "made-up\n"),
    ]);
    let (code, out, repository) = create_backup(&home);
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("No owner records found."), "{out}");
    assert!(!repository.exists(), "a refusal wrote to the repository");

    // A file the owner named `.tmp` is still a record.
    let named = Home::new(&[("work/draft.tmp", "made-up\n")]);
    let (code, out, _) = create_backup(&named);
    assert_eq!(code, 0, "{out}");
}

// #3295: two names that differ in letter case left one file and said two.
/// A Linux disk that reads `A.md` and `a.md` as one name needs a mount, which
/// the hosted runner allows.
#[cfg(target_os = "linux")]
#[test]
fn a_restore_of_two_names_one_disk_reads_as_one_restores_nothing() {
    use std::os::unix::fs::MetadataExt;
    struct Mounted(PathBuf);
    impl Drop for Mounted {
        fn drop(&mut self) {
            let _ = std::process::Command::new("sudo")
                .args(["-n", "umount"])
                .arg(&self.0)
                .status();
        }
    }
    let sudo = |args: &[&std::ffi::OsStr]| {
        std::process::Command::new("sudo")
            .arg("-n")
            .args(args)
            .status()
            .is_ok_and(|status| status.success())
    };
    let (from, archive) = backup(&[("work/A.md", "first\n"), ("work/a.md", "second\n")]);

    // A disk that keeps the two names apart restores both, as before.
    let apart = from.base.join("apart");
    let (code, out) = restore_on_corporate(&from, &from, &archive, &apart);
    assert_eq!(code, 0, "{out}");
    assert_eq!(text(&apart.join("work/A.md")), "first\n");
    assert_eq!(text(&apart.join("work/a.md")), "second\n");

    let image = from.base.join("fat.img");
    std::fs::File::create(&image)
        .unwrap()
        .set_len(16 << 20)
        .unwrap();
    let disk = from.base.join("disk");
    std::fs::create_dir(&disk).unwrap();
    let owner = std::fs::metadata(&disk).unwrap();
    let options = format!(
        "loop,uid={},gid={},umask=077,quiet",
        owner.uid(),
        owner.gid()
    );
    let mounted = sudo(&["mkfs.vfat".as_ref(), image.as_os_str()])
        && sudo(&[
            "mount".as_ref(),
            "-t".as_ref(),
            "vfat".as_ref(),
            "-o".as_ref(),
            options.as_ref(),
            image.as_os_str(),
            disk.as_os_str(),
        ]);
    if !mounted {
        assert!(
            std::env::var_os("GITHUB_ACTIONS").is_none(),
            "the runner must allow the vfat mount"
        );
        return;
    }
    let _mounted = Mounted(disk.clone());

    let used = disk.join("used");
    std::fs::create_dir(&used).unwrap();
    std::fs::write(used.join("keep.md"), "live\n").unwrap();
    for dest in [disk.join("recovered"), used.clone()] {
        let (code, out) = restore_on_corporate(&from, &from, &archive, &dest);
        assert_ne!(code, 0, "{dest:?}: {out}");
        assert!(
            out.contains("Two archive names collide on this disk. Nothing restored."),
            "{dest:?}: {out}"
        );
        assert!(!out.contains("restored 2"), "{out}");
    }
    let names = |folder: &Path| {
        std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&used), ["keep.md"]);
    assert_eq!(names(&disk), ["used"]);

    // Two folders that the disk reads as one hold both files, as before.
    let (from, archive) = backup(&[("Work/x.md", "first\n"), ("work/y.md", "second\n")]);
    // The folder on the folding disk holds a file, so the restore writes in place.
    std::fs::create_dir(disk.join("merged")).unwrap();
    std::fs::write(disk.join("merged/keep.md"), "live\n").unwrap();
    for dest in [disk.join("merged"), from.base.join("merged")] {
        let (code, out) = restore_on_corporate(&from, &from, &archive, &dest);
        assert_eq!(code, 0, "{dest:?}: {out}");
        assert_eq!(text(&dest.join("Work/x.md")), "first\n");
        assert_eq!(text(&dest.join("work/y.md")), "second\n");
    }
    assert_eq!(names(&disk.join("merged/work")).len(), 2);
}

// #3295: whether two Unicode forms of é are one name is the disk's rule.
#[test]
fn a_restore_of_two_unicode_forms_follows_the_disk() {
    // Each spelling lies in its own folder before packing: a disk that reads
    // them as one name would keep only one file.
    let from = Home::new(&[]);
    let parts = [
        ("one", "work/caf\u{e9}.md", "first\n"),
        ("two", "work/cafe\u{301}.md", "second\n"),
    ];
    let mut tar = std::process::Command::new("/usr/bin/tar");
    tar.env("COPYFILE_DISABLE", "1").args(["-czf", "-"]);
    for (folder, name, content) in parts {
        let folder = from.base.join(folder);
        std::fs::create_dir_all(folder.join("work")).unwrap();
        std::fs::write(folder.join(name), content).unwrap();
        tar.arg("-C").arg(folder).arg(name);
    }
    let packed = tar.output().unwrap();
    assert!(packed.status.success(), "{packed:?}");
    let written = careerbrew_vault::synthetic_transfer::write_legacy_raw(
        &packed.stdout,
        &from.data,
        &from.base.join("backup.key"),
        &[from.base.join("archives")],
        "20261202T100000Z",
    )
    .unwrap();
    let archive = written[0].clone();
    let ask = from.base.join("ask");
    std::fs::create_dir(&ask).unwrap();
    std::fs::write(ask.join("caf\u{e9}"), "").unwrap();
    let one = ask.join("cafe\u{301}").exists();
    let dest = from.base.join("restored");
    let (code, out) = restore_on_corporate(&from, &from, &archive, &dest);
    if one {
        assert_ne!(code, 0, "{out}");
        assert!(
            out.contains("Two archive names collide on this disk. Nothing restored."),
            "{out}"
        );
        assert!(!dest.exists(), "{out}");
    } else {
        assert_eq!(code, 0, "{out}");
        assert_eq!(text(&dest.join("work/caf\u{e9}.md")), "first\n");
        assert_eq!(text(&dest.join("work/cafe\u{301}.md")), "second\n");
    }
}

// #3295: only the folders that get a file need to take a new one.
#[test]
fn a_restore_writes_nothing_in_a_read_only_top_folder() {
    use std::os::unix::fs::PermissionsExt;
    // The archive holds no top-level file: that folder takes none.
    let from = Home::new(&[("work/note.md", "made-up\n")]);
    std::fs::remove_file(from.data.join(".plaintext")).unwrap();
    let key_path = from.base.join("backup.key");
    let targets = [from.base.join("archives")];
    let written =
        write_legacy_fixture(&from.data, &key_path, &targets, "20261202T100000Z").unwrap();
    let archive = written[0].clone();
    from.write(".plaintext", "");
    let used = from.base.join("used");
    std::fs::create_dir_all(used.join("work")).unwrap();
    let mode = |mode| std::fs::set_permissions(&used, std::fs::Permissions::from_mode(mode));
    mode(0o500).unwrap();
    let key = from.base.join("backup.key").display().to_string();
    let args = [
        "backup",
        "restore",
        archive.to_str().unwrap(),
        used.to_str().unwrap(),
    ];
    let (code, out) = said(&from, &[("CAREERBREW_KEY_FILE", key.as_str())], &args);
    mode(0o700).unwrap();
    assert_eq!(code, 0, "{out}");
    assert_eq!(text(&used.join("work/note.md")), "made-up\n");
    assert_eq!(std::fs::read_dir(used.join("work")).unwrap().count(), 1);
}

// #3295: a backup made while `data edit` was open kept its plaintext copy.
#[test]
fn a_backup_leaves_out_the_copy_of_an_open_edit() {
    let home = Home::new(&[
        ("work/note.md", "made-up\n"),
        (".edit/tmpAbc/note.md", "plaintext copy\n"),
        ("work/.edit/kept.md", "a record\n"),
    ]);
    let (code, out, repository) = create_backup(&home);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("Backup complete. Temporary editing files excluded."),
        "{out}"
    );
    let listed = std::process::Command::new("/usr/bin/tar")
        .arg("-tf")
        .arg(repository.join("snapshots").join("a".repeat(64)))
        .output()
        .unwrap();
    let listed = String::from_utf8_lossy(&listed.stdout);
    assert!(
        !listed.lines().any(|line| line.starts_with(".edit")),
        "{listed}"
    );
    assert!(listed.contains("work/.edit/kept.md"), "{listed}");

    let quiet = Home::new(&[("work/note.md", "made-up\n")]);
    std::fs::create_dir(quiet.data.join(".edit")).unwrap();
    let (code, out, _) = create_backup(&quiet);
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("editing files"), "{out}");

    // Only the folder holds editing copies. A file of that name is a record.
    let file = Home::new(&[("work/note.md", "made-up\n"), (".edit", "a record\n")]);
    let (code, out, repository) = create_backup(&file);
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("editing files"), "{out}");
    let listed = std::process::Command::new("/usr/bin/tar")
        .arg("-tf")
        .arg(repository.join("snapshots").join("a".repeat(64)))
        .output()
        .unwrap();
    let listed = String::from_utf8_lossy(&listed.stdout);
    assert!(listed.lines().any(|line| line == ".edit"), "{listed}");
    let kept = std::process::Command::new("/usr/bin/tar")
        .arg("-xOf")
        .arg(repository.join("snapshots").join("a".repeat(64)))
        .arg(".edit")
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&kept.stdout), "a record\n");
}

#[test]
fn repairs_are_automatic_and_the_retired_word_keeps_the_normal_plan() {
    for home in [Home::new(&[QUIET]), Home::new(&[QUIET, CORPORATE])] {
        let normal = mode(&home, "");
        for old in ["setup", "corporate", "corporate-setup"] {
            assert!(normal["arguments"].get(old).is_none());
            assert_eq!(mode(&home, old), normal);
        }
    }
}
