//! The cases of `tests/unit/test_job_market.py` (#2088), with no Python.
//! Synthetic offers only.
mod port_home;
use port_home::{Home, BIN};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::os::fd::{FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const NOW: &str = "2026-11-20T09:00:00+00:00";
/// A web token: at least 20 token characters.
const TOKEN: &str = "synthetic-owner-token-0123456789";
const SECTIONS: [&str; 4] = ["pay", "postings", "hiring", "permits"];

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn yaml(text: &str) -> Value {
    let canon = careerbrew_vault::json_yaml::yaml_read(text).unwrap();
    careerbrew_setup::value::from_canon(&canon)
}

/// The shipped public facts.
fn public() -> Value {
    yaml(&std::fs::read_to_string(repo().join("knowledge/job-market.yaml")).unwrap())
}

fn rows<'a>(facts: &'a Value, section: &str) -> &'a [Value] {
    facts[section].as_array().unwrap()
}

/// One private pay row; `more` replaces or adds fields.
fn offer(id: &str, more: &str) -> Value {
    let mut row = json!({"id": id, "city": "toronto", "role": "ai-engineer", "level": "staff",
        "currency": "CAD", "low": 1000, "mid": 2000, "high": 3000});
    let more: Value = serde_json::from_str(more).unwrap();
    for (key, value) in more.as_object().unwrap() {
        row[key.as_str()] = value.clone();
    }
    row
}

/// A home whose private file holds these pay rows (JSON is YAML too).
fn home(pay: &[Value]) -> Home {
    Home::new(&[("jobs/market.yaml", &json!({ "pay": pay }).to_string())])
}

fn cashcast(home: &Home, args: &[&str]) -> (i32, String, String) {
    home.run_with(NOW, &[("CAREERBREW_READER", "cashcast")], args)
}

fn facts(home: &Home, more: &[&str]) -> Value {
    let args = [&["jobs", "market", "--json"][..], more].concat();
    home.json(NOW, &args)
}

fn said(home: &Home, code: i32, args: &[&str]) -> String {
    let (got, out, err) = home.run(NOW, args);
    assert_eq!(got, code, "{args:?}: {out}{err}");
    out
}

#[test]
fn the_public_facts_hold_no_money_fields() {
    let public = public();
    let mut keys: Vec<&str> = public.as_object().unwrap().keys().map(|k| &**k).collect();
    let mut want = [&["as_of", "review_by"][..], &SECTIONS[..]].concat();
    keys.sort_unstable();
    want.sort_unstable();
    assert_eq!(keys, want);
    // A new field is a contract change (docs/cashcast.md).
    let allowed = [
        "id city currency role level company salary_only reports basis notes source confidence low mid high base_low base_mid base_high",
        "id city currency role level title low high date source confidence",
        "id role city fact source confidence",
        "id country fact source rule_source confidence",
    ];
    for (section, fields) in SECTIONS.iter().zip(allowed) {
        let mut ids = std::collections::BTreeSet::new();
        for row in rows(&public, section) {
            for key in row.as_object().unwrap().keys() {
                assert!(fields.split(' ').any(|f| f == key), "{section}: {key}");
                let money = ["tax", "rent", "price", "saving"];
                assert!(!money.iter().any(|w| key.contains(w)), "{key}");
            }
            assert!(ids.insert(row["id"].as_str().unwrap()), "{section}: {row}");
        }
    }
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    match values.len() % 2 {
        1 => values[mid],
        _ => (values[mid - 1] + values[mid]) / 2.0,
    }
}

