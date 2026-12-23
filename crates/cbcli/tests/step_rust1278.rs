//! Six commands that went to Python in a home `careerbrew init` wrote
//! (#1278): `import notion`, `ladder import`, `peer import`, `backup create`,
//! `backup restore` and `pair join`. Each case compares the native binary
//! with a recorded Python answer.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::{strict, Home, Setup, Side};
use serde_json::{json, Value};
use std::io::Seek;
use std::os::unix::fs::PermissionsExt;
use std::{
    fs,
    path::{Path, PathBuf},
};

const NOW: &str = "2026-11-20T09:00:00+00:00";
const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

/// An `init` home with `files` in its `HOME`.
fn init_home(id: &'static str, files: &[(&str, &[u8])]) -> Home {
    let h = oracle::prepare_setup(&Setup {
        id,
        cli: &[&["init"]],
        files: &[],
    });
    for (name, bytes) in files {
        let path = h._dir.path().join("snap/home").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    h
}

fn at(h: &Home, name: &str) -> String {
    h.home.join(name).display().to_string()
}

fn with_terms(h: &Home) {
    let terms = "manifest\nladder\nlesson\nbackup\npaired\npairing\n";
    let path = h._dir.path().join("snap/data/sensitive-terms.txt");
    fs::write(path, terms).unwrap();
}

#[test]
fn an_init_home_gets_pythons_answers() {
    strict(NOW);
    let files: &[(&str, &[u8])] = &[
        ("scalar.yaml", b"synthetic\n"),
        ("list.yaml", b"- one\n"),
        ("empty.yaml", b""),
        (
            "no-levels.yaml",
            b"id: synthetic\nlevels: []\ncompetencies: [x]\n",
        ),
        ("odd.cbk", b"synthetic\n"),
        ("short.cbk", b""),
        ("marks.cbk", b"not!"),
        ("folder/file", b""),
        ("bundle/pages.json", b"[]"),
    ];
    for terms in [false, true] {
        let h = init_home("six-init", files);
        if terms {
            with_terms(&h);
        }
        let same = |args: &[&str]| {
            oracle::assert_same(&h, args, true, "six in an init home");
        };
        same(&["import", "notion"]);
        same(&["import", "notion", "--check"]);
        same(&["import", "notion", "--dir", &at(&h, "bundle")]);
        for name in [
            "scalar.yaml",
            "list.yaml",
            "empty.yaml",
            "no-levels.yaml",
            "missing.yaml",
        ] {
            same(&["ladder", "import", &at(&h, name)]);
        }
        let inside = h.data.join("profile.yaml").display().to_string();
        for file in [at(&h, "missing.txt"), at(&h, "folder"), inside] {
            same(&["peer", "import", "--file", &file]);
        }
        for name in ["odd.cbk", "short.cbk", "marks.cbk"] {
            same(&["backup", "restore", &at(&h, name), &at(&h, "restored")]);
        }
        same(&["pair", "join"]);
    }
}

/// `side` run from the home folder with `input` on stdin.
fn piped(h: &Home, args: &[&str], side: &Side, input: &[u8]) -> Value {
    common::restore(h);
    let stdin = h._dir.path().join("stdin");
    fs::write(&stdin, input).unwrap();
    let seen = common::observe_configured(h, args, side, |cmd| {
        cmd.current_dir(&h.home)
            .stdin(fs::File::open(&stdin).unwrap());
    });
    assert!(!seen.stdout.contains(KEY), "the key was printed");
    oracle::result(&seen)
}

fn pair_key(h: &Home) -> PathBuf {
    h.home.join(".config/careerbrew/pair.key")
}

/// The digest of the written key, so no record holds a key.
fn written(h: &Home) -> Value {
    fs::read(pair_key(h))
        .ok()
        .map(|raw| careerbrew_day::sha256_hex(&String::from_utf8_lossy(&raw)))
        .into()
}

#[test]
fn pair_join_answers_every_stdin_line() {
    strict(NOW);
    let body = KEY.trim_end_matches('=');
    let lines: &[(&str, Vec<u8>)] = &[
        ("key", format!("{KEY}\n").into()),
        ("no newline", KEY.into()),
        ("spaces", format!("  {KEY} \t\r\n").into()),
        ("first line", format!("{KEY}\rmore\n").into()),
        ("junk inside", format!("!{body} =\n").into()),
        ("text after padding", format!("{KEY}AAAA\n").into()),
        ("plus and slash", format!("{}+/=\n", &body[2..]).into()),
        ("trailing bits", format!("{}9=\n", &body[1..]).into()),
        ("no padding", format!("{body}\n").into()),
        ("one more", format!("{body}AA==\n").into()),
        ("short", b"short\n".to_vec()),
        ("blank", b"\n".to_vec()),
        ("nothing", Vec::new()),
    ];
    let args = ["pair", "join"];
    let h = init_home("six-pair", &[]);
    for (label, input) in lines {
        let want = oracle::answer(label, json!([NOW, label, input]), || {
            let result = piped(&h, &args, &Side::Python, input);
            json!([result, written(&h)])
        });
        let result = piped(&h, &args, &Side::Native, input);
        assert_eq!(json!([result, written(&h)]), want, "{label}");
    }
    // A terms file Python reads another way: refused with the key unread.
    let odd = init_home("six-pair-odd", &[]);
    let profile = odd._dir.path().join("snap/data/profile.yaml");
    fs::write(profile, "- one\n- two\n").unwrap();
    common::restore(&odd);
    common::assert_refused(&odd, &args, "an odd profile");
    assert!(!pair_key(&odd).exists());
}

/// Text that is not UTF-8. The C locale lets the line read, so the key is not
/// valid. Another UTF-8 locale fails the read itself.
#[test]
fn pair_join_reads_bytes_that_are_not_utf_8_as_python_does() {
    strict(NOW);
    let bytes: &[(&str, Vec<u8>)] = &[
        ("start byte", b"\xff\xfe\n".to_vec()),
        ("continuation", b"ab\xe2(\n".to_vec()),
        ("cut at the end", b"ab\xe2\x82".to_vec()),
        ("after the line", [KEY.as_bytes(), b"\n\xff\n"].concat()),
    ];
    let args = ["pair", "join"];
    for (locale, name) in [("C", "six-bytes-c"), ("en_US.UTF-8", "six-bytes-utf")] {
        let mut h = init_home(name, &[]);
        common::with_env(&mut h, "LANG", locale);
        for (label, input) in bytes {
            let key = format!("{locale} {label}");
            let want = oracle::answer(&key, json!([NOW, locale, label, input]), || {
                let result = piped(&h, &args, &Side::Python, input);
                json!([result, written(&h)])
            });
            let result = piped(&h, &args, &Side::Native, input);
            assert_eq!(json!([result, written(&h)]), want, "{key}");
        }
    }
    // An encoding the port does not know: refused with stdin unread.
    let mut h = init_home("six-bytes-other", &[]);
    common::with_env(&mut h, "PYTHONIOENCODING", "latin-1");
    assert_refused_unread(&h, 64, "another encoding");
}

/// `pair join` refuses, leaves stdin where it was and writes no key.
fn assert_refused_unread(h: &Home, code: i32, label: &str) {
    let stdin = h._dir.path().join("stdin");
    fs::write(&stdin, format!("{KEY}\n")).unwrap();
    let mut file = fs::File::open(&stdin).unwrap();
    let shared = file.try_clone().unwrap();
    let before = fs::read(pair_key(h)).ok();
    let seen = common::observe_configured(h, &["pair", "join"], &Side::Native, |cmd| {
        cmd.stdin(shared);
    });
    assert_eq!(seen.code, Some(code), "{label}");
    if code == 64 {
        assert!(seen.stdout.is_empty(), "{label}");
        assert!(seen.events.is_empty(), "{label}");
    } else {
        assert!(
            seen.stdout.contains("[Errno 13] Permission denied:"),
            "{label}"
        );
        assert!(seen
            .events
            .iter()
            .any(|event| event.contains("permissionerror")));
        if common::repo().join(".venv/bin/python").is_file() {
            let want = common::observe_current(h, &["pair", "join", KEY], &Side::Python);
            assert_eq!(seen.code, want.code, "{label}");
            assert_eq!(seen.stdout, want.stdout, "{label}");
            assert_eq!(seen.files, want.files, "{label}");
        }
    }
    assert_eq!(
        file.stream_position().unwrap(),
        0,
        "{label}: stdin was read"
    );
    assert_eq!(fs::read(pair_key(h)).ok(), before, "{label}");
}

fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn pair_join_writes_a_key_only_the_owner_reads() {
    strict(NOW);
    let h = init_home("six-mode", &[]);
    let mode = || fs::metadata(pair_key(&h)).unwrap().permissions().mode() & 0o777;
    let join = |side: &Side| {
        common::observe_current(&h, &["pair", "join", KEY], side);
        (mode(), fs::read_to_string(pair_key(&h)).unwrap())
    };
    common::restore(&h);
    assert_eq!(join(&Side::Native), (0o600, KEY.to_owned()), "a new file");
    // An older, longer key that others could read.
    fs::write(
        pair_key(&h),
        "an older key that is longer than the new one here",
    )
    .unwrap();
    set_mode(&pair_key(&h), 0o644);
    assert_eq!(
        join(&Side::Native),
        (0o600, KEY.to_owned()),
        "an older file"
    );

    // A file or a folder this user cannot write: Python prints the error.
    common::restore(&h);
    let folder = pair_key(&h).parent().unwrap().to_path_buf();
    fs::create_dir_all(&folder).unwrap();
    fs::write(pair_key(&h), "older").unwrap();
    set_mode(&pair_key(&h), 0o400);
    assert_refused_unread(&h, 2, "a read-only key");
    fs::remove_file(pair_key(&h)).unwrap();
    set_mode(&folder, 0o500);
    assert_refused_unread(&h, 2, "a read-only folder");
    set_mode(&folder, 0o700);

    let target = h.home.join("linked-pair-key");
    fs::write(&target, "older").unwrap();
    std::os::unix::fs::symlink(&target, pair_key(&h)).unwrap();
    assert_eq!(join(&Side::Native), (0o600, KEY.to_owned()), "a linked key");
    assert_eq!(fs::read_link(pair_key(&h)).unwrap(), target);

    let link = h._dir.path().join("snap/home/.config/careerbrew/pair.key");
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&target, link).unwrap();
    let fill_link = |side| {
        common::restore(&h);
        let got = common::observe_current(&h, &["pair", "join", KEY], side);
        assert_eq!(got.code, Some(0), "{got:?}");
        assert_eq!(fs::read_link(pair_key(&h)).unwrap(), target);
        assert_eq!(
            (mode(), fs::read_to_string(&target).unwrap()),
            (0o600, KEY.to_owned())
        );
        got
    };
    let got = fill_link(&Side::Native);
    if common::repo().join(".venv/bin/python").is_file() {
        assert_eq!(got, fill_link(&Side::Python));
    }
}

