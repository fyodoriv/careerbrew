//! Recorded day-start preflight and sign-in cases,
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
        let step = json!({"step": "/t", "verify": verify});
        let error = careerbrew_workday::steps::entry(&step, "plugin:x").unwrap_err();
        assert!(
            error.message.contains("names its interpreter"),
            "{verify}: {error:?}"
        );
    }
    for verify in [".venv/bin/python -m unittest", "uv run python -m unittest"] {
        assert_eq!(check(verify), None);
        let step = json!({"step": "/t", "verify": verify});
        let normalized = careerbrew_workday::steps::entry(&step, "plugin:x").unwrap();
        assert_eq!(normalized["verify"], verify);
    }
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
