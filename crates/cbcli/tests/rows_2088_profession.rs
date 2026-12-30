//! The profession-switch report, from the public reads to the saved verdict:
//! behavior checks for #2088. The web route
//! runs in this process and the CLI beside it, with a made-up posting reader
//! on `PATH`. Synthetic homes only.
use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use serde_json::{json, Value};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");
const NOW: &str = "2026-12-21T10:00";
const MEANING: &str = "openings:ai-engineer";
const ASK: &str = "AI engineer=ai engineer@15-2051.00";
const EMPLOYER: &str = "CANARY-EMPLOYER-3X";
const US_ONLY: &str = "Open to candidates residing in the US.";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn job(n: u64, company: &str) -> Value {
    json!({
        "source": "ashby", "company": company, "title": "AI Engineer",
        "url": format!("https://jobs.example.com/{n}"), "location": "Toronto, Canada",
        "workplace": "remote", "text": "Python", "posted_ms": null, "salary": null,
        "pay_tiers": [],
    })
}

fn with(mut row: Value, key: &str, value: Value) -> Value {
    row[key] = value;
    row
}

fn said(n: u64, company: &str, text: &str) -> Value {
    with(job(n, company), "text", json!(text))
}

fn pay(min: u64, max: u64, currency: &str) -> Value {
    json!({"min": min, "max": max, "currency": currency})
}

fn paid(n: u64, company: &str, middle: u64) -> Value {
    let salary = pay(middle - 10_000, middle + 10_000, "CAD");
    with(job(n, company), "salary", salary)
}

/// A job open by its label whose text asks for people in another country.
fn ask_job(n: u64, company: &str) -> Value {
    let row = with(job(n, company), "location", json!("Remote - Canada"));
    with(row, "text", json!(US_ONLY))
}

fn many(count: u64, row: impl Fn(u64, &str) -> Value) -> Vec<Value> {
    (0..count).map(|n| row(n, &format!("Sample {n}"))).collect()
}

fn boards() -> Value {
    json!([
        {"name": "Example Boards", "provider": "ashby", "read": 6, "error": ""},
        {"name": "Broken Board", "provider": "ashby", "read": 0, "error": "404"},
    ])
}

/// What the posting reader answers when no test says otherwise.
fn usual() -> Vec<Value> {
    let degree = said(
        1,
        "Sample One",
        "Requirements:\n- Bachelor's degree\n- Python and Docker",
    );
    let third = said(3, "Sample Two", "Master's or PhD in Computer Science");
    let third = with(third, "location", json!("Remote - Canada"));
    let fourth = said(4, "Sample Three", "PhD in Physics required");
    vec![
        with(degree, "salary", pay(150_000, 190_000, "CAD")),
        said(2, "Sample One Inc.", "Python"),
        with(third, "workplace", json!("hybrid")),
        with(fourth, "salary", pay(100_000, 120_000, "USD")),
        with(job(5, "Sample Four"), "location", json!("Remote - US")),
    ]
}

struct Home {
    dir: tempfile::TempDir,
    now: String,
    fixtures: PathBuf,
}

impl Home {
    fn new() -> Self {
        let home = Self {
            dir: tempfile::tempdir().unwrap(),
            now: NOW.to_owned(),
            fixtures: repo().join("tests/fixtures/http"),
        };
        home.write("data/.plaintext", "");
        home.write("data/machine.yaml", "role: personal\n");
        home.write("data/settings.yaml", "timezone: America/Toronto\n");
        home.write(
            "data/profile.yaml",
            "name: Synthetic\nskills: {python: 4}\n",
        );
        home.write("checkout/package.json", "{}\n");
        home.write(
            "checkout/templates/portals.example.yml",
            "tracked_companies:\n- {name: Sample board, provider: sample}\n",
        );
        // The reader: it keeps what it was asked and answers the saved file.
        home.write(
            "bin/node",
            "#!/bin/sh\nset -eu\ntest -z \"${CAREERBREW_HOME:-}\"\nhere=${0%/*}\ncat > \"$here/request.json\"\ncat \"$here/postings.json\"\n",
        );
        let node = home.path("bin/node");
        fs::set_permissions(node, fs::Permissions::from_mode(0o700)).unwrap();
        home.postings(usual());
        home
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn reply(&self, boards: Value, postings: Vec<Value>) {
        let reply = json!({"boards": boards, "postings": postings, "hn": [], "hn_months": []});
        self.write("bin/postings.json", &reply.to_string());
    }

    fn postings(&self, rows: Vec<Value>) {
        self.reply(boards(), rows);
    }

    fn inputs(&self, yaml: &str) {
        self.write("data/jobs/profession.yaml", yaml);
    }

    fn environment(&self) -> Vec<(&'static str, String)> {
        let text = |name: &str| self.path(name).to_str().unwrap().to_owned();
        vec![
            ("HOME", text("")),
            (
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(text("data")),
            ),
            ("CAREERBREW_KEY_FILE", text("key")),
            ("CAREERBREW_CAREER_OPS_DIR", text("checkout")),
            (
                "CAREERBREW_HTTP_FIXTURES",
                self.fixtures.to_str().unwrap().to_owned(),
            ),
            (
                "CAREERBREW_NATIVE_REPO",
                repo().to_str().unwrap().to_owned(),
            ),
            ("CAREERBREW_NOW", self.now.clone()),
            ("CAREERBREW_EVENTS", "off".to_owned()),
            ("DO_NOT_TRACK", "1".to_owned()),
            ("TZ", "America/Toronto".to_owned()),
            ("PATH", format!("{}:/usr/bin:/bin", text("bin"))),
        ]
    }

    /// One request to the web app, in this process.
    fn send(&self, method: &str, body: &str) -> (u16, Value) {
        for (name, value) in self.environment() {
            std::env::set_var(name, value);
        }
        Self::request(method, body)
    }

    // Concurrent requests share the environment installed by the initial check.
    fn request(method: &str, body: &str) -> (u16, Value) {
        let state = State::new(
            Context::from_env().unwrap(),
            4173,
            Some("synthetic".into()),
            repo().join("web/dist"),
        );
        let request = Request {
            method: method.into(),
            target: "/api/jobs/profession".into(),
            headers: vec![
                ("Host".into(), "127.0.0.1:4173".into()),
                ("X-Careerbrew-Token".into(), "synthetic".into()),
                ("Content-Length".into(), body.len().to_string()),
            ],
            http09: false,
        };
        let Outcome::Answer(reply) = state.handle(&request, body.as_bytes()) else {
            panic!("{body} handed over");
        };
        let value = serde_json::from_slice(&reply.body).unwrap();
        (reply.status, value)
    }

    fn post(&self, body: &Value) -> Value {
        let (status, value) = self.send("POST", &body.to_string());
        assert_eq!(status, 200, "{body}: {value}");
        value
    }

    fn refused(&self, body: &Value) -> String {
        let (status, value) = self.send("POST", &body.to_string());
        assert_eq!(status, 400, "{body}: {value}");
        value["error"].as_str().unwrap().to_owned()
    }

    fn view(&self) -> Value {
        let (status, value) = self.send("GET", "");
        assert_eq!(status, 200, "{value}");
        value
    }

    fn saved(&self, id: &str) -> Value {
        let file = self.path(&format!("data/jobs/profession/{id}.json"));
        serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap()
    }

    /// A fresh check of the usual question; the report as it was saved.
    fn check(&self) -> Value {
        let page = self.post(&question());
        self.saved(page["report"]["id"].as_str().unwrap())
    }

    /// Marks each row of each sample right, but for the rows in `wrong`.
    fn label(&self, report: &Value, rule: &str, wrong: &[usize]) -> Value {
        let id = report["id"].as_str().unwrap();
        let mut out = report.clone();
        for (name, rows) in report["samples"].as_object().unwrap() {
            let rows = rows.as_array().unwrap();
            if rows.is_empty() {
                continue;
            }
            let marks: serde_json::Map<_, _> = rows
                .iter()
                .enumerate()
                .map(|(i, row)| {
                    let bad = name == rule && wrong.contains(&i);
                    let id = row["id"].as_str().unwrap().to_owned();
                    (id, json!(if bad { "w" } else { "r" }))
                })
                .collect();
            self.post(&json!({"action": "label", "id": id, "rule": name, "marks": marks}));
            out = self.saved(id);
        }
        out
    }

    fn label_all(&self, report: &Value) -> Value {
        self.label(report, "", &[])
    }

    fn cli(&self, args: &[&str]) -> (i32, String) {
        let out = Command::new(BIN)
            .args(args)
            .current_dir(repo())
            .env_clear()
            .envs(self.environment())
            .output()
            .unwrap();
        let text = [out.stdout, out.stderr].concat();
        (
            out.status.code().unwrap(),
            String::from_utf8_lossy(&text).into_owned(),
        )
    }

    fn asked(&self) -> Option<String> {
        fs::read_to_string(self.path("bin/request.json")).ok()
    }
}

fn question() -> Value {
    json!({"action": "check", "from": "software developer", "to": "AI engineer",
        "country": "CA", "place": "remote", "meanings": [ASK], "fresh": true})
}

/// The same question as `check()` in Python: it may answer from the cache.
fn cached_question() -> Value {
    let mut question = question();
    question.as_object_mut().unwrap().remove("fresh");
    question
}

fn verdict(report: &Value) -> &Value {
    &report["result"]["verdicts"][0]
}

fn row_of(report: &Value, rule: &str, company: &str) -> usize {
    let rows = report["samples"][rule].as_array().unwrap();
    let found = rows.iter().position(|row| row["company"] == company);
    found.unwrap_or_else(|| panic!("{company} in {rows:?}"))
}

fn companies(report: &Value, rule: &str) -> Vec<String> {
    let rows = report["samples"][rule].as_array().unwrap();
    let mut names: Vec<_> = rows
        .iter()
        .map(|row| row["company"].as_str().unwrap().to_owned())
        .collect();
    names.sort();
    names
}

fn text_of(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn table<'a>(page: &'a Value, title: &str) -> &'a Value {
    let tables = page["report"]["tables"].as_array().unwrap();
    let found = tables
        .iter()
        .find(|t| text_of(&t["title"]).starts_with(title));
    found.unwrap_or_else(|| panic!("no table {title}: {tables:?}"))
}

