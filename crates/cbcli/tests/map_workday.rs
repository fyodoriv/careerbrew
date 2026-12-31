//! Unit test map rows of the work-day runner (#2088). The native program runs
//! on a made-up home. No Python runs.
mod port_home;

use port_home::Home;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const NOW: &str = "2026-10-28T09:00:00+00:00";
const NEXT_DAY: &str = "2026-10-29T09:00:00+00:00";
const CANARIES: [&str; 2] = ["zq-canary-one", "zq-canary-two"];

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn settings(extra: &str) -> Home {
    let body = format!("timezone: Etc/UTC\nrun_pages: false\n{extra}");
    Home::new(&[("settings.yaml", &body)])
}

/// The exit code and everything printed.
fn said(home: &Home, args: &[&str]) -> (i32, String) {
    let (code, out, err) = home.run(NOW, args);
    (code, format!("{out}{err}"))
}

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Installs a plugin from a made-up source folder with these files.
fn add_plugin(home: &Home, extra: &str, files: &[(&str, &str)]) -> (i32, String) {
    let source = home.base.join("source");
    let manifest = format!("name: steps-co\nversion: 1.0.0\n{extra}");
    put(&source.join("careerbrew-plugin.yaml"), &manifest);
    for (name, text) in files {
        put(&source.join(name), text);
    }
    said(home, &["plugin", "add", source.to_str().unwrap()])
}

/// Installs a plugin that ships commands, with a stand-in `agentbrew`.
fn add_commands_plugin(home: &Home, extra: &str, files: &[(&str, &str)]) -> (i32, String) {
    use std::os::unix::fs::PermissionsExt;
    let tool = home.base.join("bin/agentbrew");
    put(&tool, "#!/bin/sh\nexit 0\n");
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    let source = home.base.join("source");
    let manifest = format!("name: steps-co\nversion: 1.0.0\n{extra}");
    put(&source.join("careerbrew-plugin.yaml"), &manifest);
    for (name, text) in files {
        put(&source.join(name), text);
    }
    let path = format!("{}:/usr/bin:/bin", home.base.join("bin").display());
    let args = ["plugin", "add", source.to_str().unwrap()];
    let (code, out, err) = home.run_with(NOW, &[("PATH", path.as_str())], &args);
    (code, format!("{out}{err}"))
}

fn plan(home: &Home, now: &str) -> Value {
    home.json(now, &["day", "run", "--json"])
}

fn step<'a>(plan: &'a Value, name: &str) -> &'a Value {
    let steps = plan["steps"].as_array().unwrap();
    let found = steps.iter().find(|row| row["step"] == json!(name));
    found.unwrap_or_else(|| panic!("no step {name}: {plan}"))
}

fn row<'a>(plan: &'a Value, name: &str) -> &'a Value {
    let rows = plan["dashboard"]["rows"].as_array().unwrap();
    let found = rows.iter().find(|row| row["step"] == json!(name));
    found.unwrap_or_else(|| panic!("no row {name}: {plan}"))
}

/// The path of a step, with `~` as the made-up home.
fn path_of(home: &Home, plan: &Value, name: &str) -> PathBuf {
    let path = step(plan, name)["path"].as_str();
    let path = path.unwrap_or_else(|| panic!("{name} has no file: {plan}"));
    match path.strip_prefix("~/") {
        Some(rest) => home.base.join(rest),
        None => PathBuf::from(path),
    }
}

#[test]
fn old_step_names_prefer_the_part_to_a_stale_agent_command() {
    let home = settings("work_steps: [/careerbrew-checkup, /careerbrew-grind]\n");
    let names = [
        ("careerbrew", "app"),
        ("careerbrew-checkup", "checkup"),
        ("careerbrew-grind", "grind"),
    ];
    for (name, _) in names {
        put(
            &home.base.join(format!(".claude/commands/{name}.md")),
            "stale",
        );
    }
    let got = plan(&home, NOW);
    for (name, part) in names {
        assert!(path_of(&home, &got, &format!("/{name}"))
            .ends_with(format!("skills/careerbrew-work-day/parts/{part}.md")));
    }
}

