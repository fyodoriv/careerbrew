//! Native reference solutions and scaling generators (rust-22), so the
//! exercise content check can run with no Python.
//!
//! Each entry ports one exercise's `solution` and `scale.generator` from
//! `knowledge/exercises/`. The runner binary `exercise-reference-runner`
//! speaks the learner-harness protocol (payload JSON on stdin, one JSON line
//! on stdout) and runs these references in place of learner code, under the
//! same child limits as every other run (`runner::child`).
//!
//! A scaling sample builds `k` fresh inputs first and then times `k` calls in
//! process CPU time, like the Python harness: input building stays outside
//! the timed part, and a solution may consume its input.
//!
//! Coverage is checked against curriculum patterns and design tests.

// Decode the argument tuple once per functional case. The generator returns
// the same type directly so the timed region never includes JSON conversion.
macro_rules! case {
    ($id:literal, $solve:ident $(, |$n:ident| $make:expr)?) => {
        super::Reference {
            id: $id, function: stringify!($solve),
            check: |args| {
                let input = serde_json::from_value(serde_json::Value::Array(args.to_vec()))
                    .map_err(|err| err.to_string())?;
                serde_json::to_value($solve(input)).map_err(|err| err.to_string())
            },
            time: case!(@time $solve $(,$n,$make)?),
            wrong_class: None,
        }
    };
    (@time $solve:ident) => {None};
    (@time $solve:ident,$n:ident,$make:expr) => {
        Some(|size,k| {
            let $n = size as usize;
            super::timed(k, || $make, $solve)
        })
    };
}

mod design;
mod dynamic;
mod graphs;
mod greedy;
mod search;
mod sequences;
mod structures;
mod trees;

use crate::{compare, py};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::hint::black_box;
use std::time::Instant;

/// One ported exercise.
pub struct Reference {
    /// The exercise `id` in its YAML file.
    pub id: &'static str,
    /// The exercise `function`, which the payload names.
    pub function: &'static str,
    /// Answers one test's `args` (an error is the Python exception text).
    pub check: fn(&[Value]) -> Result<Value, String>,
    /// Mean process CPU milliseconds of one call over `k` fresh inputs of
    /// size `n`; None when the exercise has no scaling check.
    pub time: Option<fn(i64, usize) -> f64>,
    /// A planted solution of a worse complexity class: the negative control
    /// that the scaling decision must reject.
    pub wrong_class: Option<WrongClass>,
}

/// A planted wrong-class solution: it answers tests correctly but grows one
/// class too fast.
pub struct WrongClass {
    pub check: fn(&[Value]) -> Result<Value, String>,
    pub time: fn(i64, usize) -> f64,
}

/// What `payload.code` selects.
pub const REFERENCE_CODE: &str = "reference";
pub const WRONG_CLASS_CODE: &str = "wrong-class";