#[test]
fn pair_init_replaces_the_link_target_without_replacing_the_link() {
    strict(NOW);
    for files in [&[("pair-target", b"old pairing key".as_slice())][..], &[]] {
        let h = init_home("pair-init-linked-key", files);
        let key = pair_key(&h);
        let target = h.home.join("pair-target");
        let snapshot_key = h
            ._dir
            .path()
            .join("snap")
            .join("home")
            .join(".config/careerbrew/pair.key");
        fs::create_dir_all(snapshot_key.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&target, snapshot_key).unwrap();
        let run = |side| {
            let result = piped(&h, &["pair", "init"], side, b"");
            assert_eq!(result["code"], 0, "{result:?}");
            assert_eq!(fs::read_link(&key).unwrap(), target);
            assert_eq!(
                fs::metadata(&target).unwrap().permissions().mode() & 0o777,
                0o600
            );
            let value = fs::read_to_string(&target).unwrap();
            assert!(!value.contains("old pairing key"));
            assert!(careerbrew_vault::seal(value.trim(), b"synthetic").is_ok());
            result
        };
        let got = run(&Side::Native);
        if common::repo().join(".venv/bin/python").is_file() {
            assert_eq!(got, run(&Side::Python));
        }
    }
}

/// The bundles under the home folders `dirs`, and the lines that name them,
/// without the wall-clock names.
fn created(h: &Home, side: &Side, dirs: &[&str]) -> Value {
    let mut result = piped(h, &["backup", "create"], side, b"");
    let mut counts = Vec::new();
    let mut stdout = result["stdout"].as_str().unwrap().to_owned();
    for dir in dirs {
        let found: Vec<_> = fs::read_dir(h.home.join(dir))
            .into_iter()
            .flatten()
            .map(|entry| entry.unwrap().path())
            .collect();
        counts.push(found.len());
        for path in found {
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            stdout = stdout.replace(&name, "<bundle>");
        }
    }
    result["stdout"] = stdout.replace(&at(h, ""), "<home>/").into();
    // The restore test reads the files a bundle holds (step_rust06).
    json!([result["code"], result["stdout"], result["events"], counts])
}

