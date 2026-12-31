//! Native-only /work protocol (#3166). Recorded CLI calls omit the stamp.
use super::*;
use serde_json::Value;

const STAMP: &str = "16e4edf02befb714";

#[test]
fn work_command_stamp_tracks_every_byte() {
    let command = std::fs::read_to_string(built().join("commands/work.md")).unwrap();
    assert!(command.contains(&format!("--loaded-stamp {STAMP}:KEY")));
    assert_eq!(
        STAMP,
        &careerbrew_policy::canary::sha256_hex(&command.replacen(STAMP, "STAMP", 1))[..16]
    );
}

fn update(h: &Home, stamp: &str, consent: bool) -> Value {
    let mut cmd = native_command(h, &["day", "start", "--update-only", "--json"]);
    cmd.args(["--loaded-stamp", stamp]);
    if consent {
        cmd.arg("--go-on");
    }
    let out = cmd.output().unwrap();
    let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(out.status.success(), reply["ok"] != false, "{out:?}");
    reply
}

#[test]
fn changed_hook_stops_before_work_and_go_on_marks_the_page() {
    strict(NOW);
    let mut h = update_home("work-update-hook", &[ZONE, PLAIN], "current", "0", true);
    with_claude_folder(&mut h);
    fake_tools(
        &mut h,
        &[(
            "agentbrew",
            r#"echo changed > "$HOME/.claude/hooks/demo/run""#,
        )],
    );
    restore(&h);
    let hook = h.home.join(".claude/hooks/demo");
    std::fs::create_dir_all(&hook).unwrap();
    std::fs::write(hook.join("run"), "original").unwrap();
    let first = update(&h, STAMP, false);
    assert_eq!(first["chat"]["hooks"], "old");
    assert_eq!(
        first["message"],
        "close this chat, open a new one, type /work"
    );
    assert_eq!(first["start_tasks"], false);
    assert!(!h.data.join("day").exists());
    assert!(first["update_seconds"].is_number());
    let repeated = update(&h, STAMP, false);
    assert_eq!(repeated["message"], first["message"]);
    assert_eq!(repeated["start_tasks"], false);
    std::fs::write(h._dir.path().join("checkout/commands/extra.md"), "new").unwrap();
    let accepted = update(&h, STAMP, true);
    assert_eq!(accepted["start_tasks"], true);
    assert_eq!(accepted["reload_instructions"], true);
    assert_eq!(accepted["old_parts"], true);
    let page = native_command(&h, &["day", "render"]).output().unwrap();
    assert!(page.status.success(), "{page:?}");
    assert!(String::from_utf8_lossy(&page.stdout).contains("old parts"));
    let measure = native_command(&h, &["work", "measure", "--step", "8", "--json"])
        .output()
        .unwrap();
    let report: Value = serde_json::from_slice(&measure.stdout).unwrap();
    assert_eq!(report["update_seconds"], repeated["update_seconds"]);
    assert_eq!(
        update(&h, &format!("{STAMP}:second"), false)["start_tasks"],
        true
    );
}

#[test]
fn stale_command_reloads_even_when_the_update_is_cached() {
    strict(NOW);
    let h = update_home("work-update-repeat", &[ZONE, PLAIN], "current", "0", false);
    restore(&h);
    assert_eq!(update(&h, "earlier", false)["start_tasks"], true);
    let again = update(&h, "earlier:new", false);
    assert_eq!(again["reload_instructions"], true);
    assert_eq!(again["start_tasks"], true);
    assert_eq!(again["fault"], false);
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
    let reply = update(&h, STAMP, false);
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
    update(&h, STAMP, false);
    let draft = h.data.join("work/update-chat.json");
    let mut row: Value = serde_json::from_slice(&std::fs::read(&draft).unwrap()).unwrap();
    row["kept"] = serde_json::json!(["CANARY-EMPLOYER-3X"]);
    std::fs::write(&draft, row.to_string()).unwrap();
    let outgoing = h.home.join("outgoing.json");
    std::fs::copy(&draft, &outgoing).unwrap();
    let out = native_command(
        &h,
        &["privacy", "scan", "--file", outgoing.to_str().unwrap()],
    )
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
    let answer = update(&h, STAMP, false);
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
    assert_eq!(update(&h, STAMP, false)["start_tasks"], true);
    with_env(&mut h, "CAREERBREW_CHAT_STARTED", "1");
    let reply = update(&h, STAMP, false);
    assert!(reply["skipped_minutes_ago"].is_number());
    assert_eq!(reply["chat"]["hooks"], "old");
    assert_eq!(reply["start_tasks"], false);
    let repeated = update(&h, &format!("{STAMP}:second"), false);
    assert_eq!(repeated["start_tasks"], true);
    assert_eq!(repeated["fault"], true);
    assert!(repeated["next_step"].as_str().unwrap().contains("hook"));
}

