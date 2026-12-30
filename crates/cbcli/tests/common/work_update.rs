//! Native-only /work protocol (#3166). Recorded CLI calls omit the stamp.
use super::*;
use serde_json::Value;

fn update(h: &Home, stamp: &str, consent: bool) -> Value {
    let mut cmd = native_command(h, &["day", "start", "--update-only", "--json"]);
    cmd.env("CAREERBREW_WORK_STAMP", stamp);
    if consent {
        cmd.env("CAREERBREW_WORK_REPLY", "go on");
    }
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn changed_skill_stops_before_work_and_go_on_marks_the_page() {
    strict(NOW);
    let mut h = update_home("work-update-skill", &[ZONE, PLAIN], "current", "0", true);
    with_claude_folder(&mut h);
    fake_tools(
        &mut h,
        &[(
            "agentbrew",
            r#"echo changed > "$HOME/.claude/skills/demo/SKILL.md""#,
        )],
    );
    restore(&h);
    let skill = h.home.join(".claude/skills/demo");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), "original").unwrap();
    let first = update(&h, "3166-v1", false);
    assert_eq!(first["chat"]["skills"], "old");
    assert_eq!(
        first["message"],
        "close this chat, open a new one, type /work"
    );
    assert_eq!(first["start_tasks"], false);
    assert!(!h.data.join("day").exists());
    assert!(first["update_seconds"].is_number());
    let accepted = update(&h, "3166-v1", true);
    assert_eq!(accepted["start_tasks"], true);
    assert_eq!(accepted["old_parts"], true);
    let page = native_command(&h, &["day", "render"]).output().unwrap();
    assert!(page.status.success(), "{page:?}");
    assert!(String::from_utf8_lossy(&page.stdout).contains("old parts"));
    let measure = native_command(&h, &["work", "measure", "--step", "8", "--json"])
        .output()
        .unwrap();
    let report: Value = serde_json::from_slice(&measure.stdout).unwrap();
    assert_eq!(report["update_seconds"], first["update_seconds"]);
}

#[test]
fn stale_command_asks_once_even_when_the_update_is_cached() {
    strict(NOW);
    let h = update_home("work-update-repeat", &[ZONE, PLAIN], "current", "0", false);
    restore(&h);
    assert_eq!(update(&h, "earlier", false)["start_tasks"], false);
    let again = update(&h, "earlier", false);
    assert_eq!(again["start_tasks"], true);
    assert_eq!(again["fault"], true);
    assert_eq!(again["chat"]["hooks"], "not known");
}

#[test]
fn independent_builds_overlap_and_a_failed_build_keeps_the_program() {
    strict(NOW);
    let mut h = update_home("work-update-build", &[ZONE, PLAIN], "current", "0", false);
    fake_tools(
        &mut h,
        &[(
            "bash",
            r#"
[ "$2" != --check ] || exit 1
case "$1" in
scripts/native-program.sh) self=native; other=web
  /bin/mv target/release/careerbrew-native target/release/careerbrew-native.old || exit 3 ;;
scripts/build-web.sh) self=web; other=native ;;
*) exit 0 ;;
esac
: > "$HOME/$self"
for i in 1 2 3 4 5; do
  [ -f "$HOME/$other" ] && break
  /bin/sleep 1
done
[ -f "$HOME/$other" ] || exit 2
[ "$self" = web ]
"#,
        )],
    );
    restore(&h);
    let program = h
        ._dir
        .path()
        .join("checkout/target/release/careerbrew-native");
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    std::fs::write(&program, "last good version").unwrap();
    let reply = update(&h, "3166-v1", false);
    assert_eq!(reply["start_tasks"], true);
    assert_eq!(
        std::fs::read_to_string(program).unwrap(),
        "last good version"
    );
    assert_eq!(reply["kept"], serde_json::json!(["native program"]));
    assert!(!h.data.join("work/update-success.json").exists());
}

#[test]
fn outbound_update_record_with_employer_is_refused() {
    strict(NOW);
    let h = update_home(
        "work-update-private",
        &[
            ZONE,
            PLAIN,
            ("profile.yaml", "employer: CANARY-EMPLOYER-3X\n"),
        ],
        "current",
        "0",
        false,
    );
    restore(&h);
    let draft = h.home.join("draft.json");
    std::fs::write(&draft, r#"{"part":"CANARY-EMPLOYER-3X"}"#).unwrap();
    let out = native_command(&h, &["privacy", "scan", "--file", draft.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(!String::from_utf8_lossy(&out.stdout).contains("CANARY-EMPLOYER"));
}

#[test]
fn a_program_only_update_starts_without_a_restart_or_an_invented_version() {
    strict(NOW);
    let mut h = update_home("work-program-only", &[ZONE, PLAIN], "current", "0", false);
    fake_tools(
        &mut h,
        &[(
            "bash",
            r#"
if [ "$1" = scripts/native-program.sh ]; then
    [ "$2" != --check ] || exit 1
    echo new > target/release/careerbrew-native
fi
"#,
        )],
    );
    restore(&h);
    let release = h._dir.path().join("checkout/target/release");
    std::fs::create_dir_all(&release).unwrap();
    let answer = update(&h, "3166-v1", false);
    assert_eq!(
        std::fs::read_to_string(release.join("careerbrew-native")).unwrap(),
        "new\n"
    );
    assert_eq!(answer["start_tasks"], true);
    assert_eq!(answer["chat"]["skills"], "not known");
    assert_eq!(answer["chat"]["tool_servers"], "not known");
}

#[test]
fn a_chat_that_predates_an_installed_hook_stops_even_on_a_cache_hit() {
    strict(NOW);
    let mut h = update_home("work-update-hooks", &[ZONE, PLAIN], "current", "0", true);
    with_claude_folder(&mut h);
    restore(&h);
    std::fs::write(h.home.join(".claude/hooks.json"), "{}").unwrap();
    assert_eq!(update(&h, "3166-v1", false)["start_tasks"], true);
    with_env(&mut h, "CAREERBREW_CHAT_STARTED", "1");
    let reply = update(&h, "3166-v1", false);
    assert!(reply["skipped_minutes_ago"].is_number());
    assert_eq!(reply["chat"]["hooks"], "old");
    assert_eq!(reply["start_tasks"], false);
}