/// The six public addresses, as recorded-answer files.
const ADDRESSES: [&str; 6] = [
    "www.onetcenter.org/dl_files_database_db_31_1_csv_occupation_data.csv",
    "www.onetcenter.org/dl_files_database_db_31_1_csv_job_titles.csv",
    "www.onetcenter.org/dl_files_database_db_31_1_csv_education.csv",
    "www.onetcenter.org/dl_files_database_db_31_1_csv_software_skills.csv",
    "www.onetcenter.org/dl_files_database_db_31_1_csv_knowledge.csv",
    "www.bankofcanada.ca/valet_observations_group_FX_RATES_DAILY_json",
];

/// The public files and no other. A request whose path holds more than the
/// fixed address finds no file. A request whose query holds one of `words`
/// gets a recorded error.
fn guarded(home: &mut Home, words: &[&str]) {
    let all = home.fixtures.clone();
    home.fixtures = home.path("guarded-fixtures");
    for address in ADDRESSES {
        let extension = if address.ends_with(".csv") {
            "csv"
        } else {
            "json"
        };
        let file = format!("{address}.{extension}");
        let to = home.path(&format!("guarded-fixtures/{file}"));
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(all.join(&file), to).unwrap();
        for word in words {
            home.write(
                &format!("guarded-fixtures/{address}@{word}.json"),
                "{\"__status\": 500}",
            );
        }
    }
}

/// The names of the public reads that failed.
fn unread(report: &Value) -> String {
    report["result"]["unread"].to_string()
}

// Watch the exact files. Close events keep two consecutive reads distinct.
#[cfg(target_os = "linux")]
fn public_reads<T>(home: &Home, expected: usize, run: impl FnOnce() -> T) -> T {
    use std::{
        io::Read,
        os::{fd::FromRawFd, unix::ffi::OsStrExt},
    };
    if expected > 0 {
        home.write("bin/request.json", "");
    }
    let paths = ADDRESSES.map(|name| {
        home.fixtures.join(format!(
            "{name}.{}",
            if name.ends_with(".csv") {
                "csv"
            } else {
                "json"
            }
        ))
    });
    let mut watches = Vec::new();
    for path in paths
        .into_iter()
        .chain((expected > 0).then(|| home.path("bin/request.json")))
    {
        let path = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: File owns the new descriptor and path is a valid C string.
        let file = unsafe {
            let fd = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
            assert!(fd >= 0);
            let file = fs::File::from_raw_fd(fd);
            assert!(
                libc::inotify_add_watch(fd, path.as_ptr(), libc::IN_OPEN | libc::IN_CLOSE) >= 0
            );
            file
        };
        watches.push((path, file));
    }
    let result = run();
    for (path, mut file) in watches {
        // File watches have no name payload. Expect one open and one close.
        assert_eq!(
            file.read(&mut [0; 256])
                .or_else(|e| if e.kind() == std::io::ErrorKind::WouldBlock {
                    Ok(0)
                } else {
                    Err(e)
                })
                .unwrap(),
            expected * 2 * std::mem::size_of::<libc::inotify_event>(),
            "{path:?}"
        );
    }
    result
}

#[cfg(not(target_os = "linux"))]
fn public_reads<T>(_: &Home, _: usize, run: impl FnOnce() -> T) -> T {
    run()
}

fn nothing_private_is_sent() {
    let home = Home::new();
    home.write(
        "data/profile.yaml",
        &format!("name: CANARY-PERSON-7Q\nsensitive: [{EMPLOYER}, PROJECTZEBRA]\nskills: {{typescript: 4}}\n"),
    );
    home.inputs("education: bachelor\ncurrent_base: 123457\npay_floor: 98765\nhours_week: 7\n");
    home.write(
        "data/jobs/preferences-2027.yaml",
        "current_pay_cad_year: 123457\nnote: PROJECTZEBRA\n",
    );
    let private = [
        "canary",
        "projectzebra",
        "123457",
        "98765",
        "154321",
        "165432",
        "bachelor",
        "typescript",
    ];
    let clean = |home: &Home| {
        let asked = home.asked().unwrap().to_lowercase();
        assert!(asked.contains("ai engineer"), "{asked}");
        for word in private {
            assert!(!asked.contains(word), "{word}: {asked}");
        }
    };
    let mine = json!({"pay_floor": "154321", "current_base": "165432"});
    let mut home = home;
    if std::env::var_os("CB_TEST_PUBLIC_WIRE").is_some() {
        public_wire(&mut home, &private, mine);
        return;
    }
    guarded(&mut home, &private);
    let public = ["O*NET 31.1", "Bank of Canada rates"];
    let report = public_reads(&home, 1, || home.check());
    clean(&home);
    for name in public {
        assert!(!unread(&report).contains(name), "{}", unread(&report));
    }
    // The page's own numbers stay home too.
    let page = public_reads(&home, 1, || home.post(&with(question(), "me", mine)));
    clean(&home);
    let report = home.saved(text_of(&page["report"]["id"]));
    for name in public {
        assert!(!unread(&report).contains(name), "{}", unread(&report));
    }
    // The guard sees the query: a word the address does hold fails the read.
    let mut seen = Home::new();
    guarded(&mut seen, &["recent=1"]);
    let failed = unread(&seen.check());
    assert!(failed.contains("Bank of Canada rates"), "{failed}");
    // A profession name that holds a sensitive term starts no reader.
    fs::remove_file(home.path("bin/request.json")).unwrap();
    let to = json!(format!("engineer at {EMPLOYER}"));
    let refused = public_reads(&home, 0, || {
        home.refused(&with(with(question(), "to", to), "meanings", json!([])))
    });
    assert!(!refused.contains(EMPLOYER), "{refused}");
    assert!(refused.contains("contains a sensitive term"), "{refused}");
    assert_eq!(home.asked(), None);
}

fn followed_boards(home: &Home) {
    let rows = (0..9)
        .map(|n| format!("- {{name: Board {n}, provider: ashby, slug: board-{n}}}\n"))
        .collect::<String>();
    home.write(
        "data/career-ops/portals.yml",
        &format!("tracked_companies:\n{rows}- {{name: Disabled, careers_url: https://jobs.example.com/off/, enabled: false}}\njob_boards:\n- {{name: Old name, careers_url: https://jobs.example.com/shared/, enabled: false}}\n- {{name: Board 9, careers_url: https://jobs.example.com/shared/}}\n"),
    );
    home.write(
        "checkout/templates/portals.example.yml",
        "tracked_companies:\n- {name: Alias, careers_url: https://jobs.example.com/shared}\njob_boards:\n- {name: Sample board, provider: sample}\n- {name: Alias two, provider: ashby, slug: board-1}\n- {name: Enabled example, careers_url: https://jobs.example.com/off, enabled: true}\n",
    );
}

fn check_board_request(home: &Home, report: &Value) {
    let request: Value = serde_json::from_str(&home.asked().unwrap()).unwrap();
    let entries = request["entries"].as_array().unwrap();
    assert!(!entries
        .iter()
        .any(|entry| entry.to_string().contains("jobs.example.com/off")));
    assert_eq!(entries.len(), 12);
    for (n, entry) in entries[..9].iter().enumerate() {
        assert_eq!(entry["slug"], format!("board-{n}"));
    }
    assert_eq!(entries[9]["name"], "Board 9");
    assert_eq!(entries[10]["name"], "Sample board");
    assert_eq!(entries[11]["provider"], "jobbankca");
    assert!(report["sources"].to_string().contains("1 additional board"));
    assert!(report["sources"]
        .to_string()
        .contains("10 boards you follow"));
}

