//! The YAML reader for saved files against the pinned PyYAML. The recorder
//! asks both loaders about each made-up text. `store.read_yaml` uses
//! `CSafeLoader`, and a plugin's team file uses the pure `SafeLoader`.
//! Normal runs replay the recorded answers without Python (#2381).
mod common;
#[path = "common/oracle.rs"]
#[allow(dead_code)]
mod oracle;

use careerbrew_vault::canon::Canon;
use careerbrew_vault::pyyaml_read::{read, NoValue};
use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Stdio};

const PROBE: &str = r#"
import datetime, json, struct, sys, yaml

class Other(Exception):
    pass

def canon(v, seen=()):
    if v is None:
        return {"t": "null"}
    if isinstance(v, bool):
        return {"t": "bool", "v": v}
    if isinstance(v, int):
        return {"t": "int", "v": str(v)}
    if isinstance(v, float):
        return {"t": "float", "v": struct.pack(">d", v).hex()}
    if isinstance(v, str):
        if any("\ud800" <= c <= "\udfff" for c in v):
            raise Other("surrogate")
        return {"t": "str", "v": v}
    if isinstance(v, datetime.datetime):
        return {"t": "datetime", "v": v.isoformat()}
    if isinstance(v, datetime.date):
        return {"t": "date", "v": v.isoformat()}
    if id(v) in seen:
        raise Other("recursive")
    seen = seen + (id(v),)
    if isinstance(v, list):
        return {"t": "list", "v": [canon(x, seen) for x in v]}
    if isinstance(v, dict):
        return {"t": "map", "v": [[canon(k, seen), canon(x, seen)] for k, x in v.items()]}
    raise Other(type(v).__name__)

def answer(text, loader):
    try:
        return {"value": canon(yaml.load(text, Loader=loader))}
    except Other as e:
        return {"other": str(e)}
    except Exception as e:
        return {"error": type(e).__name__}

texts = json.load(sys.stdin)
json.dump([{"pure": answer(t, yaml.SafeLoader), "c": answer(t, yaml.CSafeLoader)} for t in texts], sys.stdout)
"#;

