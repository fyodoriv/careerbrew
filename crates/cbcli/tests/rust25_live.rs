//! `rust-25` cases that start `git` or listen on a random port, so no
//! recording can hold them and they still compare with live Python (#2247).
mod common;
use common::{assert_same, observe, prepare_setup, strict, Home, Setup, Side};
use std::path::Path;

const NOW: &str = "2026-11-20T09:00:00";

const CORPORATE: (&str, &str) = ("machine.yaml", "role: corporate\n");

/// A profile that is not a map stops Python's `say`: the native side must
/// refuse, and the console script then gives Python's result.
const ODD_PROFILE: (&str, &str) = ("profile.yaml", "- one\n- two\n");

fn refuses(setup: &Setup, args: &[&str], label: &str) {
    let home = prepare_setup(setup);
    assert!(
        !assert_same(&home, args, false, label),
        "{label}: {args:?} served"
    );
}

/// A corporate machine: Python's role error, natively.
fn serves(setup: &Setup, args: &[&str], label: &str) {
    let home = prepare_setup(setup);
    assert!(
        assert_same(&home, args, true, label),
        "{label}: {args:?} handed over"
    );
    assert_eq!(observe(&home, args, &Side::Native).code, Some(2), "{label}");
}

/// A damaged record: one plain line, exit 2, and no output.
fn stops(setup: &Setup, args: &[&str], label: &str) {
    let home = prepare_setup(setup);
    let seen = observe(&home, args, &Side::Native);
    assert_eq!(seen.code, Some(2), "{label}: {args:?}");
    assert!(seen.stdout.is_empty(), "{label}: {args:?}");
}

/// Bets for `indie scan`: two whose folders do not exist and one whose
/// empty path is the current folder (`Path("")`).
const SCAN_BETS: (&str, &str) = (
    "indie/bets.yaml",
    "bets:\n  beta:\n    path: /nonexistent/beta\n    state: proposed\n  alpha:\n    path: /nonexistent/alpha\n    state: active\n  gamma:\n    path: ''\n    state: proposed\n",
);

/// Roots under the synthetic data folder (HOME is its sibling).
const SCAN_ROOTS: (&str, &str) = (
    "settings.yaml",
    "indie_roots: ' ~/../data/roots , ~/nothere,'\n",
);

/// Folders `found_repos` skips: a nested folder with no repo, a hidden
/// repo, a repo inside a `.noindex` group, and a linked worktree's child.
const SCAN_TREE: &[(&str, &str)] = &[
    SCAN_BETS,
    SCAN_ROOTS,
    ("roots/group/sub/notes.txt", "synthetic\n"),
    ("roots/.hidden/.git/HEAD", "ref: refs/heads/main\n"),
    (
        "roots/old.noindex/inner/.git/HEAD",
        "ref: refs/heads/main\n",
    ),
    ("roots/wt/.git", "gitdir: /nonexistent/wt\n"),
    ("roots/wt/child/.git/HEAD", "ref: refs/heads/main\n"),
];

/// A checkout under the data folder that both sides' `git` reads. The home
/// snapshot that each run restores holds it too.
/// Writes a file into the home and into the snapshot each run restores.
fn plant(home: &Home, rel: &str, text: &str) {
    let snap = home.home.parent().unwrap().with_file_name("snap");
    for root in [home.data.clone(), snap.join("data")] {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

fn git_repo(home: &Home, folder: &str, origin: Option<&str>) {
    let snap = home.home.parent().unwrap().with_file_name("snap");
    for root in [home.data.clone(), snap.join("data")] {
        let path = root.join(folder);
        std::fs::create_dir_all(&path).unwrap();
        let git = |args: &[&str]| {
            let done = std::process::Command::new("git")
                .arg("-C")
                .arg(&path)
                .args(args)
                .output()
                .unwrap();
            assert!(done.status.success(), "git {args:?}");
        };
        git(&["init", "-q"]);
        if let Some(origin) = origin {
            git(&["remote", "add", "origin", origin]);
        }
    }
}

#[test]
fn indie_run_picks_a_failing_pull_request_as_python_does() {
    strict(NOW);
    // Route key: "indie.run".
    let mut home = prepare_setup(&Setup {
        id: "run-red-pr",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: Etc/UTC\nrun_pages: false\nindie_roots: /nonexistent/roots\nindie_red_first: true\n",
            ),
            (
                "work/sources.yaml",
                "sources:\n- kind: github\n  user: me\n  token: env:SYNTHETIC_RED_TOKEN\n",
            ),
        ],
    });
    let pr = |number: u32, repo: &str, state: &str| {
        format!(
            r#"{{"number":{number},"state":"OPEN","viewerDidAuthor":true,"repository":{{"nameWithOwner":"{repo}"}},"commits":{{"nodes":[{{"commit":{{"statusCheckRollup":{{"state":"{state}"}}}}}}]}}}}"#
        )
    };
    let recorded = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(recorded.path().join("api.github.com")).unwrap();
    std::fs::write(
        recorded.path().join("api.github.com/graphql.json"),
        format!(
            r#"{{"data":{{"search":{{"nodes":[{},{},{}]}}}}}}"#,
            pr(3, "me/other", "FAILURE"),
            pr(4, "me/red", "SUCCESS"),
            pr(7, "Me/Red", "ERROR")
        ),
    )
    .unwrap();
    common::with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        recorded.path().to_str().unwrap(),
    );
    common::with_env(&mut home, "SYNTHETIC_RED_TOKEN", "synthetic");
    let mut bets = String::from("bets:\n");
    for (bet, origin) in [
        ("red", "git@github.com:me/red.git"),
        ("green", "https://github.com/me/green"),
        ("local", "/nonexistent/origin"),
    ] {
        let path = home.data.join("repos").join(bet);
        bets.push_str(&format!(
            "  {bet}:\n    path: {}\n    state: active\n",
            path.display()
        ));
        git_repo(&home, &format!("repos/{bet}"), Some(origin));
    }
    plant(&home, "indie/bets.yaml", &bets);
    assert_same(&home, &["indie", "run"], true, "indie.run red pull request");
    assert_same(
        &home,
        &["indie", "run", "--json"],
        true,
        "indie.run red pull request json",
    );
}