fn web_reads_the_scan_list() {
    let home = Home::new();
    followed_boards(&home);
    home.postings(many(10, job));
    let page = home.post(&with(
        question(),
        "meanings",
        json!(["AI engineer=ai engineer@15-2051"]),
    ));
    let report = home.saved(text_of(&page["report"]["id"]));
    assert_eq!(report["question"]["meanings"][0]["soc"], "15-2051.00");
    check_board_request(&home, &report);
    assert_eq!(companies(&report, MEANING).len(), 10);
    home.write("data/career-ops/portals.yml", "job_boards:\n- {name: Disabled, provider: sample, enabled: false}\n- {name: Sample board, provider: sample, enabled: false}\n");
    let sources = home.check()["sources"].to_string();
    assert!(
        sources.contains("You follow no boards") && sources.contains("has 3 boards"),
        "{sources}"
    );
    assert!(!home.asked().unwrap().contains("Sample board"));
    home.write("data/career-ops/portals.yml", "tracked_companies: []\n");
    assert!(home.check()["sources"]
        .to_string()
        .contains("portals.example.yml"));
    assert!(home.asked().unwrap().contains("Sample board"));
    for prefix in ["", "tracked_companies:\n"] {
        home.write(
            "data/career-ops/portals.yml",
            &format!("{prefix}job_boards:\n- {{name: Followed, provider: sample}}\n"),
        );
        let report = home.check();
        assert!(report["sources"].to_string().contains("1 board you follow"));
        assert!(home.asked().unwrap().contains("Followed"));
    }
    let bad = Home::new();
    bad.write("data/career-ops/portals.yml", "tracked_companies: [");
    assert!(bad.refused(&question()).contains("portals.yml"));
    assert!(bad.asked().is_none());
    let unreadable = Home::new();
    fs::create_dir_all(unreadable.path("data/career-ops/portals.yml")).unwrap();
    assert!(unreadable.refused(&question()).contains("portals.yml"));
    assert!(unreadable.asked().is_none());
}

fn companies_and_the_job_bank() {
    let home = Home::new();
    let report = home.check();
    assert_eq!(companies(&report, MEANING), ["Sample One", "Sample Three"]);
    assert!(report["sources"].as_array().unwrap().iter().all(|s| {
        text_of(&s["url"]).starts_with("https://") && !text_of(&s["terms"]).is_empty()
    }));
    let onet = report["sources"].as_array().unwrap().iter();
    let mut onet = onet.filter(|s| text_of(&s["name"]).starts_with("O*NET"));
    assert!(text_of(&onet.next().unwrap()["terms"]).contains("CC BY 4.0"));
    let meaning = "Building products on models=ai engineer,llm engineer,applied ai engineer,genai engineer@15-2051.00";
    home.post(&with(question(), "meanings", json!([meaning])));
    let asked = home.asked().unwrap();
    assert!(!asked.contains("Building products"), "{asked}");
    let asked: Value = serde_json::from_str(&asked).unwrap();
    let entries = asked["entries"].as_array().unwrap();
    let bank = entries.iter().find(|e| e["name"] == "jobbankca").unwrap();
    assert_eq!(
        bank["jobbankca"]["keywords"],
        json!(["ai engineer", "llm engineer", "applied ai engineer"])
    );
}

fn verdicts_and_labels() {
    // Nothing is estimated before the samples are checked.
    let mut home = Home::new();
    home.inputs("education: bachelor\npay_floor: 140000\ncurrent_base: 100000\n");
    let report = home.check();
    let seen = verdict(&report);
    assert_eq!(seen["estimate"], Value::Null);
    assert_eq!(seen["waiting"], json!([MEANING, "education", "pay"]));
    let text = text_of(&seen["text"]);
    assert!(
        text.contains("not checked") && !text.contains('%'),
        "{text}"
    );
    for basis in ["base", "total"] {
        for key in ["postings", "low", "median", "high", "change_pct"] {
            assert_eq!(seen["pay"][basis][key], Value::Null, "{basis} {key}");
        }
    }
    assert_eq!(seen["education"]["enough"], Value::Null);
    let page = home.view();
    let row = &table(&page, "Posted yearly pay")["rows"][0];
    for cell in 3..7 {
        assert_eq!(row[cell], "-", "{row}");
    }
    // Labeling reads no public source.
    fs::remove_file(home.path("bin/request.json")).unwrap();
    guarded(&mut home, &[]);
    let labelled = public_reads(&home, 0, || home.label_all(&report));
    assert_eq!(home.asked(), None);
    assert_eq!(verdict(&labelled)["estimate"]["label"], "estimate");
    // The labels hold on a later check of the same question.
    home.now = "2026-12-28T10:00".to_owned();
    let later = home.check();
    assert_ne!(later["id"], labelled["id"]);
    assert_eq!(verdict(&later)["estimate"], verdict(&labelled)["estimate"]);

    // The verdict names only the conditions you gave.
    let home = Home::new();
    let report = home.label_all(&home.check());
    let text = text_of(&verdict(&report)["text"]);
    assert!(
        !text.contains("education") && !text.contains("floor"),
        "{text}"
    );
    assert_eq!(verdict(&report)["openings"]["value"], 2);
    let less = home.label(&report, MEANING, &[0]);
    assert_eq!(verdict(&less)["openings"]["value"], 1);
    home.inputs("education: phd\npay_floor: 100000\n");
    let report = home.label_all(&home.check());
    let text = text_of(&verdict(&report)["text"]);
    assert!(text.contains("the education you have now"), "{text}");
    assert!(text.contains("your floor"), "{text}");
}

fn concurrent_marks() {
    use std::time::{Duration, Instant};

    let home = Home::new();
    let report = home.check();
    let id = text_of(&report["id"]);
    let pay = &report["samples"]["pay"];
    let web = |index: usize, letter: &str| {
        let row = text_of(&pay[index]["id"]);
        json!({"action":"label", "rule":"pay", "marks":{(row):letter}})
    };
    let command = |letters: &str| {
        home.cli(&[
            "jobs",
            "profession",
            "label",
            "--rule",
            MEANING,
            "--labels",
            letters,
        ])
    };
    let hold = || fs::File::open(home.path("data/jobs/profession")).unwrap();

    // Intentional difference from Python. Both writers must refuse a busy
    // report without changing it, even if no other writer completes a save.
    let guard = hold();
    guard.lock().unwrap();
    let start = Instant::now();
    assert!(home.refused(&web(0, "w")).contains("try again"));
    assert!(start.elapsed() < Duration::from_secs(5));
    let start = Instant::now();
    let (code, output) = command("rr");
    assert_ne!(code, 0);
    assert!(output.contains("try again"), "{output}");
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(home.saved(id), report);
    drop(guard);

    // Queue both writers behind the same lock. Alternate the expected
    // labels so an old value cannot satisfy the next round.
    let race = |body: Value, other: &dyn Fn()| {
        let guard = hold();
        guard.lock().unwrap();
        std::thread::scope(|scope| {
            let first = scope.spawn(|| Home::request("POST", &body.to_string()));
            let release = scope.spawn(move || {
                std::thread::sleep(Duration::from_millis(25));
                drop(guard);
            });
            other();
            release.join().unwrap();
            assert_eq!(first.join().unwrap().0, 200);
        });
    };
    for round in 0..100 {
        let (letter, letters, expected) = if round % 2 == 0 {
            ("r", "rr", "right")
        } else {
            ("w", "ww", "wrong")
        };
        race(web(0, letter), &|| {
            let (code, output) = command(letters);
            assert_eq!(code, 0, "{output}");
        });
        let saved = home.saved(id);
        let samples = &saved["samples"];
        assert_eq!(samples["pay"][0]["label"], expected, "round {round}");
        for index in 0..2 {
            assert_eq!(samples[MEANING][index]["label"], expected, "round {round}");
        }
    }
    race(web(0, "r"), &|| {
        assert_eq!(Home::request("POST", &web(1, "w").to_string()).0, 200);
    });
    let saved = home.saved(id);
    assert_eq!(saved["samples"]["pay"][0]["label"], "right");
    assert_eq!(saved["samples"]["pay"][1]["label"], "wrong");
}

