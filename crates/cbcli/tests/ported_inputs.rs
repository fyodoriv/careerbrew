//! Inputs that issue #1835 moved to Rust, compared with the running Python
//! CLI. The recorded step suites cannot start Python, so these live here.
#[path = "common/collector.rs"]
mod collector;
mod common;

use collector::collector;
use common::*;
use std::process::Command;

const NOW: &str = "2026-11-30T09:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");

/// What the recorded checkup suites set up: a throwaway index, the CPU
/// probe and its row, and no Python for the native side.
fn checkup_home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    let mut h = prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    });
    synthetic_index(&mut h);
    fake_tools(&mut h, &[("sysctl", "echo 0"), ("true", "exit 0")]);
    let cpu = match std::env::consts::ARCH {
        "aarch64" if cfg!(target_os = "macos") => "arm64",
        arch => arch,
    };
    h.aliases.push((
        format!("venv architecture {cpu} on {cpu} hardware"),
        "venv architecture on matching hardware",
    ));
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    h
}

/// The online run collects from the user's source, as `work collect` does.
#[test]
fn checkup_online_with_a_git_source_matches_python() {
    strict(NOW);
    let h = checkup_home(
        "handover-checkup-online",
        &[
            PLAIN,
            ZONE,
            (
                "work/sources.yaml",
                "sources: [{kind: git, path: /nonexistent, authors: [a@example.com]}]\n",
            ),
        ],
    );
    assert_same(&h, &["checkup"], true, "checkup git source");
}

/// The same with a source from an installed plugin.
#[test]
fn checkup_online_with_a_plugin_source_matches_python() {
    strict(NOW);
    let h = checkup_home("handover-checkup-plugin", &[PLAIN, ZONE]);
    let folder = h.home.join("plugin-src");
    std::fs::create_dir_all(&folder).unwrap();
    for (file, text) in [
        (
            "careerbrew-plugin.yaml",
            "name: handoverfixture\nversion: 0.1.0\ndescription: Synthetic plugin.\nprovides:\n  evidence_sources: evidence.yaml\n",
        ),
        (
            "evidence.yaml",
            "sources:\n- kind: git\n  path: /nonexistent-synthetic\n",
        ),
    ] {
        std::fs::write(folder.join(file), text).unwrap();
    }
    let mut add = Command::new(BIN);
    add.args(["plugin", "add"]).arg(&folder);
    base(&mut add, &h);
    let done = add.output().unwrap();
    assert!(done.status.success(), "plugin add: {done:?}");
    let _ = std::fs::remove_file(h.data.join("logs/events.jsonl"));
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    copy_tree(live, &snap);
    assert_same(&h, &["checkup"], true, "checkup plugin source");
}

/// A collect can move the coverage to a `.5` percent (issue #2122): one of
/// eight expected items is 12.5%. Both sides round it the same way.
#[test]
fn checkup_counts_collected_evidence_on_a_rounding_tie_like_python() {
    strict(NOW);
    let h = checkup_home(
        "handover-checkup-tie",
        &[
            PLAIN,
            (
                "settings.yaml",
                "timezone: Etc/UTC\nladder: tie\ntarget_level: senior\n",
            ),
            (
                "ladders/tie.yaml",
                "id: tie\nlevels: [senior]\ncompetencies:\n- {id: c1, name: Sample, weight: 1, signals: {keywords: [synthetic]}, expect: {senior: 8}}\n",
            ),
        ],
    );
    // Every side reads git history from the synthetic index's repository
    // (`GIT_DIR`), so the commit to collect goes there.
    let repo = h._dir.path().join("scan");
    let done = Command::new("git")
        .arg("--git-dir")
        .arg(repo.join(".git"))
        .args(["-c", "user.name=Sample", "-c", "user.email=a@example.com"])
        .args(["commit", "--quiet", "--no-verify", "--allow-empty"])
        .args(["-m", "feat: synthetic change"])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_DATE", "2026-11-29T10:00:00+00:00")
        .env("GIT_COMMITTER_DATE", "2026-11-29T10:00:00+00:00")
        .status()
        .unwrap();
    assert!(done.success(), "git commit");
    std::fs::create_dir_all(h.data.join("work")).unwrap();
    std::fs::write(
        h.data.join("work/sources.yaml"),
        format!(
            "sources: [{{kind: git, path: {}, authors: [a@example.com]}}]\n",
            repo.display()
        ),
    )
    .unwrap();
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    copy_tree(live, &snap);
    let mut python = observe(&h, &["checkup"], &Side::Python);
    let mut native = observe(&h, &["checkup"], &Side::Native);
    // The git cache records when each side saved it.
    for side in [&mut python, &mut native] {
        side.files.retain(|file| !file.starts_with("cache/"));
    }
    assert_eq!(native, python, "checkup rounding tie");
    // 12.5% was collected, not the 0% from before the collect.
    let saved = std::fs::read_to_string(h.data.join("checkup.json")).unwrap();
    assert!(saved.contains("0.125"), "{saved}");
}

