//! #3297: a second command saves while `work collect` runs. No sleep: the
//! fake `gh` runs the second command, or the test holds the lock.
mod common;

use common::*;

const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const PLAIN: (&str, &str) = (".plaintext", "");
const SOURCES: (&str, &str) = ("work/sources.yaml", "sources:\n- kind: gh\n");
const FEED: (&str, &str) = (
    "work/feed/events.jsonl",
    "{\"id\": \"pagerduty:P1\", \"source\": \"pagerduty\", \"kind\": \"pagerduty\", \"title\": \"Resolved page\", \"at\": \"2026-11-19T10:00:00+00:00\", \"url\": \"\", \"tags\": [], \"origin\": \"user\", \"evidence\": true, \"personal\": false}\n",
);

fn setup(id: &'static str, files: &'static [(&'static str, &'static str)], gh: &str) -> Home {
    strict("2026-11-20T09:00:00");
    let mut h = prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    });
    fake_tools(&mut h, &[("gh", gh)]);
    h
}

fn run(h: &Home, args: &[&str]) -> (Option<i32>, String) {
    let mut command = std::process::Command::new(BIN);
    command.args(args);
    base(&mut command, h);
    let output = command.output().unwrap();
    (
        output.status.code(),
        String::from_utf8(output.stdout).unwrap(),
    )
}

fn stored(h: &Home) -> String {
    std::fs::read_to_string(h.data.join("work/evidence.jsonl")).unwrap_or_default()
}

/// Starts a command while the test holds the lock of `file`, and returns
/// when the command waits for it.
fn start_behind_lock(
    h: &Home,
    file: &str,
    args: &[&str],
) -> (Vec<careerbrew_vault::lock::Held>, std::process::Child) {
    let path = h.data.join(file);
    let held = careerbrew_vault::lock::hold_rows(&path).unwrap();
    let mut command = std::process::Command::new(BIN);
    command.args(args);
    base(&mut command, h);
    let mut child = command
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    #[cfg(target_os = "linux")]
    assert!(
        waiting_on_lock(&child, &careerbrew_vault::lock::lock_path(&path)),
        "no wait for the lock"
    );
    #[cfg(not(target_os = "linux"))]
    std::thread::sleep(std::time::Duration::from_secs(2));
    assert!(child.try_wait().unwrap().is_none(), "ended under the lock");
    (held, child)
}

