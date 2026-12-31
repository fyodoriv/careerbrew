//! Pinned start answers for the agent commands report and sealed updates.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/update_checkout.rs"]
mod update_checkout;

use common::*;
use oracle::{assert_same, prepare_setup};

const NOW: &str = "2026-11-20T09:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
/// The marker that keeps a data folder plaintext (`Store::encryption_enabled`).
const PLAIN: (&str, &str) = (".plaintext", "");

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

/// A fake git for careerbrew's own checkout. Every `-C <dir>` is skipped;
/// `FAKE_MODE` picks the state (`behind`, `current`, `dirty` (the upstream
/// misses the edit), `conflict` (git refuses the merge), `detached`),
/// and `merge` leaves `$HOME/.fake-merged`, so the next HEAD and count read
/// the fast-forwarded checkout. Any other git call fails.
const START_GIT: &str = r#"merged="$HOME/.fake-merged"
while [ "$1" = -C ]; do shift 2; done
case "$*" in
"rev-parse --show-toplevel") echo "$FAKE_TOP" ;;
"rev-parse --short=12 HEAD") if [ -f "$merged" ]; then echo 222222222222; else echo 111111111111; fi ;;
"symbolic-ref --quiet --short HEAD") if [ "$FAKE_MODE" = detached ]; then exit 1; fi; echo main ;;
"rev-parse --abbrev-ref --symbolic-full-name @{u}") echo origin/main ;;
"status --porcelain --untracked-files=no") if [ "$FAKE_MODE" = dirty ] || [ "$FAKE_MODE" = conflict ]; then echo ' M notes.md'; fi ;;
"status --porcelain=v2 --branch --untracked-files=no") oid=1111111111111111111111111111111111111111; if [ -f "$merged" ]; then oid=2222222222222222222222222222222222222222; fi; printf '# branch.oid %s\n# branch.head main\n# branch.upstream origin/main\n# branch.ab +0 -0\n' "$oid"; if [ "$FAKE_MODE" = dirty ] || [ "$FAKE_MODE" = conflict ]; then echo "1 .M N... 100644 100644 100644 $oid $oid notes.md"; fi ;;
"fetch --quiet --no-tags") exit 0 ;;
"rev-list --left-right --count HEAD...@{u}") if [ -f "$merged" ] || [ "$FAKE_MODE" = current ]; then printf '0\t0\n'; else printf '0\t2\n'; fi ;;
"merge --ff-only --quiet @{u}"|"merge --ff-only --no-overwrite-ignore --quiet @{u}") if [ "$FAKE_MODE" = conflict ]; then exit 1; fi; : > "$merged" ;;
"diff --name-only 111111111111 222222222222") printf 'commands/work.md\nscripts/tool.sh\nskills/careerbrew-work-day/SKILL.md\n' ;;
*) exit 1 ;;
esac"#;

/// A home whose git, uv, bash and (when `agentbrew`) agentbrew are fakes,
/// with a ready launcher in `CAREERBREW_BIN_DIR`.
fn start_home(
    id: &'static str,
    files: &'static [(&'static str, &'static str)],
    mode: &str,
    uv_code: &str,
    agentbrew: bool,
) -> Home {
    let mut h = home(id, files);
    fake_start_tools(&mut h, mode, uv_code, agentbrew);
    let built = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    update_checkout::linked_checkout(&mut h, &built.canonicalize().unwrap(), true);
    // Workflow discovery checks that Agentfile.yaml stays inside its checkout.
    let agentfile = h._dir.path().join("checkout/Agentfile.yaml");
    std::fs::remove_file(&agentfile).unwrap();
    std::fs::copy(built.join("Agentfile.yaml"), agentfile).unwrap();
    h.aliases.push((repo().display().to_string(), "<repo>"));
    h
}

fn fake_start_tools(h: &mut Home, mode: &str, uv_code: &str, agentbrew: bool) {
    use std::os::unix::fs::PermissionsExt;
    let mut tools = vec![
        ("git", START_GIT.to_owned()),
        ("uv", format!("exit {uv_code}")),
        ("bash", "exit 0".to_owned()),
    ];
    if agentbrew {
        tools.push(("agentbrew", "exit 0".to_owned()));
    }
    let tools: Vec<(&str, &str)> = tools.iter().map(|(n, b)| (*n, b.as_str())).collect();
    fake_tools(h, &tools);
    let bin = h._dir.path().join("launcher-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let launcher = bin.join("careerbrew");
    std::fs::write(
        &launcher,
        "#!/bin/sh\n# careerbrew launcher, written by scripts/install-launcher.sh\n",
    )
    .unwrap();
    std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).unwrap();
    let top = repo().display().to_string();
    with_env(h, "FAKE_TOP", &top);
    with_env(h, "FAKE_MODE", mode);
    with_env(h, "CAREERBREW_BIN_DIR", &bin.display().to_string());
}

/// Makes `~/.claude` in the home every run restores, so a primary agent
/// shows and the agent commands repair applies.
fn with_claude_folder(h: &mut Home) {
    h.fixture.push_str("~/.claude");
    std::fs::create_dir_all(h.home.join(".claude")).unwrap();
    let snap = h
        .home
        .parent()
        .unwrap()
        .with_file_name("snap")
        .join("home/.claude");
    std::fs::create_dir_all(snap).unwrap();
}

