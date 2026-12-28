//! #124: an ask carries context, options and a recommended pick. The skill
//! text holds that rule; the command keeps the Python behaviour.
mod port_home;

use port_home::Home;

const NOW: &str = "2026-10-28T09:00:00+00:00";

// Intentional difference from Python (#58). Only the owner sees the list.
#[test]
fn waiting_drafts_follow_verified_saves_and_owner_replies() {
    let home = Home::new(&[("reply.txt", "Release schedule\nDo not preview this line.")]);
    let link = "https://example.com/threads/77";
    let file = home.data.join("reply.txt");
    for _ in 0..2 {
        let (code, out, err) = home.run_with(
            NOW,
            &[],
            &["draft", "replace", link, "--file", file.to_str().unwrap()],
        );
        assert_eq!(code, 0, "{out}{err}");
    }
    let list = ["work", "session", "list"];
    let (_, hidden, _) = home.run_with(NOW, &[], &list);
    assert!(!hidden.contains(link) && !hidden.contains("Release schedule"));
    let later = "2026-10-28T10:00:00+00:00";
    let (code, out) = home.tty(later, &[], &list);
    assert_eq!(code, 0, "{out}");
    assert_eq!(out.matches("Saved reply").count(), 1, "{out}");
    for word in ["Drafts waiting for you", link, "1h", "not checked"] {
        assert!(out.contains(word), "{out}");
    }
    assert!(!out.contains("Release schedule") && !out.contains("Do not preview"));
    let (status, work) = home.get(later, "/api/work").unwrap();
    assert_eq!(status, 200, "{work}");
    let (_, json) = home.tty(later, &[], &["work", "session", "list", "--json"]);
    let sessions: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(work["waiting_drafts"], sessions["waiting_drafts"]);
    assert_eq!(work["waiting_drafts"][0]["url"], link);
    home.ok(later, &["day", "render"]);
    let html = home.read("out/reports/latest.html");
    assert!(html.contains("Drafts waiting for you") && html.contains("Saved reply"));
    assert!(html.contains(&format!("href=\"{link}\"")));
    assert!(!html.contains("Release schedule") && !html.contains("Do not preview"));
    let feed = "work/feed/events.jsonl";
    let event = |actor: &str, thread: &str, at: &str| {
        serde_json::json!({"actor":actor,"thread":thread,"at":at}).to_string()
    };
    let after = "2026-10-28T09:10:00Z";
    home.write(
        feed,
        &[
            event("me", link, "2026-10-28T09:00:00Z"),
            event("other", link, after),
            event("me", "elsewhere", after),
        ]
        .join("\n"),
    );
    assert!(home.tty(later, &[], &list).1.contains(link));
    home.write(feed, &event("me", link, after));
    assert!(!home.tty(later, &[], &list).1.contains(link));
    home.write(feed, "");
    assert!(!home.tty(later, &[], &list).1.contains(link));
    assert_eq!(home.tty(later, &[], &["draft", "show", link]).0, 0);
    home.ok(
        later,
        &["draft", "replace", link, "--file", file.to_str().unwrap()],
    );
    let path = careerbrew_sessions::drafts::LocalBackend::new(&home.data).path(link);
    std::fs::write(&path, [0xff]).unwrap();
    assert!(home.tty(later, &[], &list).1.contains("not checked"));
    std::fs::remove_file(path).unwrap();
    assert!(!home.tty(later, &[], &list).1.contains(link));
}

