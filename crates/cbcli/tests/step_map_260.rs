//! `tests/unit/test_issue_260.py`: recorded preflight and sign-in cases,
//! and the checks of a step's `verify` and the start settings.
mod common;
#[path = "common/day_home.rs"]
mod day_home;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/seed.rs"]
pub mod seed;
use common::*;
use oracle::{assert_same, prepare_setup};
use serde_json::json;
use std::fs;

const NOW: &str = "2026-10-28T09:00:00+00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
type Files = &'static [(&'static str, &'static str)];

fn recorded(id: &'static str, files: Files) -> Home {
    let mut h = prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    });
    day_home::day_tools(&mut h);
    h
}

fn step(h: &Home, args: &[&str]) {
    assert_same(h, args, true, &args.join(" "));
    seed::snapshot(h);
}

const SIGNIN: (&str, &str) = (
    "settings.yaml",
    "timezone: Etc/UTC\nwork_checkouts: []\nwork_signin_probe: sh -c 'test -f \"$HOME/.synth-signed-in\"'\nwork_steps:\n- {step: /review, uses: [browser:sso]}\n- {step: /drafts, uses: [browser:sso, 'slack-draft:team']}\n- {step: /notes, scope: notes}\n- {step: /after-review, scope: x, after: /review}\n",
);

#[test]
fn a_failed_probe_asks_once_and_the_start_record_survives() {
    strict(NOW);
    let h = recorded("map-signin", &[PLAIN, SIGNIN]);
    let run: &[&str] = &["day", "run", "--json"];
    let start: &[&str] = &["day", "start"];
    let update: &[&str] = &["day", "update", "/careerbrew", "--status", "running"];
    for args in [run, start, run, &["day", "render"], update, start, run] {
        step(&h, args);
    }
    let snap = h.home.parent().unwrap().with_file_name("snap");
    for home in [h.home.clone(), snap.join("home")] {
        fs::write(home.join(".synth-signed-in"), "").unwrap();
    }
    step(&h, start);
    step(&h, run);
}