#[test]
fn indie_scan_matches_python() {
    strict(NOW);
    // Route key: "indie.scan".
    let empty = prepare_setup(&Setup {
        id: "scan-empty",
        cli: &[],
        files: &[],
    });
    assert_same(&empty, &["indie", "scan"], true, "indie.scan empty");
    let bets = prepare_setup(&Setup {
        id: "scan-bets",
        cli: &[],
        files: &[SCAN_BETS],
    });
    assert_same(&bets, &["indie", "scan"], true, "indie.scan default roots");
    assert_same(
        &bets,
        &["indie", "scan", "--json"],
        true,
        "indie.scan default roots json",
    );
    let tree = prepare_setup(&Setup {
        id: "scan-tree",
        cli: &[],
        files: SCAN_TREE,
    });
    assert_same(
        &tree,
        &["indie", "scan"],
        true,
        "indie.scan skipped folders",
    );
    assert_same(
        &tree,
        &["indie", "scan", "--json"],
        true,
        "indie.scan skipped folders json",
    );
    // Real checkouts: two new repos (one in a non-ASCII group, one a second
    // clone of the same origin, which is skipped) and one moved bet.
    let repos = prepare_setup(&Setup {
        id: "scan-repo",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "indie/bets.yaml",
                "bets:\n  alpha:\n    path: /nonexistent/alpha\n    state: active\n    hypothesis: a long synthetic sentence that PyYAML folds because it is far wider than eighty columns of text\n    success: 10.0\n",
            ),
            SCAN_ROOTS,
        ],
    });
    for (folder, origin) in [
        ("roots/alpha", Some("https://example.com/me/alpha.git")),
        (
            "roots/Проект/new-thing",
            Some("https://example.com/me/new.git"),
        ),
        ("roots/twin", Some("https://example.com/me/alpha.git")),
        ("roots/local_only", None),
    ] {
        git_repo(&repos, folder, origin);
    }
    let saved = |side: &Side| {
        let seen = observe(&repos, &["indie", "scan"], side);
        assert_eq!(seen.code, Some(0));
        let bets = std::fs::read_to_string(repos.data.join("indie/bets.yaml")).unwrap();
        (seen, bets)
    };
    let python = saved(&Side::Python);
    let native = saved(&Side::Native);
    assert_eq!(native, python, "indie.scan saves the found repos");
    assert!(native.0.stdout.contains("new: "));
    assert_same(
        &repos,
        &["indie", "scan", "--json"],
        true,
        "indie.scan repos json",
    );
    assert_same(&repos, &["indie", "run"], true, "indie.run with new repos");
    stops(
        &Setup {
            id: "scan-odd-roots",
            cli: &[],
            files: &[("settings.yaml", "indie_roots: 5\n")],
        },
        &["indie", "scan"],
        "indie.scan roots not text",
    );
    serves(
        &Setup {
            id: "scan-corporate",
            cli: &[],
            files: &[CORPORATE],
        },
        &["indie", "scan"],
        "indie.scan corporate",
    );
    refuses(
        &Setup {
            id: "scan-terms",
            cli: &[],
            files: &[SCAN_BETS, ODD_PROFILE],
        },
        &["indie", "scan"],
        "indie.scan redaction",
    );
}

// ---------- changes ----------

const PLAIN: (&str, &str) = (".plaintext", "");

/// A synthetic user ladder: a date, a float, non-ASCII text and an
/// `origin` key that the hash leaves out.
const LADDER: (&str, &str) = (
    "ladders/synthetic.yaml",
    "id: synthetic-ladder\nname: Synthetic ladder é\norigin: elsewhere\nsince: 2026-01-02\nlevels: [one, two]\ncompetencies:\n  - id: craft\n    name: Craft ✓\n    weight: 0.5\n    signals: {tags: [quality], keywords: [widget*]}\n    expect: {one: 1, two: 3}\n    descriptions: {two: Builds synthetic widgets}\n",
);