#[test]
fn damaged_receipts_do_not_hide_other_targets() {
    let home = Home::new(&[("reply.txt", "Unpublished opening line")]);
    let file = home.data.join("reply.txt");
    home.ok(
        NOW,
        &[
            "draft",
            "replace",
            "chat:ok",
            "--file",
            file.to_str().unwrap(),
        ],
    );
    for (i, broken) in ["{", "{}", "{\"target\":\"../bad\"}"].iter().enumerate() {
        home.write(&format!("drafts/waiting/{i:024}.json"), broken);
    }
    let digest = careerbrew_sessions::digest("chat:bad");
    home.write(
        &format!("drafts/waiting/{}.json", &digest[..24]),
        r#"{"target":"chat:bad","saved":"broken"}"#,
    );
    let (code, out) = home.tty(NOW, &[], &["work", "session", "list"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("chat:ok"), "{out}");
    let check = |text: &str| {
        assert_eq!(
            text.matches("4 receipts could not be read").count(),
            1,
            "{text}"
        );
        for part in [
            "drafts/waiting",
            "careerbrew draft replace",
            "then delete",
            "chat:ok",
        ] {
            assert!(text.contains(part), "{part} missing from {text}");
        }
        assert!(!text.contains("chat:bad"));
    };
    check(&out);
    let (status, work) = home.get(NOW, "/api/work").unwrap();
    assert_eq!(status, 200);
    let rows = &work["waiting_drafts"];
    assert_eq!(rows.as_array().unwrap().len(), 2);
    assert_eq!(rows[0]["target"], "chat:ok");
    assert_eq!(rows[1]["unreadable_receipts"], 4);
    check(&rows.to_string());
    let (code, json) = home.tty(NOW, &[], &["work", "session", "list", "--json"]);
    assert_eq!(code, 0, "{json}");
    assert_eq!(
        &serde_json::from_str::<serde_json::Value>(&json).unwrap()["waiting_drafts"],
        rows
    );
    home.ok(NOW, &["day", "render"]);
    check(&home.read("out/reports/latest.html"));
    std::fs::write(home.data.join("drafts/waiting/unreadable.json"), [0xff]).unwrap();
    let (_, out) = home.tty(NOW, &[], &["work", "session", "list"]);
    assert_eq!(
        out.matches("5 receipts could not be read").count(),
        1,
        "{out}"
    );
    assert!(out.contains("chat:ok"));
}

// US-75. Exercise the actual work-day report at both widths on hosted Linux.
// The browser profile and pictures live only for this synthetic home.
#[test]
#[cfg(target_os = "linux")]
fn us_75_waiting_drafts_on_desktop_and_phone() {
    if std::env::var_os("GITHUB_ACTIONS").is_none() {
        return;
    }
    let home = Home::new(&[("reply.txt", "Schedule the next review")]);
    let file = home.data.join("reply.txt");
    let report = home.data.join("out/reports/latest.html");
    for phase in ["before", "after"] {
        if phase == "after" {
            home.ok(
                NOW,
                &[
                    "draft",
                    "replace",
                    "https://example.com/threads/42",
                    "--file",
                    file.to_str().unwrap(),
                ],
            );
        }
        home.ok(NOW, &["day", "render"]);
        let body = home.read("out/reports/latest.html");
        assert_eq!(body.contains("Drafts waiting for you"), phase == "after");
        for (name, width) in [("desktop", 1280u32), ("phone", 390)] {
            let path = home.base.join(format!("{name}-{phase}.png"));
            let output = std::process::Command::new("google-chrome")
                .args([
                    "--headless",
                    "--disable-gpu",
                    "--no-first-run",
                    "--use-mock-keychain",
                    "--password-store=basic",
                    "--disable-background-networking",
                    "--force-device-scale-factor=1",
                ])
                .arg(format!(
                    "--user-data-dir={}",
                    home.base.join("browser").display()
                ))
                .arg(format!("--screenshot={}", path.display()))
                .arg(format!("--window-size={width},1200"))
                .arg(format!("file://{}", report.display()))
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "US-75 {name} {phase} browser failed"
            );
            let image = std::fs::read(path).unwrap();
            assert_eq!(&image[16..20], &width.to_be_bytes());
            if phase == "after" {
                let before = std::fs::read(home.base.join(format!("{name}-before.png"))).unwrap();
                assert!(image != before, "{name} must show the new block");
            }
        }
    }
}

#[test]
fn operator_sends_drafts_only_refuses_send_requests() {
    let home = Home::new(&[]);
    for args in [
        &["work", "project", "add", "synth"][..],
        &["work", "session", "open", "synth", "--id", "sess-1"],
        &["config", "set", "operator_sends_drafts", "true"],
    ] {
        let (code, out, err) = home.run_with(NOW, &[], args);
        assert_eq!(code, 0, "{out}{err}");
    }
    let ask = |q: &str| {
        home.run_with(
            NOW,
            &[],
            &[
                "work",
                "session",
                "ask",
                "sess-1",
                q,
                "--recheck",
                "https://example.com/pr/7",
            ],
        )
    };
    let (code, out, err) = ask("Send this draft?");
    assert_ne!(code, 0);
    assert!(format!("{out}{err}").contains("Drafts waiting for you"));
    assert_eq!(ask("Send this draft or revise the date?").0, 0);
}

#[test]
fn the_plain_command_still_saves_a_short_question() {
    let home = Home::new(&[]);
    for args in [
        &["work", "project", "add", "synth"][..],
        &["work", "session", "open", "synth", "--id", "sess-1"],
        &[
            "work",
            "session",
            "ask",
            "sess-1",
            "Ship it?",
            "--recheck",
            "https://example.com/pr/7",
        ],
    ] {
        let (code, out, err) = home.run_with(NOW, &[], args);
        assert_eq!(code, 0, "{args:?}: {out}{err}");
    }
}

#[test]
fn every_skill_example_of_an_ask_has_two_options_and_a_pick() {
    for skill in ["careerbrew-work-day", "careerbrew-indie"] {
        let path = format!(
            "{}/../../skills/{skill}/SKILL.md",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(&path).unwrap();
        let examples: Vec<&str> = text
            .lines()
            .filter(|line| line.contains("work session ask <id> \""))
            .collect();
        assert!(!examples.is_empty(), "{skill}: no example of an ask");
        for line in examples {
            assert!(
                line.contains("--option <a> --option <b> --pick <a>"),
                "{skill}: {line}"
            );
        }
        assert!(text.contains("never a bare id"), "{skill}");
    }
}