/// Every ported reference, in curriculum order.
pub fn all() -> Vec<Reference> {
    let mut references = vec![
        Reference {
            id: "contains-duplicate",
            function: "contains_duplicate",
            check: |args| Ok(json!(contains_duplicate(ints(arg(args, 0)?)?))),
            time: Some(|n, k| timed(k, || (0..n).collect(), contains_duplicate)),
            wrong_class: Some(WrongClass {
                check: |args| Ok(json!(contains_duplicate_pairs(ints(arg(args, 0)?)?))),
                time: |n, k| timed(k, || (0..n).collect(), contains_duplicate_pairs),
            }),
        },
        Reference {
            id: "valid-anagram",
            function: "is_anagram",
            check: |args| {
                let (s, t) = (text(arg(args, 0)?)?, text(arg(args, 1)?)?);
                Ok(json!(is_anagram((s, t))))
            },
            time: Some(|n, k| timed(k, || anagram_input(n), is_anagram)),
            wrong_class: None,
        },
        Reference {
            id: "two-sum",
            function: "two_sum",
            check: |args| {
                let (nums, target) = (ints(arg(args, 0)?)?, int(arg(args, 1)?)?);
                Ok(json!(two_sum((nums, target))?))
            },
            time: Some(|n, k| timed(k, || ((0..n).collect(), 2 * n - 3), two_sum)),
            wrong_class: None,
        },
        Reference {
            id: "group-anagrams",
            function: "group_anagrams",
            check: |args| Ok(json!(group_anagrams(texts(arg(args, 0)?)?))),
            time: Some(|n, k| timed(k, || group_input(n), group_anagrams)),
            wrong_class: None,
        },
        Reference {
            id: "top-k-frequent-elements",
            function: "top_k_frequent",
            check: |args| {
                let (nums, k) = (ints(arg(args, 0)?)?, int(arg(args, 1)?)?);
                Ok(json!(top_k_frequent((nums, k))))
            },
            time: Some(|n, k| timed(k, || frequency_input(n), top_k_frequent)),
            wrong_class: None,
        },
        Reference {
            id: "encode-and-decode-strings",
            function: "round_trip",
            check: |args| Ok(json!(round_trip(texts(arg(args, 0)?)?)?)),
            time: Some(|n, k| timed(k, || vec!["ab#1".to_owned(); n as usize], round_trip)),
            wrong_class: None,
        },
        Reference {
            id: "product-of-array-except-self",
            function: "product_except_self",
            check: |args| Ok(json!(product_except_self(ints(arg(args, 0)?)?)?)),
            time: Some(|n, k| {
                timed(
                    k,
                    || (0..n).map(|i| if i % 2 == 1 { 1 } else { -1 }).collect(),
                    product_except_self,
                )
            }),
            wrong_class: None,
        },
        Reference {
            id: "valid-sudoku",
            function: "is_valid_sudoku",
            check: |args| Ok(json!(is_valid_sudoku(&board(arg(args, 0)?)?)?)),
            time: None,
            wrong_class: None,
        },
        Reference {
            id: "longest-consecutive-sequence",
            function: "longest_consecutive",
            check: |args| Ok(json!(longest_consecutive(ints(arg(args, 0)?)?))),
            time: Some(|n, k| timed(k, || (1..=n).rev().collect(), longest_consecutive)),
            wrong_class: None,
        },
    ];
    references.extend(sequences::references());
    references.extend(design::references());
    references.extend(structures::references());
    references.extend(trees::references());
    references.extend(search::references());
    references.extend(graphs::references());
    references.extend(dynamic::references());
    references.extend(greedy::references());
    references
}

// ---------------------------------------------------------------------------
// The harness: the Rust form of `exercises.HARNESS` for native references.