/// rust-28k: the plain `day start` in a plan home, served by Rust alone
/// (`CAREERBREW_NATIVE_PYTHON` names a missing file, so a hand-over could
/// not hide a native mismatch). The fake git above stands in for
/// careerbrew's own checkout; `bash` is a fake too.
fn plain_home(
    id: &'static str,
    files: &'static [(&'static str, &'static str)],
    mode: &str,
) -> Home {
    let mut h = start_home(id, files, mode, "0", false);
    // Preflight only asks if this tool exists. The tracer would reject
    // executing the stand-in.
    fake_tools(
        &mut h,
        &[
            ("sh", "exec /bin/sh \"$@\""),
            ("sed", "printf 'GNU sed\\n'"),
            ("python3", "exit 97"),
        ],
    );
    h.aliases.push((
        h._dir.path().join("fake-bin").display().to_string(),
        "<tools>",
    ));
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    h
}

const PLAIN_FORMS: [&[&str]; 2] = [&["day", "start", "--json"], &["day", "start"]];

/// Writes one file under the home in the live copy and in the copy every
/// run restores.
fn home_file(h: &Home, rel: &str, text: &str) -> std::path::PathBuf {
    let live = h.home.join(rel);
    let snap = h
        .home
        .parent()
        .unwrap()
        .with_file_name("snap")
        .join("home")
        .join(rel);
    for path in [&live, &snap] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    live
}

/// A primary agent folder: agentbrew's commands report decides the
/// installed-command row, and the reported `/work` copy adds its missing
/// `~/` paths.
#[test]
fn day_start_with_a_primary_agent_runs_natively() {
    strict(NOW);
    // No agentbrew on PATH: no report.
    let mut h = plain_home("rust28k-agent-none", &[ZONE, PLAIN], "current");
    with_claude_folder(&mut h);
    for args in PLAIN_FORMS {
        assert_same(&h, args, true, "agent, no agentbrew");
    }
    for (id, status, ready) in [
        ("rust28k-agent-ready", "ready", "true"),
        ("rust28k-agent-stale", "stale", "false"),
    ] {
        let mut h = plain_home(id, &[ZONE, PLAIN], "current");
        with_claude_folder(&mut h);
        home_file(
            &h,
            ".claude/commands/work.md",
            "Run ~/synthetic-missing/tool.sh first, then ~/.claude.\n",
        );
        let body = format!(
            r#"printf '{{"version":1,"commands":[{{"sourcePath":"%s/commands/work.md","targets":[{{"agent":"claude-code","ready":{ready},"status":"{status}","path":"%s/.claude/commands/work.md"}}]}}]}}\n' "$(pwd -P)" "$HOME""#
        );
        h.oracle_inputs
            .push(h.home.join(".claude/commands/work.md"));
        fake_tools(&mut h, &[("agentbrew", body.as_str())]);
        for args in PLAIN_FORMS {
            assert_same(&h, args, true, id);
        }
    }
    // agentbrew that fails: no report.
    let mut h = plain_home("rust28k-agent-fails", &[ZONE, PLAIN], "current");
    with_claude_folder(&mut h);
    fake_tools(
        &mut h,
        &[("agentbrew", "echo synthetic failure 1>&2; exit 3")],
    );
    for args in PLAIN_FORMS {
        assert_same(&h, args, true, "agent, agentbrew fails");
    }
}

#[test]
fn a_sealed_update_only_start_matches_python() {
    strict(NOW);
    let h = start_home("rust28b-update-sealed", &[ZONE], "behind", "0", false);
    for args in [
        &["day", "start", "--update-only", "--json"][..],
        &["day", "start", "--update-only"],
    ] {
        let measure = |side| {
            let mut got = observe(&h, args, &side);
            assert_eq!(got.code, Some(0), "{got:?}");
            let rel = "work/update-success.json";
            let path = h.data.join(rel);
            let raw = std::fs::read(&path).unwrap();
            assert!(raw.starts_with(careerbrew_vault::MAGIC) || raw.starts_with(b"gAAAAA"));
            let keys =
                |create| careerbrew_vault::synthetic::key_for_data(&h.data, h.key.as_ref(), create);
            let store = careerbrew_vault::store::Store::new(&h.data, true, &keys);
            let saved = store.read_text(&path, None, false).unwrap().unwrap();
            let normalized = common::portable(saved, &h.aliases);
            let item = got
                .files
                .iter_mut()
                .find(|file| file.starts_with(rel))
                .unwrap();
            *item = common::file_line(rel, normalized.as_bytes());
            oracle::result(&got)
        };
        let input = serde_json::json!(oracle::start(&h, args));
        let mut expected = oracle::reference_dispatch(input, measure);
        // The retired dependency step is the only line absent from the old report.
        let old = expected["stdout"].as_str().unwrap();
        let step = if args.contains(&"--json") {
            r#"{"check": "dependencies", "ok": true}, "#
        } else {
            "  dependencies: ok\n"
        };
        assert_eq!(old.matches(step).count(), 1);
        expected["stdout"] = old.replacen(step, "", 1).into();
        let mut actual = measure(Side::Native);
        // The native plugin child now runs in place of the recorded uv stub.
        let event = actual["events"].as_array_mut().unwrap().remove(0);
        let start = expected["events"][0].as_str().unwrap();
        assert!(start.contains("day.start"));
        assert_eq!(event, start.replace("day.start", "plugin.refresh"));
        assert_eq!(actual, expected);
    }
}
