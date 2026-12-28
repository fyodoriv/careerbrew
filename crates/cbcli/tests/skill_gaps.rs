//! Five gaps in the skill texts: #220, #822, #29, #16 and #59. Each test
//! holds the rule in the skill that teaches it, and for #822 also runs the
//! commands the day planner names.
mod port_home;

use port_home::Home;

const NOW: &str = "2026-10-28T09:00:00";

fn text(name: &str) -> String {
    let path = format!("{}/../../{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path).unwrap()
}

fn holds(name: &str, phrases: &[&str]) {
    let got = text(name);
    for phrase in phrases {
        assert!(got.contains(phrase), "{name}: {phrase}");
    }
}

#[test]
fn the_work_day_repairs_setup_and_starts_while_it_asks() {
    holds(
        "skills/careerbrew-work-day/SKILL.md",
        &[
            "Do each safe setup repair without asking",
            "start the start gate and each ready step in the same turn that asks",
        ],
    );
    holds(
        "commands/work.md",
        &["do each safe setup repair without asking"],
    );
}
