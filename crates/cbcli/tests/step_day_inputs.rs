//! Compare each command that rejected a valid record in #3494.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/refresh.rs"]
mod refresh;

fn observation(h: &common::Home, args: &[&str], side: common::Side) -> serde_json::Value {
    let mut seen = common::observe(h, args, &side);
    if args[1] == "end" {
        // Apply the replay schema rule during recording too. Keep all work bytes.
        let rel = "day/work-2026-12-03.json";
        let raw = std::fs::read_to_string(h.data.join(rel)).unwrap();
        let stamps = regex::Regex::new(r#",\n  "(?:version": \d+|updated_at": "[^"]*")"#).unwrap();
        let text = stamps.replace_all(&raw, "");
        let line = seen.files.iter_mut().find(|x| x.starts_with(rel)).unwrap();
        *line = common::file_line(rel, text.as_bytes());
    }
    oracle::result(&seen)
}

fn compare(args: &[&str], records: &[&'static str]) {
    common::strict("2026-12-03T10:00:00");
    let samples: serde_json::Value =
        serde_json::from_str(include_str!("broken_inputs/samples.json")).unwrap();
    for &rel in records {
        let empty = if rel.ends_with(".json") || rel.ends_with(".yaml") {
            "{}"
        } else {
            ""
        };
        let body = samples[rel]
            .as_str()
            .unwrap_or(empty)
            .replace("every: weekly", "every: 1w");
        let mut cases = vec![body];
        if rel.starts_with("day/pm-sending-") {
            cases.push(serde_json::json!({("0".repeat(64)):{"1":true}}).to_string());
        }
        for (index, text) in cases.into_iter().enumerate() {
            let files = vec![
                (".plaintext", ""),
                ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
                (rel, text.leak() as &str),
            ];
            let mut h = oracle::prepare_setup(&common::Setup {
                id: "day-inputs",
                cli: &[],
                files: files.leak(),
            });
            h.aliases
                .push((common::repo().display().to_string(), "<repo>"));
            common::native_checkout(&mut h);
            common::fake_tools(&mut h, &[("git", "exit 128")]);
            common::with_env(&mut h, "TZ", "UTC");
            let label = format!("{args:?} {rel} {index}");
            match args[1] {
                "watch" => refresh::same(&h, args, false, &label),
                "run" | "end" => {
                    let expected =
                        oracle::answer(&format!("reader/{label}"), oracle::start(&h, args), || {
                            observation(&h, args, common::Side::Python)
                        });
                    let actual = observation(&h, args, common::Side::Native);
                    assert_eq!(actual, expected, "{label}");
                }
                _ => {
                    oracle::assert_same(&h, args, true, &label);
                }
            }
        }
    }
}

#[test]
fn plan_records() {
    compare(
        &["day", "plan"],
        &[
            "plugins.lock.json",
            "work/live-sources.yaml",
            "ladders/README.md",
            "work/agents/state.json",
            "work/live/cycles.jsonl",
            "day/pm-sent-2026-12-02.md",
            "day/pm-sent-outcome-2026-12-02.json",
            "day/pm-sent-receipt-2026-12-02.json",
            "day/pm-sending-2026-12-03.json",
            "day/pm-resets.json",
        ],
    );
}

#[test]
fn next_records() {
    compare(
        &["day", "next"],
        &[
            "plugins.lock.json",
            "work/live-sources.yaml",
            "ladders/README.md",
            "work/agents/state.json",
            "work/live/cycles.jsonl",
            "day/pm-sent-2026-12-02.md",
            "day/pm-sent-outcome-2026-12-02.json",
            "day/pm-sent-receipt-2026-12-02.json",
            "day/pm-sending-2026-12-03.json",
            "day/pm-resets.json",
        ],
    );
}

#[test]
fn focus_records() {
    compare(
        &["work", "focus"],
        &[
            "plugins.lock.json",
            "work/feed/direct-cycle.json",
            "jobs/search-plan.json",
            "jobs/target.yaml",
            "ladders/README.md",
            "day/pm-sent-2026-12-02.md",
            "day/pm-sent-outcome-2026-12-02.json",
            "day/pm-sent-receipt-2026-12-02.json",
            "day/pm-sending-2026-12-03.json",
            "day/pm-edits.jsonl",
            "day/pm-resets.json",
            "out/reports/job-switch-demo.md",
            "day/pm-2026-12-03.md",
        ],
    );
}

#[test]
fn pm_grade_records() {
    compare(
        &["day", "pm-grade"],
        &[
            "plugins.lock.json",
            "work/live-sources.yaml",
            "work/update-success.json",
            "jobs/search-plan.json",
            "jobs/target.yaml",
            "ladders/README.md",
            "work/agents/state.json",
            "work/agents/events.jsonl",
            "day/pm-sending-2026-12-03.json",
            "out/reports/job-switch-demo.md",
        ],
    );
}

#[test]
fn send_records() {
    compare(
        &["day", "send"],
        &[
            "plugins.lock.json",
            "work/live-sources.yaml",
            "work/update-success.json",
            "jobs/search-plan.json",
            "jobs/target.yaml",
            "ladders/README.md",
            "work/agents/state.json",
            "work/agents/events.jsonl",
            "out/reports/job-switch-demo.md",
        ],
    );
}

#[test]
fn history_records() {
    compare(
        &["day", "history"],
        &[
            "plugins.lock.json",
            "work/checks.yaml",
            "work/live-sources.yaml",
            "work/outlook-auth.json",
            "day/signal-resets.json",
            "ladders/README.md",
            "work/agents/state.json",
            "work/live/cycles.jsonl",
            "day/pm-sent-2026-12-02.md",
            "day/pm-sent-outcome-2026-12-02.json",
            "day/pm-sent-receipt-2026-12-02.json",
            "day/pm-sending-2026-12-03.json",
            "day/pm-resets.json",
        ],
    );
}

#[test]
fn run_records() {
    compare(
        &["day", "run", "--json"],
        &[
            "work/checks.yaml",
            "work/live-sources.yaml",
            "work/outlook-auth.json",
            "day/signal-resets.json",
            "ladders/README.md",
            "work/agents/state.json",
            "work/live/cycles.jsonl",
            "day/pm-sending-2026-12-03.json",
            "day/pm-resets.json",
        ],
    );
}

#[test]
fn check_records() {
    compare(
        &["day", "check"],
        &[
            "work/checks.yaml",
            "work/live-sources.yaml",
            "work/outlook-auth.json",
            "day/signal-resets.json",
            "ladders/README.md",
            "work/agents/state.json",
            "work/live/cycles.jsonl",
            "day/pm-sent-2026-12-02.md",
            "day/pm-sent-outcome-2026-12-02.json",
            "day/pm-sent-receipt-2026-12-02.json",
            "day/pm-sending-2026-12-03.json",
            "day/pm-resets.json",
        ],
    );
}

#[test]
fn render_records() {
    compare(
        &["day", "render"],
        &[
            "work/checks.yaml",
            "work/live-sources.yaml",
            "work/outlook-auth.json",
            "day/signal-resets.json",
            "ladders/README.md",
            "work/agents/state.json",
            "work/live/cycles.jsonl",
            "day/pm-sent-2026-12-02.md",
            "day/pm-sent-outcome-2026-12-02.json",
            "day/pm-sent-receipt-2026-12-02.json",
            "day/pm-sending-2026-12-03.json",
            "day/pm-resets.json",
        ],
    );
}

#[test]
fn log_records() {
    compare(
        &["day", "log"],
        &[
            "work/live-sources.yaml",
            "ladders/README.md",
            "work/agents/state.json",
            "day/pm-sent-2026-12-02.md",
            "day/pm-sent-outcome-2026-12-02.json",
            "day/pm-sent-receipt-2026-12-02.json",
            "day/pm-sending-2026-12-03.json",
            "out/reports/job-switch-demo.md",
        ],
    );
}

#[test]
fn end_records() {
    compare(
        &["day", "end"],
        &[
            "plugins.lock.json",
            "work/live-sources.yaml",
            "day/signal-resets.json",
            "ladders/README.md",
            "work/agents/state.json",
            "work/live/cycles.jsonl",
            "day/pm-sent-2026-12-02.md",
            "day/pm-sent-outcome-2026-12-02.json",
            "day/pm-sent-receipt-2026-12-02.json",
            "day/pm-sending-2026-12-03.json",
            "day/pm-resets.json",
            "out/reports/job-switch-demo.md",
        ],
    );
}

#[test]
fn watch_records() {
    compare(
        &["day", "watch", "once"],
        &[
            "work/outlook-auth.json",
            "work/feed/direct-cycle.json",
            "work/feed/feed-cycle.json",
            "work/feed/originals.jsonl",
            "day/suggestions.jsonl",
            "tutor/exercise-attempts.jsonl",
            "tutor/synced-solved.json",
            "ladders/README.md",
            "work/agents/state.json",
            "work/live/state.json",
            "work/live/cycles.jsonl",
        ],
    );
}