fn pay_and_currency() {
    let home = Home::new();
    home.inputs("current_base: 100000\n");
    let report = home.label_all(&home.check());
    let seen = &verdict(&report)["pay"];
    assert_eq!(seen["currency"], "CAD");
    let base = &seen["base"];
    // 100,000 to 120,000 USD at 1.25 is 125,000 to 150,000 CAD.
    assert_eq!(
        (&base["postings"], &base["low"], &base["high"]),
        (&json!(2), &json!(125_000), &json!(190_000))
    );
    assert_ne!(base["change_pct"], Value::Null);
    assert_eq!(seen["total"]["postings"], 0);

    // One job posted for each country: this country's version counts.
    for place in ["Remote - North America", "New York, United States"] {
        for us_first in [true, false] {
            let us = with(job(1, "Sample One"), "location", json!(place));
            let us = with(us, "salary", pay(200_000, 240_000, "USD"));
            let us = with(us, "posted_ms", json!(2_000));
            let here = with(job(2, "Sample One"), "salary", pay(150_000, 190_000, "CAD"));
            let here = with(here, "posted_ms", json!(1_000));
            let home = Home::new();
            let rows = if us_first {
                [us, here.clone()]
            } else {
                [here.clone(), us]
            };
            home.postings(rows.to_vec());
            let report = home.check();
            for rule in [MEANING, "pay"] {
                let urls = report["samples"][rule].as_array().unwrap();
                let urls: Vec<_> = urls.iter().map(|r| &r["url"]).collect();
                assert_eq!(urls, [&here["url"]], "{place} {us_first} {rule}");
            }
            let report = home.label_all(&report);
            let base = &verdict(&report)["pay"]["base"];
            let got = ["postings", "low", "median", "high"].map(|k| base[k].clone());
            assert_eq!(
                got,
                [json!(1), json!(150_000), json!(170_000), json!(190_000)]
            );
        }
    }

    // A middle pay that rests on one employer says so.
    let home = Home::new();
    home.inputs("current_base: 150000\n");
    let middles = [
        110_000, 111_000, 112_000, 113_000, 130_000, 131_000, 132_000,
    ];
    let usual: Vec<_> = (0..)
        .zip(middles)
        .map(|(n, middle)| paid(n, &format!("Sample {n}"), middle))
        .collect();
    let senior = with(
        paid(8, "Sample High", 300_000),
        "title",
        json!("Senior AI Engineer"),
    );
    let mut rows = usual.clone();
    rows.extend([senior, paid(9, "Sample High", 320_000)]);
    home.postings(rows);
    let middle = |home: &Home| {
        home.label_all(&home.check());
        let page = home.view();
        let table = table(&page, "Posted yearly pay").clone();
        let headers = table["headers"].as_array().unwrap();
        let at = headers.iter().position(|h| h == "Middle").unwrap();
        text_of(&table["rows"][0][at]).to_owned()
    };
    assert_eq!(
        middle(&home),
        "130,000 (without Sample High: 113,000, -13.1%)"
    );
    home.postings(usual[..4].to_vec());
    assert_eq!(middle(&home), "111,500");

    // A pay row marked wrong feeds no number.
    let home = Home::new();
    home.postings(vec![
        paid(1, "Sample One", 150_000),
        paid(2, "Sample Two", 160_000),
        paid(3, "Sample High", 900_000),
    ]);
    let report = home.label_all(&home.check());
    let high = row_of(&report, "pay", "Sample High");
    let less = home.label(&report, "pay", &[high]);
    let base = &verdict(&less)["pay"]["base"];
    assert_eq!(
        (&base["postings"], &base["high"]),
        (&json!(2), &json!(170_000))
    );
    let none = home.label(&report, "pay", &[0, 1, 2]);
    let base = &verdict(&none)["pay"]["base"];
    assert_eq!(
        (&base["postings"], &base["high"]),
        (&json!(0), &Value::Null)
    );

    // A row that is not an opening feeds no pay.
    let home = Home::new();
    home.postings(vec![
        paid(1, "Sample One", 150_000),
        paid(2, "Sample High", 900_000),
    ]);
    let report = home.label_all(&home.check());
    let high = row_of(&report, MEANING, "Sample High");
    let less = home.label(&report, MEANING, &[high]);
    assert_eq!(verdict(&less)["pay"]["base"]["high"], 160_000);

    // Each pay value keeps its own currency, and a missing one is named.
    let home = Home::new();
    home.write(
        "data/jobs/preferences-2027.yaml",
        "current_pay_cad_year: 125000\n",
    );
    home.inputs("currency: USD\n");
    assert_eq!(verdict(&home.check())["pay"]["total"]["current"], 100_000);
    fs::remove_file(home.path("data/jobs/preferences-2027.yaml")).unwrap();
    let named = "Your pay has no currency, so it was read as CAD";
    for (inputs, is_named) in [
        ("pay_floor: 100000\n", true),
        ("pay_floor: 100000\ncurrency: CAD\n", false),
        ("current_total: 100000\n", true),
    ] {
        home.inputs(inputs);
        let unread = home.check()["result"]["unread"].to_string();
        assert_eq!(unread.contains(named), is_named, "{inputs}: {unread}");
    }
}

fn education_and_estimates() {
    let home = Home::new();
    home.inputs("education: bachelor\n");
    home.postings(vec![
        said(1, "Sample One", "PhD required"),
        said(2, "Sample Two", "Bachelor's degree required"),
    ]);
    let report = home.label_all(&home.check());
    let seen = &verdict(&report)["education"];
    assert_eq!((&seen["enough"], &seen["read"]), (&json!(1), &json!(2)));
    let phd = row_of(&report, "education", "Sample One");
    let less = home.label(&report, "education", &[phd]);
    let seen = &verdict(&less)["education"];
    assert_eq!((&seen["enough"], &seen["read"]), (&json!(1), &json!(1)));

    // An opening marked wrong does not raise the estimate.
    let home = Home::new();
    let yesterday = 1_797_724_800_000_u64; // 2026-12-20 00:00 UTC
    let mut rows = many(9, job);
    rows.push(with(job(9, "Sample New"), "posted_ms", json!(yesterday)));
    home.postings(rows);
    let report = home.label_all(&home.check());
    let jobs = verdict(&report)["inputs"]["jobs_high"].as_f64().unwrap();
    assert!(
        jobs > 10.0,
        "a recent posting adds expected new jobs: {jobs}"
    );
    let new = row_of(&report, MEANING, "Sample New");
    let less = home.label(&report, MEANING, &[new]);
    assert_eq!(verdict(&less)["inputs"]["jobs_high"], 9);

    // Too many wrong rows withhold the verdict and what depends on it.
    let home = Home::new();
    home.inputs("education: bachelor\ncurrent_base: 100000\n");
    home.postings(many(9, |n, company| paid(n, company, 150_000)));
    let report = home.label(&home.check(), MEANING, &[0, 1, 2, 3, 4, 5]);
    let report = home.label_all(&report);
    let report = home.label(&report, MEANING, &[0, 1, 2, 3, 4, 5]);
    let seen = verdict(&report);
    assert_eq!(seen["estimate"], Value::Null);
    assert_eq!(seen["openings"]["value"], Value::Null);
    assert!(text_of(&seen["text"]).contains("not shown"));
    assert_eq!(
        (
            &seen["state"],
            &seen["first_step"],
            &seen["stop_after"],
            &seen["gaps"]
        ),
        (&json!("not shown"), &json!(""), &Value::Null, &json!([]))
    );
    assert_eq!(seen["pay"]["base"]["median"], Value::Null);
    assert_eq!(seen["pay"]["base"]["change_pct"], Value::Null);
    let page = home.view();
    let shown = &page["report"]["verdicts"][0];
    assert_eq!(
        (&shown["state"], &shown["estimate"]),
        (&json!("not shown"), &Value::Null)
    );
    let next = &table(&page, "What you have")["rows"][0];
    for cell in 1..5 {
        assert_eq!(next[cell], "not shown", "{next}");
    }
    let posted = &table(&page, "Posted yearly pay")["rows"][0];
    for cell in 3..7 {
        assert_eq!(posted[cell], "-", "{posted}");
    }
    let last = posted.as_array().unwrap().last().unwrap();
    assert_eq!(last, "not shown");

    // One job in nine cities counts once; a fitting opening is never denied.
    let home = Home::new();
    home.inputs("education: bachelor\n");
    let mut rows = vec![said(1, "Sample One", "Bachelor's degree required")];
    rows.extend((10..19).map(|n| {
        let city = json!(format!("City {n}, Germany"));
        with(said(n, "Sample Abroad", "PhD required"), "location", city)
    }));
    home.postings(rows);
    let report = home.label_all(&home.check());
    let seen = verdict(&report);
    assert_eq!(
        (&seen["education"]["enough"], &seen["education"]["read"]),
        (&json!(1), &json!(2))
    );
    assert!(!text_of(&seen["text"]).contains("none fits"));
    assert!(seen["inputs"]["jobs_high"].as_f64().unwrap() >= 1.0);
    home.postings(vec![said(1, "Sample One", "PhD required")]);
    let report = home.label_all(&home.check());
    let text = text_of(&verdict(&report)["text"]);
    assert!(
        text.contains("none fits the education you have now"),
        "{text}"
    );

    // No opening found is never a zero percent chance.
    let home = Home::new();
    let nurse = with(
        with(question(), "to", json!("registered nurse")),
        "place",
        json!("any"),
    );
    let page = home.post(&with(nurse, "meanings", json!([])));
    let report = home.saved(page["report"]["id"].as_str().unwrap());
    let seen = verdict(&report);
    assert_eq!(seen["name"], "Registered Nurses");
    assert_eq!(seen["estimate"], Value::Null);
    assert!(text_of(&seen["text"]).contains("does not mean that there are no jobs"));
    assert!(text_of(&seen["first_step"]).contains("licence"));

    // Your own past results replace the assumed offer rate.
    let home = Home::new();
    let from = |report: &Value| text_of(&verdict(report)["inputs"]["offer_rate_from"]).to_owned();
    assert!(from(&home.check()).contains("assumption"));
    let stages = [("applied", 40), ("screen", 8), ("onsite", 3), ("offer", 1)];
    let log: String = stages
        .iter()
        .flat_map(|(stage, count)| {
            (0..*count).map(move |n| {
                format!("{{\"company\": \"Past {n}\", \"tier\": \"practice\", \"stage\": \"{stage}\", \"at\": \"2026-10-01T10:00:00+00:00\", \"origin\": \"user\"}}\n")
            })
        })
        .collect();
    home.write("data/jobs/applications.jsonl", &log);
    let report = home.check();
    assert_eq!(from(&report), "your 40 past applications");
    let rate = |key: &str| verdict(&report)["inputs"][key].as_f64().unwrap();
    assert!(rate("offer_rate_low") < 1.0 / 40.0 && 1.0 / 40.0 < rate("offer_rate_high"));
}