/// Runs one payload and returns the result line (`results` and `scale`, or
/// `error`).
pub fn run_payload(payload: &Value) -> Value {
    let function = payload["function"].as_str().unwrap_or_default();
    let code = payload["code"].as_str().unwrap_or_default();
    let references = all();
    let Some(reference) = references.iter().find(|r| r.function == function) else {
        return json!({"error": format!("define {function} (see the signature)")});
    };
    let (check, time) = match code {
        REFERENCE_CODE => (reference.check, reference.time),
        WRONG_CLASS_CODE => match &reference.wrong_class {
            Some(wrong) => (wrong.check, Some(wrong.time)),
            None => return json!({"error": format!("{function} has no wrong-class control")}),
        },
        _ => {
            return json!({"error": "the native reference runner runs only its own references (code \"reference\" or \"wrong-class\")"})
        }
    };
    let mode = payload["compare"].as_str().unwrap_or("exact");
    let mut results = Vec::new();
    let tests = payload["tests"].as_array().cloned().unwrap_or_default();
    for (i, test) in tests.iter().enumerate() {
        let started = Instant::now();
        let mut row = Map::new();
        row.insert("i".into(), json!(i));
        let answer = if let Some(ops) = test.get("ops") {
            design::run(function, ops, &test["args"])
        } else {
            check(test["args"].as_array().map_or(&[], Vec::as_slice))
        };
        match answer {
            Ok(got) => {
                let ok = if test.get("ops").is_some() {
                    py::eq(&got, &test["expected"])
                } else {
                    compare::same(&got, &test["expected"], mode).unwrap_or(false)
                };
                row.insert("ok".into(), json!(ok));
                row.insert("got".into(), json!(clip(&repr(&got))));
            }
            Err(error) => {
                row.insert("ok".into(), json!(false));
                row.insert("error".into(), json!(clip(&error)));
                row.insert("line".into(), Value::Null);
            }
        }
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        row.insert("ms".into(), py::float_value(py::round2(ms)));
        results.push(Value::Object(row));
    }
    let mut scale = Vec::new();
    if py::truthy(payload.get("scale")) {
        let spec = &payload["scale"];
        let repeats = spec.get("repeats").and_then(Value::as_u64).unwrap_or(1) as usize;
        let max_batch = spec.get("max_batch").and_then(Value::as_u64).unwrap_or(50) as usize;
        let sizes: Vec<i64> = spec["sizes"]
            .as_array()
            .map(|sizes| sizes.iter().filter_map(Value::as_i64).collect())
            .unwrap_or_default();
        let Some(time) = time else {
            return json!({"error": format!("{function} has no native scaling generator")});
        };
        if reference.id == "climbing-stairs" && code == REFERENCE_CODE {
            for n in sizes {
                let steps = dynamic::climb_stairs((n as usize,)).steps;
                scale.push(json!({"n": n, "steps": steps}));
            }
        } else {
            // One run of each size per round, as the Python harness does.
            let repeats = repeats.max(1);
            let mut timed: Vec<(Vec<f64>, usize)> = vec![(Vec::new(), 1); sizes.len()];
            while timed.iter().any(|(runs, _)| runs.len() < repeats) {
                for (n, (runs, k)) in sizes.iter().zip(&mut timed) {
                    if runs.len() >= repeats {
                        continue;
                    }
                    let ms = time(*n, *k);
                    join_free_memory();
                    runs.push(ms);
                    if *k == 1 && max_batch > 1 && ms < 20.0 {
                        *k = max_batch.min((20.0 / ms.max(0.5)) as usize + 1);
                        runs.clear();
                    }
                }
            }
            for (n, (runs, _)) in sizes.iter().zip(timed) {
                let mut ordered = runs.clone();
                ordered.sort_by(f64::total_cmp);
                let mid = ordered.len() / 2;
                let median = (ordered[(ordered.len() - 1) / 2] + ordered[mid]) / 2.0;
                let runs: Vec<Value> = runs.into_iter().map(py::float_value).collect();
                scale.push(json!({"n": n, "ms": py::float_value(median), "runs": runs}));
            }
        }
    }
    json!({"results": results, "scale": scale})
}

/// Join the freed blocks, outside the timer. With the sizes in turns, a small
/// input is built right after a large one is freed. glibc then gives it
/// scattered blocks, and its walk is as slow as the large one (#431).
fn join_free_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim takes no pointer and is safe to call at any time.
    unsafe {
        libc::malloc_trim(0);
    }
}

fn cpu_ms() -> f64 {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: clock_gettime writes one timespec we own.
    unsafe {
        libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut now);
    }
    now.tv_sec as f64 * 1000.0 + now.tv_nsec as f64 / 1_000_000.0
}

/// Builds `k` fresh inputs, then times `k` calls in process CPU time.
fn timed<I, O>(k: usize, make: impl Fn() -> I, solve: fn(I) -> O) -> f64 {
    let batch: Vec<I> = (0..k).map(|_| make()).collect();
    let started = cpu_ms();
    for input in batch {
        black_box(solve(black_box(input)));
    }
    (cpu_ms() - started) / k as f64
}

