//! Issues #7 and #9: each claim of a career draft is sourced, labeled or
//! failing, is marked led or executed, and is compared with the manager's
//! latest rating. New in Rust, so no recorded Python answer exists.
//! Synthetic people and companies only.

use std::path::Path;
use std::process::Command;

fn put(home: &Path, name: &str, text: &str) {
    let path = home.join("data").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The exit code and everything the command said.
fn run(home: &Path, args: &[&str]) -> (Option<i32>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(home.join("data")),
        )
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOW", "2026-11-20T09:00:00+00:00")
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "UTC")
        .output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code(), said)
}

fn home() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    put(temp.path(), ".plaintext", "");
    put(
        temp.path(),
        "settings.yaml",
        "timezone: Etc/UTC\nrun_pages: false\n",
    );
    temp
}

fn save(home: &Path, name: &str, text: &str) -> (Option<i32>, String) {
    let file = home.join(name);
    std::fs::write(&file, text).unwrap();
    run(
        home,
        &["work", "proofs", "save", "--file", file.to_str().unwrap()],
    )
}

/// A led, shipped item with a scoped count, and a merged item of one person.
const PROOFS: &str = r#"[
 {"claim":"synthetic importer","date":"2026-11-10","status":"shipped","role":"led",
  "co_owners":["Sam Example"],"metric":{"value":"12 exports","scope":"other teams"},
  "url":"https://example.com/pull/1","fetched_at":"2026-11-10","snapshot":"synthetic",
  "verdict":"pass"},
 {"claim":"synthetic cleanup","date":"2026-11-11","status":"merged","role":"executed",
  "url":"https://example.com/pull/2","fetched_at":"2026-11-11","snapshot":"synthetic",
  "verdict":"pass"}
]"#;

const DRAFT: &str = "# Synthetic review

Highlights:
- Shipped the importer in November 2026, https://example.com/pull/1 (ACME-7)
- Led 12 exports for other teams, https://example.com/pull/1
- I mentored a new teammate (self-reported)
- Builds are 30% faster (self-measured)
- I improved onboarding
- Fixed the cleanup job, https://example.com/pull/2
- Did it in October, https://example.com/pull/2
- Led the cleanup, https://example.com/pull/2
- Used by 40 teams, https://example.com/pull/1
- ACME-9 is in https://example.com/pull/1
";

fn check(home: &Path, draft: &str) -> (Option<i32>, String) {
    let file = home.join("draft.md");
    std::fs::write(&file, draft).unwrap();
    run(
        home,
        &["work", "proofs", "list", "--check", file.to_str().unwrap()],
    )
}

fn prepared() -> tempfile::TempDir {
    let temp = home();
    let (code, said) = save(temp.path(), "proofs.json", PROOFS);
    assert_eq!(code, Some(0), "{said}");
    put(
        temp.path(),
        "work/evidence.jsonl",
        "{\"at\":\"2026-11-10T09:00:00+00:00\",\"kind\":\"done\",\"title\":\"ACME-7 importer\",\"url\":\"https://example.com/pull/1\",\"tags\":[\"delivery\"]}\n",
    );
    temp
}

#[test]
fn each_claim_gets_a_status_a_part_and_the_broken_rule() {
    let temp = prepared();
    let (code, said) = check(temp.path(), DRAFT);
    assert_eq!(code, Some(1), "{said}");
    for line in [
        "Manager rating: none saved",
        "line 4: sourced, led\n",
        "line 5: sourced, led\n",
        "line 6: self-reported, executed\n",
        "line 7: self-measured, executed\n",
        "line 8: failing, executed: no-source\n",
        "line 9: failing, executed: shipped-no-record\n",
        "line 10: failing, executed: period\n",
        "line 11: failing, executed: led-no-people\n",
        "line 12: failing, led: count-scope\n",
        "line 13: failing, led: ticket-title\n",
        "claims: 10, failing: 6",
    ] {
        assert!(said.contains(line), "{line:?} in {said}");
    }
    assert!(!said.contains("onboarding"), "no draft text: {said}");
}