// Intentional differences from Python (#1292) on the same saved facts.
fn wide_odds_and_implied_skills() {
    for (jobs, applied, offers, reason) in [
        (20, 20, 1, "past applications"),
        (4, 200, 20, "how many openings"),
        (20, 200, 20, "switching fields"),
    ] {
        check_wide_reason(jobs, applied, offers, reason);
    }
}

fn check_wide_reason(jobs: u64, applied: usize, offers: usize, reason: &str) {
    let home = Home::new();
    home.postings(many(jobs, |n, company| {
        if jobs == 4 {
            with(job(n, company), "posted_ms", json!(1_797_724_800_000_u64))
        } else {
            job(n, company)
        }
    }));
    let mut report = home.check();
    report["private"]["skills"] = json!(["TypeScript", "React"]);
    report["private"]["funnel"] =
        json!({"applied":applied,"screen":offers*3,"onsite":offers*2,"offer":offers});
    for row in report["rows"].as_array_mut().unwrap() {
        row["tools"] = json!(["JavaScript", "Docker"]);
    }
    let id = text_of(&report["id"]);
    home.write(
        &format!("data/jobs/profession/{id}.json"),
        &report.to_string(),
    );
    let saved = home.label_all(&report);
    let page = home.view();
    let web = &page["report"]["verdicts"][0];
    assert!(web["estimate"].is_null());
    let (code, output) = home.cli(&["jobs", "profession", "show", "--json"]);
    assert_eq!(code, 0, "{output}");
    let cli: Value = serde_json::from_str(&output).unwrap();
    for seen in [verdict(&saved), verdict(&cli)] {
        assert_eq!(seen["text"], web["text"]);
        assert!(text_of(&seen["text"]).contains(reason), "{seen}");
        assert!(!text_of(&seen["text"]).contains('%'));
        assert!(!seen["gaps"].to_string().contains("JavaScript"));
        assert!(seen["gaps"].to_string().contains("Docker"));
        assert_eq!(seen["first_step"], web["first_step"]);
        assert!(!text_of(&seen["first_step"]).contains("JavaScript"));
        assert!(
            seen["estimate"]["high"].as_f64().unwrap() - seen["estimate"]["low"].as_f64().unwrap()
                > 0.5
        );
    }
}

fn ask_first_jobs() {
    let home = Home::new();
    let other = with(
        ask_job(1, "Sample One"),
        "salary",
        pay(150_000, 190_000, "CAD"),
    );
    home.postings(vec![other.clone(), job(2, "Sample Two")]);
    let report = home.check();
    assert_eq!(companies(&report, MEANING), ["Sample Two"]);
    let unread = report["result"]["unread"].to_string();
    assert!(
        unread.contains("1 job is open here by its label"),
        "{unread}"
    );
    let page = home.view();
    let row = &table(&page, "Ask first")["rows"][0];
    assert!(row[0].to_string().contains("Sample One"), "{row}");
    assert!(row[0].to_string().contains(text_of(&other["url"])), "{row}");
    assert!(text_of(&row[3]).contains("residing in the US"), "{row}");

    let home = Home::new();
    let second = with(job(3, "Sample Two"), "title", json!("Senior AI Engineer"));
    home.postings(vec![
        ask_job(1, "Sample One"),
        ask_job(2, "Sample Two"),
        second,
        job(4, "Sample Three"),
    ]);
    let report = home.check();
    // A company that is open already is not counted twice.
    assert_eq!(companies(&report, "ask-first"), ["Sample One"]);
    let (code, asked) = home.cli(&["jobs", "profession", "label", "--rule", "ask-first"]);
    assert!(
        code == 0 && asked.contains("residing in the US"),
        "{code} {asked}"
    );
    let id = report["id"].as_str().unwrap();
    let marks = |rule: &str, letter: &str, report: &Value| {
        let rows = report["samples"][rule].as_array().unwrap();
        let marks: serde_json::Map<_, _> = rows
            .iter()
            .map(|r| (text_of(&r["id"]).to_owned(), json!(letter)))
            .collect();
        json!({"action": "label", "id": id, "rule": rule, "marks": marks})
    };
    home.post(&marks(MEANING, "r", &report));
    let seen = home.saved(id);
    let seen = verdict(&seen);
    assert!(
        !seen["estimate"].is_null(),
        "the ask-first sample is never needed"
    );
    assert_eq!(
        (&seen["inputs"]["jobs_low"], &seen["inputs"]["jobs_high"]),
        (&json!(2), &json!(3))
    );
    let openings = text_of(&seen["openings_text"]);
    assert!(
        openings.starts_with("2 to 3 (") && openings.contains("1 ask first"),
        "{openings}"
    );
    home.post(&marks("ask-first", "w", &report));
    let seen = home.saved(id);
    let seen = verdict(&seen);
    assert_eq!(
        (&seen["inputs"]["jobs_low"], &seen["inputs"]["jobs_high"]),
        (&json!(3), &json!(3))
    );
    assert!(!text_of(&seen["openings_text"]).contains("ask first"));
    let page = home.view();
    let rows = table(&page, "Ask first")["rows"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(rows[0][0].to_string().contains("Sample Two"), "{rows:?}");

    let home = Home::new();
    let only = with(
        ask_job(1, "Sample One"),
        "salary",
        pay(150_000, 190_000, "CAD"),
    );
    home.postings(vec![only]);
    let report = home.label_all(&home.check());
    let seen = verdict(&report);
    assert_eq!(
        (&seen["inputs"]["jobs_low"], &seen["inputs"]["jobs_high"]),
        (&json!(0), &json!(1))
    );
    assert_eq!(seen["estimate"]["low"].as_f64(), Some(0.0));
    assert!(seen["estimate"]["high"].as_f64().unwrap() > 0.0);
    assert_eq!(
        seen["pay"]["base"]["median"],
        Value::Null,
        "pay counts open jobs only"
    );

    let home = Home::new();
    home.postings(many(7, ask_job));
    let report = home.label(&home.check(), "ask-first", &[0, 1, 2, 3, 4, 5, 6]);
    assert_eq!(report["result"]["checks"]["ask-first"]["status"], "checked");
    assert_eq!(verdict(&report)["inputs"]["jobs_low"], 7);

    // A report saved before the ask-first sample still opens.
    let home = Home::new();
    home.postings(vec![job(1, "Sample One"), ask_job(2, "Sample Two")]);
    let mut old = home.label_all(&home.check());
    let id = text_of(&old["id"]).to_owned();
    old["samples"].as_object_mut().unwrap().remove("ask-first");
    old["result"]["checks"]
        .as_object_mut()
        .unwrap()
        .remove("ask-first");
    for seen in old["result"]["verdicts"].as_array_mut().unwrap() {
        seen.as_object_mut().unwrap().remove("state");
        seen["pay"].as_object_mut().unwrap().remove("status");
    }
    home.write(&format!("data/jobs/profession/{id}.json"), &old.to_string());
    assert_eq!(home.view()["report"]["verdicts"][0]["state"], "estimate");
    let (code, out) = home.cli(&["jobs", "profession", "show"]);
    assert!(code == 0 && out.contains("Estimate: "), "{code} {out}");
    let row = old["samples"][MEANING][0]["id"].as_str().unwrap();
    let marks = json!({ row: "w" });
    home.post(&json!({"action": "label", "id": id, "rule": MEANING, "marks": marks}));
    let openings = text_of(&verdict(&home.saved(&id))["openings_text"]).to_owned();
    assert!(openings.starts_with("0 to 1 ("), "{openings}");
}

fn sources_that_fail() {
    // A source that fails is named and does not stop the report.
    let mut home = Home::new();
    home.fixtures = home.path("no-fixtures");
    fs::create_dir_all(&home.fixtures).unwrap();
    let report = home.check();
    let unread = report["result"]["unread"].to_string();
    for name in ["Broken Board", "O*NET 31.1", "Bank of Canada rates"] {
        assert!(unread.contains(name), "{name}: {unread}");
    }
    assert_eq!(verdict(&report)["openings"]["found"], 2);

    // When every source fails, nothing is saved over the last report.
    let down = json!([{"name": "Down", "provider": "ashby", "read": 0, "error": "503"}]);
    let home = Home::new();
    home.reply(down.clone(), Vec::new());
    let refused = home.refused(&cached_question());
    assert!(refused.contains("no job source could be read"), "{refused}");
    assert_eq!(home.view()["report"], Value::Null, "nothing is saved");
    // The failed read is not cached: the retry reads the sources again.
    home.postings(usual());
    let page = home.post(&cached_question());
    let report = home.saved(text_of(&page["report"]["id"]));
    let report = home.label_all(&report);
    assert_eq!(verdict(&report)["openings"]["found"], 2);
    home.reply(down, Vec::new());
    home.refused(&question());
    let kept = home.saved(text_of(&report["id"]));
    assert_eq!(kept["samples"], report["samples"]);
    home.postings(usual());
    let page = home.post(&cached_question());
    let again = home.saved(text_of(&page["report"]["id"]));
    assert_eq!(verdict(&again)["openings"]["found"], 2);

    // Labels outlive a check that misses their rows; a cleared one stays so.
    let home = Home::new();
    home.label_all(&home.check());
    home.postings(Vec::new());
    home.check();
    home.postings(usual());
    let back = home.check();
    assert_eq!(verdict(&back)["openings"]["status"], "checked");
    let rows = back["samples"][MEANING].as_array().unwrap();
    let marks: serde_json::Map<_, _> = rows
        .iter()
        .map(|r| (text_of(&r["id"]).to_owned(), json!("-")))
        .collect();
    home.post(&json!({"action": "label", "id": back["id"], "rule": MEANING, "marks": marks}));
    assert_eq!(verdict(&home.check())["openings"]["labelled"], 0);
}

fn sensitive_terms_and_the_saved_files() {
    for (term, leak) in [(EMPLOYER, EMPLOYER), ("Zébra Soft", "bra Soft")] {
        let home = Home::new();
        home.write(
            "data/profile.yaml",
            &format!("name: Synthetic\nsensitive: [{term}]\n"),
        );
        let mut all = boards().as_array().unwrap().clone();
        all.insert(0, json!({"name": format!("{term} Careers"), "provider": "ashby", "read": 0, "error": "404"}));
        home.reply(json!(all), usual());
        home.check();
        let (code, out) = home.cli(&["jobs", "profession", "show", "--json"]);
        assert_eq!(code, 0, "{out}");
        assert!(!out.contains(leak), "{out}");
        let shown: Value = serde_json::from_str(&out).unwrap();
        assert!(!shown["result"]["unread"].as_array().unwrap().is_empty());
    }

    // The saved report is encrypted.
    let home = Home::new();
    fs::remove_file(home.path("data/.plaintext")).unwrap();
    let page = home.post(&question());
    let id = text_of(&page["report"]["id"]);
    let raw = fs::read(home.path(&format!("data/jobs/profession/{id}.json"))).unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains("Sample One"));

    // The run page's summary holds no posting text; the page itself does.
    let home = Home::new();
    home.inputs("education: bachelor\ncurrent_base: 123457\n");
    home.check();
    let (code, out) = home.cli(&[
        "jobs",
        "profession",
        "label",
        "--rule",
        MEANING,
        "--labels",
        "rr",
    ]);
    assert_eq!(code, 0, "{out}");
    let mut pages = String::new();
    let mut summaries = String::new();
    for entry in fs::read_dir(home.path("data/out/reports")).unwrap() {
        let path = entry.unwrap().path();
        let text = fs::read_to_string(&path).unwrap_or_default();
        match path.extension().and_then(|e| e.to_str()) {
            Some("html") => pages.push_str(&text),
            Some("json") => summaries.push_str(&text),
            _ => {}
        }
    }
    assert!(pages.contains("Sample One"), "{pages}");
    assert!(!summaries.is_empty());
    for text in ["Sample One", "123457", "AI engineer", "software developer"] {
        assert!(!summaries.contains(text), "{text}: {summaries}");
    }
}