const BASELINE: &[&[&str]] = &[&["changes"]];

/// A source page to fetch goes through the proxy that `urllib` picks. The
/// stand-in proxy refuses the tunnel, so both sides leave each page out.
#[test]
fn changes_fetch_sends_its_pages_through_the_proxy_like_python() {
    use std::io::{BufRead, BufReader, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    strict(NOW);
    // `urllib` sends CONNECT to the proxy's host whatever its scheme says, so
    // a SOCKS scheme asks the same stand-in (#2274).
    for (id, scheme) in [
        ("changes-pages-proxy", "http"),
        ("changes-pages-proxy-socks", "socks5"),
    ] {
        let mut home = prepare_setup(&Setup {
            id,
            cli: BASELINE,
            files: &[
                PLAIN,
                (
                    "jobs/strategy.json",
                    r#"{"tiers": {"a": [{"company": "Stripe"}]}}"#,
                ),
            ],
        });
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let proxy = format!("{scheme}://{}", listener.local_addr().unwrap());
        common::with_env(&mut home, "https_proxy", &proxy);
        let tunnels = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&tunnels);
        // The thread ends with the test process.
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    continue;
                }
                if line.starts_with("CONNECT stripe.com:443 ") {
                    seen.fetch_add(1, Ordering::SeqCst);
                }
                while !line.trim().is_empty() {
                    line.clear();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                }
                let _ = stream.write_all(
                    b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
            }
        });
        let native = observe(&home, &["changes", "--fetch"], &Side::Native);
        assert_eq!(native.code, Some(0), "{native:?}");
        assert!(
            tunnels.load(Ordering::SeqCst) > 0,
            "no tunnel was asked for"
        );
        assert_same(
            &home,
            &["changes", "--fetch"],
            true,
            "changes proxied pages",
        );
    }
}

/// A file after a run: whether it is a link, whether it is sealed, its text.
fn state(home: &common::Home, rel: &str) -> (bool, bool, String) {
    let path = home.data.parent().unwrap().join(rel);
    let link = path.symlink_metadata().unwrap().is_symlink();
    let raw = std::fs::read(&path).unwrap();
    let key = std::fs::read_to_string(&home.key).ok();
    let sealed = raw.starts_with(careerbrew_vault::MAGIC) || raw.starts_with(b"gAAAAA");
    let plain = careerbrew_vault::open(key.as_deref().map(str::trim), &raw).unwrap();
    (link, sealed, String::from_utf8(plain).unwrap())
}

fn native(home: &Home, args: &[&str]) -> String {
    observe(home, args, &Side::Native).stdout
}

#[test]
fn indie_scan_skips_a_file_with_a_control_character() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "scan-icon-file",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    git_repo(&home, "apps/alpha", None);
    std::fs::write(home.data.join("apps/Icon\r"), "").unwrap();
    plant(
        &home,
        "settings.yaml",
        &format!(
            "timezone: Etc/UTC\nindie_roots: {}\n",
            home.data.join("apps").display()
        ),
    );
    let done = observe(&home, &["indie", "scan"], &Side::Native);
    assert_eq!(done.code, Some(0), "{done:?}");
    assert!(done.stdout.contains("alpha"), "{done:?}");
}

#[test]
fn indie_run_behind_a_proxy_still_prints_the_plan() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "run-red-pr-proxy",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: Etc/UTC\nrun_pages: false\nindie_roots: /nonexistent/roots\nindie_red_first: true\n",
            ),
            (
                "work/sources.yaml",
                "sources:\n- kind: github\n  user: me\n  token: env:SYNTHETIC_RED_TOKEN\n",
            ),
        ],
    });
    git_repo(&home, "repos/red", Some("https://github.com/me/red"));
    let bet = format!(
        "bets:\n  red:\n    path: {}\n    state: active\n",
        home.data.join("repos/red").display()
    );
    plant(&home, "indie/bets.yaml", &bet);
    common::with_env(&mut home, "SYNTHETIC_RED_TOKEN", "synthetic");
    // Nothing listens on port 1, so no request leaves the machine.
    common::with_env(&mut home, "HTTPS_PROXY", "http://127.0.0.1:1");
    let done = observe(&home, &["indie", "run"], &Side::Native);
    assert_eq!(done.code, Some(0), "{done:?}");
    assert!(done.stdout.contains("red"), "{done:?}");
    common::with_env(&mut home, "HTTPS_PROXY", "ftp://127.0.0.1:1");
    let noted = common::native_terminal(&home, &["indie", "run"]);
    assert_eq!(noted.code, Some(0), "{noted:?}");
    assert!(
        noted
            .stdout
            .contains("failing pull requests were not checked"),
        "{noted:?}"
    );
}
