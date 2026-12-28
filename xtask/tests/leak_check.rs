//! Controls for `cargo xtask leak-check` (rust-27b slice 1): synthetic
//! canaries in throwaway Git repos. Each test owns its temp folder. Output
//! must carry term ids only, never the canary text.
#[path = "support/release_oracle.rs"]
mod reference;
use std::path::Path;
use std::process::{Command, Output};

const XTASK: &str = env!("CARGO_BIN_EXE_careerbrew-xtask");
const CANARY: &str = "zqxcanaryterm";
const TERM_ID: &str = "t-"; // checked by prefix; exact ids are unit-tested

fn git(repo: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "git {args:?}");
}

fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q"]);
    git(dir.path(), &["config", "user.email", "ci@example.com"]);
    git(dir.path(), &["config", "user.name", "ci"]);
    git(dir.path(), &["config", "commit.gpgsign", "false"]);
    std::fs::write(dir.path().join("README.md"), "clean text\n").unwrap();
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-qm", "init"]);
    std::fs::write(
        dir.path().join(".terms"),
        format!("# a comment\nqzx\n{CANARY}\n"),
    )
    .unwrap();
    dir
}

fn scan(repo: &Path, extra: &[&str]) -> Output {
    Command::new(XTASK)
        .arg("leak-check")
        .args(extra)
        .arg("--repo")
        .arg(repo)
        .arg("--terms-file")
        .arg(repo.join(".terms"))
        .output()
        .unwrap()
}

fn stdout(out: &Output) -> String {
    let text = String::from_utf8(out.stdout.clone()).unwrap();
    assert!(!text.to_lowercase().contains(CANARY), "a term was printed");
    text
}

fn commit(repo: &Path, name: &str, bytes: &[u8]) {
    std::fs::write(repo.join(name), bytes).unwrap();
    git(repo, &["add", name]);
    git(repo, &["commit", "-qm", name]);
}