#[test]
fn a_plugin_keeps_its_own_checkup_step() {
    let home = settings("");
    let (code, out) = add_commands_plugin(
        &home,
        "work_steps: [/careerbrew-checkup]\nprovides: {commands: commands}\n",
        &[("commands/careerbrew-checkup.md", "Plugin checkup")],
    );
    assert_eq!(code, 0, "{out}");
    let got = plan(&home, NOW);
    assert_eq!(step(&got, "/careerbrew-checkup")["from"], "plugin:steps-co");
    assert!(path_of(&home, &got, "/careerbrew-checkup").ends_with("commands/careerbrew-checkup.md"));
}

#[test]
fn the_plan_is_careerbrew_then_settings_then_plugins() {
    let home = settings("");
    home.ok(
        NOW,
        &["config", "set", "work_steps", "standup, /review-prs"],
    );
    let steps = "work_steps: [/review-prs, {step: team-sync}]\n";
    let (code, out) = add_plugin(&home, steps, &[]);
    assert_eq!(code, 0, "{out}");
    let got = plan(&home, NOW);
    let listed: Vec<(&str, &str)> = got["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row["step"].as_str().unwrap(), row["from"].as_str().unwrap()))
        .collect();
    assert_eq!(
        listed,
        [
            ("/careerbrew", "careerbrew"),
            ("/standup", "settings"),
            ("/review-prs", "settings"),
            ("/team-sync", "plugin:steps-co"),
        ]
    );
    assert!(
        path_of(&home, &got, "/careerbrew").ends_with("skills/careerbrew-work-day/parts/app.md")
    );
    assert_eq!(got["dashboard"]["title"], json!("Work day Wed Oct 28"));
    let rows = got["dashboard"]["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    assert!(rows.iter().all(|row| row["status"] == json!("waiting")));
    assert_eq!(got["machine"], json!("personal"));
    assert!(got["rule"].as_str().unwrap().contains("draft"), "{got}");
}

#[test]
fn a_bad_step_declaration_is_refused_and_nothing_is_saved() {
    let home = settings("");
    let before = home.read("settings.yaml");
    for bad in ["/ok, not a step", "/a:..:..:secrets"] {
        let (code, out) = said(&home, &["config", "set", "work_steps", bad]);
        assert!(code != 0 && out.contains("step"), "{bad}: {code} {out}");
        assert_eq!(home.read("settings.yaml"), before, "{bad}");
    }
    let (code, out) = add_plugin(&home, "work_steps: /not-a-list\n", &[]);
    assert!(code != 0 && out.contains("work_steps"), "{code} {out}");
    assert!(!home.data.join("plugins/steps-co").exists());

    // A mapping without `step:` stops the day plan (ledger refuse).
    let home = settings("work_steps: [{name: /x}]\n");
    for args in [
        &["day", "run", "--json"][..],
        &["day", "update", "/careerbrew", "--status", "done"],
    ] {
        let (code, out) = said(&home, args);
        assert!(code != 0 && out.contains("step"), "{args:?}: {code} {out}");
    }
    assert!(!home.data.join("day/work-2026-10-28.json").exists());
}

#[test]
fn day_render_names_the_story_on_a_bad_step_list() {
    let home = settings("work_steps: /not-a-list\n");
    let (code, out) = said(&home, &["day", "render"]);
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("work_steps") && out.contains("US-94"), "{out}");
    assert!(!home.data.join("out/reports").exists());
    // Any other value that is no list stops it too, and an empty text is no
    // step, as `steps.validate` reads them.
    for bad in ["work_steps: 5\n", "work_steps: {step: /x}\n"] {
        let home = settings(bad);
        let (code, out) = said(&home, &["day", "render"]);
        assert_eq!(code, 2, "{bad}: {out}");
        assert!(out.contains("US-94"), "{bad}: {out}");
        assert!(!home.data.join("out/reports").exists(), "{bad}");
    }
    for none in ["work_steps: ''\n", "work_steps: null\n"] {
        let (code, out) = said(&settings(none), &["day", "render"]);
        assert_eq!(code, 0, "{none}: {out}");
    }
}

#[test]
fn a_plugins_own_command_and_skill_are_found() {
    let home = settings("");
    let extra = "work_steps: [/team-sync, /acme-review, /standup]\nprovides: {commands: commands, skills: skills}\n";
    let user_only = "---\nname: standup\ndisable-model-invocation: true\n---\n";
    let files = [
        ("commands/team-sync.md", "# team sync\n"),
        ("commands/standup.md", "# standup\n"),
        (
            "skills/acme-review/SKILL.md",
            "---\nname: acme-review\n---\n",
        ),
        ("skills/standup/SKILL.md", user_only),
    ];
    let (code, out) = add_commands_plugin(&home, extra, &files);
    assert_eq!(code, 0, "{out}");
    let got = plan(&home, NOW);
    assert!(path_of(&home, &got, "/team-sync").ends_with("commands/team-sync.md"));
    assert!(path_of(&home, &got, "/acme-review").ends_with("acme-review/SKILL.md"));
    // A skill comes before a command of the same name, and its flag is read.
    assert!(path_of(&home, &got, "/standup").ends_with("standup/SKILL.md"));
    assert_eq!(step(&got, "/standup")["user_only"], json!(true));
    assert_eq!(step(&got, "/team-sync")["user_only"], json!(false));
}

#[test]
fn update_writes_one_row_and_refuses_bad_input() {
    let home = settings("work_steps: [/standup]\n");
    let done = [
        "day",
        "update",
        "standup",
        "--status",
        "done",
        "--summary",
        "made-up summary",
        "--link",
        "https://example.com/pr/1",
    ];
    home.ok(NOW, &done);
    home.ok(
        NOW,
        &["day", "update", "/standup", "--needs-you", "pick one"],
    );
    let got = plan(&home, NOW);
    let saved = row(&got, "/standup");
    assert_eq!(saved["status"], json!("done"), "{saved}");
    assert_eq!(saved["ended"], json!(NOW), "{saved}");
    assert_eq!(row(&got, "/careerbrew")["status"], json!("waiting"));
    let state = home.read("day/work-2026-10-28.json");
    let document: Value = serde_json::from_str(&state).unwrap();
    let rows = document["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    let expected = json!({
        "step": "/standup",
        "status": "done",
        "summary": "made-up summary",
        "needs_you": "pick one",
        "link": "https://example.com/pr/1",
        "at": NOW,
        "started": "",
        "attempt": 0,
        "retry": false,
        "timed_out": false,
        "verify": "",
        "error_class": "",
        "next": "",
        "ended": NOW,
        "seconds": null
    });
    assert_eq!(rows[0], expected);

    let long = "x".repeat(201);
    for (args, want) in [
        (
            &["day", "update", "/nope", "--status", "done"][..],
            "not in today's plan",
        ),
        (
            &["day", "update", "/standup", "--status", "finished"],
            "finished",
        ),
        (
            &["day", "update", "/standup", "--link", "file:///etc/hosts"],
            "http",
        ),
        (&["day", "update", "/standup", "--summary", &long], "200"),
        (&["day", "update", "/standup"], "nothing to change"),
    ] {
        let (code, out) = said(&home, args);
        assert!(code != 0 && out.contains(want), "{args:?}: {code} {out}");
        assert_eq!(home.read("day/work-2026-10-28.json"), state, "{args:?}");
    }
    let (_, unknown) = said(&home, &["day", "update", "/nope", "--status", "done"]);
    assert!(unknown.contains("US-94"), "{unknown}");
    let (_, empty) = said(&home, &["day", "update", "/standup"]);
    assert!(empty.contains("US-94"), "{empty}");

    // Rows are kept per day.
    let next = plan(&home, NEXT_DAY);
    assert_eq!(row(&next, "/standup")["status"], json!("waiting"));
}