#[test]
fn legacy_instruction_prompt_respects_prior_hook_decisions() {
    strict(NOW);
    let h = update_home("work-legacy-prompt", &[ZONE, PLAIN], "current", "0", false);
    restore(&h);
    assert_eq!(update(&h, STAMP, false)["start_tasks"], true);
    let file = h.data.join("work/update-chat.json");
    let mut record: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    for accepted in [false, true] {
        let row = record["chats"]
            .as_object_mut()
            .unwrap()
            .values_mut()
            .next()
            .unwrap();
        row["pending"] = true.into();
        row["asked"] = serde_json::json!({"hooks":"earlier","skills":"changed"});
        if accepted {
            row["accepted"] = serde_json::json!({"hooks":"earlier"});
        }
        std::fs::write(&file, record.to_string()).unwrap();
        let reply = update(&h, STAMP, false);
        assert_eq!(reply["start_tasks"], accepted);
        if accepted {
            assert_eq!(reply["reload_instructions"], true);
        }
    }
}

#[test]
fn damaged_update_records_are_preserved_and_an_unwritable_folder_is_actionable() {
    strict(NOW);
    for (id, bad) in [
        ("update-broken", "{"),
        ("update-shape", r#"{"pending":[]}"#),
        ("update-folder", ""),
    ] {
        let h = update_home(id, &[ZONE, PLAIN], "current", "0", false);
        restore(&h);
        let work = h.data.join("work");
        if bad.is_empty() {
            std::fs::write(&work, "blocked").unwrap();
        } else {
            std::fs::create_dir_all(&work).unwrap();
            std::fs::write(work.join("update-chat.json"), bad).unwrap();
        }
        let reply = update(&h, STAMP, false);
        assert_eq!(reply["start_tasks"], true, "{reply}");
        assert!(reply["warning"]
            .as_str()
            .unwrap()
            .contains("work/update-chat.json"));
        assert!(reply["next_step"].is_string());
        if !bad.is_empty() {
            let backup = reply["backup"].as_str().unwrap();
            assert_eq!(std::fs::read_to_string(h.data.join(backup)).unwrap(), bad);
        }
    }
}

#[test]
fn stamped_updates_keep_the_legacy_keys_and_failure_detail() {
    strict(NOW);
    for (id, mode, fail_build) in [
        ("update-refused", "detached", false),
        ("update-detail", "current", true),
    ] {
        let mut h = update_home(id, &[ZONE, PLAIN], mode, "0", false);
        if fail_build {
            fake_tools(
                &mut h,
                &[("bash", r#"[ "$1" != scripts/native-program.sh ] || exit 1"#)],
            );
        }
        restore(&h);
        let plain = native_command(&h, &["day", "start", "--update-only", "--json"])
            .output()
            .unwrap();
        let original: Value = serde_json::from_slice(&plain.stdout).unwrap();
        restore(&h);
        let result = update(&h, STAMP, false);
        for key in original.as_object().unwrap().keys() {
            assert!(result.get(key).is_some(), "missing {key} in {result}");
        }
        assert_eq!(original["refresh"], result["refresh"]);
        if fail_build {
            assert_eq!(original["repairs"][0]["check"], "native program");
            assert!(original["repairs"][0]["detail"].is_string());
            assert_eq!(
                result["repairs"][0]["detail"],
                original["repairs"][0]["detail"]
            );
        }
        assert!(result["next_step"].is_string());
    }
}

#[test]
fn plugins_wait_for_native_publication() {
    strict(NOW);
    let mut h = update_home("work-update-order", &[ZONE, PLAIN], "current", "0", false);
    fake_tools(
        &mut h,
        &[(
            "bash",
            r#"if [ "$1" = scripts/native-program.sh ] && [ "$2" != --check ]; then
/bin/sleep 1
if /usr/bin/grep -q plugin.refresh "$CAREERBREW_HOME/logs/events.jsonl" 2>/dev/null; then
  : > "$HOME/early"
fi
: > "$HOME/published"
fi"#,
        )],
    );
    restore(&h);
    let reply = update(&h, STAMP, false);
    assert!(h.home.join("published").exists(), "{reply}");
    assert!(!h.home.join("early").exists(), "{reply}");
    let events = std::fs::read_to_string(h.data.join("logs/events.jsonl")).unwrap();
    assert!(events.contains("plugin.refresh"), "{reply}");
}

#[test]
fn refused_sources_are_never_built_or_deployed() {
    strict(NOW);
    for plugin in [true, false] {
        let mut h = if plugin {
            let (mut home, source) = home_with_local_plugin("update-dirty-plugin");
            update_checkout::linked_checkout(&mut home, &built(), true);
            with_env(&mut home, "SOURCE", source.to_str().unwrap());
            home
        } else {
            let mut home = update_home("update-dirty-self", &[ZONE, PLAIN], "conflict", "0", true);
            restore(&home);
            with_env(&mut home, "SOURCE", "none");
            home
        };
        std::fs::create_dir_all(h.home.join(".claude")).unwrap();
        let git = format!("if [ \"$2\" = \"$SOURCE\" ]; then FAKE_TOP=\"$SOURCE\"; FAKE_MODE=conflict; fi\n{START_GIT}");
        let marker = r#"echo ran >> "$HOME/unsafe""#;
        fake_tools(
            &mut h,
            &[
                ("git", &git),
                ("agentbrew", marker),
                ("uv", marker),
                ("bash", marker),
            ],
        );
        let reply = update(&h, STAMP, false);
        assert!(!h.home.join("unsafe").exists(), "{reply}");
        assert!(
            reply["skipped_repairs"]
                .as_array()
                .is_some_and(|r| !r.is_empty()),
            "{reply}"
        );
    }
}

#[test]
fn one_dangling_skill_does_not_mask_a_changed_skill_or_bad_settings() {
    strict(NOW);
    let mut h = update_home("work-update-dangling", &[ZONE, PLAIN], "current", "0", true);
    with_claude_folder(&mut h);
    fake_tools(
        &mut h,
        &[("agentbrew", r#"echo new > "$HOME/.claude/skills/ok""#)],
    );
    restore(&h);
    let dir = h.home.join(".claude/skills");
    std::fs::create_dir_all(&dir).unwrap();
    std::os::unix::fs::symlink("gone", dir.join("dangling")).unwrap();
    std::fs::write(dir.join("ok"), "old").unwrap();
    std::fs::write(h.home.join(".claude/settings.json"), "{").unwrap();
    std::fs::create_dir(h.home.join(".claude/config.toml")).unwrap();
    let answer = update(&h, STAMP, false);
    assert_eq!(answer["chat"]["tool_servers"], "not known");
    assert_eq!(answer["chat"]["skills"], "old");
    assert_eq!(answer["chat"]["hooks"], "not known");
    for item in ["dangling", "settings.json", "config.toml"] {
        assert!(answer["unreadable"].to_string().contains(item), "{answer}");
    }
}

#[test]
fn a_remote_plugin_without_a_digest_keeps_the_native_decision() {
    strict(NOW);
    let h = update_home(
        "work-update-remote",
        &[
            ZONE,
            PLAIN,
            (
                "plugins.lock.json",
                r#"{"plugins":{"demo":{"name":"demo","version":"1.0.0","origin":"plugin:demo","source":"https://example.com/demo.git"}}}"#,
            ),
            (
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: 1.0.0\n",
            ),
        ],
        "current",
        "0",
        false,
    );
    restore(&h);
    let answer = update(&h, STAMP, false);
    assert_eq!(answer["start_tasks"], true);
    assert!(answer["warning"].as_str().unwrap().contains("digest"));
    assert!(answer["warning"].is_string());
    assert!(answer["update_seconds"].is_number());
}

#[test]
fn an_identical_rewrite_does_not_outdate_the_chat() {
    strict(NOW);
    let mut h = update_home("work-update-rewrite", &[ZONE, PLAIN], "current", "0", true);
    with_claude_folder(&mut h);
    fake_tools(
        &mut h,
        &[("agentbrew", r#"echo same > "$HOME/.claude/hooks.json""#)],
    );
    restore(&h);
    std::fs::write(h.home.join(".claude/hooks.json"), "same\n").unwrap();
    let started = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    with_env(&mut h, "CAREERBREW_CHAT_STARTED", &started.to_string());
    std::thread::sleep(std::time::Duration::from_secs(1));
    assert_eq!(update(&h, STAMP, false)["start_tasks"], true);
    assert_eq!(update(&h, STAMP, false)["start_tasks"], true);
}

#[test]
fn branch_return_does_not_touch_shared_tool_branches() {
    strict(NOW);
    let mut h = update_home(
        "work-tool-branch",
        &[PLAIN, ("settings.yaml", "day_branch_return: true\n")],
        "current",
        "0",
        false,
    );
    let git = format!(
        r#"case "$2" in
*/tooling/*)
  FAKE_TOP="$2"
  case "$3" in
    symbolic-ref) echo feature; exit 0 ;;
    status|switch|checkout|merge|fetch) : > "$HOME/switched"; exit 0 ;;
  esac ;;
esac
{START_GIT}"#
    );
    fake_tools(&mut h, &[("git", &git)]);
    restore(&h);
    for name in ["agentbrew", "dotfiles"] {
        std::fs::create_dir_all(h.home.join("apps/tooling").join(name).join(".git")).unwrap();
    }
    let reply = update(&h, STAMP, false);
    assert!(!h.home.join("switched").exists(), "{reply}");
    assert_eq!(reply["kept"], serde_json::json!(["agentbrew", "dotfiles"]));
}

#[test]
fn tracked_edit_survives_a_safe_careerbrew_fast_forward() {
    strict(NOW);
    let h = update_home("work-update-safe-edit", &[ZONE, PLAIN], "dirty", "0", false);
    restore(&h);
    let edit = h._dir.path().join("checkout/notes.md");
    assert!(!edit.is_symlink());
    std::fs::write(&edit, "draft").unwrap();
    let answer = update(&h, STAMP, false);
    let row = &answer["refresh"][0];
    assert_eq!(row["behind"], 2, "{answer}");
    assert_eq!(row["status"], "fast-forwarded (local changes kept)");
    assert_eq!(row["after"], "222222222222");
    assert_eq!(std::fs::read_to_string(edit).unwrap(), "draft");
}

fn shared_tool_case(mode: &'static str) {
    strict(NOW);
    let mut h = update_home(mode, &[ZONE, PLAIN], "current", "0", true);
    with_claude_folder(&mut h);
    with_env(&mut h, "TOOL_CASE", mode);
    let git = format!(
        r#"case "$2" in
*/tooling/dotfiles)
  FAKE_TOP="$2"
  case "$3" in
    symbolic-ref)
      if [ "$TOOL_CASE" = custom ]; then
        if [ "$6" = HEAD ]; then echo release/tools; else echo origin/release/tools; fi
        exit 0
      fi ;;
    rev-parse)
      if [ "$4" = --abbrev-ref ] && [ "$TOOL_CASE" = custom ]; then echo origin/release/tools; exit 0; fi ;;
    status)
      if [ "$TOOL_CASE" = tracked ]; then echo ' M edited'; fi
      if [ "$TOOL_CASE" = untracked ] && [ "$5" != --untracked-files=no ]; then echo '?? draft'; fi
      exit 0 ;;
    fetch) : > "$HOME/fetched"; exit 0 ;;
    rev-list) printf '0\t2\n'; exit 0 ;;
    merge) [ "$4" = --ff-only ] || exit 1; : > "$HOME/advanced"; exit 0 ;;
    switch|checkout) : > "$HOME/switched"; exit 1 ;;
  esac ;;
esac
{START_GIT}"#
    );
    fake_tools(
        &mut h,
        &[
            ("git", &git),
            ("agentbrew", r#": > "$HOME/synced""#),
            ("uv", r#"echo "$1" >> "$HOME/repairs""#),
        ],
    );
    restore(&h);
    let top = h.home.join("apps/tooling/dotfiles");
    std::fs::create_dir_all(top.join(".git")).unwrap();
    if mode == "untracked" {
        std::fs::write(top.join("draft"), "keep").unwrap();
    }
    let reply = update(&h, STAMP, false);
    assert!(h.home.join("synced").exists(), "{reply}");
    assert!(!h.home.join("switched").exists());
    assert_eq!(
        h.home.join("advanced").exists(),
        mode != "tracked",
        "{reply}"
    );
    assert_eq!(h.home.join("fetched").exists(), mode != "tracked");
    assert!(!h.home.join("repairs").exists(), "{reply}");
    let rows = reply["repairs"].as_array().unwrap();
    for name in ["native program", "launcher", "plugins", "agent commands"] {
        assert!(
            rows.iter().any(|r| r["check"] == name && r["ok"] == true),
            "{reply}"
        );
    }
    assert_eq!(reply["skipped_repairs"], serde_json::json!([]));
    if mode == "tracked" {
        assert_eq!(reply["kept"], serde_json::json!(["dotfiles"]));
        assert_eq!(reply["kept_details"][0]["reason"], "local changes");
        let cached = update(&h, STAMP, false);
        assert!(cached["skipped_minutes_ago"].is_number());
        assert_eq!(cached["kept"], reply["kept"]);
        assert_eq!(cached["kept_details"], reply["kept_details"]);
        assert_eq!(cached["ok"], false);
        assert!(reply["kept_details"][0]["next_step"].is_string());
    }
}

#[test]
fn shared_non_main_default_advances_and_syncs() {
    shared_tool_case("custom");
}
#[test]
fn shared_untracked_files_allow_fast_forward_and_sync() {
    shared_tool_case("untracked");
}
#[test]
fn shared_tracked_edit_keeps_checkout_and_syncs() {
    shared_tool_case("tracked");
}

#[test]
fn stamped_start_reports_a_failed_success_stamp() {
    strict(NOW);
    let h = update_home(
        "work-update-no-stamp",
        &[ZONE, PLAIN],
        "current",
        "0",
        false,
    );
    restore(&h);
    std::fs::create_dir_all(h.data.join("work/update-success.json")).unwrap();
    let reply = update(&h, STAMP, false);
    assert!(
        reply["warning"]
            .as_str()
            .unwrap()
            .contains("could not record the source update"),
        "{reply}"
    );
    assert!(reply["next_step"].is_string());
    assert_eq!(reply["start_tasks"], true);
}

#[test]
fn bad_work_checkouts_returns_a_native_reason() {
    strict(NOW);
    let h = update_home(
        "work-update-invalid",
        &[PLAIN, ("settings.yaml", "work_checkouts: invalid\n")],
        "current",
        "0",
        false,
    );
    restore(&h);
    let reply = update(&h, STAMP, false);
    assert_eq!(reply["start_tasks"], false);
    assert!(reply["warning"]
        .as_str()
        .unwrap()
        .contains("careerbrew config set work_checkouts careerbrew"));
    assert_eq!(reply["update_seconds"], 0.0);
    let plain = native_command(&h, &["day", "start", "--update-only", "--json"])
        .output()
        .unwrap();
    assert_eq!(plain.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&plain.stderr).trim(),
        reply["warning"].as_str().unwrap()
    );
}

