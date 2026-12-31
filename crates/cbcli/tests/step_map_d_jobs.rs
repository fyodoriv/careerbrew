//! Part D of #2088: the job-hunt rows of the unit test map (issues 835, 715
//! and 721), against recorded Python answers. Synthetic data only.
#[path = "common/before_3344.rs"]
mod before_3344;
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use oracle::{assert_same, prepare_setup};

const NOW: &str = "2026-12-07T10:00:00";
const STRATEGY: &[&str] = &["jobs", "strategy", "--json"];
const WEEK: &[&str] = &["jobs", "week", "--json"];
const BOTH: &[&[&str]] = &[STRATEGY, WEEK];
type Files = Vec<(&'static str, String)>;

fn run_at(now: &str, id: &'static str, files: Files, commands: &[&[&str]]) {
    strict(now);
    let mut all = vec![(".plaintext", "")];
    all.push(("jobs/search.json", "{\"started\": \"2026-11-02\"}"));
    all.extend(files.into_iter().map(|(name, text)| (name, &*text.leak())));
    let mut home = prepare_setup(&Setup {
        id,
        cli: &[],
        files: all.leak(),
    });
    // The pinned console reads this checkout's strategy files too.
    native_checkout(&mut home);
    for args in commands {
        if args.starts_with(&["jobs", "strategy"]) && !oracle::recording() {
            let case = oracle::replay_case(&home, args, id);
            let mut got = observe(&home, args, &Side::Native);
            got.stdout = before_3344::recorded(&got.stdout, id);
            before_3344::files(&home, &mut got.files, id);
            oracle::compare(&case, &got, true, id);
        } else {
            assert_same(&home, args, true, id);
        }
    }
}

fn run(id: &'static str, files: Files, commands: &[&[&str]]) {
    run_at(NOW, id, files, commands);
}

/// `company|stage|day|tier|origin` rows, split at `;`. A day of `-` is none.
fn apps(spec: &str) -> (&'static str, String) {
    let rows = spec.split(';').map(|row| {
        let part: Vec<&str> = row.split('|').collect();
        let at = match part[2] {
            "-" => String::new(),
            day => format!("{day}T10:00:00+00:00"),
        };
        let tier = part.get(3).unwrap_or(&"practice");
        let origin = part.get(4).unwrap_or(&"user");
        let (company, stage) = (part[0], part[1]);
        format!("{{\"company\":\"{company}\",\"tier\":\"{tier}\",\"stage\":\"{stage}\",\"at\":\"{at}\",\"origin\":\"{origin}\"}}\n")
    });
    ("jobs/applications.jsonl", rows.collect())
}

/// `company|state|report` rows of the career-ops tracker; the report is optional.
fn tracker(spec: &str) -> (&'static str, String) {
    let head = "| # | Date | Company | Role | Score | Status | PDF | Report | Notes |\n|---|---|---|---|---|---|---|---|---|\n";
    let rows = spec.split(';').enumerate().map(|(at, row)| {
        let part: Vec<&str> = row.split('|').collect();
        let report = part.get(2).map_or("-".into(), |n| format!("[{n}](x.md)"));
        let (num, day, company, state) = (at + 1, at % 8, part[0], part[1]);
        format!(
            "| {num} | 2026-11-2{day} | {company} | Staff | 4.6/5 | {state} | x | {report} | a |\n"
        )
    });
    let text = format!("{head}{}", rows.collect::<String>());
    ("career-ops/data/applications.md", text)
}

/// `number day from to` changes of the career-ops status ledger, split at `;`.
fn ledger(spec: &str) -> (&'static str, String) {
    let rows = spec.split(';').map(|row| {
        let part = row.split(' ').collect::<Vec<_>>().join("\t");
        format!("{part}\tset-status\t\n")
    });
    ("career-ops/data/status-log.tsv", rows.collect())
}

fn report(name: &'static str, company: &str, url: &str, score: &str) -> (&'static str, String) {
    let title = format!("# Evaluation: {company} — Staff Engineer");
    (
        name,
        format!("{title}\n\n**URL:** {url}\n**Score:** {score}\n"),
    )
}

/// One report for each `;` name. The plan lists a spent company only when a
/// report names it.
fn scored(names: &str) -> Files {
    let rows = names.split(';').enumerate().map(|(n, company)| {
        let name = format!("career-ops/reports/{}-s.md", 101 + n);
        let url = format!("https://jobs.example.com/{n}");
        report(name.leak(), company, &url, "4.0/5")
    });
    rows.collect()
}

fn chosen(text: &str) -> (&'static str, String) {
    ("jobs/chosen.json", text.to_owned())
}

#[test]
fn a_rejection_or_withdrawal_before_any_interview() {
    let rows = "Northwind|applied|2026-12-01;Northwind|rejected|2026-12-02;\
        Contoso|applied|2026-12-01|dream;Contoso|withdrawn|2026-12-02|dream";
    let mut files = scored("Northwind;Contoso");
    files.push(apps(rows));
    run("d835-before", files, BOTH);
}

#[test]
fn a_rejection_or_withdrawal_after_a_screen() {
    let rows = "Northwind|applied|2026-12-01;Northwind|screen|2026-12-02;\
        Northwind|rejected|2026-12-03;Contoso|applied|2026-12-01|dream;\
        Contoso|screen|2026-12-02|dream;Contoso|withdrawn|2026-12-03|dream";
    let mut files = scored("Northwind;Contoso");
    files.push(apps(rows));
    run("d835-after", files, BOTH);
}

#[test]
fn three_resume_rejections_leave_the_pass_rate() {
    let rows = "A|applied|2026-12-01;A|rejected|2026-12-02;B|applied|2026-12-01;\
        B|rejected|2026-12-02;C|applied|2026-12-01;C|rejected|2026-12-02;\
        D|screen|2026-12-02;D|onsite|2026-12-03;E|onsite|2026-12-03;E|offer|2026-12-04;\
        F|screen|2026-12-02;F|rejected|2026-12-03";
    run("d835-three", vec![apps(rows)], BOTH);
}

#[test]
fn a_chosen_dream_company_after_a_rejection() {
    let url = "https://jobs.example.com/1";
    let resume = "Example Shop|applied|2026-12-01|dream;Example Shop|rejected|2026-12-02|dream";
    let after = "Example Shop|screen|2026-12-04|dream;Example Shop|rejected|2026-12-05|dream";
    let again = format!("{resume};{after}");
    for (id, rows) in [("d835-dream-resume", resume), ("d835-dream-loop", &again)] {
        let shop = report("career-ops/reports/001-s.md", "Example Shop", url, "4.6/5");
        let files = vec![shop, chosen(r#"{"1":"dream"}"#), apps(rows)];
        run(id, files, &[STRATEGY]);
    }
}

#[test]
fn the_cooldown_runs_from_the_rejection() {
    let rows = "Northwind|applied|2025-10-20;Northwind|screen|2025-11-01;\
        Northwind|rejected|2026-01-10";
    let mut files = scored("Northwind");
    files.push(apps(rows));
    run("d835-cooldown", files.clone(), &[STRATEGY]);
    let later = "2027-01-11T10:00:00";
    run_at(later, "d835-cooldown-over", files, &[STRATEGY]);
}

/// Four companies with a loop in 2024: a new rejection alone, the same in
/// reverse file order, a second rejection, and a new screen.
#[test]
fn a_rejection_after_an_old_loop() {
    let old = |c| format!("{c}|applied|2024-02-01;{c}|onsite|2024-03-01;{c}|rejected|2024-03-10");
    let new = |c| format!("{c}|applied|2026-11-20;{c}|rejected|2026-12-01");
    let rows = [
        old("Aco"),
        new("Aco"),
        new("Bco"),
        old("Bco"),
        old("Cco"),
        "Cco|rejected|2026-12-01".into(),
        old("Dco"),
        new("Dco"),
        "Dco|screen|2026-11-25".into(),
    ];
    let mut files = scored("Aco;Bco;Cco;Dco");
    files.push(apps(&rows.join(";")));
    run("d835-old-loop", files, &[STRATEGY]);
}

/// Only the Notion row with a date is a loop: not a `jobs log` rejection,
/// and not a Notion row with no date.
#[test]
fn a_rejection_alone_from_each_source() {
    let rows = "Zzalpha|rejected|2026-06-01|history|notion;\
        Zzbeta|rejected|-|history|notion;Zzgamma|rejected|2026-06-01";
    let mut files = scored("Zzalpha;Zzbeta;Zzgamma");
    files.push(apps(rows));
    run("d835-notion", files, &[STRATEGY]);
}

#[test]
fn a_tracker_rejection_needs_an_interview_in_the_ledger() {
    let rows = tracker("Northwind|Rejected;Contoso|Rejected;Fabrikam|Discarded");
    let log = ledger(
        "1 2026-11-24 Evaluated Applied;1 2026-12-01 Applied Rejected;\
         2 2026-11-24 Evaluated Applied;2 2026-11-28 Applied Responded;\
         2 2026-12-02 Responded Rejected;3 2026-11-26 Applied Discarded",
    );
    let mut files = scored("Northwind;Contoso;Fabrikam");
    files.extend([rows, log]);
    run("d835-ledger", files, BOTH);
}

#[test]
fn three_tracker_rows_reach_the_funnel() {
    let rows = tracker("Northwind|Applied|001;Contoso|Interview|002;Fabrikam|Discarded");
    run("d715-three", vec![rows], BOTH);
}

/// One company per state and spelling, so each count and the list of spent
/// companies change when a state maps to another stage.
#[test]
fn every_career_ops_state() {
    let states = "Applied;Responded;Assessment;Interview;Offer;Hired;Rejected;Discarded;\
        Evaluated;Speculative;SKIP;;Applied 2026-12-01;Ghosted;**applied**;  SENT ;aplicado;\
        online  assessment;entrevista";
    let rows: Vec<String> = states
        .split(';')
        .enumerate()
        .map(|(n, state)| format!("C{n}|{state}"))
        .collect();
    let names: Vec<String> = (0..rows.len()).map(|n| format!("C{n}")).collect();
    let mut files = scored(&names.join(";"));
    files.push(tracker(&rows.join(";")));
    run("d715-states", files, BOTH);
}

#[test]
fn the_status_ledger_dates_each_stage() {
    let rows = "Northwind|Rejected|001;Contoso|Discarded;Fabrikam|Discarded;Tailspin|Evaluated";
    let log = ledger(
        "1 2026-11-24 Evaluated Applied;001 2026-12-02 Applied Interview;\
         1 2026-12-05 Interview Rejected;2 2026-11-25 Evaluated Discarded;\
         3 2026-11-26 Applied Discarded",
    );
    run("d715-ledger", vec![tracker(rows), log], BOTH);
}

#[test]
fn a_row_without_a_ledger_and_a_later_hand_edit() {
    let rows = tracker("Northwind|Interview;?|Applied");
    let log = ledger("1 2026-11-24 Evaluated Applied");
    run("d715-no-ledger", vec![rows, log], BOTH);
}

#[test]
fn a_tracker_company_spends_its_loop_under_any_spelling() {
    let url = "https://jobs.example.com/1";
    let files = vec![
        report("career-ops/reports/001-x.md", "Northwind", url, "4.0/5"),
        report("career-ops/reports/002-x.md", "Contoso", url, "4.8/5"),
        tracker("Northwind Inc.|Interview|001"),
        apps("CONTOSO, LLC|screen|2026-12-02|target"),
    ];
    run("d715-spelling", files, &[STRATEGY]);
}

#[test]
fn a_report_row_takes_the_report_company_and_tier() {
    let url = "https://jobs.example.com/1";
    let files = vec![
        report("career-ops/reports/001-x.md", "Northwind", url, "4.0/5"),
        chosen(r#"{"1":"practice"}"#),
        tracker("northwind|Responded|001"),
    ];
    run("d715-report-row", files, BOTH);
}

/// Each report spells a company plainly; its application does not.
#[test]
fn spellings_of_one_company() {
    let names = "Acme Inc.;  DEMO,  LLC. ;zeta corp;B, Co, Ltd;Bco;Inc;example  shop";
    let rows: Vec<String> = names
        .split(';')
        .map(|name| format!("{name}|screen|2026-12-01"))
        .collect();
    let mut files = scored("Acme;Demo;Zeta;B;Bco;Inc;Example Shop");
    files.push(apps(&rows.join(";")));
    run("d715-keys", files, &[STRATEGY]);
}

/// Report 1 names a closed posting under another spelling of its link. `N/A`
/// and `ftp` links have no key, so a verdict never marks them.
#[test]
fn closed_postings_and_link_keys() {
    let mut files: Files = vec![
        (
            "career-ops/reports/001-a.md",
            "HTTP://Jobs.Example.com./x/?utm_source=a&b=2&a=1#top",
        ),
        (
            "career-ops/reports/002-b.md",
            "https://jobs.example.com/x?id=1",
        ),
        ("career-ops/reports/003-c.md", "https://jobs.example.com/y"),
        ("career-ops/reports/004-d.md", "N/A"),
        ("career-ops/reports/005-e.md", "ftp://jobs.example.com/z"),
    ]
    .into_iter()
    .map(|(file, url)| report(file, &file[19..24], url, "4.5/5"))
    .collect();
    let verdicts = [
        "url\tchecked_at\tresult",
        "https://jobs.example.com/x?a=1&b=2\t2026-12-02T10:00:00+00:00\texpired",
        "https://jobs.example.com/x?id=2\t2026-12-02\texpired",
        "https://jobs.example.com/y\t2026-12-02T10:00:00+00:00\tactive",
        "https://jobs.example.com/y/\t2026-12-01T10:00:00+00:00\texpired",
        "N/A\t2026-12-02\texpired",
        "ftp://jobs.example.com/z\t2026-12-02\texpired\n",
    ];
    files.push(("career-ops/data/liveness-checks.tsv", verdicts.join("\n")));
    files.push(chosen(r#"{"1":"target"}"#));
    run("d721-closed", files, &[&["jobs", "strategy"], STRATEGY]);
}