/// Made-up texts, each with a name that says which form it holds.
const CASES: &[(&str, &str)] = &[
    // Merge keys.
    (
        "merge one map",
        "d: &d {a: 1, b: 2}\nx:\n  <<: *d\n  c: 3\n",
    ),
    (
        "merge is overridden",
        "d: &d {a: 1, b: 2}\nx:\n  a: 9\n  <<: *d\n",
    ),
    (
        "merge list",
        "a: &a {k: 1}\nb: &b {k: 2, j: 3}\nx:\n  <<: [*a, *b]\n",
    ),
    (
        "two merge lines",
        "a: &a {k: 1, i: 1}\nb: &b {k: 2, j: 3}\nx:\n  <<: *a\n  <<: *b\n",
    ),
    ("merge inline map", "x:\n  <<: {a: 1}\n  b: 2\n"),
    ("merge at the root", "<<: {a: 1}\nb: 2\n"),
    (
        "merge of a merged map",
        "a: &a {k: 1}\nb: &b\n  <<: *a\n  j: 2\nc:\n  <<: *b\n",
    ),
    (
        "merge in a list item",
        "d: &d {a: 1}\nx:\n- <<: *d\n  b: 2\n",
    ),
    ("quoted merge key", "x:\n  '<<': 1\n"),
    ("merge of a scalar", "x:\n  <<: 1\n"),
    ("merge list with a scalar", "x:\n  <<: [1]\n"),
    ("merge sign as a value", "a: <<\n"),
    ("merge sign as an item", "- <<\n"),
    // Explicit tags.
    ("str tag on a number", "a: !!str 5\n"),
    ("int tag", "a: !!int 5\n"),
    ("int tag on quoted text", "a: !!int '0x1A'\n"),
    ("int tag on a word", "a: !!int five\n"),
    ("float tag on an int", "a: !!float 1\n"),
    ("bool tag", "a: !!bool 'Yes'\n"),
    ("bool tag on a word", "a: !!bool maybe\n"),
    ("null tag", "a: !!null anything\n"),
    ("timestamp tag", "a: !!timestamp '2026-01-02'\n"),
    ("timestamp tag on a word", "a: !!timestamp soon\n"),
    ("map tag", "a: !!map {b: 1}\n"),
    ("seq tag", "a: !!seq [1]\n"),
    ("seq tag on a map", "a: !!seq {b: 1}\n"),
    ("str tag on a list", "a: !!str [1]\n"),
    ("set tag", "a: !!set {b: null}\n"),
    ("binary tag", "a: !!binary aGk=\n"),
    ("omap tag", "a: !!omap [{b: 1}]\n"),
    ("local tag", "a: !mine 5\n"),
    ("python tag", "a: !!python/tuple [1]\n"),
    ("bare tag", "a: ! 5\n"),
    ("long tag", "a: !<tag:yaml.org,2002:int> 5\n"),
    (
        "tag directive",
        "%TAG !y! tag:yaml.org,2002:\n---\na: !y!int 5\n",
    ),
    // Keys.
    ("null key", "null: 1\nb: 2\n"),
    ("tilde key in a value", "a:\n  ~: 1\n"),
    ("empty key", "a:\n  : 1\n"),
    ("number keys", "1: a\n2.5: b\n"),
    ("bool and date keys", "yes: a\n2026-01-02: b\n"),
    ("list key", "? [1, 2]\n: a\n"),
    ("map key in a value", "a:\n  ? {b: 1}\n  : c\n"),
    ("block key", "? a\n: b\n"),
    ("repeated key", "a: 1\nb: 2\na: 3\n"),
    ("one and true keys", "1: a\ntrue: b\n"),
    ("one and one point zero", "1: a\n1.0: b\n"),
    ("two nan keys", ".nan: a\n.nan: b\n"),
    // Anchors.
    ("scalar anchor", "a: &x 5\nb: *x\n"),
    ("list anchor", "a: &x [1, 2]\nb: *x\n"),
    ("map anchor twice used", "a: &x {k: v}\nb: *x\nc: *x\n"),
    ("anchor not defined", "a: *x\n"),
    ("anchor defined twice", "a: &x 1\nb: &x 2\nc: *x\n"),
    ("anchor inside itself", "a: &x [*x]\n"),
    ("anchor on nothing", "a: &x\nb: *x\n"),
    ("anchored key", "&k a: 1\nb: *k\n"),
    ("anchor on the root", "&r\na: 1\n"),
    // Documents.
    ("empty text", ""),
    ("only a comment", "# nothing here\n"),
    ("only a start mark", "---\n"),
    ("two documents", "a: 1\n---\nb: 2\n"),
    ("end mark", "a: 1\n...\n"),
    ("yaml directive", "%YAML 1.1\n---\na: 1\n"),
    ("newer yaml directive", "%YAML 1.2\n---\na: yes\n"),
    // Plain scalars.
    ("bool words", "[yes, No, ON, off, y, n]\n"),
    ("int forms", "[0x1A, 010, 0b11, 1_000, -0, +12, 0o7, 08]\n"),
    ("base sixty", "[1:30, 190:20:30.15, 1:99]\n"),
    ("float forms", "[1.5, 1e5, 1.0e+5, .5, -.inf, .nan, 1.]\n"),
    ("null forms", "[~, null, Null, NULL, nil]\n"),
    ("dates", "[2026-01-02, 2026-1-2, '2026-01-02']\n"),
    (
        "date times",
        "a: 2026-01-02 03:04:05\nb: 2026-01-02T03:04:05.5+02:00\nc: 2026-01-02t03:04:05Z\n",
    ),
    ("month out of range", "a: 2026-13-01\n"),
    ("second sixty", "a: 2026-01-02 03:04:60\n"),
    ("value sign", "a: =\n"),
    // Layout and syntax.
    ("tab indentation", "a:\n\tb: 1\n"),
    ("tab after a colon", "a:\tb\n"),
    ("tab after a value", "a: 1\t\nb: 2\n"),
    ("tab only line", "a:\n\t\n- 1\n"),
    ("tab after a dash", "-\ta\n"),
    ("tab in a block scalar", "a: |\n  x\ty\n"),
    ("unclosed quote", "a: 'b\n"),
    ("unclosed bracket", "a: [1, 2\n"),
    ("two colons", "a: b: c\n"),
    ("bad indentation", "a:\n  b: 1\n c: 2\n"),
    ("control character", "a: b\u{7}\n"),
    ("delete character", "a: b\u{7f}\n"),
    ("byte order mark", "\u{feff}a: 1\n"),
    ("inner byte order mark", "a: 1\n\u{feff}b: 2\n"),
    ("windows line ends", "a: 1\r\nb: |\r\n  c\r\n"),
    ("bare carriage return", "a: 1\rb: 2\r"),
    ("next line character", "a: 1\u{85}b: 2\n"),
    ("line separator", "a: 1\u{2028}b: 2\n"),
    (
        "block scalars",
        "a: |\n  x\n  y\nb: >-\n  x\n  y\nc: |+\n  z\n\n",
    ),
    ("folded plain text", "a: one\n  two\n\n  three\n"),
    ("flow without a space", "{a:1, b: [x,y]}\n"),
    ("quoted key in flow", "{\"a\":1}\n"),
    ("nested dashes", "- - a\n  - b\n"),
    ("colon inside a word", "a: key:value\n"),
    ("reserved at sign", "a: @b\n"),
    ("reserved backtick", "a: `b\n"),
    ("surrogate escape", "a: \"\\ud800\"\n"),
    ("escapes", "a: \"\\x41\\u00e9\\t\\N\\_\\L\"\n"),
    ("unknown escape", "a: \"\\q\"\n"),
    ("comment without a space", "a: 'b'#c\n"),
    ("question mark in flow", "{? a: b}\n"),
    ("trailing comma", "[a, b,]\n"),
    ("pair in a flow list", "[a: 1, b]\n"),
    (
        "very deep list",
        "[[[[[[[[[[[[[[[[[[[[1]]]]]]]]]]]]]]]]]]]]\n",
    ),
    (
        "low closing bracket",
        "team:\n  days: [\n    mon,\n    tue\n  ]\n",
    ),
    ("low closing brace", "team: {\n  minutes: 5\n}\n"),
    (
        "two low closing brackets",
        "a:\n  b: [[\n    1\n  ]\n  ]\nc: [\n  2\n]\n",
    ),
    ("flow items at the margin", "a: [\nb,\nc]\n"),
    ("closing bracket alone", "]\n"),
    ("tab inside quotes", "a: \"x\ty\"\n"),
    ("tab before a comment", "a: 1\t# note\n"),
    // Tabs next to a `-`, `?` or `:` marker (review of #2296).
    ("tab dash behind a question mark", "? - \ta\n: 1\n"),
    ("tab dash behind a colon", "? a\n: -\ta\n"),
    ("tab after a nested dash", "- - \ta\n"),
    ("tab after a dash and a space", "- \ta\n"),
    ("tab after a question mark", "?\ta\n: 1\n"),
    ("tab after a dash in a map", "a:\n- \tb\n"),
    ("tab before a dash", "a:\n- b\n\t- c\n"),
    ("tab between flow items", "a: [1,\t2]\n"),
    ("tab in plain text", "a: b\tc\n"),
    ("tab before a quoted value", "a: \t'b'\n"),
    ("tab in a comment", "a: 1 #\tnote\n"),
    ("tab after a block header", "a: |\t\n  b\n"),
    ("tab alone before a value", "\ta: 1\n"),
    // Forms the settings rewrite check accepts or refuses.
    ("tab first in block text", "a: |\n  \tx\n"),
    ("tab line in block text", "note: |\n  a\n  \t\n  b\n"),
    ("tab line opens block text", "note: |\n  \t\n  x\n"),
    ("tab line alone in block text", "a: |\n  \t\nb: 1\n"),
    (
        "tab line in numbered block text",
        "a: |2\n    x\n  \t\nb: 1\n",
    ),
    ("tab line in double quotes", "note: \"a\n\t\nb\"\n"),
    ("trailing tab in folded text", "a: >\n  b\t\n  c\n"),
    // Review of #2381: markers inside brackets, quoted text with less indent,
    // anchor names, directives and a comment against a block header.
    ("question mark against a flow item", "[?a]\n"),
    ("question mark against a flow key", "{?a: 1}\n"),
    ("colon against a flow item", "[:a]\n"),
    ("colon against a flow value", "{a: :b}\n"),
    ("question mark inside flow text", "[a?b]\n"),
    ("flow item with no key", "[: a]\n"),
    ("flow entry with no key", "{: a}\n"),
    (
        "quoted text with less indent",
        "team-a:\n  note: \"x\ny\"\n",
    ),
    ("dot in an anchor name", "a: &x.y 1\n"),
    ("colon in an anchor name", "a: &x: 1\n"),
    ("major version two", "%YAML 2.0\n---\na: 1\n"),
    ("comment against a block header", "a: |#c\n  b\n"),
    ("two unknown directives", "%FOO\n%BAR\n---\na: 1\n"),
    // Third review of #2381.
    ("bar against a flow item", "[|a]\n"),
    ("greater against a flow value", "{a: >b}\n"),
    ("greater alone in a list", "[>]\n"),
    ("bracket against an anchor", "a: &x[1]\n"),
    ("brace against an anchor", "a: &x{b: 1}\n"),
    ("tag against a closing bracket", "[!!str]\n"),
    ("null tag against a closing bracket", "[!!null]\n"),
    ("tag against a comma", "[!!str, a]\n"),
    ("tag alone", "a: !\n"),
    ("flow question mark with no key", "[? ]\n"),
    ("flow keys with no text", "[ ? a : b , ? : c ]\n"),
    ("comment against a numbered header", "a: |2#c\n  b\n"),
    ("comment against a full header", "a: >1-#c\n b\n"),
    // Found by the machine search.
    ("block text with no final line break", "a: |\n  b"),
    ("flow tag at the end of the text", "[!!str,"),
    ("flow question mark before a bracket", "[?  ]]\n"),
];