#[test]
fn two_old_chats_each_reload_after_another_chat_updates() {
    strict(NOW);
    let mut h = update_home("work-chats", &[ZONE, PLAIN], "current", "0", true);
    with_claude_folder(&mut h);
    fake_tools(
        &mut h,
        &[(
            "agentbrew",
            r#"if [ -f "$HOME/change" ]; then echo new > "$HOME/.claude/skills/demo"; fi"#,
        )],
    );
    restore(&h);
    let dir = h.home.join(".claude/skills");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("demo"), "old").unwrap();
    let keys = [format!("{STAMP}:first"), format!("{STAMP}:second")];
    for key in &keys {
        assert_eq!(update(&h, key, false)["start_tasks"], true);
    }
    std::fs::write(h.home.join("change"), "").unwrap();
    let out = native_command(
        &h,
        &[
            "day",
            "start",
            "--update-only",
            "--force",
            "--json",
            "--loaded-stamp",
            &format!("{STAMP}:updater"),
        ],
    )
    .output()
    .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(std::fs::read_to_string(dir.join("demo")).unwrap(), "new\n");
    for key in &keys {
        let prompt = update(&h, key, false);
        assert_eq!(prompt["chat"]["skills"], "old", "{prompt}");
        assert_eq!(prompt["start_tasks"], true);
        assert_eq!(prompt["reload_instructions"], true);
        assert_eq!(prompt["fault"], false);
        assert!(prompt["message"].is_null());
        let next = update(&h, key, false);
        assert_eq!(next["start_tasks"], true);
        assert_eq!(next["fault"], false);
    }
}