#[test]
fn row_text_shows_on_the_page_and_to_a_granted_agent_only() {
    // Pages stay on here: `day render` writes the report.
    let body = "timezone: Etc/UTC\nwork_steps: [/standup, /review-prs, /deploy]\n";
    let home = Home::new(&[("settings.yaml", body)]);
    let summary = format!("met {}", CANARIES[0]);
    let ask = format!("approve the {} draft", CANARIES[1]);
    home.ok(
        NOW,
        &[
            "day",
            "update",
            "/careerbrew",
            "--status",
            "done",
            "--summary",
            &summary,
        ],
    );
    home.ok(
        NOW,
        &[
            "day",
            "update",
            "/standup",
            "--status",
            "running",
            "--needs-you",
            &ask,
        ],
    );
    home.ok(
        NOW,
        &[
            "day",
            "update",
            "/deploy",
            "--status",
            "failed",
            "--link",
            "https://example.com/ci/9",
            "--error-class",
            "network",
        ],
    );

    let hidden = home.ok(NOW, &["day", "run", "--json"]);
    assert!(
        !CANARIES.iter().any(|canary| hidden.contains(canary)),
        "{hidden}"
    );
    let got: Value = serde_json::from_str(&hidden).unwrap();
    assert_eq!(
        *row(&got, "/careerbrew"),
        json!({"step": "/careerbrew", "status": "done", "at": NOW, "needs_you": false,
               "started": "", "attempt": 0, "overdue": false, "verify": "",
               "error_class": "", "next": "", "ended": NOW, "seconds": null,
               "median": null, "slow": false})
    );
    assert_eq!(row(&got, "/standup")["needs_you"], json!(true));

    let (_, rendered) = said(&home, &["day", "render"]);
    for secret in [CANARIES[0], CANARIES[1], "example.com/ci"] {
        assert!(!rendered.contains(secret), "{secret}: {rendered}");
    }
    let page = std::fs::read_to_string(home.data.join("out/reports/latest.html")).unwrap();
    for canary in CANARIES {
        assert!(page.contains(canary), "{canary}: {page}");
    }

    let summary = home.ok(NOW, &["report", "latest", "--json"]);
    for secret in [CANARIES[0], CANARIES[1], "example.com/ci"] {
        assert!(!summary.contains(secret), "{secret}: {summary}");
    }
    let run: Value = serde_json::from_str(&summary).unwrap();
    let ids = |kind: &str| {
        let items = run[kind].as_array().unwrap();
        let ids = items.iter().map(|item| item["id"].as_str().unwrap());
        ids.map(str::to_owned).collect::<Vec<_>>()
    };
    assert_eq!(ids("done"), ["/careerbrew"], "{summary}");
    assert_eq!(ids("blockers"), ["/deploy"], "{summary}");
    assert_eq!(ids("next"), ["ask-/standup", "/review-prs"], "{summary}");
    assert_eq!(run["counts"]["needs_you"], json!(1), "{summary}");
    assert_eq!(run["status"], json!("blocked"), "{summary}");

    let grant = "policy:\n  agent_may_read_business: true\n";
    let (code, out) = add_plugin(&home, grant, &[]);
    assert_eq!(code, 0, "{out}");
    let shown = home.ok(NOW, &["day", "run", "--json"]);
    assert!(
        shown.contains(CANARIES[0]),
        "a granted agent sees the text: {shown}"
    );
}