fn ask_python(texts: &[&str]) -> Value {
    let mut child = Command::new(common::repo().join(".venv/bin/python"))
        .args(["-P", "-s", "-c", PROBE])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(json!(texts).to_string().as_bytes())
        .unwrap();
    let done = child.wait_with_output().unwrap();
    assert!(done.status.success(), "the PyYAML probe failed");
    serde_json::from_slice(&done.stdout).unwrap()
}

/// Keep only one digest per public card. The tutor component test checks
/// the production loader against these same pinned Python answers.
#[test]
fn committed_deck_fields() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../knowledge/cards");
    let mut paths: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "yaml"))
        .collect();
    paths.sort();
    let files: Vec<_> = paths
        .iter()
        .map(|p| std::fs::read_to_string(p).unwrap())
        .collect();
    let inputs: Vec<_> = files
        .iter()
        .map(|s| careerbrew_day::sha256_hex(s))
        .collect();
    let digest = |mut card: Value| {
        card.sort_all_objects();
        careerbrew_day::sha256_hex(&card.to_string())
    };
    let want = oracle::answer("committed-deck", json!(inputs), || {
        let texts: Vec<_> = files.iter().map(String::as_str).collect();
        let answers = ask_python(&texts);
        let mut hashes = Vec::new();
        for answer in answers.as_array().unwrap() {
            assert_eq!(answer["pure"], answer["c"]);
            let value = Canon::from_json(&answer["c"]["value"]).unwrap();
            let text = careerbrew_vault::json_yaml::json_write(&value).unwrap();
            let data: Value = serde_json::from_str(&text).unwrap();
            hashes.extend(
                data["cards"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .cloned()
                    .map(digest),
            );
        }
        json!(hashes)
    });
    let mut got = Vec::new();
    for file in files {
        let data = careerbrew_setup::value::from_canon(&read(&file).unwrap());
        got.extend(
            data["cards"]
                .as_array()
                .unwrap()
                .iter()
                .cloned()
                .map(digest),
        );
    }
    assert!(got.len() > 100);
    assert_eq!(json!(got), want);
}