#[test]
fn consent_survives_midnight_and_only_covers_the_prompted_versions() {
    strict("2026-11-20T23:59:00");
    let h = update_home("work-midnight", &[ZONE, PLAIN], "current", "0", false);
    restore(&h);
    let key = "previous:night";
    let tools = h._dir.path().join("checkout/.mcp.json");
    assert!(!tools.exists() && !tools.is_symlink());
    assert_eq!(update(&h, key, false)["start_tasks"], true);
    std::fs::write(&tools, "{}").unwrap();
    assert_eq!(update(&h, key, false)["start_tasks"], false);
    strict("2026-11-21T00:01:00");
    assert_eq!(update(&h, key, false)["start_tasks"], false);
    assert_eq!(update(&h, key, true)["start_tasks"], true);
    let next = update(&h, key, false);
    assert_eq!(next["start_tasks"], true);
    assert_eq!(next["fault"], false);
    std::fs::write(&tools, "new").unwrap();
    assert_eq!(update(&h, key, false)["start_tasks"], false);
    std::fs::write(&tools, "newer").unwrap();
    assert_eq!(update(&h, key, true)["start_tasks"], false);
    assert_eq!(update(&h, key, false)["start_tasks"], false);
    strict("2026-12-07T00:01:00");
    assert_eq!(update(&h, key, true)["start_tasks"], false);
    assert_eq!(update(&h, key, false)["start_tasks"], true);
}