#[test]
fn medians_and_the_posting_sample_follow_the_written_rules() {
    let public = public();
    let group =
        |row: &Value| ["city", "role", "level"].map(|key| row[key].as_str().unwrap().to_owned());
    let mut companies = std::collections::BTreeMap::<[String; 3], Vec<String>>::new();
    for post in rows(&public, "postings") {
        let title = post["title"].as_str().unwrap();
        let company = title.split(',').next().unwrap().to_lowercase();
        companies.entry(group(post)).or_default().push(company);
    }
    let of_postings = |row: &&Value| row["basis"] == "postings";
    let (company_rows, medians): (Vec<&Value>, Vec<&Value>) = rows(&public, "pay")
        .iter()
        .filter(of_postings)
        .partition(|row| row["company"].is_string());
    assert!(!medians.is_empty());
    for row in &medians {
        let posts: Vec<&Value> = rows(&public, "postings")
            .iter()
            .filter(|post| group(post) == group(row))
            .collect();
        assert!(!posts.is_empty(), "{row}");
        let pick = |f: &dyn Fn(&Value) -> f64| median(posts.iter().map(|p| f(p)).collect());
        let number = |p: &Value, key: &str| p[key].as_f64().unwrap();
        for (field, want) in [
            ("low", pick(&|p| number(p, "low"))),
            (
                "mid",
                pick(&|p| (number(p, "low") + number(p, "high")) / 2.0),
            ),
            ("high", pick(&|p| number(p, "high"))),
        ] {
            assert!((number(row, field) - want).abs() <= 500.0, "{row} {field}");
        }
    }
    // One posting per company, and no group without a median.
    let reports: std::collections::BTreeMap<[String; 3], usize> = medians
        .iter()
        .map(|row| (group(row), row["reports"].as_u64().unwrap() as usize))
        .collect();
    let counted: std::collections::BTreeMap<_, _> = companies
        .iter()
        .map(|(group, names)| {
            let one: std::collections::BTreeSet<_> = names.iter().collect();
            assert_eq!(one.len(), names.len(), "{group:?}");
            (group.clone(), names.len())
        })
        .collect();
    assert_eq!(reports, counted);
    for row in company_rows.iter().filter(|row| row["city"] == "toronto") {
        let company = row["company"].as_str().unwrap();
        assert!(companies[&group(row)].iter().any(|c| c == company), "{row}");
    }
}

fn keys(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, item) in map {
                found.push(key.to_lowercase());
                keys(item, found);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| keys(item, found)),
        _ => {}
    }
}

#[test]
fn no_knowledge_file_holds_money_facts() {
    let money = [
        "tax", "taxes", "rent", "rents", "price", "prices", "saving", "savings",
    ];
    let mut folders = vec![repo().join("knowledge")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let kind = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            // A script holds no data keys.
            if matches!(kind, "md" | "sh") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let value = match kind {
                "json" => serde_json::from_str(&text).unwrap(),
                "toml" => toml::from_str(&text).unwrap(),
                "yaml" | "yml" => {
                    // One value for each document of the stream.
                    Value::Array(text.split("\n---\n").map(yaml).collect())
                }
                _ => panic!("teach this test to read {}", path.display()),
            };
            let mut found = Vec::new();
            keys(&value, &mut found);
            for key in &found {
                let words = key.split(|c: char| !c.is_ascii_lowercase());
                for word in words {
                    assert!(!money.contains(&word), "{}: {key}", path.display());
                }
            }
        }
    }
}

#[test]
fn the_json_contract_and_its_filters() {
    let public = public();
    let home = Home::new(&[]);
    let all = facts(&home, &[]);
    let names: Vec<&str> = all.as_object().unwrap().keys().map(|k| &**k).collect();
    let mut want = [
        "schema",
        "as_of",
        "review_by",
        "pay",
        "postings",
        "hiring",
        "permits",
    ];
    let mut got = names.clone();
    got.sort_unstable();
    want.sort_unstable();
    assert_eq!(got, want);
    assert_eq!(all["schema"], "careerbrew.jobs-market/1");
    for key in ["as_of", "review_by", "pay", "postings", "hiring", "permits"] {
        assert_eq!(all[key], public[key], "{key}");
    }
    let filters = [
        "--role",
        "AI engineer",
        "--level",
        "staff",
        "--city",
        "toronto",
    ];
    let some = facts(&home, &filters);
    for section in ["pay", "postings"] {
        assert!(!rows(&some, section).is_empty());
        for row in rows(&some, section) {
            let got = [&row["role"], &row["level"], &row["city"]];
            assert_eq!(got, ["ai-engineer", "staff", "toronto"]);
        }
    }
    let hiring: Vec<&Value> = rows(&public, "hiring")
        .iter()
        .filter(|r| r["role"] == "ai-engineer")
        .filter(|r| r["city"].is_null() || r["city"] == "toronto")
        .map(|r| &r["id"])
        .collect();
    let got: Vec<&Value> = rows(&some, "hiring").iter().map(|r| &r["id"]).collect();
    assert_eq!(got, hiring);
    assert_eq!(some["permits"], public["permits"]);
}