#[test]
fn an_event_marked_personal_during_collect_stays_out() {
    let gh =
        format!("'{BIN}' work feed mark pagerduty:P1 personal >/dev/null || exit 1\nprintf '[]'");
    let h = setup("collect-3297-personal", &[ZONE, PLAIN, SOURCES, FEED], &gh);
    let (code, out) = run(&h, &["work", "collect"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(!stored(&h).contains("pagerduty:P1"), "{}", stored(&h));
    assert!(out.contains("evidence: 0 new, 0 total"), "{out}");
}

#[test]
fn a_personal_mark_waits_for_a_collect_that_saves_its_first_row() {
    let h = setup("collect-3297-forget", &[ZONE, PLAIN, FEED], "printf '[]'");
    let (held, mut child) = start_behind_lock(
        &h,
        "work/evidence.jsonl",
        &["work", "feed", "mark", "pagerduty:P1", "personal"],
    );
    std::fs::write(
        h.data.join("work/evidence.jsonl"),
        "{\"id\": \"pagerduty:P1\", \"title\": \"Resolved page\"}\n",
    )
    .unwrap();
    drop(held);
    assert!(child.wait().unwrap().success());
    assert!(!stored(&h).contains("pagerduty:P1"), "{}", stored(&h));
}

/// A `gh` whose first call runs a second `work collect` before it answers.
/// The second one reads `new.json`, the first answers `old.json`.
const TWICE: &str = "dir=$(dirname \"$0\")\nif [ -f \"$dir/overlap\" ]; then\n  rm \"$dir/overlap\"\n  \"$dir/second\" >/dev/null || exit 1\n  cat \"$dir/old.json\"\nelse\n  cat \"$dir/new.json\"\nfi";

const QUIET: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");

/// The output of the first collect, which saves last. It reads `old` at
/// 09:00. The second one reads `new` at `second_at`.
fn overlapping(
    id: &'static str,
    files: &'static [(&'static str, &'static str)],
    second_at: &str,
    old: &str,
    new: &str,
) -> (Home, String) {
    let h = setup(id, files, TWICE);
    let bin = h._dir.path().join("fake-bin");
    for (file, title) in [("old.json", old), ("new.json", new)] {
        let row = format!(
            r#"[{{"number":7,"title":"{title}","url":"https://example.test/o/r/pull/7","createdAt":"2026-11-10T00:00:00Z","closedAt":"","state":"open","repository":{{"nameWithOwner":"o/r"}},"isDraft":false}}]"#
        );
        std::fs::write(bin.join(file), row).unwrap();
    }
    std::fs::write(bin.join("overlap"), "").unwrap();
    let second = bin.join("second");
    std::fs::write(
        &second,
        format!("#!/bin/sh\nCAREERBREW_NOW={second_at} exec '{BIN}' work collect\n"),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&second, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (code, out) = run(&h, &["work", "collect"]);
    assert_eq!(code, Some(0), "{out}");
    (h, out)
}

#[test]
fn a_slower_collect_keeps_the_newer_title() {
    let (h, out) = overlapping(
        "collect-3297-title",
        &[ZONE, PLAIN, SOURCES],
        "2026-11-20T09:05:00",
        "Draft",
        "Released",
    );
    assert!(stored(&h).contains("Released"), "{}", stored(&h));
    assert!(!stored(&h).contains("Draft"), "{}", stored(&h));
    assert!(
        out.contains("note: 1 evidence row(s) changed while this collect read its sources"),
        "{out}"
    );
}

#[test]
fn a_collect_that_read_later_replaces_the_row_saved_before_it() {
    let (h, out) = overlapping(
        "collect-3297-later",
        &[ZONE, PLAIN, SOURCES],
        "2026-11-20T08:55:00",
        "Released",
        "Draft",
    );
    assert!(stored(&h).contains("Released"), "{}", stored(&h));
    assert!(!stored(&h).contains("Draft"), "{}", stored(&h));
    assert!(!out.contains("changed while this collect"), "{out}");
}

#[test]
fn a_collect_that_saves_second_reports_the_stored_row_as_old() {
    let (_h, out) = overlapping(
        "collect-3297-counts",
        &[QUIET, PLAIN, SOURCES],
        "2026-11-20T09:05:00",
        "Released",
        "Released",
    );
    assert!(out.contains("evidence: 0 new, 1 total"), "{out}");
    assert!(out.contains("source gh: 0 new, 1 total"), "{out}");
    assert!(!out.contains("changed while this collect"), "{out}");
}

#[test]
fn a_failed_collect_does_not_write_an_older_total_over_a_newer_one() {
    let gh = "cat \"$(dirname \"$0\")/answer.json\" 2>/dev/null || exit 1";
    let h = setup(
        "collect-3297-totals",
        &[
            ZONE,
            PLAIN,
            SOURCES,
            ("work/collect-counts.json", "{\"gh\":1}"),
        ],
        gh,
    );
    let counts = h.data.join("work/collect-counts.json");
    let (held, mut child) = start_behind_lock(&h, "work/collect-counts.json", &["work", "collect"]);
    // Another collect saves 3 before this failed one writes.
    std::fs::write(&counts, "{\"gh\":3}").unwrap();
    drop(held);
    assert_eq!(child.wait().unwrap().code(), Some(1));
    let rows: Vec<String> = [1, 2]
        .iter()
        .map(|n| {
            format!(
                r#"{{"number":{n},"title":"synthetic {n}","url":"https://example.test/o/r/pull/{n}","createdAt":"2026-11-10T00:00:00Z","closedAt":"","state":"open","repository":{{"nameWithOwner":"o/r"}},"isDraft":false}}"#
            )
        })
        .collect();
    std::fs::write(
        h._dir.path().join("fake-bin/answer.json"),
        format!("[{}]", rows.join(",")),
    )
    .unwrap();
    let (code, out) = run(&h, &["work", "collect"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.contains("warning: fewer items than at the last collect: gh (2, was 3)"),
        "{out}"
    );
}

/// One `gh` row of a pull request.
fn pull(number: u8, title: &str) -> String {
    format!(
        r#"{{"number":{number},"title":"{title}","url":"https://example.test/o/r/pull/{number}","createdAt":"2026-11-10T00:00:00Z","closedAt":"","state":"open","repository":{{"nameWithOwner":"o/r"}},"isDraft":false}}"#
    )
}

const TWO_SOURCES: (&str, &str) = ("work/sources.yaml", "sources:\n- kind: gh\n- kind: gh\n");

/// The first source of the first collect runs a whole second collect, in a
/// later second than the first one started. Then the second source reads
/// the newer title.
const LATE_SOURCE: &str = "dir=$(dirname \"$0\")\nif [ -f \"$dir/overlap\" ]; then\n  rm \"$dir/overlap\"\n  start=$(date +%s)\n  turns=0\n  while [ \"$(date +%s)\" = \"$start\" ]; do\n    turns=$((turns+1))\n    [ $turns -lt 20000 ] || exit 1\n  done\n  env -u CAREERBREW_NOW \"$dir/second\" >/dev/null || exit 1\n  cp \"$dir/new.json\" \"$dir/answer.json\"\n  printf '[]'\nelse\n  cat \"$dir/answer.json\"\nfi";

#[test]
fn a_source_read_after_another_save_wins_without_a_fixed_time() {
    let h = setup(
        "collect-3297-late-source",
        &[QUIET, PLAIN, TWO_SOURCES],
        LATE_SOURCE,
    );
    let bin = h._dir.path().join("fake-bin");
    for (file, title) in [("answer.json", "Draft"), ("new.json", "Released")] {
        std::fs::write(bin.join(file), format!("[{}]", pull(7, title))).unwrap();
    }
    std::fs::write(bin.join("overlap"), "").unwrap();
    let second = bin.join("second");
    std::fs::write(&second, format!("#!/bin/sh\nexec '{BIN}' work collect\n")).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&second, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut command = std::process::Command::new(BIN);
    command.args(["work", "collect"]);
    base(&mut command, &h);
    let output = command.env_remove("CAREERBREW_NOW").output().unwrap();
    assert!(output.status.success());
    assert!(stored(&h).contains("Released"), "{}", stored(&h));
    assert!(!stored(&h).contains("Draft"), "{}", stored(&h));
}

/// The two `gh` sources of one collect answer in turn. The first call of all
/// runs a second collect.
const IN_TURN: &str = "dir=$(dirname \"$0\")\nif [ -f \"$dir/overlap\" ]; then\n  rm \"$dir/overlap\"\n  \"$dir/second\" >/dev/null || exit 1\nfi\nif [ -f \"$dir/flip\" ]; then\n  rm \"$dir/flip\"\n  cat \"$dir/new.json\"\nelse\n  : > \"$dir/flip\"\n  cat \"$dir/old.json\"\nfi";

#[test]
fn the_last_copy_of_a_repeated_row_is_the_one_compared() {
    let h = setup(
        "collect-3297-repeated",
        &[QUIET, PLAIN, TWO_SOURCES],
        IN_TURN,
    );
    let bin = h._dir.path().join("fake-bin");
    for (file, title) in [("old.json", "Draft"), ("new.json", "Released")] {
        let rows = format!("[{},{}]", pull(7, title), pull(8, title));
        std::fs::write(bin.join(file), rows).unwrap();
    }
    std::fs::write(bin.join("overlap"), "").unwrap();
    let second = bin.join("second");
    std::fs::write(&second, format!("#!/bin/sh\nexec '{BIN}' work collect\n")).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&second, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (code, out) = run(&h, &["work", "collect"]);
    assert_eq!(code, Some(0), "{out}");
    let rows = stored(&h);
    assert_eq!(rows.matches("Released").count(), 2, "{rows}");
    assert!(!rows.contains("Draft"), "{rows}");
    assert!(!out.contains("changed while this collect"), "{out}");
}

/// Writes the script a fake `gh` runs as the second collect, and arms it.
fn second_collect(bin: &std::path::Path) {
    std::fs::write(bin.join("overlap"), "").unwrap();
    let second = bin.join("second");
    std::fs::write(&second, format!("#!/bin/sh\nexec '{BIN}' work collect\n")).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&second, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// `work collect` without a fixed time, so each read takes the real clock.
fn collect_on_the_real_clock(h: &Home) -> String {
    let mut command = std::process::Command::new(BIN);
    command.args(["work", "collect"]);
    base(&mut command, h);
    let output = command.env_remove("CAREERBREW_NOW").output().unwrap();
    let out = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{out}");
    out
}

/// One read that takes longer than a second: one `gh` process prints a part,
/// waits while a second collect saves the old title, then prints the rest.
const PAGES: &str = "dir=$(dirname \"$0\")\nif [ -f \"$dir/overlap\" ]; then\n  rm \"$dir/overlap\"\n  printf '['\n  cat \"$dir/page1.json\"\n  start=$(date +%s)\n  turns=0\n  while [ \"$(date +%s)\" = \"$start\" ]; do\n    turns=$((turns+1))\n    [ $turns -lt 20000 ] || exit 1\n  done\n  env -u CAREERBREW_NOW \"$dir/second\" >/dev/null || exit 1\n  printf ','\n  cat \"$dir/page2.json\"\n  printf ']'\nelse\n  cat \"$dir/old.json\"\nfi";

#[test]
fn a_title_printed_late_in_a_long_read_wins_over_a_save_made_during_it() {
    let h = setup("collect-3297-pages", &[QUIET, PLAIN, SOURCES], PAGES);
    let bin = h._dir.path().join("fake-bin");
    for (file, rows) in [
        ("page1.json", pull(6, "First page")),
        ("page2.json", pull(7, "Released")),
        ("old.json", format!("[{}]", pull(7, "Draft"))),
    ] {
        std::fs::write(bin.join(file), rows).unwrap();
    }
    second_collect(&bin);
    collect_on_the_real_clock(&h);
    assert!(stored(&h).contains("Released"), "{}", stored(&h));
    assert!(!stored(&h).contains("Draft"), "{}", stored(&h));
}

/// The first source answers. The second source waits for the next second,
/// then runs a second collect, which reads the new title.
const AFTER_THE_READ: &str = "dir=$(dirname \"$0\")\nif [ -f \"$dir/overlap\" ] && [ -f \"$dir/first-read\" ]; then\n  rm \"$dir/overlap\"\n  start=$(date +%s)\n  turns=0\n  while [ \"$(date +%s)\" = \"$start\" ]; do\n    turns=$((turns+1))\n    [ $turns -lt 20000 ] || exit 1\n  done\n  cp \"$dir/new.json\" \"$dir/answer.json\"\n  env -u CAREERBREW_NOW \"$dir/second\" >/dev/null || exit 1\n  printf '[]'\nelse\n  : > \"$dir/first-read\"\n  cat \"$dir/answer.json\"\nfi";

#[test]
fn a_row_read_after_our_read_ended_stays() {
    let h = setup(
        "collect-3297-after",
        &[QUIET, PLAIN, TWO_SOURCES],
        AFTER_THE_READ,
    );
    let bin = h._dir.path().join("fake-bin");
    for (file, title) in [("answer.json", "Draft"), ("new.json", "Released")] {
        std::fs::write(bin.join(file), format!("[{}]", pull(7, title))).unwrap();
    }
    second_collect(&bin);
    let out = collect_on_the_real_clock(&h);
    assert!(stored(&h).contains("Released"), "{}", stored(&h));
    assert!(!stored(&h).contains("Draft"), "{}", stored(&h));
    assert!(
        out.contains("note: 1 evidence row(s) changed while this collect read its sources"),
        "{out}"
    );
}

#[test]
fn an_older_collect_that_saves_last_keeps_the_newer_totals() {
    let h = setup("collect-3309-totals", &[QUIET, PLAIN, SOURCES], TWICE);
    let bin = h._dir.path().join("fake-bin");
    let older = format!("[{},{}]", pull(7, "Kept"), pull(8, "Gone"));
    std::fs::write(bin.join("old.json"), older).unwrap();
    std::fs::write(bin.join("new.json"), format!("[{}]", pull(7, "Kept"))).unwrap();
    std::fs::write(bin.join("overlap"), "").unwrap();
    let second = bin.join("second");
    let script =
        format!("#!/bin/sh\nCAREERBREW_NOW=2026-11-20T09:05:00 exec '{BIN}' work collect\n");
    std::fs::write(&second, script).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&second, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (code, out) = run(&h, &["work", "collect"]);
    assert_eq!(code, Some(0), "{out}");
    let counts = std::fs::read_to_string(h.data.join("work/collect-counts.json")).unwrap();
    assert!(counts.contains(r#""gh":1"#), "{counts}");
}

/// A feed of one evidence event with this title.
fn feed_titled(h: &Home, title: &str) {
    let row = FEED.1.replace("Resolved page", title);
    std::fs::write(h.data.join("work/feed/events.jsonl"), row).unwrap();
}

#[test]
fn a_day_refresh_saves_the_title_the_feed_has_when_it_holds_the_lock() {
    let mut h = setup("collect-3309-refresh", &[ZONE, PLAIN, FEED], "printf '[]'");
    let checkout = repo().display().to_string();
    with_env(&mut h, "CAREERBREW_NATIVE_REPO", &checkout);
    with_env(&mut h, "CAREERBREW_NOTIFY", "off");
    let (code, out) = run(&h, &["start", "--no-watch", "--no-web"]);
    assert_eq!(code, Some(0), "{out}");
    feed_titled(&h, "Second title");
    let (held, mut child) = start_behind_lock(&h, "work/evidence.jsonl", &["day", "watch", "once"]);
    feed_titled(&h, "Third title");
    drop(held);
    assert!(child.wait().unwrap().success());
    assert!(stored(&h).contains("Third title"), "{}", stored(&h));
}

/// #3309: the feed stops being readable while collect waits to save. The
/// message names the feed, not the evidence file.
#[test]
fn a_feed_that_cannot_be_read_again_is_named() {
    let h = setup(
        "collect-3297-personal",
        &[ZONE, PLAIN, SOURCES, FEED],
        "printf '[]'",
    );
    let (held, child) = start_behind_lock(&h, "work/evidence.jsonl", &["work", "collect"]);
    std::fs::write(h.data.join("work/feed/events.jsonl"), "[]\n").unwrap();
    drop(held);
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("could not read the work feed"), "{out:?}");
}