#[test]
fn a_clean_repo_passes() {
    let r = repo();
    let out = scan(r.path(), &[]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(stdout(&out), "privacy scan: 1 file(s), 0 finding(s)\n");
}

#[test]
fn a_tracked_canary_fails_with_its_id_and_line() {
    let r = repo();
    commit(
        r.path(),
        "notes.md",
        format!("one\nsee {CANARY} here\n").as_bytes(),
    );
    let out = scan(r.path(), &[]);
    assert_eq!(out.status.code(), Some(1));
    let text = stdout(&out);
    assert!(
        text.contains(&format!("LEAK  notes.md:2: {TERM_ID}")),
        "{text}"
    );
    assert!(text.contains("(working: whole word)"), "{text}");
    assert!(
        text.contains("privacy scan: 2 file(s), 1 finding(s)"),
        "{text}"
    );
    assert!(text.contains("add --show"), "{text}");
}

#[test]
fn a_look_alike_spelling_is_found() {
    let r = repo();
    commit(r.path(), "a.md", "Z-Q-X c4n4ry_t3rm\n".as_bytes());
    let out = scan(r.path(), &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stdout(&out).contains("letters spread across"));
}

#[test]
fn a_short_term_matches_only_literally() {
    let r = repo();
    commit(r.path(), "a.md", b"q-z-x\n");
    assert_eq!(scan(r.path(), &[]).status.code(), Some(0));
}

#[test]
fn a_private_path_is_a_finding() {
    let r = repo();
    std::fs::create_dir(r.path().join("private")).unwrap();
    commit(r.path(), "private/x.txt", b"x\n");
    let out = scan(r.path(), &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stdout(&out).contains("LEAK  private/x.txt: path-under-private"));
}

#[test]
fn a_tracked_binary_or_appended_bytes_file_is_skipped_like_python() {
    let r = repo();
    let mut bytes = format!("{CANARY}\n").into_bytes();
    bytes.extend_from_slice(&[0xff, 0xfe, 0x00]);
    commit(r.path(), "blob.bin", &bytes);
    let out = scan(r.path(), &[]);
    assert_eq!(out.status.code(), Some(0));
    assert!(stdout(&out).contains("1 file(s), 0 finding(s)"));
}

#[test]
fn a_staged_binary_blob_fails_closed() {
    let r = repo();
    std::fs::write(r.path().join("blob.bin"), [0xffu8, 0xfe, 0x00]).unwrap();
    git(r.path(), &["add", "blob.bin"]);
    let out = scan(r.path(), &["--staged"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stdout(&out).contains("LEAK  Git index or working tree: scan-incomplete"));
}

#[test]
fn staged_mode_reads_the_staged_blob_not_the_working_file() {
    let r = repo();
    std::fs::write(r.path().join("s.md"), format!("{CANARY}\n")).unwrap();
    git(r.path(), &["add", "s.md"]);
    std::fs::write(r.path().join("s.md"), "clean now\n").unwrap();
    let out = scan(r.path(), &["--staged"]);
    assert_eq!(out.status.code(), Some(1));
    let text = stdout(&out);
    assert!(text.contains("LEAK  s.md:1: t-"), "{text}");
    assert!(text.contains("(staged: whole word)"), "{text}");
    assert!(
        text.contains("privacy scan: 1 file(s), 1 finding(s)"),
        "{text}"
    );
}

#[test]
fn a_missing_terms_file_or_bad_flag_is_a_usage_error() {
    let r = repo();
    std::fs::remove_file(r.path().join(".terms")).unwrap();
    assert_eq!(scan(r.path(), &[]).status.code(), Some(2));
    let out = Command::new(XTASK)
        .args(["leak-check", "--nope"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn a_tracked_file_in_a_deleted_folder_is_skipped_like_python() {
    let r = repo();
    std::fs::create_dir(r.path().join("gone")).unwrap();
    commit(r.path(), "gone/a.md", b"clean\n");
    std::fs::remove_dir_all(r.path().join("gone")).unwrap();
    let out = scan(r.path(), &[]);
    assert_eq!(out.status.code(), Some(0));
    assert!(stdout(&out).contains("1 file(s), 0 finding(s)"));
}

#[test]
fn a_non_utf8_tracked_name_is_scanned_like_python() {
    use std::os::unix::ffi::OsStrExt;
    let r = repo();
    let name = std::ffi::OsStr::from_bytes(b"n\xffame.md");
    // APFS refuses a name that is not UTF-8 (EILSEQ), so no repo on macOS can
    // track one; the Linux runners still cover this case.
    match std::fs::write(r.path().join(name), format!("{CANARY}\n")) {
        Err(e) if cfg!(target_os = "macos") && e.raw_os_error() == Some(92) => return,
        other => other.unwrap(),
    }
    let ok = Command::new("git")
        .arg("-C")
        .arg(r.path())
        .args(["-c", "user.email=ci@example.com", "-c", "user.name=ci"])
        .arg("add")
        .arg(name)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status()
        .unwrap()
        .success();
    assert!(ok);
    git(
        r.path(),
        &[
            "-c",
            "user.email=ci@example.com",
            "-c",
            "user.name=ci",
            "commit",
            "-qm",
            "n",
        ],
    );
    let out = scan(r.path(), &[]);
    assert_eq!(out.status.code(), Some(1));
    let text = stdout(&out);
    assert!(!text.contains("scan-incomplete"), "{text}");
    assert!(text.contains("2 file(s), 1 finding(s)"), "{text}");
}

#[test]
fn a_terms_file_split_by_a_lone_carriage_return_reads_each_term() {
    let r = repo();
    std::fs::write(r.path().join(".terms"), format!("qzx\r{CANARY}")).unwrap();
    commit(r.path(), "a.md", format!("{CANARY}\n").as_bytes());
    let out = scan(r.path(), &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stdout(&out).contains("LEAK  a.md:1: t-"));
}

#[test]
fn a_working_file_with_carriage_returns_reads_like_python_read_text() {
    let r = repo();
    // A lone CR splits the canary; Python's read_text turns it into a newline.
    commit(r.path(), "crlf.md", b"one\r\ntwo zqxcan\raryterm\r\n");
    let out = scan(r.path(), &[]);
    assert_eq!(out.status.code(), Some(1));
    let text = stdout(&out);
    assert!(text.contains("LEAK  crlf.md:2: "), "{text}");
    assert!(
        text.contains("(working: letters spread over 2 lines, likely a false match)"),
        "{text}"
    );
}

fn isolated(program: &Path, home: &Path) -> Command {
    let mut cmd = Command::new(program);
    cmd.env("HOME", home)
        .env("CAREERBREW_HOME", home.join("data"))
        .env("CAREERBREW_KEY_FILE", home.join("key"))
        .env("CAREERBREW_ENCRYPT", "on")
        .env("CAREERBREW_EVENTS", "off");
    cmd
}

#[test]
fn configured_terms_and_snapshot_diagnostics_match_python() {
    let r = repo();
    let home = tempfile::tempdir().unwrap();
    if reference::recording() {
        let python = reference::pinned().join(".venv/bin/python");
        let setup = isolated(&python, home.path())
            .arg("-c")
            .arg(
                r#"
from careerbrew import paths,store
root=paths.data_root()
store.write_yaml(root/"profile.yaml",{"name":"qzxprofile","sensitive":["qzxextra"]})
store.write_text(root/"sensitive-terms.txt","zqxcanaryterm\n")
"#,
            )
            .status()
            .unwrap();
        assert!(setup.success());
    } else {
        let data = home.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        let keys = |create| {
            careerbrew_vault::synthetic::key_for_data(&data, &home.path().join("key"), create)
        };
        let store = careerbrew_vault::store::Store::new(&data, true, &keys);
        store
            .write_text(
                &data.join("profile.yaml"),
                "name: qzxprofile\nsensitive:\n- qzxextra\n",
            )
            .unwrap();
        store
            .write_text(&data.join("sensitive-terms.txt"), &format!("{CANARY}\n"))
            .unwrap();
    }
    assert!(home.path().join("key").is_file());
    let rel = "web/visual/__screenshots__/fixture/example.png";
    let path = r.path().join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let native = || {
        isolated(Path::new(XTASK), home.path())
            .args(["leak-check", "--configured", "--staged", "--repo"])
            .arg(r.path())
            .output()
            .unwrap()
    };
    let generator = r#"
import struct,zlib,sys,subprocess
from argparse import Namespace
from pathlib import Path
from careerbrew.cli import cmd_privacy_scan
repo,rel,case=sys.argv[1:]
def chunk(k,b):
    return struct.pack(">I",len(b))+k+b+struct.pack(">I",zlib.crc32(k+b))
def png():
    term="zqxcanaryterm"
    raw=term.encode(case.split(":")[0]) if ":" in case else b""
    width=(len(raw)+2)//3 or 1
    pixels=b"\0"+raw.ljust(width*3,b" ")
    if case=="oversize":width=0xffffffff
    if case=="short":pixels=pixels[:-1]
    if case=="long":pixels+=b"extra"
    if case=="filter":pixels=b"\5"+pixels[1:]
    compressed=zlib.compress(pixels,0 if case.endswith(":0") else 9)
    if case=="unused":compressed+=zlib.compress(b"")
    if case=="cut":compressed=compressed[:-1]
    extra=chunk(b"tEXt",b"note\0hidden") if case=="metadata" else b""
    header=struct.pack(">IIBBBBB",width,1,8,2,0,0,0)
    data=b"\x89PNG\r\n\x1a\n"+chunk(b"IHDR",header)+extra+chunk(b"IDAT",compressed[:3])+chunk(b"IDAT",compressed[3:])+chunk(b"IEND",b"")
    if case=="crc":data=data[:-1]+bytes([data[-1]^1])
    if case=="trailing":data+=b"x"
    return data
Path(repo,rel).write_bytes(png())
subprocess.run(["git","-C",repo,"add","--",rel],check=True)
sys.exit(cmd_privacy_scan(Namespace(files=[],repo=repo,staged=True,show=False)))
"#;
    let oracle = |case: &str| {
        let expected =
            reference::with_files(r.path(), &["<repo>", rel, case], &[rel], generator, || {
                let python = reference::pinned().join(".venv/bin/python");
                isolated(&python, home.path())
                    .arg("-c")
                    .arg(generator)
                    .arg(r.path())
                    .arg(rel)
                    .arg(case)
                    .output()
                    .unwrap()
            });
        if !reference::recording() {
            git(r.path(), &["add", "--", rel]);
        }
        expected
    };
    for case in [
        "valid",
        "oversize",
        "short",
        "long",
        "filter",
        "unused",
        "cut",
        "metadata",
        "crc",
        "trailing",
        "utf-8:0",
        "utf-8:9",
        "utf-16-le:0",
        "utf-16-le:9",
        "utf-16-be:0",
        "utf-16-be:9",
    ] {
        let expected = oracle(case);
        assert!(
            expected.stderr.is_empty(),
            "{}",
            String::from_utf8_lossy(&expected.stderr)
        );
        assert_eq!(
            expected.status.code(),
            Some(i32::from(case != "valid")),
            "{case}"
        );
        let actual = native();
        let text = stdout(&actual);
        assert_eq!(
            actual.status.code(),
            expected.status.code(),
            "{case}: {text}"
        );
        assert_eq!(text, String::from_utf8(expected.stdout).unwrap(), "{case}");
    }
    std::fs::write(
        r.path().join("notes.md"),
        "qzxprofile\nqzxextra\nzqxcanaryterm\n",
    )
    .unwrap();
    git(r.path(), &["add", "notes.md"]);
    let expected = oracle("valid");
    let out = native();
    assert_eq!(out.status.code(), Some(1));
    let text = stdout(&out);
    assert!(
        text.contains("3 finding(s)") && !text.contains("qzxprofile") && !text.contains("qzxextra")
    );
    assert_eq!(out.stdout, expected.stdout);
    std::fs::remove_file(home.path().join("key")).unwrap();
    assert_eq!(native().status.code(), Some(2));
    assert!(!home.path().join("key").exists());
}

// Issue #4: a plain match inside a longer word, in a file that the push does
// not change, warns. Every other match blocks.

/// A repo whose `origin/main` holds `card.md`, then one unrelated commit.
fn published(card: &str) -> tempfile::TempDir {
    let r = repo();
    commit(r.path(), "card.md", card.as_bytes());
    git(r.path(), &["branch", "-M", "main"]);
    git(
        r.path(),
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    commit(r.path(), "other.md", b"unrelated\n");
    r
}

fn exit_of(repo: &Path, tips: Option<&str>) -> (Option<i32>, String) {
    let mut cmd = Command::new(XTASK);
    cmd.args(["leak-check", "--repo"])
        .arg(repo)
        .arg("--terms-file")
        .arg(repo.join(".terms"))
        .env_remove("CAREERBREW_PUSH_TIPS");
    if let Some(tips) = tips {
        cmd.env("CAREERBREW_PUSH_TIPS", tips);
    }
    let out = cmd.output().unwrap();
    (out.status.code(), stdout(&out))
}

const INSIDE: &str = "many zqxcanaryterms here\n";

#[test]
fn only_a_plain_inside_word_match_in_public_text_warns() {
    // (public text of card.md, warns)
    let table: &[(&str, bool)] = &[
        (INSIDE, true),
        ("Zqxcanaryterms\n", true),
        ("the unzqxcanaryterm\n", true),
        ("two qzxes\n", true),
        ("\u{2026} and zqxcanaryterms\n", true),
        // whole word and look-alike spelling
        ("zqxcanaryterm\n", false),
        ("Zqxcanaryterm.\n", false),
        ("key: zqxcanaryterm # note\n", false),
        ("my_zqxcanaryterm\n", false),
        ("qzx\n", false),
        ("zqx-canary-term\n", false),
        ("zqxc4narytermy\n", false),
        ("zqx-canaryterms\n", false),
        // not an ordinary word
        ("2zqxcanaryterm\n", false),
        ("zqxcanaryterm42\n", false),
        ("myZqxcanaryterm\n", false),
        ("zqxcanarytermCorp\n", false),
        ("ZQXCANARYTERMS\n", false),
        ("zqxcanaryterm\u{65e5}\n", false),
        // an escape, a hidden or a full-width character
        ("line\\nzqxcanaryterm\n", false),
        ("x\u{200b}zqxcanaryterm\n", false),
        ("zqxcanaryterm\u{ff53}\n", false),
        ("zqxcanary\u{200b}terms\n", false),
        // spread over words or lines
        ("azqx canaryterm\n", false),
        ("azqxcanary\nterms\n", false),
        // one blocking match beside a warning one
        ("zqxcanaryterms and zqxcanaryterm\n", false),
    ];
    for (text, warns) in table {
        let (code, out) = exit_of(published(text).path(), None);
        assert_eq!(code, Some(i32::from(!warns)), "{text:?}\n{out}");
        if *warns {
            assert!(out.contains("WARN  card.md:1: t-"), "{text:?}\n{out}");
            assert!(out.contains("0 finding(s)"), "{text:?}\n{out}");
        } else {
            assert!(out.contains("LEAK  card.md:"), "{text:?}\n{out}");
        }
    }
}

fn append(repo: &Path, name: &str) {
    let mut text = std::fs::read(repo.join(name)).unwrap();
    text.extend_from_slice(b"one more line\n");
    std::fs::write(repo.join(name), text).unwrap();
}

#[test]
fn a_match_in_a_changed_or_new_file_blocks() {
    type Change = fn(&Path);
    let table: &[(&str, Change)] = &[
        ("working edit", |r| append(r, "card.md")),
        ("staged edit", |r| {
            append(r, "card.md");
            git(r, &["add", "card.md"]);
        }),
        ("committed edit", |r| {
            append(r, "card.md");
            git(r, &["commit", "-qam", "edit"]);
        }),
        ("edit then revert", |r| {
            append(r, "card.md");
            git(r, &["commit", "-qam", "edit"]);
            git(r, &["revert", "--no-edit", "HEAD"]);
        }),
        ("new committed file", |r| {
            commit(r, "new.md", INSIDE.as_bytes())
        }),
        ("new staged file", |r| {
            std::fs::write(r.join("new.md"), INSIDE).unwrap();
            git(r, &["add", "new.md"]);
        }),
        ("renamed file", |r| {
            git(r, &["mv", "card.md", "moved.md"]);
            git(r, &["commit", "-qm", "move"]);
        }),
        ("mode change", |r| {
            git(r, &["update-index", "--chmod=+x", "card.md"]);
            git(r, &["commit", "-qm", "mode"]);
        }),
        ("edit hidden from git diff", |r| {
            git(r, &["update-index", "--assume-unchanged", "card.md"]);
            append(r, "card.md");
        }),
        ("edit inside a merge commit", |r| {
            git(r, &["switch", "-qc", "side", "HEAD~1"]);
            commit(r, "side.md", b"side\n");
            git(r, &["switch", "-q", "main"]);
            git(r, &["merge", "-q", "--no-commit", "side"]);
            append(r, "card.md");
            git(r, &["add", "card.md"]);
            git(r, &["commit", "-qm", "merge"]);
        }),
    ];
    for (name, change) in table {
        let r = published(INSIDE);
        change(r.path());
        let (code, out) = exit_of(r.path(), None);
        assert_eq!(code, Some(1), "{name}\n{out}");
        assert!(out.contains("inside a longer word"), "{name}\n{out}");
    }
}

#[test]
fn a_pushed_branch_or_an_unknown_base_blocks() {
    let r = published(INSIDE);
    let tip = |rev: &str| {
        let out = Command::new("git")
            .arg("-C")
            .arg(r.path())
            .args(["rev-parse", rev])
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    git(r.path(), &["branch", "-q", "clean"]);
    git(r.path(), &["switch", "-qc", "side"]);
    append(r.path(), "card.md");
    git(r.path(), &["commit", "-qam", "side edit"]);
    git(r.path(), &["switch", "-q", "main"]);
    assert_eq!(exit_of(r.path(), Some(&tip("clean"))).0, Some(0));
    assert_eq!(exit_of(r.path(), Some("")).0, Some(0));
    for tips in [tip("side"), "unpublished-remote".into(), "0".repeat(40)] {
        assert_eq!(exit_of(r.path(), Some(&tips)).0, Some(1), "{tips}");
    }
    // No origin/main.
    git(r.path(), &["update-ref", "-d", "refs/remotes/origin/main"]);
    assert_eq!(exit_of(r.path(), None).0, Some(1));
}

#[test]
fn a_shallow_clone_or_a_folder_below_the_root_blocks() {
    let r = published(INSIDE);
    let copy = tempfile::tempdir().unwrap();
    let url = format!("file://{}", r.path().display());
    git(copy.path(), &["clone", "-q", "--depth", "1", &url, "c"]);
    let clone = copy.path().join("c");
    std::fs::copy(r.path().join(".terms"), clone.join(".terms")).unwrap();
    assert_eq!(exit_of(&clone, None).0, Some(1));

    std::fs::create_dir(r.path().join("sub")).unwrap();
    std::fs::copy(r.path().join(".terms"), r.path().join("sub/.terms")).unwrap();
    commit(r.path(), "sub/card.md", INSIDE.as_bytes());
    git(
        r.path(),
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    assert_eq!(exit_of(r.path(), None).0, Some(0));
    assert_eq!(exit_of(&r.path().join("sub"), None).0, Some(1));
}