#[test]
fn a_draft_with_sources_and_labels_passes() {
    let temp = prepared();
    let (code, said) = check(
        temp.path(),
        "- Shipped the importer, https://example.com/pull/1\n- I helped (self-reported)\n",
    );
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("claims: 2, failing: 0"), "{said}");
}

#[test]
fn the_rating_is_shown_first_and_a_claim_above_it_is_named() {
    let temp = prepared();
    let (code, said) = save(
        temp.path(),
        "rating.yaml",
        "rating:\n  date: 2026-11-15\n  source: synthetic review form\n  level: meets\n  areas:\n    leadership: below\n  text: Synthetic feedback\n",
    );
    assert_eq!(code, Some(0), "{said}");

    let (code, said) = check(
        temp.path(),
        "- A strong quarter (self-reported)\n- I showed leadership and led it, https://example.com/pull/1\n",
    );
    assert_eq!(code, Some(1), "{said}");
    assert!(said.starts_with("Manager rating of 2026-11-15"), "{said}");
    assert!(
        said.contains("line 1: failing, executed: over-rating"),
        "{said}"
    );
    assert!(said.contains("line 2: failing, led: over-rating"), "{said}");
    assert!(!said.contains("Synthetic feedback"), "a pipe: {said}");

    let (code, said) = run(temp.path(), &["work", "promo"]);
    assert_eq!(code, Some(0), "{said}");
    let promo = std::fs::read_dir(temp.path().join("data/out"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        // The draft has an HTML page beside it, and a disk lists them in any order.
        .find(|path| {
            path.file_name().is_some_and(|name| {
                let name = name.to_string_lossy();
                name.starts_with("promo-") && name.ends_with(".md")
            })
        })
        .expect("a promotion draft");
    let text = std::fs::read_to_string(promo).unwrap();
    let first = text.split("\n\n").nth(1).unwrap_or("");
    assert_eq!(
        first,
        "> Manager rating: meets (2026-11-15, source: synthetic review form). Below the bar: leadership. Synthetic feedback",
        "{text}"
    );
}

#[test]
fn a_rating_without_a_date_or_source_is_refused() {
    let temp = home();
    let (code, said) = save(temp.path(), "rating.yaml", "rating:\n  level: meets\n");
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("a rating needs date"), "{said}");
}

/// The review of #3031: a rating beside a proof list saves both.
#[test]
fn a_file_with_proofs_and_a_rating_saves_both() {
    let temp = home();
    let records = temp.path().join("data/work/proofs/records.jsonl");
    let mixed = |rating: &str| format!("{{\"rating\": {rating}, \"proofs\": {PROOFS}}}");

    let (code, said) = save(temp.path(), "mixed.json", &mixed(r#"{"level": "meets"}"#));
    assert_eq!(code, Some(2), "{said}");
    assert!(!records.exists(), "a refused file saves nothing: {said}");

    let rating = r#"{"date": "2026-11-15", "source": "synthetic form", "level": "meets"}"#;
    let (code, said) = save(temp.path(), "mixed.json", &mixed(rating));
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("2 added"), "{said}");
    assert!(
        said.contains("manager rating of 2026-11-15 saved"),
        "{said}"
    );
    let saved = std::fs::read_to_string(records).unwrap();
    for claim in ["synthetic importer", "synthetic cleanup"] {
        assert!(saved.contains(claim), "{claim}: {saved}");
    }
    let (_, said) = check(temp.path(), "- I helped (self-reported)\n");
    assert!(said.starts_with("Manager rating of 2026-11-15"), "{said}");

    // A rating that cannot be written still says what happened to the proofs.
    let stored = temp.path().join("data/work/rating.json");
    std::fs::remove_file(&stored).unwrap();
    std::fs::create_dir(&stored).unwrap();
    let (code, said) = save(temp.path(), "mixed.json", &mixed(rating));
    assert_ne!(code, Some(0), "{said}");
    assert!(
        said.contains("the proofs are saved, the rating is not"),
        "{said}"
    );
}

#[test]
fn a_count_with_another_scope_fails() {
    let temp = prepared();
    let (code, said) = check(
        temp.path(),
        "- Led 12 exports company-wide, https://example.com/pull/1\n",
    );
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("line 1: failing, led: count-scope"), "{said}");
}

#[test]
fn saving_a_rating_with_json_answers_json() {
    let temp = home();
    let file = temp.path().join("rating.yaml");
    std::fs::write(
        &file,
        "rating:\n  date: 2026-11-15\n  source: synthetic form\n  level: meets\n",
    )
    .unwrap();
    let (code, said) = run(
        temp.path(),
        &[
            "work",
            "proofs",
            "save",
            "--file",
            file.to_str().unwrap(),
            "--json",
        ],
    );
    assert_eq!(code, Some(0), "{said}");
    let answer: serde_json::Value = serde_json::from_str(&said).expect("JSON");
    assert_eq!(answer["rating_saved"], "2026-11-15", "{said}");
}

#[test]
fn monthly_ticket_dates_and_pull_titles_support_a_draft_without_a_log() {
    let temp = home();
    let proofs = PROOFS.replace("pull/2", "browse/ACME-8");
    let (code, said) = save(temp.path(), "proofs.json", &proofs);
    assert_eq!(code, Some(0), "{said}");
    put(
        temp.path(),
        "work/proofs/months/2026-11-tickets.json",
        r#"{"sources":[{"url":"https://example.com/browse/ACME-8","at":"2026-10-29T12:00:00Z","title":"cleanup"}]}"#,
    );
    put(
        temp.path(),
        "work/proofs/months/2026-11.json",
        r#"{"sources":[{"url":"https://example.com/pull/1","title":"ACME-7 importer"}]}"#,
    );
    let (code, said) = check(temp.path(),
        "- Did it in October, https://example.com/browse/ACME-8\n- ACME-7 importer, https://example.com/pull/1\n");
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("line 1: sourced, executed"), "{said}");
    assert!(said.contains("line 2: sourced, led"), "{said}");
}