/// Python `repr` of a JSON-loaded value, for the `got` field.
pub fn repr(value: &Value) -> String {
    match value {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Number(number) if py::is_float(number) => py::float_repr(py::number_f64(number)),
        Value::Number(number) => number.to_string(),
        Value::String(text) => py::repr_str(text),
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(repr).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(items) => {
            let parts: Vec<String> = items
                .iter()
                .map(|(key, item)| format!("{}: {}", py::repr_str(key), repr(item)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

/// Python `text[:300]`.
fn clip(text: &str) -> String {
    text.chars().take(300).collect()
}

// ---------------------------------------------------------------------------
// Argument readers: the Python exception text when a test passes a wrong type.

fn arg(args: &[Value], index: usize) -> Result<&Value, String> {
    args.get(index)
        .ok_or_else(|| "TypeError: missing a required positional argument".to_owned())
}

fn int(value: &Value) -> Result<i64, String> {
    value
        .as_i64()
        .ok_or_else(|| format!("TypeError: expected an int, got {}", repr(value)))
}

fn ints(value: &Value) -> Result<Vec<i64>, String> {
    list(value)?.iter().map(int).collect()
}

fn text(value: &Value) -> Result<String, String> {
    value
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("TypeError: expected a str, got {}", repr(value)))
}

fn texts(value: &Value) -> Result<Vec<String>, String> {
    list(value)?.iter().map(text).collect()
}

fn list(value: &Value) -> Result<&Vec<Value>, String> {
    value
        .as_array()
        .ok_or_else(|| format!("TypeError: expected a list, got {}", repr(value)))
}

fn board(value: &Value) -> Result<Vec<Vec<String>>, String> {
    list(value)?.iter().map(texts).collect()
}

// ---------------------------------------------------------------------------
// 001 to 009: arrays and hashing.

fn contains_duplicate(nums: Vec<i64>) -> bool {
    let mut seen = HashSet::with_capacity(nums.len());
    nums.into_iter().any(|x| !seen.insert(x))
}

/// The wrong-class control: compares every pair, O(n^2).
fn contains_duplicate_pairs(nums: Vec<i64>) -> bool {
    for (i, a) in nums.iter().enumerate() {
        for b in &nums[i + 1..] {
            if black_box(*a) == black_box(*b) {
                return true;
            }
        }
    }
    false
}

fn anagram_input(n: i64) -> (String, String) {
    let s: String = (0..n).map(|i| char::from(b'a' + (i % 26) as u8)).collect();
    let t: String = s.chars().rev().collect();
    (s, t)
}

fn is_anagram((s, t): (String, String)) -> bool {
    if s.chars().count() != t.chars().count() {
        return false;
    }
    let mut counts: HashMap<char, i64> = HashMap::new();
    for c in s.chars() {
        *counts.entry(c).or_insert(0) += 1;
    }
    for c in t.chars() {
        match counts.get_mut(&c) {
            Some(count) if *count > 0 => *count -= 1,
            _ => return false,
        }
    }
    true
}

fn two_sum((nums, target): (Vec<i64>, i64)) -> Result<Vec<i64>, String> {
    let mut seen: HashMap<i64, i64> = HashMap::with_capacity(nums.len());
    for (i, x) in nums.into_iter().enumerate() {
        let want = target
            .checked_sub(x)
            .ok_or("OverflowError: int too large")?;
        if let Some(&j) = seen.get(&want) {
            return Ok(vec![j, i as i64]);
        }
        seen.insert(x, i as i64);
    }
    Ok(Vec::new())
}

fn group_input(n: i64) -> Vec<String> {
    (0..n)
        .map(|i| {
            (0..5)
                .map(|k| char::from(b'a' + ((i + k) % 26) as u8))
                .collect()
        })
        .collect()
}

fn group_anagrams(strs: Vec<String>) -> Vec<Vec<String>> {
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut groups: Vec<Vec<String>> = Vec::new();
    for word in strs {
        let mut key: Vec<char> = word.chars().collect();
        key.sort_unstable();
        let key: String = key.into_iter().collect();
        let slot = *index.entry(key).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[slot].push(word);
    }
    groups
}

fn frequency_input(n: i64) -> (Vec<i64>, i64) {
    let background = (0..n - 10).map(|i| i % (n / 10));
    (background.chain(0..5).chain(0..5).collect(), 5)
}

fn top_k_frequent((nums, k): (Vec<i64>, i64)) -> Vec<i64> {
    // Counter keeps first-seen order; so does this count.
    let mut order: Vec<i64> = Vec::new();
    let mut counts: HashMap<i64, usize> = HashMap::new();
    for x in &nums {
        let count = counts.entry(*x).or_insert(0);
        if *count == 0 {
            order.push(*x);
        }
        *count += 1;
    }
    let mut buckets: Vec<Vec<i64>> = vec![Vec::new(); nums.len() + 1];
    for value in order {
        buckets[counts[&value]].push(value);
    }
    let mut out = Vec::new();
    for bucket in buckets.iter().skip(1).rev() {
        for value in bucket {
            out.push(*value);
            if out.len() as i64 == k {
                return out;
            }
        }
    }
    out
}

fn round_trip(strs: Vec<String>) -> Result<Vec<String>, String> {
    let mut encoded = String::new();
    for word in &strs {
        encoded.push_str(&word.len().to_string());
        encoded.push('#');
        encoded.push_str(word);
    }
    let bytes = encoded.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let hash = bytes[i..]
            .iter()
            .position(|&b| b == b'#')
            .ok_or("ValueError: substring not found")?
            + i;
        let len: usize = encoded[i..hash]
            .parse()
            .map_err(|_| "ValueError: invalid literal for int()")?;
        out.push(encoded[hash + 1..hash + 1 + len].to_owned());
        i = hash + 1 + len;
    }
    Ok(out)
}

fn product_except_self(nums: Vec<i64>) -> Result<Vec<i64>, String> {
    let overflow = || "OverflowError: int too large".to_owned();
    let mut out = vec![1_i64; nums.len()];
    let mut left = 1_i64;
    for (slot, x) in out.iter_mut().zip(&nums) {
        *slot = left;
        left = left.checked_mul(*x).ok_or_else(overflow)?;
    }
    let mut right = 1_i64;
    for (slot, x) in out.iter_mut().zip(&nums).rev() {
        *slot = slot.checked_mul(right).ok_or_else(overflow)?;
        right = right.checked_mul(*x).ok_or_else(overflow)?;
    }
    Ok(out)
}

fn is_valid_sudoku(board: &[Vec<String>]) -> Result<bool, String> {
    let mut rows: Vec<HashSet<&str>> = vec![HashSet::new(); 9];
    let mut cols: Vec<HashSet<&str>> = vec![HashSet::new(); 9];
    let mut boxes: Vec<HashSet<&str>> = vec![HashSet::new(); 9];
    for (r, seen_in_row) in rows.iter_mut().enumerate() {
        for (c, seen_in_col) in cols.iter_mut().enumerate() {
            let d = board
                .get(r)
                .and_then(|row| row.get(c))
                .ok_or("IndexError: list index out of range")?;
            if d == "." {
                continue;
            }
            let b = (r / 3) * 3 + c / 3;
            if !seen_in_row.insert(d) || !seen_in_col.insert(d) || !boxes[b].insert(d) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn longest_consecutive(nums: Vec<i64>) -> i64 {
    let set: HashSet<i64> = nums.into_iter().collect();
    let mut best = 0;
    for &x in &set {
        if !set.contains(&(x - 1)) {
            let mut y = x;
            while set.contains(&(y + 1)) {
                y += 1;
            }
            best = best.max(y - x + 1);
        }
    }
    best
}