// Python reads such a file as empty, today's and yesterday's (#2413).
#[test]
fn a_status_file_that_is_no_mapping_reads_as_empty() {
    for file in ["day/work-2026-10-28.json", "day/work-2026-10-27.json"] {
        for body in ["[\"not\", \"an\", \"object\"]", "null", "0"] {
            let home = settings("");
            home.write(file, body);
            let got = plan(&home, NOW);
            assert_eq!(
                row(&got, "/careerbrew")["status"],
                json!("waiting"),
                "{body}"
            );
            assert_eq!(home.read(file), body, "day run writes no status file");
            let update = ["day", "update", "/careerbrew", "--status", "running"];
            let (code, out) = said(&home, &update);
            assert_eq!(code, 0, "{file} {body}: {out}");
            let got = plan(&home, NOW);
            assert_eq!(
                row(&got, "/careerbrew")["status"],
                json!("running"),
                "{body}"
            );
        }
    }
}

#[test]
fn shared_and_native_skills_and_old_short_names_resolve() {
    let home = settings("work_steps: [/native-only, /shared-only, /learn-project]\n");
    for (folder, name) in [(".codex", "native-only"), (".agents", "shared-only")] {
        let file = home
            .base
            .join(folder)
            .join("skills")
            .join(name)
            .join("SKILL.md");
        put(&file, "---\ndescription: Made up.\n---\n");
    }
    let got = plan(&home, NOW);
    for (folder, name) in [(".codex", "native-only"), (".agents", "shared-only")] {
        let want = format!("~/{folder}/skills/{name}/SKILL.md");
        assert_eq!(step(&got, &format!("/{name}"))["path"], json!(want));
    }
    let old = path_of(&home, &got, "/learn-project");
    assert!(
        old.ends_with("skills/careerbrew-learn-project/SKILL.md"),
        "{old:?}"
    );
}