/// The recorded answers, one per case, in the order of `CASES`.
fn recorded() -> Vec<Value> {
    let texts: Vec<&str> = CASES.iter().map(|(_, text)| *text).collect();
    let answers = oracle::answer("pyyaml-table", json!(texts), || ask_python(&texts));
    answers.as_array().expect("a list of answers").clone()
}

/// Texts that both loaders read the same way and the reader still refuses.
/// A refusal is safe: the caller does not decide for PyYAML.
const REFUSED: &[&str] = &[
    "two nan keys",
    "bare carriage return",
    "next line character",
    "line separator",
    // Forms the parser reads differently.
    "question mark against a flow item",
    "question mark against a flow key",
    "colon against a flow item",
    "colon against a flow value",
    "flow item with no key",
    "flow entry with no key",
    "major version two",
    // A tab that is not quoted or block text.
    "tab indentation",
    "tab only line",
    "tab after a dash",
    "tab dash behind a question mark",
    "tab dash behind a colon",
    "tab after a nested dash",
    "tab after a dash and a space",
    "tab after a question mark",
    "tab after a dash in a map",
    "tab before a dash",
    "tab alone before a value",
    // Quoted or folded text with a line that starts or ends with a tab, which
    // line folding can drop.
    "tab line in double quotes",
    "trailing tab in folded text",
    // The port panics on some texts that end inside block text.
    "block text with no final line break",
];