#[test]
fn the_preflight_names_each_trap() {
    strict(NOW);
    const GNU: &str = "echo 'sed (GNU sed) 4.9'";
    const BSD: &str = "echo 'sed: illegal option -- -' >&2; exit 1";
    const ODD: &str = "echo 'unexpected error'; exit 1";
    const SED: &str = "echo /synthetic/bin/sed";
    const PY: &str = "echo /synthetic/bin/python3";
    // (id, shell, sed, bash major, `command -v sed`, `command -v python3`)
    #[rustfmt::skip]
    let cases: [(&'static str, &str, &str, &str, &str, &str); 7] = [
        ("map-trap-zsh", "/bin/zsh", GNU, "3", SED, PY),
        ("map-trap-bsd", "/bin/bash", BSD, "5", SED, PY),
        ("map-trap-no-python", "/bin/bash", BSD, "5", SED, "exit 1"),
        ("map-trap-no-sed", "/bin/bash", "exit 127", "5", "exit 1", PY),
        ("map-trap-broken-sed", "/bin/bash", "exit 127", "5", SED, PY),
        ("map-trap-odd-sed", "/bin/bash", ODD, "5", SED, PY),
        ("map-trap-no-bash", "/bin/bash", GNU, "", SED, PY),
    ];
    for (id, shell, sed, major, lookup, python) in cases {
        let mut h = recorded(id, &[PLAIN, ("settings.yaml", "timezone: Etc/UTC\n")]);
        let sh = format!("case \"$2\" in\n'command -v sed') {lookup} ;;\n'command -v python3') {python} ;;\n*) exec /bin/sh \"$@\" ;;\nesac");
        let bash = format!("echo {major}");
        fake_tools(&mut h, &[("sed", sed), ("bash", &bash), ("sh", &sh)]);
        with_env(&mut h, "SHELL", shell);
        for args in [&["day", "start", "--json"][..], &["day", "start"]] {
            assert_same(&h, args, true, id);
        }
    }
}

#[test]
fn the_shell_traps_file_names_each_safe_form() {
    let file = repo().join("skills/careerbrew-work-day/shell-traps.md");
    let traps = fs::read_to_string(file).unwrap();
    #[rustfmt::skip]
    let needles = ["${=F}", "declare -A", "sed -i ''", "$VAR", "uv run python -m unittest", ".venv/bin/python"];
    for needle in needles {
        assert!(traps.contains(needle), "{needle}");
    }
}

#[test]
fn a_verify_with_a_bare_python_is_refused() {
    let check = |verify: &str| {
        let steps = json!([{"step": "/t", "verify": verify}]);
        careerbrew_setup::plugins::work_step_error(Some(&steps), "plugin:x")
    };
    #[rustfmt::skip]
    let bare = ["python3 -m unittest", "python -m pytest", "env python3 -m unittest", "python3.12 -m unittest", "sh -c 'python3 -m unittest'", "/usr/bin/env -S VAR=1 python3 -m x", "/bin/sh -c 'python3 -m x'"];
    for verify in bare {
        let why = check(verify).unwrap_or_default();
        assert!(why.contains("names its interpreter"), "{verify}: {why}");
    }
    assert_eq!(check(".venv/bin/python -m unittest"), None);
    assert_eq!(check("uv run python -m unittest"), None);
}

#[test]
fn the_start_settings_are_checked() {
    use careerbrew_web::setting_values::{check, Checked};
    for (key, raw, part) in [
        ("work_checkouts", "relative/path", "full path"),
        ("work_signin_probe", "sh -c 'oops", "unclosed quote"),
    ] {
        assert!(
            matches!(check(key, raw), Some(Checked::Refused(why)) if why.contains(part)),
            "{key}"
        );
    }
}

/// `app` is behind until it is merged. `plugin-src` and `managed-clone` are
/// two checkouts of one remote.
const CHECKOUTS_GIT: &str = r#"dir=""
while [ "$1" = -C ]; do dir="$2"; shift 2; done
top="$FAKE_TOP"; url=git@github.com:synth-owner/careerbrew.git
for name in app plugin-src managed-clone; do
  case "$dir" in *"/$name"|*"/$name"/*) top="${dir%%/$name*}/$name"; url=git@github.com:synth-owner/team.git ;; esac
done
case "$top" in */app) url="" ;; esac
commit=111111111111; counts='0\t0'
case "$top" in
*/app) if [ -f "$HOME/.synth-merged" ]; then commit=222222222222; else counts='0\t2'; fi ;;
esac
case "$*" in
"rev-parse --show-toplevel") echo "$top" ;;
"config --get remote.origin.url") if [ -n "$url" ]; then echo "$url"; else exit 1; fi ;;
"rev-parse --short=12 HEAD") echo "$commit" ;;
"symbolic-ref --quiet --short HEAD") echo main ;;
"rev-parse --abbrev-ref --symbolic-full-name @{u}") echo origin/main ;;
"status --porcelain --untracked-files=no") : ;;
"fetch --quiet --no-tags") exit 0 ;;
"rev-list --left-right --count HEAD...@{u}") printf "$counts\n" ;;
"merge --ff-only --quiet @{u}") : > "$HOME/.synth-merged" ;;
*) exit 1 ;;
esac"#;

fn checkouts_home(id: &'static str, files: Files) -> Home {
    let mut h = recorded(id, files);
    fake_tools(&mut h, &[("git", CHECKOUTS_GIT)]);
    h
}