/// The repo scan reads a staged picture, and an index it cannot read is a
/// failed row. Each case uses its own throwaway index.
#[test]
fn machine_ready_scans_the_index_like_python() {
    strict(NOW);
    let shot = "web/visual/__screenshots__/us-04-strategy.spec.ts/season-strategy-phone-linux.png";
    for (id, staged) in [
        ("handover-ready-shot", true),
        ("handover-ready-scan", false),
    ] {
        let mut h = prepare_setup(&Setup {
            id,
            cli: &[],
            files: &[PLAIN, ZONE],
        });
        synthetic_index(&mut h);
        // Python adds a row when this checkout has no current native build.
        // That is a fact about the test machine, so its check answers yes.
        fake_tools(
            &mut h,
            &[(
                "bash",
                "case \"$1\" in *build-native.sh) exit 0 ;; esac\nexec /bin/bash \"$@\"",
            )],
        );
        if staged {
            let mut add = Command::new("git");
            add.args(["add", "--", shot]);
            base(&mut add, &h);
            add.envs(h.env.iter().map(|(key, value)| (key, value)));
            assert!(add.status().unwrap().success());
        } else {
            let junk = h._dir.path().join("junk-index");
            std::fs::write(&junk, "not an index").unwrap();
            with_env(&mut h, "GIT_INDEX_FILE", junk.to_str().unwrap());
        }
        assert_same(&h, &["machine", "ready"], true, "machine.ready");
    }
}

/// With no off switch the numbers are saved, and after a yes they become
/// the one install event. The duration is read from the clock, so the fresh
/// cases compare everything but its digits.
#[test]
fn telemetry_record_install_without_a_switch_matches_python() {
    strict(NOW);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let started: &'static str = (now - 60_000).to_string().leak();
    let args = |started: &'static str| {
        [
            "telemetry",
            "record-install",
            "--started",
            started,
            "--ok",
            "true",
        ]
    };
    let digitless = |events: &[String]| -> Vec<String> {
        events
            .iter()
            .map(|row| match row.split_once("duration_ms\":") {
                Some((head, tail)) => {
                    let tail = tail.trim_start_matches(|c: char| c == ' ' || c.is_ascii_digit());
                    format!("{head}duration_ms\":{tail}")
                }
                None => row.clone(),
            })
            .collect()
    };
    let names = |files: &[String]| -> Vec<String> {
        files
            .iter()
            .map(|line| line.split(' ').next().unwrap().to_owned())
            .collect()
    };
    for (id, settings) in [
        ("handover-install-fresh", "{}\n"),
        ("handover-install-yes", "telemetry_consent: 'yes'\n"),
    ] {
        let files: &'static [(&'static str, &'static str)] =
            Box::leak(Box::new([PLAIN, ("settings.yaml", settings)]));
        let mut home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        with_env(&mut home, "DO_NOT_TRACK", "0");
        let want = observe(&home, &args(started), &Side::Python);
        let native = observe(&home, &args(started), &Side::Native);
        assert_eq!(native.code, want.code, "{id}: exit");
        assert_eq!(native.stdout, want.stdout, "{id}: stdout");
        assert_eq!(names(&native.files), names(&want.files), "{id}: files");
        assert_eq!(
            digitless(&native.events),
            digitless(&want.events),
            "{id}: events"
        );
        // A time long past is the same error on both sides.
        assert_same(&home, &args("1"), true, "record-install old");
    }
}