/// Keep both the label and the destination of a link.
fn shown_cell(cell: &Value) -> Value {
    if cell.is_array() {
        return cell.clone();
    }
    json!(cell
        .as_str()
        .map_or_else(|| cell.to_string(), str::to_owned))
}

fn page_cell(cell: &str) -> Value {
    let content = cell.split_once("</td>").unwrap().0;
    if let Some(url) = content.strip_prefix("<a href=\"") {
        return json!([plain(content), plain(url.split_once('"').unwrap().0)]);
    }
    json!(plain(content))
}

fn page_rows(html: &str, title: &str) -> Vec<Vec<Value>> {
    let mark = format!(">{title} <span class=\"count\">(");
    let at = html.find(&mark);
    let section = &html[at.unwrap_or_else(|| panic!("no table {title}"))..];
    let section = &section[..section.find("</section>").unwrap()];
    let Some(body) = section.split("<tbody>").nth(1) else {
        return Vec::new();
    };
    body.split("<tr>")
        .skip(1)
        .map(|row| row.split("<td>").skip(1).map(page_cell).collect())
        .collect()
}

/// The text of one cell: no tags, and the entities read back.
fn plain(cell: &str) -> String {
    let mut inside = false;
    let text: String = cell
        .split("</td>")
        .next()
        .unwrap()
        .chars()
        .filter(|c| {
            let tag = inside || *c == '<';
            inside = tag && *c != '>';
            !tag
        })
        .collect();
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

fn the_web_page() {
    let home = Home::new();
    assert_eq!(home.view()["report"], Value::Null);
    let mine = json!({"education": "bachelor", "pay_floor": "150000"});
    let mut page = home.post(&with(question(), "me", mine));
    assert_eq!(page["me"].as_object().unwrap().len(), 2);
    assert_eq!(page["me"]["education"], "bachelor");
    assert_eq!(page["me"]["pay_floor"].as_f64(), Some(150_000.0));
    // The form gets back what it can send again.
    assert_eq!(page["report"]["question"]["meanings"], json!([ASK]));
    assert_eq!(page["report"]["verdicts"][0]["estimate"], Value::Null);
    let id = text_of(&page["report"]["id"]).to_owned();
    let samples = page["report"]["samples"].as_array().unwrap().clone();
    for sample in samples {
        let rows = sample["rows"].as_array().unwrap();
        if rows.is_empty() {
            continue;
        }
        let marks: serde_json::Map<_, _> = rows
            .iter()
            .map(|r| (text_of(&r["id"]).to_owned(), json!("r")))
            .collect();
        page = home
            .post(&json!({"action": "label", "id": id, "rule": sample["rule"], "marks": marks}));
    }
    let saved = home.saved(&id);
    let shown = &page["report"]["verdicts"][0];
    assert_eq!(shown["text"], verdict(&saved)["text"]);
    let estimate = format!("Estimate: {} chance", text_of(&shown["estimate"]));
    assert!(
        text_of(&verdict(&saved)["text"]).contains(&estimate),
        "{estimate}"
    );

    // The page's tables, row by row, are the run page's.
    let (code, out) = home.cli(&["jobs", "profession", "show"]);
    assert_eq!(code, 0, "{out}");
    let html = fs::read_to_string(home.path("data/out/reports/latest.html")).unwrap();
    let titles: Vec<_> = html
        .split("<section aria-labelledby=")
        .skip(1)
        .map(|section| {
            let heading = section.split_once(" <span class=\"count\">(").unwrap().0;
            plain(heading.rsplit_once('>').unwrap().1)
        })
        .filter(|title| !title.starts_with("Sample for "))
        .collect();
    let web_titles: Vec<_> = page["report"]["tables"]
        .as_array()
        .unwrap()
        .iter()
        .map(|table| text_of(&table["title"]))
        .collect();
    assert_eq!(web_titles, titles);
    let mut compared = 0;
    for table in page["report"]["tables"].as_array().unwrap() {
        let title = text_of(&table["title"]);
        if title.starts_with("Sample for ") {
            continue;
        }
        let web: Vec<Vec<Value>> = table["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row.as_array().unwrap().iter().map(shown_cell).collect())
            .collect();
        assert_eq!(web, page_rows(&html, title), "{title}");
        compared += web.len();
    }
    assert!(compared > 0, "{html}");

    // Only the rows the page marked are saved.
    let home = Home::new();
    let report = home.check();
    let row = |n: usize| text_of(&report["samples"][MEANING][n]["id"]).to_owned();
    let (first, second) = (row(0), row(1));
    let body = |marks: Value| json!({"action": "label", "id": report["id"], "rule": MEANING, "marks": marks});
    let labels = || {
        let saved = home.saved(text_of(&report["id"]));
        let rows = saved["samples"][MEANING].as_array().unwrap().clone();
        rows.iter()
            .map(|r| text_of(&r["label"]).to_owned())
            .collect::<Vec<_>>()
    };
    home.post(&body(json!({ &first: "w" })));
    home.post(&body(json!({ &second: "r" })));
    assert_eq!(labels(), ["wrong", "right"]);
    home.post(&body(json!({ &first: "-" })));
    assert_eq!(labels(), ["", "right"]);
    for (marks, words) in [
        (json!({"gone": "r"}), "the sample changed"),
        (json!({ &first: "x"}), "right"),
        (json!({}), "mark at least one row"),
    ] {
        let refused = home.refused(&body(marks));
        assert!(refused.contains(words), "{words}: {refused}");
    }
    assert_eq!(labels(), ["", "right"]);

    // An empty value removes it.
    let home = Home::new();
    home.inputs("education: bachelor\npay_floor: 150000\ncurrency: CAD\n");
    let page = home.post(&with(question(), "me", json!({"pay_floor": ""})));
    assert_eq!(
        page["me"],
        json!({"education": "bachelor", "currency": "CAD"})
    );
    let report = home.label_all(&home.saved(text_of(&page["report"]["id"])));
    assert!(!text_of(&verdict(&report)["text"]).contains("floor"));
    let (code, out) = home.cli(&["jobs", "profession", "set", "--set", "currency="]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(home.view()["me"]["currency"], Value::Null);
}

fn wrong_requests() {
    let mut home = Home::new();
    guarded(&mut home, &[]);
    let check = |me: Value| json!({"action": "check", "from": "a", "to": "b", "me": me});
    for (body, words) in [
        (
            check(json!({"pay_floor": "0"})),
            "pay_floor must be above 0",
        ),
        (check(json!({"skills": "x"})), "use one of"),
        (
            json!({"action": "check", "from": "", "to": "b"}),
            "name both professions",
        ),
        (
            with(check(json!({})), "country", json!("ZZ")),
            "country must be one of",
        ),
        (
            json!({"action": "label", "rule": "pay", "labels": "r"}),
            "no report yet",
        ),
        (json!({"action": "send"}), "check or label"),
    ] {
        let refused = public_reads(&home, 0, || home.refused(&body));
        assert!(refused.contains(words), "{words}: {refused}");
    }
    assert_eq!(home.asked(), None);
    for (args, words) in [
        (&["set", "--set", "pay_floor=abc"][..], "must be a number"),
        (&["set", "--set", "salary=1"], "use KEY=VALUE"),
        (&["show"], "no report yet"),
        (
            &["check", "--from", "a", "--to", "b", "--country", "ZZ"],
            "country must be one of",
        ),
    ] {
        let mut all = vec!["jobs", "profession"];
        all.extend(args);
        let (code, out) = home.cli(&all);
        assert!(
            code != 0 && code != 64 && out.contains(words),
            "{args:?}: {code} {out}"
        );
    }
    // A work machine refuses the command before any read.
    home.write("data/machine.yaml", "role: corporate\n");
    let (code, out) = home.cli(&["jobs", "profession", "check", "--from", "a", "--to", "b"]);
    assert!(code != 0 && out.contains("personal-only"), "{code} {out}");
    assert_eq!(home.asked(), None);
}

fn the_command_runs_the_whole_path() {
    let home = Home::new();
    followed_boards(&home);
    let ok = |args: &[&str]| {
        let mut all = vec!["jobs", "profession"];
        all.extend(args);
        let (code, out) = home.cli(&all);
        assert_eq!(code, 0, "{args:?}: {out}");
        out
    };
    ok(&["set", "--set", "education=bachelor"]);
    let output = ok(&[
        "check",
        "--from",
        "software developer",
        "--to",
        "AI engineer",
        "--place",
        "remote",
        "--meaning",
        ASK,
    ]);
    assert!(output.contains("10 boards you follow"), "{output}");
    let checked: Value = serde_json::from_str(&ok(&["show", "--json"])).unwrap();
    check_board_request(&home, &checked);
    let listed = ok(&["label"]);
    assert!(
        listed.contains(&format!("--rule {MEANING}: 0 of 2 rows labeled")),
        "{listed}"
    );
    let rows = ok(&["label", "--rule", MEANING]);
    assert!(rows.contains("https://jobs.example.com/"), "{rows}");
    let (code, out) = home.cli(&[
        "jobs",
        "profession",
        "label",
        "--rule",
        MEANING,
        "--labels",
        "r",
    ]);
    assert_ne!(code, 0, "{out}");
    ok(&["label", "--rule", MEANING, "--labels", "rr"]);
    let shown: Value = serde_json::from_str(&ok(&["show", "--json"])).unwrap();
    assert_eq!(shown["result"]["checks"][MEANING]["status"], "checked");
}

fn the_catalog_adds_only_the_profession_report() {
    let rows = |name: &str| -> Vec<Value> {
        let path = repo().join("xtask/tests/fixtures/capture").join(name);
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    };
    let old = rows("actions-reference-job-market-v24.json");
    let new = rows("actions-reference-profession-switch-v24.json");
    let (added, kept): (Vec<_>, Vec<_>) = new
        .into_iter()
        .partition(|row| row["name"] == "jobs.profession");
    assert_eq!(kept, old);
    assert_eq!(added.len(), 1);
    let (code, out) = Home::new().cli(&["actions", "jobs.profession", "--json"]);
    assert_eq!(code, 0, "{out}");
    let live: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(live["actions"].as_array().unwrap(), &added);
}

/// The one test here: the web app reads this process's environment.
#[test]
fn the_profession_report_from_the_public_reads_to_the_verdict() {
    if std::env::var_os("CB_TEST_PUBLIC_WIRE").is_some() {
        return nothing_private_is_sent();
    }
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "the_profession_report_from_the_public_reads_to_the_verdict",
        ])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("CB_TEST_PUBLIC_WIRE", "1")
        .output()
        .unwrap();
    assert!(
        child.status.success() && String::from_utf8_lossy(&child.stdout).contains("1 passed"),
        "{child:?}"
    );
    nothing_private_is_sent();
    companies_and_the_job_bank();
    web_reads_the_scan_list();
    verdicts_and_labels();
    concurrent_marks();
    pay_and_currency();
    education_and_estimates();
    wide_odds_and_implied_skills();
    ask_first_jobs();
    sources_that_fail();
    sensitive_terms_and_the_saved_files();
    the_web_page();
    wrong_requests();
    the_command_runs_the_whole_path();
    the_catalog_adds_only_the_profession_report();
}

fn test_tls(dir: &Path) -> std::sync::Arc<rustls::ServerConfig> {
    use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
    let config =
        "[req]\ndistinguished_name=name\n[name]\n[ca]\nbasicConstraints=critical,CA:TRUE\n";
    fs::write(dir.join("ca.cnf"), config).unwrap();
    let extensions = "subjectAltName=DNS:www.onetcenter.org,DNS:www.bankofcanada.ca\nextendedKeyUsage=serverAuth\n";
    fs::write(dir.join("server.ext"), extensions).unwrap();
    for args in [
        "req -x509 -newkey rsa:2048 -nodes -days 2 -subj /CN=Test-CA -config ca.cnf -extensions ca -keyout ca.key -out ca.pem",
        "req -newkey rsa:2048 -nodes -subj /CN=localhost -keyout server.key -out server.csr",
        "x509 -req -in server.csr -CA ca.pem -CAkey ca.key -CAcreateserial -days 2 -extfile server.ext -out server.pem",
    ] {
        let mut openssl = Command::new("openssl");
        let out = openssl.current_dir(dir).args(args.split(' ')).output().unwrap();
        assert!(out.status.success(), "{out:?}");
    }
    let cert = CertificateDer::from_pem_file(dir.join("server.pem")).unwrap();
    let key = PrivateKeyDer::from_pem_file(dir.join("server.key")).unwrap();
    let server = rustls::ServerConfig::builder().with_no_client_auth();
    std::sync::Arc::new(server.with_single_cert(vec![cert], key).unwrap())
}

fn public_wire(home: &mut Home, private: &[&str], mine: Value) {
    use std::io::{BufRead, BufReader, Write};
    use std::net::{TcpListener, TcpStream};
    fn head(stream: &mut impl std::io::Read) -> String {
        BufReader::new(stream)
            .lines()
            .map(Result::unwrap)
            .take_while(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }
    let certs = tempfile::tempdir().unwrap();
    let tls = test_tls(certs.path());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    // This process handles only the synthetic search. The proxy never forwards.
    std::env::set_var("SSL_CERT_FILE", certs.path().join("ca.pem"));
    std::env::set_var("https_proxy", format!("http://{address}"));
    let fixtures = std::mem::take(&mut home.fixtures);
    let server = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for socket in listener.incoming() {
            let mut socket = socket.unwrap();
            socket
                .set_read_timeout(Some(std::time::Duration::from_secs(10)))
                .unwrap();
            let connect = head(&mut socket);
            if connect.is_empty() {
                break;
            }
            let host = connect
                .split_whitespace()
                .nth(1)
                .unwrap()
                .strip_suffix(":443")
                .unwrap();
            socket
                .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .unwrap();
            let connection = rustls::ServerConnection::new(tls.clone()).unwrap();
            let mut stream = rustls::StreamOwned::new(connection, socket);
            let request = head(&mut stream);
            // A tunnel can carry a path or the full proxy request target.
            let mut words = request.split_whitespace();
            assert_eq!(words.next(), Some("GET"));
            let raw = words.next().unwrap();
            let address;
            let url = if raw.starts_with('/') {
                address = format!("https://{host}{raw}");
                &address
            } else {
                raw
            };
            let target = careerbrew_sources::http::parse_url(url).unwrap();
            assert_eq!(target.scheme, "https");
            assert_eq!(target.host, host);
            let ext = if target.path.ends_with(".csv") {
                ".csv"
            } else {
                ".json"
            };
            let file = careerbrew_sources::http::fixture_path(&fixtures, url, ext).unwrap();
            let bytes = fs::read(file).unwrap();
            seen.push(format!("{connect}\n{request}"));
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            )
            .unwrap();
            stream.write_all(&bytes).unwrap();
            stream.flush().unwrap();
        }
        seen
    });
    home.check();
    let first = home.asked().unwrap();
    home.post(&with(question(), "me", mine));
    drop(TcpStream::connect(address).unwrap());
    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 2 * ADDRESSES.len());
    let all = format!(
        "{}\n{first}\n{}",
        requests.join("\n"),
        home.asked().unwrap()
    )
    .to_lowercase();
    for word in private {
        assert!(
            !all.contains(&word.to_lowercase()),
            "private field reached a public request"
        );
    }
}