/// Writes one file, under `data/` or `home/`, into the live home and into the
/// copy that every run restores.
fn put(h: &Home, rel: &str, text: &str) {
    let live = h.home.parent().unwrap();
    for root in [live.to_owned(), live.with_file_name("snap")] {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

#[test]
fn a_behind_checkout_is_fast_forwarded() {
    strict(NOW);
    const SETTINGS: &str = "timezone: Etc/UTC\nwork_checkouts: [~/app]\n";
    let h = checkouts_home("map-behind", &[PLAIN, ("settings.yaml", SETTINGS)]);
    put(&h, "home/app/README.md", "synthetic\n");
    step(&h, &["day", "start"]);
    step(&h, &["day", "run", "--json"]);
}

#[test]
fn a_browser_step_asks_nothing_without_a_probe_and_nothing_else_needs_one() {
    strict(NOW);
    let cases: [(&'static str, Files); 2] = [
        (
            "map-no-probe",
            &[
                PLAIN,
                (
                    "settings.yaml",
                    "timezone: Etc/UTC\nwork_checkouts: []\nwork_steps:\n- {step: /a, uses: [browser:sso]}\n",
                ),
            ],
        ),
        (
            "map-no-signin",
            &[
                PLAIN,
                (
                    "settings.yaml",
                    "timezone: Etc/UTC\nwork_checkouts: []\nwork_signin_probe: 'false'\nwork_steps: [/a]\n",
                ),
            ],
        ),
    ];
    for (id, files) in cases {
        let h = recorded(id, files);
        step(&h, &["day", "start", "--json"]);
    }
}

/// A plugin step comes from the plugin's folder, a linked skill from the clone
/// that it links into. A URL plugin and a copied command have no source. A
/// pipe sees each plugin folder as a label.
#[test]
fn each_step_names_its_source_and_a_pipe_sees_labels() {
    strict(NOW);
    const SETTINGS: &str =
        "timezone: Etc/UTC\nwork_checkouts: [careerbrew]\nwork_steps: [/notes, /copied]\n";
    let h = checkouts_home("map-sources", &[PLAIN, ("settings.yaml", SETTINGS)]);
    let live = h.home.parent().unwrap();
    let manifest = |name: &str, step: &str| {
        format!(
            "name: {name}\nversion: '1'\nwork_steps: [{{step: {step}, scope: team}}]\nprovides: {{skills: skills}}\n"
        )
    };
    let folder = live.join("home/plugin-src");
    let lock = json!({"plugins": {
        "start-co": {"name": "start-co", "version": "1", "origin": "plugin:start-co", "local_path": folder},
        "url-co": {"name": "url-co", "version": "1", "origin": "plugin:url-co"},
    }});
    put(&h, "data/plugins.lock.json", &lock.to_string());
    for (name, step) in [("start-co", "/team-sync"), ("url-co", "/url-step")] {
        let skill = &step[1..];
        let at = format!("data/plugins/{name}");
        put(
            &h,
            &format!("{at}/careerbrew-plugin.yaml"),
            &manifest(name, step),
        );
        put(
            &h,
            &format!("{at}/skills/{skill}/SKILL.md"),
            "---\nname: s\n---\n",
        );
    }
    put(
        &h,
        "home/plugin-src/skills/team-sync/SKILL.md",
        "---\nname: s\n---\n",
    );
    put(
        &h,
        "home/managed-clone/skills/notes/SKILL.md",
        "---\nname: notes\n---\n",
    );
    put(&h, "home/.claude/commands/copied.md", "# copied\n");
    for root in [live.to_owned(), live.with_file_name("snap")] {
        fs::create_dir_all(root.join("home/.claude/skills")).unwrap();
        std::os::unix::fs::symlink(
            "../../managed-clone/skills/notes",
            root.join("home/.claude/skills/notes"),
        )
        .unwrap();
    }
    let mut h = h;
    let commands = h.home.join(".claude/commands").display().to_string();
    with_env(&mut h, "CAREERBREW_COMMANDS_DIR", &commands);
    step(&h, &["day", "run", "--json"]);
    step(&h, &["day", "start", "--json"]);
    step(&h, &["day", "start"]);
}

/// A saved start record with rows of an older form stays in the plan. The
/// writers save sorted keys.
#[test]
fn saved_warning_and_older_rows_stay_in_the_plan() {
    strict(NOW);
    let day = r#"{"day": "2026-10-28", "handled": {}, "rows": [], "start": {"at": "2026-10-28T08:00:00+00:00", "handoff": {"from": "", "items": []}, "preflight": [{"check": "shell", "ok": true, "safe": "use an array", "status": "warn", "value": "zsh"}, {"check": "legacy", "ok": false, "safe": "legacy guidance", "value": "old"}, {"check": "mcp synthetic", "ok": false, "safe": "repair", "value": "failed"}, {"check": "normal", "ok": true, "safe": "none", "value": "ok"}], "refresh": [], "signin": {"status": "none needed", "steps": [], "why": ""}}}"#;
    const SETTINGS: &str = "timezone: Etc/UTC\nwork_checkouts: []\n";
    let h = recorded("map-old-rows", &[PLAIN, ("settings.yaml", SETTINGS)]);
    put(&h, "data/day/work-2026-10-28.json", day);
    step(&h, &["day", "run", "--json"]);
}

/// The MCP rows exist only on macOS. Their rule is checked on every system.
#[test]
fn a_failed_mcp_server_row_fails() {
    let rows = careerbrew_setup::preflight::check_rows(
        &json!({"synth": {"command": "synth-missing"}}),
        &json!({"servers": {"synth": {"command_found": false}}}),
        "",
    );
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["ok"], json!(false), "{rows:?}");
}
