//! #124: an ask carries context, options and a recommended pick. The skill
//! text holds that rule; the command keeps the Python behaviour.
mod port_home;

use port_home::Home;

const NOW: &str = "2026-10-28T09:00:00";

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
