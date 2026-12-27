//! Keep the Python model guard active in the hosted recorder (#1382).
mod common;
use std::path::Path;

/// The string literals in `text` that are Python flags, alone or joined, with
/// `I`, `E` or `S` among them.
fn past_guard_flags(text: &str) -> usize {
    text.split("\"-")
        .skip(1)
        .filter_map(|rest| rest.split_once('"'))
        .filter(|(flag, _)| {
            flag.chars().all(|c| "bBdEiIOPqsSuvx".contains(c)) && flag.contains(['I', 'E', 'S'])
        })
        .count()
}

/// `-I` and `-E` drop `PYTHONPATH`, and `-S` skips `sitecustomize`: each
/// turns the guard off without a word. The isolated parser probe in
/// `common/cli_reference.rs` builds its own environment and only parses
/// arguments or renders help.
#[test]
fn no_test_starts_python_past_the_guard() {
    fn visit(root: &Path, dir: &Path, seen: &mut usize) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            if path.is_dir() {
                visit(root, &path, seen);
            } else if name.ends_with(".rs") && name != "model_guard.rs" {
                let text = std::fs::read_to_string(&path).unwrap();
                let found = past_guard_flags(&text);
                let relative = path.strip_prefix(root).unwrap();
                let allowed = usize::from(relative == Path::new("common/cli_reference.rs"));
                assert_eq!(found, allowed, "{name}: use -P and -s, not -I, -E or -S");
                *seen += 1;
            }
        }
    }
    for flag in ["-I", "-IB", "-Es", "-sS", "-BI"] {
        assert_eq!(past_guard_flags(&format!("arg(\"{flag}\")")), 1, "{flag}");
    }
    for flag in ["-P", "-B", "--json", "-I x"] {
        assert_eq!(past_guard_flags(&format!("arg(\"{flag}\")")), 0, "{flag}");
    }
    let mut seen = 0;
    let root = common::repo().join("crates/cbcli/tests");
    visit(&root, &root, &mut seen);
    assert!(seen > 50, "{seen}");
}
