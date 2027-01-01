use super::*;

const FILE_FIX: &str = "work/fixers.jsonl";
fn at(h: &Home, minute: u8) -> Command {
    let mut c = turn(h);
    c.env("CAREERBREW_NOW", format!("2026-12-02T18:{minute:02}:00Z"));
    c
}
fn look(h: &Home, minute: u8) {
    output(&mut at(h, minute), 0);
}
fn plant(h: &Home, state: Value) {
    let mut events = vec![json!({"index":1,"day":"2026-12-02","state":"Pending"})];
    if state != "Pending" {
        events.push(json!({"index":1,"day":"2026-12-02","state":state}));
    }
    journal(h, &events);
}
fn launches(h: &Home) -> String {
    fs::read_to_string(h.home.join("launches")).unwrap_or_default()
}
fn status(h: &Home) -> Value {
    serde_json::from_str::<Value>(&list(h)).unwrap()["returned"][0]["repair"].clone()
}
fn due() -> Home {
    let h = returned();
    plant(&h, json!("Failed"));
    look(&h, 0);
    h
}
#[test]
fn only_four_outcomes_after_fifteen_minutes() {
    for (state, reason) in [
        (json!("Failed"), "Orca refused the launch."),
        (json!("Unavailable"), "The place is unavailable."),
        (json!("Pending"), "The restart is unknown."),
        (json!({"Launched":"unconfirmed"}), "The restart is unknown."),
        (
            Value::Null,
            "Two restarts already attempted for this issue.",
        ),
    ] {
        let h = returned();
        if state.is_null() {
            let mut board = rows(&h);
            let mut entries = vec![];
            for i in 1..=2 {
                entries.push(json!({"index":2*i-1,"day":"2026-12-02","state":"Pending"}));
                for j in 0..2 {
                    let mut row = board[j].clone();
                    row["number"] = json!(i + 1);
                    row["id"] = json!(format!("b{}", board.len() + 1));
                    board.push(row);
                }
            }
            replace(&h, &board);
            journal(&h, &entries);
        } else {
            plant(&h, state);
        }
        look(&h, 0);
        look(&h, 14);
        assert_eq!(launches(&h), "");
        look(&h, 15);
        look(&h, 31);
        assert_eq!(launches(&h),format!("agent\nlaunch\n--surface\nchat\n--agent\nclaude\n--worktree\npath:{}/one's checkout\n--prompt\nRun careerbrew work claim take --session chat issue:sample/one#42 first. Stop if another chat holds it. {reason} This is a short repair only. Do not work on the task, write code, push or change a pull request. Read careerbrew work claim list, the newest handover, git status and the open pull request. Find the one cause. Free a place only when Orca shows no chat for this task. Give the task back once with careerbrew board add --kind handover --task issue:sample/one#42@NUMBER --file NOTE using your claim number. Start NOTE with this exact line: Repair of watcher return issue:sample/one#42\nThen give the cause or say none found, what changed and the next step. Even if you find no cause, hand back before stopping. Finish the handover and stop by 100,000 tokens.\n--json\n",h.home.canonicalize().unwrap().display()));
        assert_eq!(status(&h), "repair chat started");
        assert!(!h.data.join("work/allowance.yaml").exists());
    }
}
#[test]
fn changed_outcome_and_lost_reply() {
    let h = due();
    plant(&h, json!("Unavailable"));
    look(&h, 15);
    look(&h, 29);
    assert_eq!(launches(&h), "");
    fs::write(h.home.join("case"), "empty").unwrap();
    look(&h, 30);
    look(&h, 50);
    assert_eq!(status(&h), "repair chat unknown");
    assert_eq!(launches(&h).matches("launch\n").count(), 1);
}
#[test]
fn recheck_before_repair() {
    for case in [
        "busy",
        "quota",
        "blocked",
        "closed",
        "assigned",
        "unreadable",
    ] {
        let h = due();
        fs::write(h.home.join("case"), case).unwrap();
        look(&h, 15);
        assert_eq!(launches(&h), "");
        assert!(status(&h).as_str().unwrap().starts_with("no repair chat."));
        if case == "busy" {
            assert_eq!(
                status(&h),
                "no repair chat. An agent is working in the folder."
            );
        }
    }
}
#[test]
fn four_a_day() {
    let h = returned();
    let mut board = rows(&h);
    let mut entries = vec![];
    for i in 0..5 {
        if i > 0 {
            for j in 0..2 {
                let mut row = board[j].clone();
                row["task"] = json!(format!("issue:sample/one#{}", 42 + i));
                row["id"] = json!(format!("b{}", board.len() + 1));
                board.push(row);
            }
        }
        entries.push(json!({"index":2*i+1,"day":"2026-12-02","state":"Pending"}));
    }
    replace(&h, &board);
    journal(&h, &entries);
    for t in [0, 15, 16, 17, 18, 19] {
        look(&h, t);
    }
    assert_eq!(launches(&h).matches("launch\n").count(), 4);
    assert!(list(&h).contains("Four repair chats already attempted today."));
}
#[test]
fn restart_first_even_with_damage() {
    for damage in [false, true] {
        let h = due();
        let mut board = rows(&h);
        for j in 0..2 {
            let mut row = board[j].clone();
            row["task"] = json!("issue:sample/one#43");
            row["id"] = json!(format!("b{}", board.len() + 1));
            board.push(row);
        }
        replace(&h, &board);
        if damage {
            fs::write(h.data.join(FILE_FIX), "broken").unwrap();
        }
        look(&h, 15);
        assert_eq!(launches(&h).matches("launch\n").count(), 1);
        assert!(launches(&h).contains("#43 first."));
        look(&h, 16);
        if damage {
            assert!(list(&h).contains("Cannot read work/fixers.jsonl."));
            assert_eq!(fs::read_to_string(h.data.join(FILE_FIX)).unwrap(), "broken");
            assert_eq!(launches(&h).matches("launch\n").count(), 1);
        } else {
            assert_eq!(launches(&h).matches("launch\n").count(), 2);
        }
    }
}
#[test]
fn simultaneous_repairs() {
    for _ in 0..20 {
        let h = due();
        fs::write(h.home.join("case"), "pair").unwrap();
        let first = at(&h, 15)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let began = std::time::Instant::now();
        while !h.home.join("entered").exists() {
            assert!(began.elapsed() < Duration::from_secs(8));
            std::thread::sleep(Duration::from_millis(10));
        }
        fs::rename(h.data.join("day/watch.lock"), h.home.join("first.lock")).unwrap();
        let second = at(&h, 15).output().unwrap();
        fs::write(h.home.join("done"), "").unwrap();
        assert!(second.status.success());
        assert!(first.wait_with_output().unwrap().status.success());
        assert_eq!(launches(&h).matches("launch\n").count(), 1);
    }
}
fn deployment(h: &Home) {
    fs::create_dir_all(h.data.join("work/measure")).unwrap();
    fs::write(h.data.join("work/measure/merges.json"),json!([{"step":6,"day":"2026-12-01","inside":true,"commit":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","merged_at":1796126400}]).to_string()).unwrap();
}
fn measure(h: &Home) -> Value {
    let mut c = native_command(h, &["work", "measure", "--step", "6", "--json"]);
    c.env("CAREERBREW_NOW", "2026-12-02T18:55:00Z");
    serde_json::from_str::<Value>(&output(&mut c, 0)).unwrap()
}

#[test]
fn repair_claim_never_confirms_an_unknown_restart() {
    for damage in [false, true] {
        let h = fixture("confirm");
        deployment(&h);
        look(&h, 0);
        let pending = serde_json::from_str(stored(&h, FILE_NAME).lines().next().unwrap()).unwrap();
        journal(&h, &[pending]);
        look(&h, 15);
        assert_eq!(status(&h), "repair chat started");
        let before = stored(&h, FILE_NAME);
        assert!(reserved(&h));
        assert_eq!(measure(&h)["restarts"], 0);
        if damage {
            fs::write(h.data.join(FILE_FIX), "broken").unwrap();
        }
        output(
            cmd(&h, "b", TAKE).env("CAREERBREW_NOW", "2026-12-02T18:16:00Z"),
            0,
        );
        look(&h, 17);
        assert_eq!(stored(&h, FILE_NAME), before);
        assert!(reserved(&h));
        assert_eq!(measure(&h)["restarts"], 0);
    }
}

fn competitors(h: &Home, count: usize) {
    let mut board = rows(h);
    for i in 0..count {
        for j in 0..2 {
            let mut r = board[j].clone();
            r["task"] = json!(format!("issue:sample/one#{}", 43 + i));
            r["id"] = json!(format!("b{}", board.len() + 1));
            board.push(r);
        }
    }
    replace(h, &board);
}

#[test]
fn read_only_restart_file_accepts_a_skip_before_a_due_repair() {
    let h = due();
    competitors(&h, 1);
    fs::write(h.home.join("case"), "closed-43").unwrap();
    fs::set_permissions(h.data.join(FILE_NAME), fs::Permissions::from_mode(0o444)).unwrap();
    look(&h, 15);
    assert_eq!(launches(&h).matches("launch\n").count(), 1);
    assert_eq!(status(&h), "repair chat started");
    let journal = stored(&h, FILE_NAME);
    let entry: Value = serde_json::from_str(journal.lines().next_back().unwrap()).unwrap();
    assert_eq!(entry["index"], 3);
    assert_eq!(entry["state"]["Skip"], "The issue is not open.");
}

#[test]
fn read_only_restart_history_allows_an_independent_repair() {
    let h = due();
    let path = h.data.join(FILE_NAME);
    let before = fs::read(&path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    look(&h, 15);
    assert_eq!(status(&h), "repair chat started");
    assert_eq!(fs::read(path).unwrap(), before);
}

#[test]
fn lost_launch_reply_keeps_the_attempt_and_updates_the_next_claim() {
    let h = returned();
    competitors(&h, 1);
    journal(
        &h,
        &[
            json!({"index":1,"day":"2026-12-02","state":"Pending"}),
            json!({"index":3,"day":"2026-12-02","state":"Pending"}),
        ],
    );
    look(&h, 0);
    fs::write(h.home.join("case"), "silent").unwrap();
    look(&h, 15);
    let mut phases = std::collections::BTreeMap::new();
    for line in stored(&h, FILE_FIX).lines() {
        let row: Value = serde_json::from_str(line).unwrap();
        phases.insert(row["index"].as_u64().unwrap(), row["phase"].clone());
    }
    assert_eq!(phases[&1], "Pending");
    assert_eq!(phases[&3], json!({"Wait":"Another chat used this turn."}));
    assert_eq!(launches(&h).matches("launch\n").count(), 1);
}

#[test]
fn unavailable_place_leaves_a_launch_for_repair() {
    let h = due();
    competitors(&h, 1);
    let lock = fs::File::create(h.data.join("work/.allowance.yaml.lock")).unwrap();
    lock.lock().unwrap();
    look(&h, 15);
    assert!(stored(&h, FILE_NAME).contains("Unavailable"));
    assert_eq!(launches(&h).matches("launch\n").count(), 1);
    assert!(launches(&h).contains("#42 first."));
}

#[test]
fn repair_has_time_even_after_slow_restart_checks() {
    let h = due();
    competitors(&h, 9);
    let gh = h.home.join("gh");
    let fake = fs::read_to_string(&gh).unwrap().replace("slow:issue*)",r#"slow:issue*) if test "$3" = 42; then echo '{"state":"OPEN","labels":[],"assignees":[]}'; exit 0; fi;"#);
    fs::write(gh, fake).unwrap();
    fs::write(h.home.join("case"), "slow").unwrap();
    look(&h, 15);
    assert!(
        fs::read_to_string(h.home.join("checked"))
            .unwrap()
            .lines()
            .count()
            < 9
    );
    assert_eq!(launches(&h).matches("launch\n").count(), 1);
    assert!(launches(&h).contains("#42 first."));
}

#[test]
fn short_launch_budget_preserves_the_only_attempt() {
    let h = returned();
    competitors(&h, 5);
    let entries: Vec<_> = (0..6)
        .map(|i| json!({"index":2*i+1,"day":"2026-12-02","state":"Pending"}))
        .collect();
    journal(&h, &entries);
    look(&h, 0);
    let gh = h.home.join("gh");
    let fake = fs::read_to_string(&gh).unwrap().replace("slow:issue*)",r#"slow:issue*) if test "$3" = 47; then echo '{"state":"OPEN","labels":[],"assignees":[]}'; exit 0; fi;"#);
    fs::write(gh, fake).unwrap();
    fs::write(h.home.join("case"), "slow").unwrap();
    look(&h, 15);
    assert_eq!(launches(&h), "");
    assert!(list(&h).contains("This turn ran out of time. A later turn tries again."));
    for line in stored(&h, FILE_FIX).lines() {
        assert!(serde_json::from_str::<Value>(line).unwrap()["phase"]["Wait"].is_string());
    }
}

#[test]
fn journal_guards_survive_a_day_change() {
    use std::os::unix::fs::symlink;
    for fixing in [false, true] {
        for (fault, reason) in [
            ("suffix", "Cannot read"),
            ("file", "link"),
            ("folder", "link"),
            ("lock", "Waiting"),
            ("label", "Cannot check the GitHub issue."),
        ] {
            let h = if fixing { due() } else { returned() };
            if !fixing {
                journal(
                    &h,
                    &[json!({"index":1,"day":"2026-12-02","state":{"Skip":"Waiting."}})],
                );
            }
            let file = h.data.join(if fixing { FILE_FIX } else { FILE_NAME });
            if fault == "suffix" {
                let mut bytes = fs::read(&file).unwrap();
                bytes.push(b'!');
                fs::write(&file, bytes).unwrap();
            }
            let before = fs::read(&file).unwrap();
            let mut hold = None;
            match fault {
                "suffix" => (),
                "lock" => {
                    let lock = fs::File::create(careerbrew_vault::lock::lock_path(&file)).unwrap();
                    lock.lock().unwrap();
                    hold = Some(lock);
                }
                "label" => fs::write(h.home.join("case"), "blank").unwrap(),
                _ => {
                    let path = match fault {
                        "file" => file.clone(),
                        "folder" => h.data.join("work"),
                        _ => unreachable!(),
                    };
                    let moved = path.with_extension("saved");
                    fs::rename(&path, &moved).unwrap();
                    symlink(moved, path).unwrap();
                }
            }
            fs::write(h.data.join("day/plan-2026-12-03.json"), "{}").unwrap();
            output(turn(&h).env("CAREERBREW_NOW", "2026-12-03T00:01:00Z"), 0);
            assert_eq!(launches(&h), "", "{fault}, fixing={fixing}");
            if fault == "folder" {
                let out = cmd(&h, "a", &["work", "claim", "list", "--json"])
                    .env("CAREERBREW_NOW", "2026-12-02T18:00:00Z")
                    .output()
                    .unwrap();
                assert_eq!(out.status.code(), Some(1), "fixing={fixing}: {out:?}");
                assert_eq!(
                    out.stderr, b"The work is a link. Restore the original path.\n",
                    "fixing={fixing}"
                );
            } else {
                let result = list(&h);
                assert!(result.contains(reason), "{fault}: {result}");
                if fault == "suffix" {
                    let key = if fixing { "repair" } else { "restart" };
                    let parsed: Value = serde_json::from_str(&result).unwrap();
                    let state = parsed["returned"][0][key].as_str().unwrap();
                    assert!(
                        state.contains("unknown. Check Orca before releasing the place."),
                        "{state}"
                    );
                }
            }
            if fault != "label" {
                assert_eq!(fs::read(file).unwrap(), before);
            }
            drop(hold);
            if fault == "lock" {
                output(turn(&h).env("CAREERBREW_NOW", "2026-12-03T00:02:00Z"), 0);
                assert_eq!(launches(&h).matches("launch\n").count(), 1);
            }
        }
    }
}

#[test]
fn linked_data_root_allows_both_kinds_of_launch() {
    for fixing in [false, true] {
        let h = if fixing { due() } else { returned() };
        // Linked roots ignore the test clock. Make the previous look old on any runner.
        if fixing {
            let mut first: Value = serde_json::from_str(stored(&h, FILE_FIX).trim()).unwrap();
            first["since"] = json!(1);
            let key = careerbrew_vault::synthetic::key_for_data(
                &h.data,
                std::path::Path::new(&h.key),
                false,
            )
            .unwrap();
            fs::write(
                h.data.join(FILE_FIX),
                careerbrew_vault::seal(key.trim(), format!("{first}\n").as_bytes()).unwrap(),
            )
            .unwrap();
        }
        let day = chrono::Utc::now().date_naive();
        fs::write(h.data.join(format!("day/plan-{day}.json")), "{}").unwrap();
        let moved = h.data.with_extension("saved");
        fs::rename(&h.data, &moved).unwrap();
        std::os::unix::fs::symlink(moved, &h.data).unwrap();
        look(&h, 15);
        assert_eq!(
            launches(&h).matches("launch\n").count(),
            1,
            "fixing={fixing}"
        );
    }
}

#[test]
fn fixer_lock_failure_names_write_access() {
    let h = returned();
    plant(&h, json!("Failed"));
    fs::create_dir(h.data.join("work/.fixers.jsonl.lock")).unwrap();
    assert!(output(&mut at(&h, 0), 0).contains("Cannot read or write work/fixers.jsonl."));
    assert!(!h.data.join(FILE_FIX).exists());
}

#[test]
fn missing_step_date_is_not_journal_damage() {
    let h = due();
    assert_eq!(
        measure(&h)["fixers_over_reason"],
        "No readable step 6 deployment date."
    );
}

#[test]
fn damaged_board_is_not_journal_damage() {
    let h = due();
    deployment(&h);
    fs::write(h.data.join("work/board.jsonl"), "broken").unwrap();
    assert_eq!(
        measure(&h)["fixers_over_reason"],
        "Cannot read work/board.jsonl."
    );
}

#[test]
fn missing_provider_claim_keeps_both_counts() {
    let h = due();
    deployment(&h);
    look(&h, 15);
    let report = measure(&h);
    assert_eq!(report["fixers"], 1);
    assert_eq!(report["fixers_ok"], 0);
    assert!(report["fixers_over"].is_null());
    assert_eq!(
        report["fixers_over_reason"],
        "No repair claim within 30 minutes of the saved attempt."
    );
}

#[test]
fn only_the_timely_claimant_can_complete_a_repair() {
    for (minute, takeover, expected) in [(31, false, 0), (30, true, 0), (30, false, 1)] {
        let h = due();
        deployment(&h);
        look(&h, 15);
        output(
            cmd(&h, "alpha", TAKE).env(
                "CAREERBREW_NOW",
                format!("2026-12-02T18:{}:00Z", 15 + minute),
            ),
            0,
        );
        let mut board = rows(&h);
        let mut last = board.last().unwrap().clone();
        if takeover {
            last["id"] = json!("b4");
            last["chat"] = json!("beta");
            last["number"] = json!(3);
            last["at"] = json!("2026-12-02T18:47:00Z");
            board.push(last.clone());
        }
        last["id"] = json!(format!("b{}", board.len() + 1));
        last["kind"] = json!("handover");
        last["at"] = json!("2026-12-02T18:50:00Z");
        last["process"] = Value::Null;
        last["text"] = json!("Resume the draft.");
        board.push(last);
        replace(&h, &board);
        let report = measure(&h);
        assert_eq!(report["fixers"], 1);
        assert_eq!(report["fixers_ok"], expected);
        if minute == 31 {
            assert!(report["fixers_over"].is_null());
            assert_eq!(
                report["fixers_over_reason"],
                "No repair claim within 30 minutes of the saved attempt."
            );
        }
    }
}

#[test]
fn repair_handover_returns_to_plan() {
    let h = due();
    look(&h, 15);
    deployment(&h);
    fs::write(h.home.join("note"),"Repair of watcher return issue:sample/one#42\nNo cause found. No changes. Resume the draft.").unwrap();
    assert_eq!(measure(&h)["fixers_ok"], 0);
    output(
        cmd(&h, "alpha", TAKE).env("CAREERBREW_NOW", "2026-12-02T18:16:00Z"),
        0,
    );
    output(
        add(&h, "alpha", "handover", "issue:sample/one#42@2")
            .env("CAREERBREW_NOW", "2026-12-02T18:17:00Z"),
        0,
    );
    look(&h, 18);
    look(&h, 40);
    assert_eq!(launches(&h).matches("launch\n").count(), 1);
    assert_eq!(rows(&h).last().unwrap()["kind"], "handover");
    assert!(serde_json::from_str::<Value>(&list(&h))
        .unwrap()
        .get("returned")
        .is_none());
    assert!(output(
        cmd(&h, "c", NEXT).env("CAREERBREW_NOW", "2026-12-02T18:41:00Z"),
        0
    )
    .contains("handover issue:sample/one#42"));
    let next: Value = serde_json::from_str(&output(
        cmd(&h, "c", NEXT)
            .arg("--json")
            .env("CAREERBREW_NOW", "2026-12-02T18:41:00Z"),
        0,
    ))
    .unwrap();
    assert_eq!(next["task"], TASK);
    assert_eq!(next["number"], 2);
    assert_eq!(
        next["text"].as_str().unwrap().lines().next(),
        Some("Repair of watcher return issue:sample/one#42")
    );
    assert_eq!(
        next["next_command"],
        "careerbrew work claim take --session chat issue:sample/one#42"
    );
    let recipe = output(
        cmd(
            &h,
            "c",
            &["work", "start", "--host", "claude", "--issue", "42"],
        )
        .current_dir(h.home.join("one's checkout"))
        .env("PATH", &h.path)
        .env("CAREERBREW_NOW", "2026-12-02T18:41:00Z"),
        0,
    );
    assert!(recipe.contains("Open handover: 2026-12-02 claude @2"));
    let skill = include_str!("../../../../skills/careerbrew-work-plan/SKILL.md");
    assert!(skill.contains("Repair of watcher return issue:OWNER/PROJECT#N"));
    let report = measure(&h);
    assert_eq!(report["fixers"], 1);
    assert_eq!(report["fixers_ok"], 1);
    assert!(report["fixers_over"].is_null() && report["fixers_over_reason"].is_string());
}

#[test]
fn exclude_every_wait_even_if_the_next_check_would_pass() {
    use careerbrew_workday::{fixer::outcome, restart::*};
    for reason in [
        BAD,
        DAILY,
        PLACE,
        PROCESS,
        FOLDER,
        REMOTE,
        AGENTS,
        "An agent is working in the folder.",
        ISSUE,
        CLOSED,
        BLOCKED,
        ASSIGNED,
        USAGE,
        QUOTA,
        NEWER,
        LATER,
        TIME,
        "Old wording.",
    ] {
        assert_eq!(outcome(&State::Skip(reason.into())), None, "{reason}");
    }
    assert_eq!(outcome(&State::Confirmed), None);
    assert_eq!(
        outcome(&State::Skip(LIMIT.into())),
        Some("Two restarts already attempted for this issue.")
    );
}