#[test]
fn a_plugin_step_takes_its_own_file_and_never_a_host_copy() {
    let home = settings("");
    let skill = "skills/private-review/SKILL.md";
    for host in [".claude", ".codex"] {
        put(&home.base.join(host).join(skill), "another owner\n");
    }
    let extra = "work_steps: [/private-review]\nprovides: {skills: skills}\n";
    let (code, out) = add_plugin(&home, extra, &[(skill, "---\ndescription: Own.\n---\n")]);
    assert_eq!(code, 0, "{out}");
    let installed = home.data.join("plugins/steps-co").join(skill);
    let got = plan(&home, NOW);
    assert_eq!(path_of(&home, &got, "/private-review"), installed);

    std::fs::remove_file(&installed).unwrap();
    let got = plan(&home, NOW);
    let gone = step(&got, "/private-review");
    assert_eq!(gone["path"], Value::Null, "{gone}");
    let error = gone["source_error"].as_str().unwrap_or_default();
    assert!(error.contains("plugin source unavailable"), "{gone}");
}

#[test]
fn a_command_file_selection_resolves_without_its_siblings() {
    for selection in ["commands/team-check.md", "commands/team-*.md"] {
        let home = settings("");
        let extra = format!(
            "work_steps: [/team-check, /other-owner]\nprovides: {{commands: '{selection}'}}\n"
        );
        let files = [
            ("commands/team-check.md", "selected\n"),
            ("commands/other-owner.md", "not selected\n"),
        ];
        let (code, out) = add_commands_plugin(&home, &extra, &files);
        assert_eq!(code, 0, "{out}");
        let got = plan(&home, NOW);
        assert!(path_of(&home, &got, "/team-check").ends_with("commands/team-check.md"));
        let other = step(&got, "/other-owner");
        assert_eq!(other["path"], Value::Null, "{selection}: {other}");
        assert!(other["source_error"].is_string(), "{selection}: {other}");
    }
}

#[test]
fn work_ships_from_the_commands_folder_and_the_docs_say_who_owns_it() {
    let read = |name: &str| std::fs::read_to_string(repo().join(name)).unwrap();
    let work = read("commands/work.md");
    assert!(work.contains("careerbrew day run --json"));
    assert!(work.contains("skills/careerbrew-work-day/SKILL.md"));
    assert!(!work.to_lowercase().contains("plugin review") && !work.contains("pluginReview"));
    assert!(read("Agentfile.yaml").contains("./commands"));
    let vision = read("docs/VISION.md");
    assert!(vision.contains("No hosted service; a local web app only."));
    assert!(!vision.contains("no web UI"));
    assert!(vision.contains("work-day runner") && vision.contains("career work"));
    let readme = read("README.md");
    assert!(readme.contains("/work") && readme.contains("career work"));
}
