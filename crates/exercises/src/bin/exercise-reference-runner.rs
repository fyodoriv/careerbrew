//! Native reference runner for the exercise content check (rust-22).
//!
//! It speaks the learner-harness protocol: the payload JSON on stdin, one
//! JSON result line on stdout. It runs the Rust references in
//! `careerbrew_exercises::reference`, never learner code: `payload.code` must
//! be `reference` or `wrong-class` (the planted negative control). The
//! runner core starts it like any language runner, so its limits, its fresh
//! `cb-run-*` folder and its cleared environment apply. It starts no other
//! program, so the check needs no Python.

use std::io::Read;

fn check() -> Result<bool, String> {
    use careerbrew_exercises::{catalog, runner::Language};
    let language = Language {
        program: std::env::current_exe().map_err(|_| "runner unavailable")?,
        args: vec![],
    };
    let rows = catalog::load(std::path::Path::new("knowledge/exercises"))?;
    let problems = catalog::check_all(&rows, &language)?;
    for problem in &problems {
        println!("{problem}")
    }
    println!(
        "exercises: {} checked, {} problem(s)",
        rows.len(),
        problems.len()
    );
    Ok(problems.is_empty())
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--check") {
        match check() {
            Ok(true) => return,
            Ok(false) => std::process::exit(1),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(2)
            }
        }
    }
    let mut input = String::new();
    let payload = match std::io::stdin().read_to_string(&mut input) {
        Ok(_) => serde_json::from_str(&input).unwrap_or(serde_json::Value::Null),
        Err(_) => serde_json::Value::Null,
    };
    let result = careerbrew_exercises::reference::run_payload(&payload);
    println!("{result}");
}