/// 2026-11-03T23:30:00Z, so another day east of UTC.
const MESSAGE: &str = "https://synthetic.slack.com/archives/C0SYN/p1793748600000100";

#[test]
fn a_date_must_be_the_day_of_the_linked_message() {
    let temp = prepared();
    let draft = format!(
        "- I asked on 2026-11-03 (self-reported), {MESSAGE}\n\
         - I asked on November 3 (self-reported), {MESSAGE}?thread_ts=1\n\
         - I asked in November (self-reported), {MESSAGE}\n\
         - I asked on 2026-11-04 (self-reported), {MESSAGE}\n\
         - I asked on 5 November (self-reported), {MESSAGE}\n\
         - I asked in October (self-reported), {MESSAGE}\n"
    );
    let (_, said) = check(temp.path(), &draft);
    for line in [
        "line 1: self-reported, executed\n",
        "line 2: self-reported, executed\n",
        "line 3: self-reported, executed\n",
        "line 4: failing, executed: message-date\n",
        "line 5: failing, executed: message-date\n",
        "line 6: failing, executed: message-date\n",
    ] {
        assert!(said.contains(line), "{line:?} in {said}");
    }

    // The same message is the next day in the user's zone.
    put(
        temp.path(),
        "settings.yaml",
        "timezone: Europe/Berlin\nrun_pages: false\n",
    );
    let (code, said) = check(
        temp.path(),
        &format!("- I asked on 2026-11-04 (self-reported), {MESSAGE}\n"),
    );
    assert_eq!(code, Some(0), "{said}");
}

#[test]
fn a_period_follows_the_merge_or_close_date_before_the_proof_date() {
    let temp = prepared();
    // Both proofs are dated November; the sources closed in October.
    put(
        temp.path(),
        "work/evidence.jsonl",
        "{\"kind\":\"github\",\"at\":\"2026-09-30T09:00:00+00:00\",\"merged_at\":\"2026-10-28T09:00:00Z\",\"title\":\"ACME-7 importer\",\"url\":\"https://example.com/pull/1\"}\n",
    );
    put(
        temp.path(),
        "work/proofs/months/2026-11.json",
        r#"{"sources":[{"title":"cleanup","url":"https://example.com/pull/2","closedAt":"2026-10-29T09:00:00Z"}]}"#,
    );
    let (code, said) = check(
        temp.path(),
        "- Did it in October, https://example.com/pull/1\n\
         - Did it in October, https://example.com/pull/2\n\
         - Did it in November, https://example.com/pull/1\n\
         - Did it on 2026-11-11, https://example.com/pull/2\n",
    );
    assert_eq!(code, Some(1), "{said}");
    for line in [
        "line 1: sourced, led\n",
        "line 2: sourced, executed\n",
        "line 3: failing, led: period\n",
        "line 4: failing, executed: period\n",
    ] {
        assert!(said.contains(line), "{line:?} in {said}");
    }
}