#[test]
fn backup_create_expands_a_tilde_as_python_does() {
    strict(NOW);
    let settings = "backup_targets: [~/first, ~/second/deeper]\n";
    for (label, env) in [
        ("settings", None),
        ("environment", Some("~/third:~/fourth")),
    ] {
        let mut h = oracle::prepare_setup(&Setup {
            id: "six-create",
            cli: &[],
            files: &[(".plaintext", ""), ("notes/synthetic.md", "synthetic\n")],
        });
        let path = h._dir.path().join("snap/data/settings.yaml");
        fs::write(path, settings).unwrap();
        if let Some(value) = env {
            common::with_env(&mut h, "CAREERBREW_BACKUP_DIRS", value);
        }
        let dirs = ["first", "second/deeper", "third", "fourth"];
        let want = oracle::answer(label, json!([NOW, label, settings, env]), || {
            created(&h, &Side::Python, &dirs)
        });
        assert_eq!(created(&h, &Side::Native, &dirs), want, "{label}");
    }
    let mut other = oracle::prepare_setup(&Setup {
        id: "six-create-user",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    common::with_env(&mut other, "CAREERBREW_BACKUP_DIRS", "~nobody/x");
    common::restore(&other);
    common::assert_refused(&other, &["backup", "create"], "another user's home");
}

/// Each restored file with its bytes.
fn tree(dir: PathBuf) -> Value {
    let mut out = std::collections::BTreeMap::new();
    let mut stack = vec![dir.clone()];
    while let Some(folder) = stack.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let text = String::from_utf8_lossy(&fs::read(&path).unwrap()).into_owned();
                let name = path.strip_prefix(&dir).unwrap().display().to_string();
                out.insert(name, text);
            }
        }
    }
    json!(out)
}

#[test]
fn backup_restore_reads_relative_and_tilde_paths() {
    strict(NOW);
    let h = oracle::prepare_setup(&Setup {
        id: "six-restore",
        cli: &[&["backup", "create"]],
        files: &[(".plaintext", ""), ("notes/synthetic.md", "synthetic\n")],
    });
    // Joined in parts: the readiness scan reads a `home/` path as a user's.
    let snap = h._dir.path().join("snap").join("home");
    let folder = snap.join("Backups").join("careerbrew");
    let name = fs::read_dir(folder).unwrap().next().unwrap().unwrap();
    let file = format!("Backups/careerbrew/{}", name.file_name().to_str().unwrap());
    for dest in ["restored", "~/restored"] {
        let args = ["backup", "restore", file.as_str(), dest];
        let run = |side: &Side| {
            let result = piped(&h, &args, side, b"");
            json!([
                result["code"],
                result["stdout"],
                result["events"],
                tree(h.home.join("restored"))
            ])
        };
        let want = oracle::answer(dest, json!([NOW, dest]), || run(&Side::Python));
        assert_eq!(run(&Side::Native), want, "{dest}");
        assert_eq!(want[0], 0, "{dest}");
    }
}