#[test]
fn unreadable_update_record_stays_in_place() {
    strict(NOW);
    let h = update_home(
        "work-protected-record",
        &[ZONE, PLAIN],
        "current",
        "0",
        false,
    );
    restore(&h);
    let record = h.data.join("work/update-chat.json");
    std::fs::create_dir_all(record.parent().unwrap()).unwrap();
    let sealed = careerbrew_vault::MAGIC;
    std::fs::write(&record, sealed).unwrap();
    let reply = update(&h, STAMP, false);
    assert!(reply["warning"]
        .as_str()
        .unwrap()
        .contains("work/update-chat.json"));
    assert!(reply.get("backup").is_none());
    assert_eq!(std::fs::read(record).unwrap(), sealed);
}

#[test]
fn consecutive_instruction_updates_do_not_interrupt_work() {
    strict(NOW);
    let mut h = update_home("work-restart", &[ZONE, PLAIN], "current", "0", true);
    with_claude_folder(&mut h);
    fake_tools(
        &mut h,
        &[(
            "agentbrew",
            r#"if [ -f "$HOME/second" ]; then
  echo second > "$HOME/.claude/skills/demo"
  echo second > "$FAKE_TOP/commands/extra.md"
else
  echo first > "$HOME/.claude/skills/demo"
  exit 1
fi"#,
        )],
    );
    restore(&h);
    std::fs::create_dir_all(h.home.join(".claude/skills")).unwrap();
    let first = format!("{STAMP}:first");
    let fresh = format!("{STAMP}:fresh");
    let initial = update(&h, &first, false);
    assert_eq!(initial["start_tasks"], true);
    assert_eq!(initial["reload_instructions"], true);
    std::fs::write(h.home.join("second"), "").unwrap();
    let second = update(&h, &fresh, false);
    assert_eq!(second["chat"]["skills"], "old");
    assert_eq!(second["chat"]["commands"], "old");
    assert_eq!(second["start_tasks"], true, "{second}");
    assert_eq!(second["fault"], false);
    assert_eq!(second["reload_instructions"], true);
    assert!(second["message"].is_null());
    assert_eq!(update(&h, &fresh, false)["start_tasks"], true);
    assert_eq!(update(&h, &first, true)["start_tasks"], false);
}
