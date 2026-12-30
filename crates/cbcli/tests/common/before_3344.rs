//! Intentional differences #3344. Only replay comparisons restore Python's
//! zero for no data, pending screens as losses and plural for one employer.
use super::common::{file_line, Home};
use careerbrew_vault::{open, seal, synthetic::key_for_data, MAGIC};
use std::path::Path;

pub fn recorded(text: &str, case: &str) -> String {
    let mut old = text.replace("1 practice company;", "1 practice companies;");
    let pending = match case {
        "names" | "d715-report-row" => Some(("practice", 1)),
        "d715-spelling" => Some(("target", 1)),
        "d715-keys" => Some(("practice", 7)),
        _ => None,
    };
    if let Some((tier, count)) = pending {
        let prefix = format!("\"{tier}\": {{\n      \"loops\": ");
        old = old.replace(&format!("{prefix}0,"), &format!("{prefix}{count},"));
    }
    if matches!(case, "target" | "dream") {
        // Two passes and one unanswered screen. The old third loop
        // unlocked target early, before the later offer unlocked dream.
        old = old.replace(
            "\"loops\": 2,\n      \"pass_rate\": 1.0",
            "\"loops\": 3,\n      \"pass_rate\": 0.667",
        );
    }
    if case == "target" {
        // The saved JSON escapes the arrow. Markdown and stdout use UTF-8.
        let now = if old.contains(r"NOW \u2192 Practice:") {
            r"NOW \u2192 "
        } else {
            "NOW → "
        };
        old = old
            .replace("phase: practice", "phase: target")
            .replace("Phase now: **practice**", "Phase now: **target**")
            .replace("\"phase\": \"practice\"", "\"phase\": \"target\"")
            .replace(&format!("{now}Practice:"), "Practice:")
            .replace("Target: after", &format!("{now}Target: after"));
    }
    old.replace("\"pass_rate\": null", "\"pass_rate\": 0.0")
}

pub fn files(home: &Home, rows: &mut [String], case: &str) {
    for row in rows {
        let Some((path @ ("jobs/strategy.json" | "out/strategy.md"), _)) = row.split_once(' ')
        else {
            continue;
        };
        let raw = std::fs::read(home.data.join(path)).unwrap();
        if raw.starts_with(MAGIC) {
            let key = key_for_data(&home.data, Path::new(&home.key), false).unwrap();
            let plain = open(Some(&key), &raw).unwrap();
            let old = recorded(std::str::from_utf8(&plain).unwrap(), case);
            *row = file_line(path, &seal(&key, old.as_bytes()).unwrap());
        } else if let Ok(text) = std::str::from_utf8(&raw) {
            *row = file_line(path, recorded(text, case).as_bytes());
        }
    }
}