// #1223: small misreads. The native answer differs from the Python one on
// purpose: see docs/rust-migration.md.

#[test]
fn a_label_string_may_start_with_an_unmarked_row() {
    let home = Home::new();
    // Three rows or more: a bare `--` stays the end-of-options marker.
    home.postings(many(9, job));
    let report = home.check();
    let rows = report["samples"][MEANING].as_array().unwrap().len();
    assert!(rows > 2, "{rows} rows");
    // Python's argparse read `-r...` as an option and refused it.
    for first in ["-", "--"] {
        let letters = format!("{first}{}", "r".repeat(rows - first.len()));
        let (code, said) = home.cli(&[
            "jobs",
            "profession",
            "label",
            "--rule",
            MEANING,
            "--labels",
            &letters,
        ]);
        assert_eq!(code, 0, "{letters}: {said}");
    }
}

#[test]
fn a_cleared_label_does_not_return_from_an_older_report() {
    let mut home = Home::new();
    let report = home.check();
    let id = report["samples"][MEANING][0]["id"].clone();
    let mark = |home: &Home, report: &Value, letter: &str| {
        let marks: serde_json::Map<_, _> = [(id.as_str().unwrap().to_owned(), json!(letter))]
            .into_iter()
            .collect();
        home.post(&json!({"action": "label", "id": report["id"], "rule": MEANING, "marks": marks}));
    };
    let label_of = |report: &Value| {
        let rows = report["samples"][MEANING].as_array().unwrap();
        rows.iter().find(|row| row["id"] == id).unwrap()["label"].clone()
    };
    mark(&home, &report, "r");
    home.now = "2026-12-22T10:00".to_owned();
    let second = home.check();
    assert_eq!(label_of(&second), "right");
    mark(&home, &second, "-");
    home.now = "2026-12-23T10:00".to_owned();
    // Python copied the label of the first day back.
    assert_eq!(label_of(&home.check()), "");
}