#[test]
fn a_linked_source_gives_the_only_dates_of_its_proof() {
    let temp = prepared();
    let (code, said) = save(
        temp.path(),
        "two.json",
        r#"[{"claim":"synthetic exporter","date":"2026-11-10","status":"merged","role":"executed",
          "sources":[
            {"url":"https://example.com/pull/3","fetched_at":"2026-11-10","snapshot":"synthetic"},
            {"url":"https://example.com/pull/4","fetched_at":"2026-11-10","snapshot":"synthetic"}],
          "verdict":"pass"}]"#,
    );
    assert_eq!(code, Some(0), "{said}");
    put(
        temp.path(),
        "work/evidence.jsonl",
        "{\"kind\":\"github\",\"merged_at\":\"2026-10-28T09:00:00Z\",\"title\":\"first\",\"url\":\"https://example.com/pull/3\"}\n\
         {\"kind\":\"github\",\"merged_at\":\"2026-11-05T09:00:00Z\",\"title\":\"second\",\"url\":\"https://example.com/pull/4\"}\n",
    );
    let (_, said) = check(
        temp.path(),
        "- Did it in November, https://example.com/pull/3\n\
         - Did it in October, https://example.com/pull/3\n\
         - Did it in November, https://example.com/pull/3 https://example.com/pull/4\n\
         - The synthetic exporter landed in October\n",
    );
    for line in [
        "line 1: failing, executed: period\n",
        "line 2: sourced, executed\n",
        "line 3: sourced, executed\n",
        "line 4: sourced, executed\n",
    ] {
        assert!(said.contains(line), "{line:?} in {said}");
    }
}

#[test]
fn a_written_day_is_a_date_and_no_count() {
    let temp = prepared();
    let (_, said) = check(
        temp.path(),
        "- Did it on 11 November, https://example.com/pull/2\n\
         - Did it on November 11th, https://example.com/pull/2\n\
         - Did it on 3 November, https://example.com/pull/2\n\
         - Merged on November 3rd, https://example.com/pull/2\n\
         - Reviewed 3 November reports, https://example.com/pull/2\n\
         - Released 3 November across all regions, https://example.com/pull/2\n\
         - Merged 3 November this year, https://example.com/pull/2\n\
         - All 3 may pass, https://example.com/pull/2\n",
    );
    for line in [
        "line 1: sourced, executed\n",
        "line 2: sourced, executed\n",
        "line 3: failing, executed: period\n",
        "line 4: failing, executed: period\n",
        "line 5: failing, executed: count-scope\n",
        // The cited merge proves neither the stated day nor a release.
        "line 6: failing, executed: period, shipped-no-record\n",
        "line 7: failing, executed: period\n",
        "line 8: failing, executed: count-scope\n",
    ] {
        assert!(said.contains(line), "{line:?} in {said}");
    }
}

#[test]
fn the_latest_month_wins_for_duplicate_source_titles_and_dates() {
    let temp = prepared();
    for (month, title) in [("11", "ACME-8"), ("10", "ACME-7")] {
        put(
            temp.path(),
            &format!("work/proofs/months/2026-{month}.json"),
            &serde_json::json!({"sources":[{"url":"https://example.com/pull/2",
                "title":title,"closedAt":format!("2026-{month}-15T12:00:00Z")}]})
            .to_string(),
        );
    }
    let (code, said) = check(temp.path(), "- ACME-8 on 2026-11-15, https://example.com/pull/2\n- Did it in October, https://example.com/pull/2\n");
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("line 1: sourced, executed"), "{said}");
    assert!(said.contains("line 2: failing, executed: period"), "{said}");
}