/// A missing storage key and a venv for another CPU stop the checkup with
/// one sentence, before the first write.
#[test]
fn checkup_names_a_blocked_setup_and_writes_nothing() {
    strict(NOW);
    let sealed = prepare_setup(&Setup {
        id: "handover-checkup-no-key",
        cli: &[&["init"]],
        files: &[ZONE],
    });
    let mut h = checkup_home("handover-checkup-cpu", &[PLAIN, ZONE]);
    let other = if cfg!(target_arch = "x86_64") {
        0xb7
    } else {
        0x3e
    };
    let mut head = [0u8; 20];
    head[..6].copy_from_slice(&[0x7f, b'E', b'L', b'F', 2, 1]);
    head[18] = other;
    let python = h._dir.path().join("other-cpu-python");
    std::fs::write(&python, head).unwrap();
    std::fs::set_permissions(&python, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", python.to_str().unwrap());
    let mut keyless = sealed;
    let absent = keyless._dir.path().join("no-key");
    with_env(
        &mut keyless,
        "CAREERBREW_KEY_FILE",
        absent.to_str().unwrap(),
    );
    for (home, said) in [
        (&keyless, "error: The data folder is encrypted"),
        (&h, "error: The Python in .venv is built for another CPU"),
    ] {
        restore(home);
        let mut before = Vec::new();
        walk(&home.data, &home.data, &mut before);
        let out = observe(home, &["checkup", "--offline"], &Side::Native);
        assert_eq!(out.code, Some(2), "{}", out.stdout);
        assert!(out.stdout.starts_with(said), "{}", out.stdout);
        assert!(out.events.is_empty(), "{said}");
        let mut after = out.files.clone();
        before.sort();
        after.sort();
        assert_eq!(after, before, "{said}: wrote");
    }
}

/// A parse error reads as argparse words it, at any terminal width.
#[test]
fn parser_errors_match_python_at_other_widths() {
    let h = prepare_setup(&Setup {
        id: "handover-parser",
        cli: &[],
        files: &[PLAIN],
    });
    let reg = careerbrew_cli::registry::Registry::load().unwrap();
    let mut cases: Vec<Vec<String>> = Vec::new();
    for row in &reg.rows {
        let name = row.get("name").and_then(|n| n.as_str()).unwrap();
        let words: Vec<String> = name.split('.').map(str::to_owned).collect();
        cases.push(words.clone());
        for arg in row.get("args").and_then(|a| a.as_array()).unwrap() {
            let kind = arg.get("kind").and_then(|k| k.as_str());
            let flag = arg.get("flag").and_then(|k| k.as_str());
            if let Some(flag) = flag {
                if kind == Some("int") || kind == Some("choice") {
                    let mut case = words.clone();
                    case.extend([flag.to_owned(), "zz".to_owned()]);
                    cases.push(case);
                }
            }
        }
    }
    // A switch with a value, a prefix of two flags, a wrong positional.
    cases.push(["checkup", "--offline=yes"].map(str::to_owned).to_vec());
    cases.push(["indie", "review", "--json=1"].map(str::to_owned).to_vec());
    cases.push(["start", "--no-w"].map(str::to_owned).to_vec());
    // Every command whose one positional lists choices.
    for row in &reg.rows {
        let name = row.get("name").and_then(|n| n.as_str()).unwrap();
        let args = row.get("args").and_then(|a| a.as_array()).unwrap();
        let positional: Vec<_> = args.iter().filter(|a| a.get("flag").is_none()).collect();
        if positional.len() == 1 && positional[0].get("choices").is_some() {
            let mut case: Vec<String> = name.split('.').map(str::to_owned).collect();
            case.push("zz".to_owned());
            cases.push(case);
        }
    }
    // A flag with no value after it.
    cases.push(["indie", "review", "--weeks"].map(str::to_owned).to_vec());
    cases.push(
        ["indie", "review", "--weeks", "--json"]
            .map(str::to_owned)
            .to_vec(),
    );
    // A number outside a list of numbers.
    cases.push(
        ["indie", "review", "--weeks", "30"]
            .map(str::to_owned)
            .to_vec(),
    );
    let mut served = 0;
    let mut wrong = Vec::new();
    for (at, case) in cases.iter().enumerate() {
        let columns = ["120", "50"][at % 2];
        let mut native = std::process::Command::new(BIN);
        native.args(case);
        base(&mut native, &h);
        let native = native.env("COLUMNS", columns).output().unwrap();
        // Only a parse error is compared: a command that runs is another test.
        let said = String::from_utf8_lossy(&native.stderr).into_owned();
        if native.status.code() != Some(2) || !said.starts_with("usage: ") {
            continue;
        }
        let args: Vec<&str> = case.iter().map(String::as_str).collect();
        let want = python(&h, &args)
            .env("COLUMNS", columns)
            .env("CAREERBREW_NATIVE", "off")
            .output()
            .unwrap();
        let want = String::from_utf8_lossy(&want.stderr).into_owned();
        served += 1;
        if said != want {
            wrong.push(format!("{case:?} at {columns}:\n{said}---\n{want}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {served}:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    assert!(served > 30, "only {served} errors served");
}

/// A saved page under a data folder with a space: the browser gets the same
/// escaped address from both sides.
#[test]
fn open_report_with_a_space_in_the_path_matches_python() {
    let h = prepare_setup(&Setup {
        id: "handover-open-space",
        cli: &[],
        files: &[PLAIN],
    });
    let id = "start-20261130-090000";
    let data = h.home.join("Career Reports");
    let pages = data.join("out/reports");
    std::fs::create_dir_all(&pages).unwrap();
    std::fs::write(data.join(".plaintext"), "").unwrap();
    let summary = format!(
        "{{\"id\": \"{id}\", \"run\": \"start\", \"at\": \"2026-11-30T09:00:00+00:00\", \"seq\": 1}}"
    );
    std::fs::write(pages.join(format!("{id}.json")), summary).unwrap();
    std::fs::write(pages.join(format!("{id}.html")), "<p>page</p>").unwrap();
    // A checkout with no built web app: the page file is what opens.
    let bare = h.home.join("bare-repo");
    std::fs::create_dir_all(&bare).unwrap();
    let seen = h.home.join("seen");
    let browser = h.home.join("browser");
    std::fs::write(
        &browser,
        format!("#!/bin/sh\necho \"$1\" >> {}\n", seen.display()),
    )
    .unwrap();
    std::fs::set_permissions(
        &browser,
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    let args = ["open", "--report", id];
    let run = |mut cmd: Command| {
        let _ = std::fs::remove_file(&seen);
        let out = cmd
            .env("CAREERBREW_HOME", &data)
            .env("CAREERBREW_ENCRYPT", "off")
            .env("BROWSER", &browser)
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            std::fs::read_to_string(&seen).unwrap_or_default(),
        )
    };
    let mut native = Command::new(BIN);
    native.args(args);
    base(&mut native, &h);
    native.env("CAREERBREW_NATIVE_REPO", &bare);
    let mine = run(native);
    // Python's own checkout has a built web app, so it opens that instead:
    // the address to compare is its `Path.as_uri` of the page.
    let page = pages.join(format!("{id}.html"));
    let theirs = Command::new(repo().join(".venv/bin/python"))
        .args([
            "-c",
            "import pathlib,sys; print(pathlib.Path(sys.argv[1]).as_uri())",
        ])
        .arg(&page)
        .output()
        .unwrap();
    assert_eq!(mine.0, Some(0), "{mine:?}");
    assert_eq!(mine.2, String::from_utf8_lossy(&theirs.stdout));
    assert!(mine.2.contains("Career%20Reports"), "{mine:?}");
}

/// Runs a command on a new terminal and types `argv[1]` at the question.
const ANSWER_PTY: &str = "import os, pty, sys\npid, fd = pty.fork()\nif pid == 0:\n    os.execv(sys.argv[2], sys.argv[2:])\nout = b''\nsent = False\nwhile True:\n    try:\n        chunk = os.read(fd, 65536)\n    except OSError:\n        break\n    if not chunk:\n        break\n    out += chunk\n    if not sent and b'[y/n] ' in out:\n        os.write(fd, (sys.argv[1] + '\\n').encode())\n        sent = True\n_, status = os.waitpid(pid, 0)\nsys.stdout.write(out.decode().replace('\\r\\n', '\\n'))\nsys.exit(os.waitstatus_to_exitcode(status))\n";

/// The one-time telemetry question of a bare start reads, asks and saves as
/// Python does; a second start after a no is served too.
#[test]
fn start_asks_the_telemetry_question_as_python_does() {
    let args = ["start", "--no-watch", "--no-web", "--no-refresh"];
    for answer in ["n", ""] {
        let h = prepare_setup(&Setup {
            id: "handover-start-question",
            cli: &[],
            files: &[PLAIN],
        });
        let venv = repo().join(".venv/bin/python");
        let run = |native: bool| {
            let mut cmd = Command::new(&venv);
            cmd.arg("-c").arg(ANSWER_PTY).arg(answer);
            if native {
                cmd.arg(BIN).args(args);
            } else {
                cmd.arg(&venv).args(["-m", "careerbrew"]).args(args);
            }
            base(&mut cmd, &h);
            cmd.env_remove("DO_NOT_TRACK")
                .env("CAREERBREW_POSTHOG_KEY", "phc_canary")
                .env("CAREERBREW_TELEMETRY_URL", "http://127.0.0.1:9");
            if native {
                cmd.env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
            } else {
                cmd.env("CAREERBREW_NATIVE", "off");
            }
            let out = cmd.output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout).into_owned();
            assert_eq!(out.status.code(), Some(0), "{answer:?}: {text}");
            let asked = text.find("careerbrew: share").map(|from| {
                let tail = &text[from..];
                let end = tail.find("\nchange a default").or(tail.find("\npage: "));
                tail[..end.unwrap_or(tail.len())].to_owned()
            });
            let state = std::fs::read_to_string(h.data.join("telemetry.json")).unwrap();
            let settings = std::fs::read_to_string(h.data.join("settings.yaml")).unwrap();
            (asked, state, settings)
        };
        restore(&h);
        let theirs = run(false);
        restore(&h);
        let mine = run(true);
        assert!(mine.0.is_some(), "{answer:?}: no question");
        assert_eq!(mine, theirs, "{answer:?}");
        if answer == "n" {
            // Served again with the saved no, and no second question.
            let again = run(true);
            assert_eq!(again.0, None);
        }
    }
}

/// A save that fails at the question names the file to check, in both
/// programs. The file is damaged, or replaced by a folder, while the question
/// waits.
#[test]
fn a_failed_save_at_the_telemetry_question_names_the_file() {
    let args = ["start", "--no-watch", "--no-web", "--no-refresh"];
    // `ANSWER_PTY`, which damages `argv[2]` before it types the answer.
    let damage = "        p, k = sys.argv[2], sys.argv[3]\n        if k == 'folder':\n            os.path.exists(p) and os.remove(p)\n            os.mkdir(p)\n        else:\n            open(p, 'w').write('{')\n        os.write(fd,";
    let script = ANSWER_PTY
        .replace("sys.argv[2], sys.argv[2:]", "sys.argv[4], sys.argv[4:]")
        .replace("        os.write(fd,", damage);
    let mut wrong = Vec::new();
    let answer_lost = "error: could not save the answer; check telemetry.json, then retry";
    let time_lost =
        "error: saved the answer, but not the consent time; check telemetry.json, then retry";
    let settings_lost =
        "error: could not save settings.yaml; check the settings file and local data key, then retry";
    let cases = [
        ("y", "telemetry.json", "text", answer_lost),
        ("n", "telemetry.json", "text", time_lost),
        ("y", "telemetry.json", "folder", answer_lost),
        ("n", "telemetry.json", "folder", time_lost),
        ("y", "settings.yaml", "text", settings_lost),
        ("n", "settings.yaml", "text", settings_lost),
        ("y", "settings.yaml", "folder", settings_lost),
        ("n", "settings.yaml", "folder", settings_lost),
    ];
    for (answer, file, kind, expected) in cases {
        let h = prepare_setup(&Setup {
            id: "handover-start-question-failed",
            cli: &[],
            files: &[PLAIN],
        });
        let venv = repo().join(".venv/bin/python");
        for native in [false, true] {
            restore(&h);
            let mut cmd = Command::new(&venv);
            cmd.arg("-c")
                .arg(&script)
                .arg(answer)
                .arg(h.data.join(file))
                .arg(kind);
            if native {
                cmd.arg(BIN).args(args);
            } else {
                cmd.arg(&venv).args(["-m", "careerbrew"]).args(args);
            }
            base(&mut cmd, &h);
            cmd.env_remove("DO_NOT_TRACK")
                .env("CAREERBREW_POSTHOG_KEY", "phc_canary")
                .env("CAREERBREW_TELEMETRY_URL", "http://127.0.0.1:9");
            if native {
                cmd.env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
            } else {
                cmd.env("CAREERBREW_NATIVE", "off");
            }
            let out = cmd.output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout);
            let case = format!("native {native}, {answer}, {file} {kind}");
            assert!(text.contains("careerbrew: share"), "{case}: {text}");
            // The question may share its line with the error.
            let said = text
                .lines()
                .find_map(|line| line.find("error: ").map(|at| &line[at..]));
            if said != Some(expected) {
                wrong.push(format!("{case}: said {said:?}"));
            }
            // Python's `start` reads the settings again after the question
            // and stops there.
            let stops = !native && file == "settings.yaml";
            if !stops && out.status.code() != Some(0) {
                wrong.push(format!("{case}: exit {:?}", out.status.code()));
            }
            let settings = std::fs::read_to_string(h.data.join("settings.yaml"));
            if settings.is_ok_and(|text| text.contains("telemetry_consent: 'yes'")) {
                wrong.push(format!("{case}: saved a yes"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// After a saved yes a terminal start stays native, asks nothing and stamps
/// a yes that has no time, as Python does. Today's send try is already used,
/// so neither side sends.
#[test]
fn a_start_on_a_terminal_after_a_yes_is_served() {
    strict(NOW);
    let args = ["start", "--no-watch", "--no-web", "--no-refresh"];
    // A served `settings.yaml` holds the example's settings too.
    let example = std::fs::read_to_string(repo().join("profile/examples/settings.yaml")).unwrap();
    let settings = format!("{example}telemetry_consent: 'yes'\n");
    for (id, state) in [
        (
            "start-yes-stamped",
            "{\"last_attempt_day\": \"2026-11-30\", \"offset\": 0, \"telemetry_consent_time\": \"2026-11-01T09:00:00+00:00\"}",
        ),
        ("start-yes-plain", "{\"last_attempt_day\": \"2026-11-30\"}"),
    ] {
        let h = prepare_setup(&Setup {
            id,
            cli: &[],
            files: &[],
        });
        let data = h._dir.path().join("snap/data");
        std::fs::create_dir_all(&data).unwrap();
        let yes = ("settings.yaml", settings.as_str());
        for (name, body) in [PLAIN, yes, ("telemetry.json", state)] {
            std::fs::write(data.join(name), body).unwrap();
        }
        let venv = repo().join(".venv/bin/python");
        let run = |native: bool| {
            restore(&h);
            let mut cmd = Command::new(&venv);
            cmd.arg("-c").arg(ANSWER_PTY).arg("");
            if native {
                cmd.arg(BIN).args(args);
            } else {
                cmd.arg(&venv).args(["-m", "careerbrew"]).args(args);
            }
            base(&mut cmd, &h);
            cmd.env_remove("DO_NOT_TRACK")
                .env("CAREERBREW_POSTHOG_KEY", "phc_canary");
            if native {
                cmd.env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
            } else {
                cmd.env("CAREERBREW_NATIVE", "off");
            }
            let out = cmd.output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout).into_owned();
            assert_eq!(out.status.code(), Some(0), "{id} {native}: {text}");
            assert!(!text.contains("careerbrew: share"), "{id}: {text}");
            let saved = std::fs::read_to_string(h.data.join("telemetry.json")).unwrap();
            let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
            let mut saved = saved.as_object().unwrap().clone();
            // A new stamp holds the clock and the log's length at that moment.
            if id == "start-yes-plain" {
                for name in ["telemetry_consent_time", "offset"] {
                    assert!(saved.remove(name).is_some(), "{id} {native}: {name}");
                }
            }
            saved
        };
        assert_eq!(run(true), run(false), "{id}");
    }
}

/// `changes --fetch` with nothing to download is the plain check: the
/// baseline, the answer and the saved snapshot match Python's.
#[test]
fn changes_fetch_with_no_page_to_download_matches_python() {
    for strategy in [
        None,
        Some("{\"tiers\": {\"reach\": [{\"company\": \"Canary Co\"}]}}"),
    ] {
        let files: &'static [(&'static str, &'static str)] = match strategy {
            None => &[PLAIN, ZONE],
            Some(_) => &[
                PLAIN,
                ZONE,
                (
                    "jobs/strategy.json",
                    "{\"tiers\": {\"reach\": [{\"company\": \"Canary Co\"}]}}",
                ),
            ],
        };
        let mut h = prepare_setup(&Setup {
            id: "handover-changes-fetch",
            cli: &[],
            files,
        });
        with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
        assert_same(&h, &["changes", "--fetch"], true, "fetch, nothing to read");
    }
}

/// A cycle on a home with the owner's own profile: the same answer and the
/// same day log as Python's. CPU time and memory differ by run.
#[test]
fn watch_once_with_an_own_profile_matches_python() {
    let mut h = prepare_setup(&Setup {
        id: "handover-watch-profile",
        cli: &[&["init"]],
        files: &[
            PLAIN,
            (
                "profile.yaml",
                "name: Canary Owner\ncurrent_level: senior\ntarget_level: staff\n",
            ),
        ],
    });
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    with_env(&mut h, "CAREERBREW_NOTIFY", "off");
    let run = |side: &Side| {
        let out = observe(&h, &["day", "watch", "once"], side);
        let answer = out.stdout.split(", ").next().unwrap().to_owned();
        let mut logs: Vec<(String, String)> = std::fs::read_dir(h.data.join("day"))
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("log-"))
            .map(|name| {
                let text = std::fs::read_to_string(h.data.join("day").join(&name)).unwrap();
                // Times and resource figures differ by run.
                (name, text.replace(|c: char| c.is_ascii_digit(), "#"))
            })
            .collect();
        logs.sort();
        (out.code, answer, logs)
    };
    let theirs = run(&Side::Python);
    let mine = run(&Side::Native);
    assert_eq!(mine.0, Some(0), "{}", mine.1);
    assert_eq!(mine, theirs);
}

/// An unknown option or a spare word: the top parser's usage and message.
#[test]
fn unrecognized_arguments_match_python() {
    let h = prepare_setup(&Setup {
        id: "handover-unknown",
        cli: &[],
        files: &[PLAIN],
    });
    for args in [
        &["checkup", "--bogus"][..],
        &["checkup", "--offline", "--bogus=1", "--other"],
        &["checkup", "now"],
        &["changes", "one", "two"],
        &["time", "report", "--verbose"],
        &["work", "priority", "set", "acme", "extra", "--rank", "2"],
        &["work", "priority", "set", "--rank", "2", "acme", "extra"],
    ] {
        // The top parser's usage wraps at the width too.
        for columns in ["80", "50"] {
            let mut native = Command::new(BIN);
            native.args(args);
            base(&mut native, &h);
            native
                .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
                .env("COLUMNS", columns);
            let native = native.output().unwrap();
            let mut want = python(&h, args);
            want.env("CAREERBREW_NATIVE", "off").env("COLUMNS", columns);
            let want = want.output().unwrap();
            assert_eq!(native.status.code(), want.status.code(), "{args:?}");
            assert_eq!(
                String::from_utf8_lossy(&native.stderr),
                String::from_utf8_lossy(&want.stderr),
                "{args:?} at {columns}"
            );
        }
    }
}

/// An unknown notification id: the same error and event as Python, and no
/// server or browser.
#[test]
fn notify_open_of_an_unknown_id_matches_python() {
    let mut h = prepare_setup(&Setup {
        id: "handover-notify-unknown",
        cli: &[],
        files: &[PLAIN, ZONE],
    });
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    assert_same(&h, &["notify", "open", "n-canary"], true, "unknown id");
}

/// A word that names no command of its group, at every group.
#[test]
fn unknown_commands_match_python() {
    let h = prepare_setup(&Setup {
        id: "handover-unknown-command",
        cli: &[],
        files: &[PLAIN],
    });
    let reg = careerbrew_cli::registry::Registry::load().unwrap();
    let mut groups: Vec<String> = Vec::new();
    for row in &reg.rows {
        let name = row.get("name").and_then(|n| n.as_str()).unwrap();
        let words: Vec<&str> = name.split('.').collect();
        for taken in 1..=words.len() {
            let path = words[..taken].join(" ");
            let group = reg
                .help(&path)
                .is_some_and(|page| page.split("\n\n").next().unwrap().contains("} ..."));
            if group && !groups.contains(&path) {
                groups.push(path);
            }
        }
    }
    let mut wrong = Vec::new();
    for (at, group) in groups.iter().enumerate() {
        let columns = ["80", "120", "50"][at % 3];
        let mut args: Vec<&str> = group.split_whitespace().collect();
        args.push("zz");
        let mut native = Command::new(BIN);
        native.args(&args);
        base(&mut native, &h);
        native
            .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
            .env("COLUMNS", columns);
        let native = native.output().unwrap();
        let mut want = python(&h, &args);
        want.env("CAREERBREW_NATIVE", "off").env("COLUMNS", columns);
        let want = want.output().unwrap();
        let said = String::from_utf8_lossy(&native.stderr).into_owned();
        let want_said = String::from_utf8_lossy(&want.stderr).into_owned();
        if said != want_said || native.status.code() != want.status.code() {
            wrong.push(format!("{args:?}:\n{said}---\n{want_said}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {}:\n{}",
        wrong.len(),
        groups.len(),
        wrong.join("\n")
    );
    assert!(groups.len() > 30, "only {} groups", groups.len());
}

const CORPORATE: (&str, &str) = ("machine.yaml", "role: corporate\n");
const DEMO_LOCK: (&str, &str) = (
    "plugins.lock.json",
    r#"{"plugins": {"demo": {"origin": "plugin:demo"}}}"#,
);
const DEMO_HOSTS: (&str, &str) = (
    "plugins/demo/careerbrew-plugin.yaml",
    "name: demo\nversion: '1'\npolicy:\n  allowed_hosts: [example.invalid]\n",
);

/// A home's id, its files and the collector it names.
type Collector = (
    &'static str,
    &'static [(&'static str, &'static str)],
    &'static str,
);

/// A corporate machine sends only to a host the policy lists by name: no
/// list, a subdomain of a listed name and loopback all stay closed.
#[test]
fn a_corporate_machine_needs_its_collector_listed_by_name() {
    strict(NOW);
    let cases: [Collector; 3] = [
        (
            "handover-corporate-no-list",
            &[PLAIN, CORPORATE],
            "https://collector.example.invalid",
        ),
        (
            "handover-corporate-subdomain",
            &[PLAIN, CORPORATE, DEMO_LOCK, DEMO_HOSTS],
            "https://sub.example.invalid",
        ),
        (
            "handover-corporate-loopback",
            &[PLAIN, CORPORATE],
            "http://127.0.0.1:9",
        ),
    ];
    for (id, files, url) in cases {
        let mut h = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        with_env(&mut h, "DO_NOT_TRACK", "0");
        with_env(&mut h, "CAREERBREW_POSTHOG_KEY", "phc_synthetic0000");
        with_env(&mut h, "CAREERBREW_TELEMETRY_URL", url);
        for args in [&["telemetry", "on"], &["telemetry", "send"]] {
            let theirs = observe(&h, args, &Side::Python);
            let mine = observe(&h, args, &Side::Native);
            assert_eq!(mine, theirs, "{id} {args:?}");
        }
    }
}

/// A new home with no key and nothing sealed yet is not blocked: Python makes
/// the key on the first write.
#[test]
fn checkup_on_a_new_home_without_a_key_is_not_blocked() {
    strict(NOW);
    let mut h = checkup_home("handover-checkup-new-home", &[ZONE]);
    let absent = h._dir.path().join("no-key-yet");
    with_env(&mut h, "CAREERBREW_KEY_FILE", absent.to_str().unwrap());
    let out = observe(&h, &["checkup", "--offline"], &Side::Native);
    // Only a finished run prints its count: a crash or a refusal does not.
    assert!(matches!(out.code, Some(0 | 1)), "{}", out.stdout);
    assert!(out.stdout.contains(" passed"), "{}", out.stdout);
}

/// A `telemetry off` during the first batch stops the later ones, and the
/// cursor stays after the batch that was sent.
#[test]
fn telemetry_send_stops_when_consent_is_withdrawn() {
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "handover-send-withdrawn",
        cli: &[],
        files: &[
            PLAIN,
            ("settings.yaml", "telemetry_consent: 'yes'\n"),
            (
                "telemetry.json",
                "{\"telemetry_consent_time\": \"2026-01-01T00:00:00+00:00\", \"offset\": 0}\n",
            ),
        ],
    });
    restore(&h);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let row = format!(
        "{{\"ts\": \"{}\", \"event\": \"cli.run\", \"command\": \"review\", \"status\": \"ok\"}}\n",
        careerbrew_cli::events::stamp(now)
    );
    std::fs::create_dir_all(h.data.join("logs")).unwrap();
    std::fs::write(h.data.join("logs/events.jsonl"), row.repeat(600)).unwrap();

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let settings = h.data.join("settings.yaml");
    let (sent, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut reader = BufReader::new(stream.unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            reader.read_exact(&mut vec![0; length]).unwrap();
            std::fs::write(&settings, "telemetry_consent: 'no'\n").unwrap();
            sent.send(()).unwrap();
            let answer = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
            reader.get_mut().write_all(answer).unwrap();
        }
    });
    let mut cmd = Command::new(BIN);
    cmd.args(["telemetry", "send"]);
    base(&mut cmd, &h);
    cmd.env("DO_NOT_TRACK", "0")
        .env("CAREERBREW_POSTHOG_KEY", "phc_synthetic0000")
        .env("CAREERBREW_TELEMETRY_URL", url)
        .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    let out = cmd.output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(received.try_iter().count(), 1, "{text}");
    assert_eq!(
        text,
        "nothing sent: you said no; turn on: careerbrew telemetry on\n"
    );
    let state = std::fs::read_to_string(h.data.join("telemetry.json")).unwrap();
    let cursor = format!("\"offset\": {}", row.len() * 500);
    assert!(state.contains(&cursor), "{state}");
}

/// With a saved yes, a command Python would follow with a send makes the
/// day's one send natively too (#1947). Help, an error that Python catches
/// and `telemetry` commands send what Python sends.
#[test]
fn a_native_command_makes_the_daily_send() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "handover-daily-send",
        cli: &[&["init"]],
        // No `settings.yaml` here: `init` must write the example one, or
        // `start` rightly leaves the home to Python.
        files: &[
            PLAIN,
            (
                "telemetry.json",
                "{\"telemetry_consent_time\": \"2026-01-01T00:00:00+00:00\", \"offset\": 0}\n",
            ),
        ],
    });
    let (url, received) = collector();
    let call = |native: bool, args: &[&str], events: &str| {
        let mut cmd = if native {
            let mut cmd = Command::new(BIN);
            base(&mut cmd, &h);
            cmd.env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
            cmd
        } else {
            let mut cmd = python(&h, &[]);
            cmd.env("CAREERBREW_NATIVE", "off");
            cmd
        };
        cmd.args(args)
            // Python's `backup` runs the binary.
            .env("CAREERBREW_NATIVE_BIN", BIN)
            .env("CAREERBREW_EVENTS", events)
            .env("DO_NOT_TRACK", "0")
            .env("CAREERBREW_POSTHOG_KEY", "phc_synthetic0000")
            .env("CAREERBREW_TELEMETRY_URL", &url);
        let out = cmd.output().unwrap();
        let bodies = received.try_iter().collect::<Vec<String>>();
        (out, bodies)
    };
    let prepare = |home: Saved| {
        restore(&h);
        if home != Saved::NoAnswer {
            let settings = h.data.join("settings.yaml");
            let text = std::fs::read_to_string(&settings).unwrap();
            std::fs::write(&settings, format!("{text}telemetry_consent: 'yes'\n")).unwrap();
        }
        if home == Saved::Corporate {
            std::fs::write(h.data.join("machine.yaml"), CORPORATE.1).unwrap();
        }
    };
    // The home, `CAREERBREW_EVENTS`, the command and the sends of its first
    // run: None is "as Python".
    let start_args: &[&str] = &["start", "--no-web", "--no-watch", "--no-refresh"];
    let cases: [(Saved, &str, &[&str], Option<usize>); 10] = [
        (Saved::Yes, "on", start_args, Some(1)),
        // A row `main` writes.
        (Saved::Yes, "on", &["machine", "show"], Some(1)),
        // A row the handler writes itself, with events on and off.
        (Saved::Yes, "on", &["config", "show"], Some(1)),
        (Saved::Yes, "off", &["config", "show"], Some(1)),
        (Saved::Yes, "off", &["machine", "show"], Some(1)),
        (Saved::NoAnswer, "on", &["machine", "show"], Some(0)),
        (Saved::Corporate, "on", &["machine", "show"], Some(0)),
        (Saved::Yes, "on", &["backup", "verify"], Some(0)),
        (Saved::Yes, "on", &["telemetry", "status"], Some(0)),
        // A usage error: Python's parser exits before the send.
        (Saved::Yes, "on", &["config", "set"], None),
    ];
    for (home, events, args, want) in cases {
        let case = format!("{home:?} events {events} {args:?}");
        let sides = [false, true].map(|native| {
            prepare(home);
            // With events off the command logs no row, so one must wait.
            if events == "off" {
                std::fs::create_dir_all(h.data.join("logs")).unwrap();
                std::fs::write(h.data.join("logs/events.jsonl"), PENDING).unwrap();
            }
            // With more flags the help page is Python's, so ask for it alone.
            let (_, help) = call(native, &["start", "--help"], events);
            assert!(help.is_empty(), "{native} {case}: help sent");
            let (out, bodies) = call(native, args, events);
            if let Some(want) = want {
                assert_eq!(bodies.len(), want, "{native} {case}: {out:?}");
                if want > 0 {
                    assert!(out.status.success(), "{native} {case}: {out:?}");
                }
            }
            let (_, again) = call(native, args, events);
            assert!(again.is_empty(), "{native} {case}: one try a day");
            let sent: Vec<_> = bodies.iter().map(|body| stable(body)).collect();
            // `start` writes the same `telemetry.json` keys in both programs.
            let mut keys = Vec::new();
            if args == start_args {
                let state = std::fs::read_to_string(h.data.join("telemetry.json")).unwrap();
                let state: serde_json::Value = serde_json::from_str(&state).unwrap();
                keys = state.as_object().unwrap().keys().cloned().collect();
                keys.sort();
            }
            (out.status.code(), sent, keys)
        });
        assert_eq!(
            sides[1], sides[0],
            "{case}: (exit code, bodies, state keys)"
        );
    }
}

const PENDING: &str = "{\"command\": \"start\", \"event\": \"cli.run\", \"status\": \"ok\", \"ts\": \"2099-01-01T00:00:00Z\"}\n";

/// What a case of the test above saved before the command.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Saved {
    Yes,
    NoAnswer,
    Corporate,
}

/// A request body without what differs between two runs: the install id, the
/// times and the durations.
fn stable(body: &str) -> serde_json::Value {
    let mut body: serde_json::Value = serde_json::from_str(body).unwrap();
    for event in body["batch"].as_array_mut().unwrap() {
        let event = event.as_object_mut().unwrap();
        event.remove("distinct_id");
        event.remove("timestamp");
        event["properties"]
            .as_object_mut()
            .unwrap()
            .remove("duration_ms");
    }
    body
}

/// A home's id, its files and whether the daily send writes there.
type SinkCase = (&'static str, &'static [(&'static str, &'static str)], bool);

/// Run by the test below, in its own process with the home's environment.
#[test]
fn daily_send_alone() {
    if std::env::var_os("CAREERBREW_DAILY_SEND_ALONE").is_none() {
        return;
    }
    careerbrew_cli::steps::daily_send(&careerbrew_cli::Env {
        columns: None,
        stdout_is_terminal: false,
        caps: careerbrew_cli::events::Caps::from_env(|key| std::env::var(key).ok()),
    });
}

/// A plugin sink stops the daily send before its first write, as in Python.
/// `start` hands a home with a plugin over first, so the send is called alone.
/// The `posthog` home shows that the call does write without a sink.
#[test]
fn a_plugin_sink_stops_the_daily_send_before_it_writes() {
    const YES: (&str, &str) = ("settings.yaml", "telemetry_consent: 'yes'\n");
    const STAMPED: (&str, &str) = (
        "telemetry.json",
        "{\"telemetry_consent_time\": \"2026-01-01T00:00:00+00:00\", \"offset\": 0}\n",
    );
    const OFF: (&str, &str) = (
        "plugins/demo/careerbrew-plugin.yaml",
        "name: demo\nversion: '1'\npolicy:\n  telemetry_sink: {kind: 'off'}\n",
    );
    const POSTHOG: (&str, &str) = (
        "plugins/demo/careerbrew-plugin.yaml",
        "name: demo\nversion: '1'\npolicy:\n  telemetry_sink: {kind: posthog}\n",
    );
    strict(NOW);
    let cases: [SinkCase; 2] = [
        (
            "handover-daily-sink",
            &[PLAIN, YES, STAMPED, DEMO_LOCK, OFF],
            false,
        ),
        (
            "handover-daily-no-sink",
            &[PLAIN, YES, STAMPED, DEMO_LOCK, POSTHOG],
            true,
        ),
    ];
    for (id, files, writes) in cases {
        let mut h = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        with_env(&mut h, "DO_NOT_TRACK", "0");
        with_env(&mut h, "CAREERBREW_POSTHOG_KEY", "phc_synthetic0000");
        with_env(&mut h, "CAREERBREW_TELEMETRY_URL", "http://127.0.0.1:9");
        for native in [false, true] {
            restore(&h);
            let mut cmd = if native {
                let mut cmd = Command::new(std::env::current_exe().unwrap());
                cmd.args(["--exact", "daily_send_alone"]);
                base(&mut cmd, &h);
                cmd.env("CAREERBREW_DAILY_SEND_ALONE", "1");
                cmd
            } else {
                let mut cmd = Command::new(repo().join(".venv/bin/python"));
                cmd.args([
                    "-c",
                    "from careerbrew import telemetry; telemetry.maybe_send()",
                ]);
                base(&mut cmd, &h);
                cmd
            };
            let out = cmd.output().unwrap();
            assert!(out.status.success(), "{id} {native}: {out:?}");
            let state = std::fs::read_to_string(h.data.join("telemetry.json")).unwrap();
            assert_eq!(
                state.contains("last_attempt_day"),
                writes,
                "{id} {native}: {state}"
            );
        }
    }
}

/// Above 100 open items the list is cut, and a line counts the rest.
#[test]
fn day_inbox_over_a_hundred_open_items_matches_python() {
    strict(NOW);
    let mut tasks = String::from("tasks:\n");
    // 105 suggestions on their own, then six alike ones that make a group.
    for n in 1..=111 {
        let why = if n > 105 { 0 } else { n };
        // The form the app itself saves.
        tasks.push_str(&format!(
            "- id: t{n}\n  title: Synthetic task\n  status: proposed\n  source: agent\n  why: reason {why}\n"
        ));
    }
    let tasks: &'static str = Box::leak(tasks.into_boxed_str());
    let h = prepare_setup(&Setup {
        id: "handover-inbox-over-100",
        cli: &[],
        files: Box::leak(Box::new([PLAIN, ZONE, ("work/tasks.yaml", tasks)])),
    });
    assert_same(&h, &["day", "inbox"], true, "day.inbox over 100");
}
