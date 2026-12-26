//! Temporary, scratch branch only: the machine search of #2381.
mod common;

use careerbrew_vault::pyyaml_read::{read, NoValue};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

#[test]
fn search() {
    let script = common::repo().join("crates/cbcli/tests/yaml_fuzz.py");
    let mut child = Command::new(common::repo().join(".venv/bin/python"))
        .arg(script)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let parts: Vec<String> = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    std::panic::set_hook(Box::new(|_| {}));
    let (mut total, mut valued, mut errors, mut refused) = (0u64, 0u64, 0u64, 0u64);
    let mut wrong: HashSet<Vec<usize>> = HashSet::new();
    let mut kinds: BTreeMap<String, u64> = BTreeMap::new();
    let mut roots = Vec::new();
    for row in lines {
        let (ids, pure, c): (Vec<usize>, Value, Value) =
            serde_json::from_str(&row.unwrap()).unwrap();
        let text: String = ids.iter().map(|i| parts[*i].as_str()).collect();
        total += 1;
        let got = std::panic::catch_unwind(|| read(&text));
        let kind = |a: &Value| match () {
            () if a.is_null() || !a["error"].is_null() => "error",
            () if !a["other"].is_null() => "other",
            () => "value",
        };
        let (ok, mine) = match &got {
            Ok(Ok(value)) => {
                valued += 1;
                let value = value.to_json();
                (pure["value"] == value && c["value"] == value, "value")
            }
            Ok(Err(NoValue::Error)) => {
                errors += 1;
                (kind(&pure) == "error" && kind(&c) == "error", "Error")
            }
            Ok(Err(NoValue::Refused(_))) => {
                refused += 1;
                (true, "refused")
            }
            Err(_) => (false, "panic"),
        };
        if ok {
            continue;
        }
        let class = format!("reader {mine}, pure {}, c {}", kind(&pure), kind(&c));
        *kinds.entry(class.clone()).or_default() += 1;
        // A root has no smaller wrong text inside it.
        let root = (0..ids.len()).all(|drop| {
            let mut less = ids.clone();
            less.remove(drop);
            !wrong.contains(&less)
        });
        if root && roots.len() < 1500 {
            roots.push(format!("ROOT {text:?} | {class}"));
        }
        if ids.len() < 6 {
            wrong.insert(ids);
        }
    }
    assert!(child.wait().unwrap().success());
    println!("COUNTS texts={total} value={valued} error={errors} refused={refused}");
    for (class, n) in &kinds {
        println!("CLASS {n} {class}");
    }
    for root in &roots {
        println!("{root}");
    }
    let count: u64 = kinds.values().sum();
    panic!("FINAL texts={total} value={valued} error={errors} refused={refused} wrong={count}");
}
