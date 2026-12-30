//! Keep Linux's automatic port allocation away from fixed test endpoints.
use regex::Regex;
use std::{collections::BTreeSet, fs, path::Path, process::Command};

type Ports = BTreeSet<u16>;

fn listed(text: &str) -> Ports {
    let mut ports = Ports::new();
    for line in text.lines() {
        let (range, owner) = line.split_once('#').expect("name the test after #");
        assert!(!owner.trim().is_empty());
        let range = range.trim();
        let (first, last) = range.split_once('-').unwrap_or((range, range));
        let (first, last): (u16, u16) = (first.parse().unwrap(), last.parse().unwrap());
        assert!(first <= last);
        ports.extend(first..=last);
    }
    ports
}

fn endpoints(source: &str, number: &Regex) -> Ports {
    // Include table-driven listeners and the calendar test's recorded and
    // deliberately refused addresses. Ignore client-only URL fixtures.
    if !["::bind(", ".bind(", ".listen(", "--port"]
        .iter()
        .any(|marker| source.contains(marker))
    {
        return Ports::new();
    }
    source
        .lines()
        .map(str::trim_start)
        .filter(|line| !line.starts_with("//") && !line.starts_with('#'))
        .flat_map(|line| number.captures_iter(line))
        .map(|m| m[1].replace('_', "").parse::<u16>().unwrap())
        .filter(|port| (32768..=60999).contains(port))
        .collect()
}

fn port_pattern() -> Regex {
    // Host:port, tuple fields, listener arguments and port assignments.
    Regex::new(r"(?i)(?::|(?:^|[,(]|[^<>!]=|--port|port:)\s*)([3-5][0-9]_?[0-9]{3}|60_?[0-9]{3})\b")
        .unwrap()
}

fn differences(used: &Ports, reserved: &Ports) -> (Ports, Ports) {
    (used - reserved, reserved - used)
}

#[test]
fn catches_an_unlisted_listener_and_a_stale_reservation() {
    let used = endpoints(
        r#"TcpListener::bind(("127.0.0.1", 32_768));
        server.listen(60999);
        server.listen(61000);"#,
        &port_pattern(),
    );
    let reserved = listed("32768-32769 # sample");
    assert_eq!(
        differences(&used, &reserved),
        (Ports::from([60999]), Ports::from([32769]))
    );
}

#[test]
fn every_fixed_test_port_is_reserved_and_used() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let files = Command::new("git")
        .current_dir(root)
        .args([
            "ls-files",
            "--",
            "crates",
            "xtask",
            "tests/e2e",
            "web/e2e",
            "e2e",
        ])
        .output()
        .unwrap();
    assert!(files.status.success());
    let number = port_pattern();
    let mut used = Ports::new();
    for path in String::from_utf8(files.stdout).unwrap().lines() {
        if path != "xtask/tests/fixed_ports.rs"
            && [".rs", ".ts", ".js", ".sh"]
                .iter()
                .any(|ext| path.ends_with(ext))
        {
            used.extend(endpoints(
                &fs::read_to_string(root.join(path)).unwrap(),
                &number,
            ));
        }
    }
    let reserved = listed(include_str!("../../.github/test-ports.txt"));
    let (missing, stale) = differences(&used, &reserved);
    assert!(
        missing.is_empty() && stale.is_empty(),
        "update .github/test-ports.txt: missing {missing:?}, unused {stale:?}"
    );
}