/// Where the two loaders differ, or PyYAML gives a type with no native form,
/// only a refusal agrees. A refusal of anything else must be listed.
fn agrees(name: &str, got: &Result<Canon, NoValue>, answer: &Value) -> bool {
    if name == "unclosed bracket" && !matches!(got, Err(NoValue::Error)) {
        return false;
    }
    let refused = matches!(got, Err(NoValue::Refused(_)));
    let (pure, c) = (&answer["pure"], &answer["c"]);
    if pure != c || !pure["other"].is_null() {
        return refused && !REFUSED.contains(&name);
    }
    if REFUSED.contains(&name) {
        return refused;
    }
    // The sign of a NaN differs between processors.
    let nan = |value: &Value| {
        value
            .to_string()
            .replace("fff8000000000000", "7ff8000000000000")
    };
    match got {
        Ok(value) => pure["error"].is_null() && nan(&value.to_json()) == nan(&pure["value"]),
        Err(NoValue::Error) => !pure["error"].is_null(),
        // A refusal of a text that PyYAML rejects is safe.
        Err(NoValue::Refused(_)) => !pure["error"].is_null(),
    }
}

/// The parts the machine search of #2381 built every small text from. It tried
/// each text of up to 5 parts and 2,000,000 of 6 parts.
const PARTS: [&str; 23] = [
    "a", "1", "~", "\"x\"", "[", "]", "{", "}", ",", ":", ": ", "?", "-", "|", ">", "&x", "*x",
    "!", "!!str", "<<", "#", "\n", "  ",
];

/// A fixed sample of the search: the same 1,000 texts on every run.
fn sample() -> Vec<String> {
    let mut state = 2381_u64;
    let mut next = move |bound: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % bound
    };
    (0..1000)
        .map(|at| {
            let mut text: String = (0..2 + at % 5)
                .map(|_| PARTS[next(PARTS.len() as u64) as usize])
                .collect();
            // Half of them end as a file does.
            if at % 2 == 0 {
                text.push('\n');
            }
            text
        })
        .collect()
}

#[test]
fn the_reader_agrees_with_pyyaml_on_a_sample_of_small_texts() {
    let texts = sample();
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    let answers = oracle::answer("pyyaml-sample", json!(texts), || ask_python(&texts));
    let answers = answers.as_array().expect("a list of answers");
    assert_eq!(answers.len(), texts.len());
    let wrong: Vec<String> = texts
        .iter()
        .zip(answers)
        .filter_map(|(text, answer)| {
            let got = read(text);
            let (pure, c) = (&answer["pure"], &answer["c"]);
            let right = match &got {
                Ok(value) => {
                    let value = value.to_json();
                    pure["value"] == value && c["value"] == value
                }
                Err(NoValue::Error) => !pure["error"].is_null() && !c["error"].is_null(),
                Err(NoValue::Refused(_)) => true,
            };
            (!right).then(|| format!("{text:?}\n  reader {got:?}\n  PyYAML {answer}"))
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "{} differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn the_reader_agrees_with_pyyaml_on_each_text() {
    let answers = recorded();
    assert!(CASES.len() >= 60);
    assert_eq!(answers.len(), CASES.len());
    let wrong: Vec<String> = CASES
        .iter()
        .zip(&answers)
        .filter_map(|((name, text), answer)| {
            let got = read(text);
            (!agrees(name, &got, answer))
                .then(|| format!("{name}: {text:?}\n  reader {got:?}\n  PyYAML {answer}"))
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "{} differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}