/// Intentional difference from Python (#3206): an empty CSV cannot replace the O*NET cache.
#[test]
fn empty_occupation_download_keeps_the_good_table() {
    let mut home = Home::new();
    guarded(&mut home, &[]);
    let key = [
        json!("profession-onet"),
        json!("https://www.onetcenter.org/dl_files/database/db_31_1_csv/"),
        json!(1),
    ]
    .map(|value| careerbrew_setup::value::to_canon(&value));
    let path = careerbrew_vault::helpers::cache_path(&home.path("data"), &key).unwrap();
    // The country disclaimer always mentions O*NET. Only a failure names the source version.
    let source = "O*NET 31.1";
    let first = home.check();
    assert!(!unread(&first).contains(source));
    let good = fs::read(&path).unwrap();
    fs::write(home.fixtures.join(format!("{}.csv", ADDRESSES[0])), "").unwrap();
    // Failed and complete reads have different report ids. Avoid a tie in latest().
    home.now = "2026-12-21T10:01".to_owned();
    assert!(unread(&home.check()).contains(source));
    assert_eq!(fs::read(path).unwrap(), good);
    home.now = "2026-12-21T10:02".to_owned();
    let page = home.post(&cached_question());
    let recovered = home.saved(text_of(&page["report"]["id"]));
    assert!(!unread(&recovered).contains(source));
    assert_eq!(recovered["occupations"], first["occupations"]);
}

#[test]
fn a_reply_where_most_boards_failed_is_not_kept_for_a_day() {
    let home = Home::new();
    let failed = |name: &str| json!({"name": name, "provider": "ashby", "read": 0, "error": "503"});
    home.reply(
        json!([
            {"name": "Quiet Board", "provider": "ashby", "read": 0, "error": ""},
            failed("Broken One"),
            failed("Broken Two"),
        ]),
        vec![],
    );
    assert!(home.post(&cached_question())["report"]["id"].is_string());
    home.postings(usual());
    // The outage is over. Python answered from the empty reply until the next day.
    let page = home.post(&cached_question());
    let report = home.saved(page["report"]["id"].as_str().unwrap());
    assert!(!report["rows"].as_array().unwrap().is_empty(), "{report}");
}

#[test]
fn wrong_pay_rows_do_not_advise_other_job_titles() {
    let home = Home::new();
    home.postings(many(10, |n, company| paid(n, company, 150_000)));
    home.inputs("pay_floor: 100000\ncurrency: CAD\n");
    let report = home.check();
    let labeled = home.label(&report, "pay", &[0, 1, 2, 3, 4, 5]);
    // The answer after a mark, and the answer of a new check.
    for report in [labeled, home.check()] {
        let text = text_of(&verdict(&report)["text"]).to_owned();
        assert!(text.contains("wrong for pay."), "{text}");
        assert!(text.contains("Other job titles do not fix this"), "{text}");
        assert!(!text.contains("Change the job titles"), "{text}");
    }
}

// Intentional differences from Python (#3348): annualize a leading period,
// keep rejected pay in the check, and never recommend applying below the floor.
#[test]
fn monthly_salary_contributes_yearly_bounds() {
    let home = Home::new();
    let mut rows = many(3, |n, company| {
        with(job(n, company), "salary", pay(144_000, 180_000, "CAD"))
    });
    rows.push(said(
        4,
        "Sample Four",
        "Monthly base salary: CAD 12,000 - 15,000",
    ));
    home.postings(rows);
    let report = home.label_all(&home.check());
    let base = &verdict(&report)["pay"]["base"];
    assert_eq!(base["postings"], 4);
    assert_eq!(base["low"], 144_000);
    assert_eq!(base["high"], 180_000);
}

#[test]
fn all_pay_readings_wrong_still_blocks_the_estimate() {
    let home = Home::new();
    home.inputs("pay_floor: 100000\ncurrency: CAD\n");
    home.postings(many(6, |n, company| paid(n, company, 150_000)));
    let report = home.label(&home.check(), "pay", &[0, 1, 2, 3, 4, 5]);
    let page = home.view();
    let (code, output) = home.cli(&["jobs", "profession", "show", "--json"]);
    assert_eq!(code, 0, "{output}");
    let cli: Value = serde_json::from_str(&output).unwrap();
    for seen in [
        verdict(&report),
        verdict(&cli),
        &page["report"]["verdicts"][0],
    ] {
        assert_eq!(seen["state"], "not shown");
        assert!(seen["estimate"].is_null());
        assert!(
            text_of(&seen["text"]).contains("not shown. 6 or more sample rows were wrong for pay.")
        );
        assert_eq!(seen["first_step"], "");
    }
}

#[test]
fn below_floor_changes_the_first_step() {
    let home = Home::new();
    home.inputs("pay_floor: 100000\ncurrency: CAD\n");
    home.postings(many(3, |n, company| {
        with(job(n, company), "salary", pay(70_000, 80_000, "CAD"))
    }));
    let report = home.label_all(&home.check());
    let page = home.view();
    let (code, output) = home.cli(&["jobs", "profession", "show", "--json"]);
    assert_eq!(code, 0, "{output}");
    let cli: Value = serde_json::from_str(&output).unwrap();
    for seen in [
        verdict(&report),
        verdict(&cli),
        &page["report"]["verdicts"][0],
    ] {
        assert!(text_of(&seen["text"]).contains("none fits your pay floor"));
        assert_eq!(
            seen["first_step"],
            "No opening meets your pay floor. Look for roles that pay at least CAD 100,000."
        );
    }
}

#[test]
fn majority_wrong_in_a_short_pay_sample_blocks_only_with_a_floor() {
    let home = Home::new();
    home.postings(many(3, |n, company| paid(n, company, 150_000)));
    home.inputs("pay_floor: 100000\ncurrency: CAD\n");
    let report = home.label(&home.check(), "pay", &[0, 1]);
    let seen = verdict(&report);
    assert_eq!(seen["state"], "not shown");
    assert!(text_of(&seen["text"]).contains("Most sample rows were wrong for pay."));
    let home = Home::new();
    home.postings(many(3, |n, company| paid(n, company, 150_000)));
    let report = home.label(&home.check(), "pay", &[0, 1]);
    assert_eq!(verdict(&report)["state"], "estimate");
}