#[test]
fn private_rows_win_by_id_and_stay_hidden_from_a_pipe() {
    let public = public();
    let mut own = rows(&public, "pay")[0].clone();
    let public_id = own["id"].as_str().unwrap().to_owned();
    own["mid"] = json!(1234567);
    let new = offer(
        "offer-exampleco",
        r#"{"company":"exampleco","role":"exampleco-role","mid":7654321}"#,
    );
    let home = home(&[own, new]);
    let (code, out, err) = cashcast(&home, &["jobs", "market", "--json", "--show"]);
    assert_eq!(code, 0, "{out}{err}");
    let shown: Value = serde_json::from_str(&out).unwrap();
    let pay = rows(&shown, "pay");
    assert_eq!(pay.len(), rows(&public, "pay").len() + 1);
    for (id, mid) in [(&*public_id, 1234567), ("offer-exampleco", 7654321)] {
        let row = pay.iter().find(|r| r["id"] == id).unwrap();
        assert_eq!((&row["mid"], &row["private"]), (&json!(mid), &json!(true)));
    }
    for args in [&["jobs", "market"][..], &["jobs", "market", "--json"]] {
        let out = said(&home, 0, args);
        for secret in ["exampleco", "1234567", "1,234,567", "7654321", "7,654,321"] {
            assert!(!out.contains(secret), "{args:?}: {secret}");
        }
        let note = match args.len() {
            2 => "2 private row(s) hidden",
            _ => "private_hidden",
        };
        assert!(out.contains(note), "{out}");
    }
    let hidden = facts(&home, &[]);
    assert_eq!(hidden["private_hidden"], 2);
    assert_eq!(hidden["pay"], public["pay"]);
    // No error names a private row.
    let out = said(&home, 2, &["jobs", "market", "--role", "nowhere"]);
    assert!(!out.contains("exampleco"), "{out}");
    assert!(out.contains("2 private row(s) hidden"), "{out}");
    home.write("jobs/market.yaml", "exampleco: []");
    assert!(!said(&home, 2, &["jobs", "market"]).contains("exampleco"));
}

