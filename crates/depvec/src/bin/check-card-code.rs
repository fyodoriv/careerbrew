//! Check public teaching examples without executing snippets or starting Python.
use careerbrew_depvec::code_parse;
use regex::Regex;
use serde_json::{json, Value};
use std::process::ExitCode;
use yaml_rust2::YamlLoader;

#[derive(Default)]
struct Report {
    checked: usize,
    problems: Vec<String>,
}
impl Report {
    fn record(&mut self, id: &str, lang: &str, valid: bool) {
        self.checked += 1;
        if !valid {
            self.problems.push(format!("{id}: {lang} does not parse"))
        }
    }
    fn block(&mut self, id: &str, lang: &str, code: &str, files: &Regex) {
        let valid = match lang {
            "python" => code_parse::run("python-parse", &json!(code)).is_ok(),
            "json" => serde_json::from_str::<Value>(code).is_ok(),
            "yaml" | "yml" => YamlLoader::load_from_str(code).is_ok_and(|docs| docs.len() <= 1),
            "js" | "javascript" | "jsx" | "ts" | "typescript" | "tsx" => {
                let loader = match lang {
                    "javascript" => "js",
                    "typescript" => "ts",
                    other => other,
                };
                let split = files.is_match(code);
                for part in files.split(code).filter(|p| !split || !p.trim().is_empty()) {
                    self.record(
                        id,
                        loader,
                        code_parse::run("js-parse", &json!({"loader":loader,"code":part})).is_ok(),
                    )
                }
                return;
            }
            _ => return,
        };
        self.record(id, lang, valid)
    }
}
fn check() -> Result<Report, &'static str> {
    let fence = Regex::new(r"(?ms)^\x60{3}(\w+)\n(.*?)^\x60{3}").unwrap();
    let files = Regex::new(r"(?m)^// [\w./-]+\.(?:m?[jt]sx?|c[jt]s)\b.*$").unwrap();
    let mut report = Report::default();
    let mut paths = vec![];
    for entry in std::fs::read_dir("knowledge/cards").map_err(|_| "cannot open deck")? {
        let path = entry.map_err(|_| "cannot read deck entry")?.path();
        if path.extension().is_some_and(|s| s == "yaml") {
            paths.push(path)
        }
    }
    paths.sort();
    for path in paths {
        let text = std::fs::read_to_string(path).map_err(|_| "cannot read deck")?;
        let docs = YamlLoader::load_from_str(&text).map_err(|_| "invalid deck YAML")?;
        let [deck] = docs.as_slice() else {
            return Err("expected one deck");
        };
        for card in deck["cards"].as_vec().ok_or("missing cards")? {
            let id = card["id"].as_str().ok_or("missing card id")?;
            for m in fence.captures_iter(card["explanation"].as_str().ok_or("missing explanation")?)
            {
                report.block(id, &m[1].to_lowercase(), &m[2], &files);
            }
        }
    }
    Ok(report)
}
fn main() -> ExitCode {
    match check() {
        Ok(report) => {
            for line in &report.problems {
                println!("{line}")
            }
            println!(
                "card code: {} example(s) checked, {} problem(s)",
                report.checked,
                report.problems.len()
            );
            if report.problems.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}

#[test]
fn invalid_examples_fail_without_disclosing_code() {
    let mut r = Report::default();
    let files = Regex::new(r"(?m)^// .*\.js$").unwrap();
    for (lang, code) in [
        ("python", "def broken("),
        ("json", "{"),
        ("yaml", "x: ["),
        ("ts", "const sentinel: = 1"),
        ("js", "// a.js\nconst a=1\n// b.js\nconst b="),
        ("text", "{"),
    ] {
        r.block("sample", lang, code, &files)
    }
    assert_eq!(r.checked, 6);
    assert_eq!(r.problems.len(), 5);
    assert!(!r.problems.join("").contains("sentinel"));
}