#[test]
fn a_piped_show_keeps_offers_hidden_and_the_cashcast_reader_needs_json() {
    let home = home(&[offer("offer-canary", r#"{"company":"canaryco"}"#)]);
    for args in [
        &["jobs", "market", "--show"][..],
        &["jobs", "market", "--json", "--show"],
    ] {
        let out = said(&home, 0, args);
        assert!(!out.contains("canary"), "{out}");
        let note = match args.len() {
            3 => "1 private row(s) hidden",
            _ => "\"private_hidden\": 1",
        };
        assert!(out.contains(note), "{out}");
        let unknown = [args, &["--city", "nowhere"]].concat();
        let out = said(&home, 2, &unknown);
        assert!(
            !out.contains("canary") && out.contains("own terminal"),
            "{out}"
        );
    }
    for (args, shown) in [
        (&["jobs", "market", "--show"][..], false),
        (&["jobs", "market", "--json"], false),
        (&["jobs", "market", "--json", "--show"], true),
    ] {
        let (code, out, err) = cashcast(&home, args);
        assert_eq!(code, 0, "{out}{err}");
        assert_eq!(out.contains("offer-canary"), shown, "{args:?}: {out}");
        assert_eq!(out.contains("canary"), shown, "{args:?}: {out}");
    }
    // The owner's profile terms do not redact what the owner asked for.
    home.write("profile.yaml", "employer: Examplecorp\n");
    let row = offer("offer-examplecorp", r#"{"company":"Examplecorp"}"#);
    home.write("jobs/market.yaml", &json!({ "pay": [row] }).to_string());
    let (_, out, _) = cashcast(&home, &["jobs", "market", "--json", "--show"]);
    let shown: Value = serde_json::from_str(&out).unwrap();
    let private = rows(&shown, "pay").iter().find(|r| r["private"] == true);
    let private = private.unwrap();
    assert_eq!(private["id"], "offer-examplecorp");
    assert_eq!(private["company"], "Examplecorp");
}

/// The program on a new terminal.
fn on_a_terminal(home: &Home, args: &[&str]) -> String {
    let (mut main, mut side) = (0, 0);
    let null = std::ptr::null_mut();
    // SAFETY: openpty writes two fresh descriptors; the null settings are valid.
    let opened = unsafe {
        libc::openpty(
            &mut main,
            &mut side,
            null,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(opened, 0);
    // SAFETY: each descriptor is owned exactly once from here.
    let (main, side) = unsafe { (OwnedFd::from_raw_fd(main), OwnedFd::from_raw_fd(side)) };
    let mut command = Command::new(BIN);
    command
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home.base)
        .env("TZ", "UTC")
        .env("CAREERBREW_HOME", &home.data)
        .env("CAREERBREW_NOW", NOW)
        .env("DO_NOT_TRACK", "1")
        .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
        .stdin(side.try_clone().unwrap())
        .stdout(side.try_clone().unwrap())
        .stderr(side);
    let mut child = command.spawn().unwrap();
    drop(command);
    let mut out = Vec::new();
    // Linux ends a terminal read with an error once the child has gone.
    let _ = std::fs::File::from(main).read_to_end(&mut out);
    assert!(child.wait().unwrap().success());
    String::from_utf8_lossy(&out).into_owned()
}

#[test]
fn the_owner_sees_private_rows_with_show() {
    let home = home(&[offer("offer-canary", r#"{"company":"canaryco"}"#)]);
    let args = ["jobs", "market", "--show"];
    let out = on_a_terminal(&home, &args);
    assert!(out.contains("canaryco (private)"), "{out}");

    // The web app proves its owner with the stored token on stdin.
    let token = json!({"token": TOKEN, "created": NOW});
    home.write("day/web-token.json", &token.to_string());
    let mut child = Command::new(BIN)
        .args(args)
        .env_clear()
        .env("HOME", &home.base)
        .env("TZ", "UTC")
        .env("CAREERBREW_HOME", &home.data)
        .env("CAREERBREW_NOW", "2099-01-01T00:00:00+00:00")
        .env("CAREERBREW_OWNER_PROOF", "stdin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(format!("{TOKEN}\n").as_bytes()).unwrap();
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    // A token that is expired at the pinned time proves nothing.
    assert!(!String::from_utf8_lossy(&out.stdout).contains("canary"));
    let mut child = Command::new(BIN)
        .args(args)
        .env_clear()
        .env("HOME", &home.base)
        .env("TZ", "UTC")
        .env("CAREERBREW_HOME", &home.data)
        .env("CAREERBREW_OWNER_PROOF", "stdin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let created = chrono::Utc::now().to_rfc3339();
    let token = json!({"token": TOKEN, "created": created});
    home.write("day/web-token.json", &token.to_string());
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(format!("{TOKEN}\n").as_bytes()).unwrap();
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    let out = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.contains("canaryco (private)"), "{out}");
}

#[test]
fn a_broken_private_file_is_a_clear_error() {
    let home = Home::new(&[]);
    let mut lots = offer("x", "{}");
    lots["mid"] = json!("lots");
    let lots = json!({ "pay": [lots] }).to_string();
    for (text, message) in [
        ("pay: [unclosed", "is not valid YAML"),
        ("- a list", "must be a mapping of sections"),
        ("exampleco: []", "has unknown sections"),
        ("pay: {}\nhiring: 7", "`hiring` must be a list"),
        ("pay: [text]", "`pay` row 1 must be a mapping"),
        (
            "pay: [{id: x}]",
            "needs text in: city, role, level, currency",
        ),
        (&*lots, "needs a number in: mid"),
    ] {
        home.write("jobs/market.yaml", text);
        let out = said(&home, 2, &["jobs", "market", "--json"]);
        assert!(out.contains(message), "{text}: {out}");
        assert!(out.contains("jobs/market.yaml"), "{text}: {out}");
    }
    // A parse error never quotes the file.
    for tag in ["bool", "int", "float", "timestamp"] {
        home.write("jobs/market.yaml", &format!("pay: !!{tag} canaryco\n"));
        for args in [
            &["jobs", "market"][..],
            &["data", "show", "jobs/market.yaml", "--keys"],
        ] {
            let (code, out, err) = home.run(NOW, args);
            assert_ne!(code, 0, "{tag}: {out}");
            assert!(
                !out.contains("canary") && !err.contains("canary"),
                "{out}{err}"
            );
            assert!(
                out.contains("jobs/market.yaml"),
                "{tag} {args:?}: {out}{err}"
            );
        }
    }
    home.write("jobs/market.yaml", "");
    for field in ["role", "level", "city"] {
        let flag = format!("--{field}");
        let out = said(&home, 2, &["jobs", "market", &flag, "nowhere"]);
        let want = format!("unknown {field} `nowhere`; on file: ");
        assert!(out.contains(&want), "{out}");
        let public = public();
        let first = &rows(&public, "pay")[0][field];
        assert!(out.contains(first.as_str().unwrap()), "{out}");
    }
}

#[test]
fn data_show_hides_the_offers_from_a_pipe() {
    let home = home(&[offer("offer-canary", r#"{"company":"canaryco"}"#)]);
    for name in [
        "jobs/market.yaml",
        "private/jobs/market.yaml",
        "JOBS/Market.yaml",
    ] {
        // A file system that tells the letter cases apart lacks the last name.
        if !home
            .data
            .join(name.trim_start_matches("private/"))
            .is_file()
        {
            continue;
        }
        let out = said(&home, 3, &["data", "show", name]);
        assert!(
            !out.contains("canary") && out.contains("holds your offers"),
            "{out}"
        );
    }
    home.write("jobs/leads.md", "a lead\n");
    let out = said(&home, 0, &["data", "show", "jobs/market.yaml", "--keys"]);
    assert!(!out.contains("canary"), "{out}");
    assert!(said(&home, 0, &["data", "show", "jobs/leads.md"]).contains("a lead"));
    home.write(
        "jobs/market.yaml",
        "exampleco:\n  pay: 1\npay:\n  - id: a\n    canaryco: {low: 1}\n",
    );
    let out = said(&home, 0, &["data", "show", "jobs/market.yaml", "--keys"]);
    assert!(
        !out.contains("canary") && !out.contains("exampleco"),
        "{out}"
    );
    assert!(out.contains("pay[].id: str"), "{out}");
    assert!(out.contains("unknown keys not shown: 2"), "{out}");
}

#[test]
fn a_policy_opens_data_show_and_a_corporate_machine_is_refused() {
    let home = home(&[offer("offer-canary", r#"{"company":"canaryco"}"#)]);
    let plugin = home.base.join("policy");
    std::fs::create_dir(&plugin).unwrap();
    std::fs::write(
        plugin.join("careerbrew-plugin.yaml"),
        "name: sample-policy\nversion: '1'\npolicy:\n  agent_may_read_business: true\n",
    )
    .unwrap();
    home.ok(NOW, &["plugin", "add", plugin.to_str().unwrap()]);
    let out = said(&home, 0, &["data", "show", "jobs/market.yaml"]);
    assert!(out.contains("offer-canary"), "{out}");
    home.write("machine.yaml", "role: corporate\n");
    let out = said(&home, 2, &["jobs", "market"]);
    assert!(out.contains("personal-only"), "{out}");
}

#[test]
fn the_plain_view_prints_sources_and_says_when_the_facts_are_stale() {
    let public = public();
    let home = Home::new(&[]);
    let review_by = public["review_by"].as_str().unwrap();
    let day = chrono::NaiveDate::parse_from_str(review_by, "%Y-%m-%d").unwrap();
    for (day, stale) in [(day, false), (day.succ_opt().unwrap(), true)] {
        let now = format!("{day}T09:00:00+00:00");
        let out = home.ok(&now, &["jobs", "market"]);
        assert_eq!(out.contains("stale"), stale, "{day}: {out}");
        for row in rows(&public, "pay") {
            for key in ["source", "notes"] {
                let text = row[key].as_str().unwrap_or("");
                assert!(out.contains(text), "{}: {key}", row["id"]);
            }
        }
    }
}
