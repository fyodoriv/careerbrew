#[path = "support/release_oracle.rs"]
mod reference;
use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
    path::Path,
    process::{Command, Output},
};

const LIST: &str = "config/public-release-exclude.txt";
fn git(dir: &Path, args: &[&str]) -> Vec<u8> {
    let out = Command::new("git")
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    out.stdout
}
fn init(dir: &Path) {
    fs::create_dir_all(dir.join("config")).unwrap();
    git(dir, &["init", "-q"]);
}
fn commit(dir: &Path) {
    git(dir, &["add", "--", "config", "public"]);
    git(dir, &["commit", "-qm", "fixture"]);
}
fn run(dir: &Path, args: &[&str], native: bool) -> Output {
    if native {
        return Command::new(env!("CARGO_BIN_EXE_release-tree"))
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap();
    }
    let paths: &[&str] = if args == ["--write-release-tree", "reference"] {
        &["reference"]
    } else {
        &[]
    };
    reference::with_files(dir, args, paths, "", || {
        let root = reference::pinned();
        Command::new(root.join(".venv/bin/python"))
            .arg(root.join("scripts/public-readiness.py"))
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap()
    })
}
fn compare(dir: &Path, args: &[&str], ok: bool) -> String {
    let reference = run(dir, args, false);
    assert_eq!(reference.status.success(), ok, "{reference:?}");
    assert_eq!(run(dir, args, true), reference, "{args:?}");
    String::from_utf8(reference.stdout).unwrap()
}

#[test]
fn exclusions_and_exports() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    init(dir);
    fs::create_dir_all(dir.join("public/omit")).unwrap();
    fs::write(
        dir.join(LIST),
        "# example\npublic/omit/\n!public/omit/keep.md\n",
    )
    .unwrap();
    for (name,data) in [
        ("omit/keep.md","kept"),("omit/two words.md","omit"),("omit/x.txt","omit"),
        ("guide.md","[link](omit/two%20words.md#h) [keep](omit/keep.md) [url](https://example.org)\npublic/omit/x.txt. public/omit/x.txt\n"),
        ("tool","run"),("one.gif","text"),("two","x\0x"),("three","%PDF-1.4"),("four","RIFF1234WAVE"),
    ]{fs::write(dir.join("public").join(name),data).unwrap()}
    fs::set_permissions(dir.join("public/tool"), fs::Permissions::from_mode(0o755)).unwrap();
    symlink("omit/x.txt", dir.join("public/link")).unwrap();
    commit(dir);
    fs::write(dir.join("public/tool"), "dirty").unwrap();
    fs::write(dir.join(LIST), "changed").unwrap();
    let status = git(dir, &["status", "--porcelain"]);
    let list = compare(
        dir,
        &[
            "--tree",
            "HEAD",
            "--list-dangling",
            "--list-binaries",
            "--tree-hash",
            "--release-tree-id",
        ],
        true,
    );
    assert!(
        list.starts_with("2\tpublic/guide.md\n1\tpublic/link\n"),
        "{list}"
    );
    assert_eq!(list.lines().count(), 7);
    assert_eq!(status, git(dir, &["status", "--porcelain"]));
    compare(dir, &["--released", "--tree-hash"], false);
    let expected = run(dir, &["--write-release-tree", "reference"], false);
    assert!(expected.status.success());
    assert_eq!(
        run(dir, &["--write-release-tree", "native"], true),
        expected
    );
    compare(dir, &["--write-release-tree", "native"], false);
    for folder in ["native", "reference"] {
        let exported = dir.join(folder);
        assert_eq!(fs::read(exported.join("public/tool")).unwrap(), b"run");
        assert_eq!(
            fs::read_link(exported.join("public/link")).unwrap(),
            Path::new("omit/x.txt")
        );
        assert!(!exported.join("public/omit/x.txt").exists());
        git(&exported, &["init", "-q"]);
        commit(&exported);
        let id = compare(
            &exported,
            &["--released", "--tree-hash", "--release-tree-id"],
            true,
        );
        assert!(list.ends_with(&id));
        compare(&exported, &["--released", "--list-dangling"], true);
    }
    let target = tempfile::tempdir().unwrap();
    symlink(target.path(), dir.join("linked")).unwrap();
    assert!(!run(dir, &["--write-release-tree", "linked"], true)
        .status
        .success());
    assert_eq!(target.path().read_dir().unwrap().count(), 0);
}
#[test]
fn invalid_lists_and_unknown_commits() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    init(dir);
    fs::write(dir.join("public"), "file").unwrap();
    fs::write(dir.join("config/other"), "other").unwrap();
    commit(dir);
    compare(dir, &["--tree", "unknown-ref", "--tree-hash"], false);
    // Python includes its own usage banner. Both reject an option as an operand.
    for arg in ["--tree", "--write-release-tree"] {
        for native in [false, true] {
            let out = run(dir, &[arg, "--help", "--tree-hash"], native);
            assert_eq!(out.status.code(), Some(2));
            assert!(out.stdout.is_empty());
            assert!(String::from_utf8(out.stderr)
                .unwrap()
                .contains(&format!("argument {arg}: expected one argument")));
        }
    }
    assert!(!dir.join("--help").exists());
    compare(dir, &["--tree-hash"], false);
    for rule in [
        "# nothing",
        "config/",
        "missing",
        "PUBLIC",
        "public\n!public",
        "public\n!extra",
        "public\nconfig/",
    ] {
        fs::write(dir.join(LIST), rule).unwrap();
        commit(dir);
        compare(dir, &["--release-tree-id"], false);
        compare(dir, &["--write-release-tree", "absent"], false);
        assert!(!dir.join("absent").exists());
    }
}

const PROJECT: &str = "[project]\nname='fixture.tools'\nauthors=[{name='Hélène Ångstraße', email='writer@example.invalid'}]\nrepository='github.com/demo-handle/fixture.tools'\n";
const ALLOW: &str = "config/public-readiness-allow.txt";

fn fixture() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    init(dir);
    fs::create_dir_all(dir.join("public/omit")).unwrap();
    fs::write(dir.join("public/omit").join("excluded"), "excluded").unwrap();
    fs::write(dir.join(LIST), "public/omit/\n").unwrap();
    fs::write(dir.join("pyproject.toml"), PROJECT).unwrap();
    fs::write(dir.join(ALLOW), "pyproject.toml\n").unwrap();
    symlink("outside", dir.join("public/link")).unwrap();
    git(dir, &["add", "pyproject.toml"]);
    commit(dir);
    let tools = dir.join("tools");
    fs::create_dir(&tools).unwrap();
    symlink("/usr/bin/git", tools.join("git")).unwrap();
    let scanner = tools.join("gitleaks");
    fs::write(&scanner,r#"#!/bin/sh
set -eu
echo scanner-canary
echo scanner-canary >&2
[ -z "${GITLEAKS_CONFIG+x}${GITLEAKS_CONFIG_TOML+x}" ]
[ "$*" = "detect --no-git --no-banner --redact --exit-code 0 --source $8 --ignore-gitleaks-allow --gitleaks-ignore-path ${11} --report-format json --report-path ${15}" ]
[ -d "${11}" ]
[ ! -e "$8/public/omit" ]
[ -f "$8/public/link" ] && [ ! -L "$8/public/link" ] || exit 1
case "$SCAN" in
  error) exit 3 ;;
  absent) exit 0 ;;
  broken) printf 'broken' >"${15}" ;;
  hits) printf '[{"value":"scanner-canary"},{}]' >"${15}" ;;
  *) printf '[]' >"${15}" ;;
esac
"#).unwrap();
    fs::set_permissions(scanner, fs::Permissions::from_mode(0o755)).unwrap();
    tmp
}

fn audit(dir: &Path, mode: &str, code: i32) -> serde_json::Value {
    audit_with_account(dir, mode, code, "")
}

fn audit_with_account(dir: &Path, mode: &str, code: i32, account: &str) -> serde_json::Value {
    let run_audit = |native| {
        let mut cmd = if native {
            let mut c = Command::new(env!("CARGO_BIN_EXE_release-tree"));
            c.arg("--audit");
            c
        } else {
            let mut c = Command::new(reference::pinned().join(".venv/bin/python"));
            c.arg("-c")
                .arg(
                    r#"
import json,runpy,sys
ref=runpy.run_path(sys.argv[1])
tree=ref['Tree']('HEAD')
assert not tree.problem
n,note=ref['s7_inventory'](tree)
out={'S7': ('fail',n,note) if n else ('unsigned',0,'inventory complete, review not signed')}
out['S3']=ref['s3'](tree,False)
for surface in ('s11','s13','s21'):
    out[surface.upper()]=ref[surface](tree)
print(json.dumps(out,sort_keys=True,separators=(',',':')))
sys.exit(int(any(status in ('fail','error') for status,_,_ in out.values())))
"#,
                )
                .arg(reference::pinned().join("scripts/public-readiness.py"));
            c
        };
        cmd.current_dir(dir)
            .env_clear()
            .env("HOME", dir)
            .env("PATH", dir.join("tools"))
            .env("SCAN", mode)
            .env("PUBLIC_READINESS_ACCOUNT", account)
            .env("GITLEAKS_CONFIG", "unused")
            .env("GITLEAKS_CONFIG_TOML", "unused");
        if native {
            reference::cargo_tree(dir, "HEAD", &mut cmd)
        } else {
            cmd.output().unwrap()
        }
    };
    let mut expected = reference::answer(dir, &["--audit", mode, account], || run_audit(false));
    expected.stdout = String::from_utf8(expected.stdout)
        .unwrap()
        .replace("in pyproject.toml", "in Cargo.toml")
        .into_bytes();
    let got = run_audit(true);
    for marker in [
        "scanner-canary",
        "demo-handle",
        "writer@example.invalid",
        "case-account",
    ] {
        assert!(!format!("{got:?}").contains(marker));
    }
    assert_eq!(got, expected);
    assert_eq!(got.status.code(), Some(code), "{got:?}");
    serde_json::from_slice(&got.stdout).unwrap()
}

#[test]
fn machine_checks_only_report_counts_and_never_sign() {
    let tmp = fixture();
    let dir = tmp.path();
    fs::write(dir.join("public/untracked"), "fixture.tools/pull/123").unwrap();
    let clean = audit(dir, "clean", 0);
    fs::remove_file(dir.join("public/untracked")).unwrap();
    assert_eq!(clean["S7"][0], "unsigned");
    assert_eq!(clean["S11"][0], "pass");
    for mode in ["error", "absent", "broken"] {
        assert_eq!(audit(dir, mode, 1)["S11"][0], "error");
    }
    assert_eq!(audit(dir, "hits", 1)["S11"][1], 2);
    fs::write(
        dir.join("public/guide.md"),
        "[guide](omit/excluded)\nfixture.tools/issues/45 fixture.tools/pull/9",
    )
    .unwrap();
    fs::write(dir.join("public/other"), "fixtureXtools/pull/9").unwrap();
    fs::write(dir.join("public/.gitleaksignore"), "").unwrap();
    commit(dir);
    let dirty = audit(dir, "hits", 1);
    for id in ["S11", "S13", "S21"] {
        assert_eq!(dirty[id][1], 1)
    }
    fs::remove_file(dir.join("tools/gitleaks")).unwrap();
    fs::write(dir.join("tools/gitleaks"), "not executable").unwrap();
    fs::remove_file(dir.join("public/.gitleaksignore")).unwrap();
    fs::write(dir.join("pyproject.toml"), "invalid").unwrap();
    git(dir, &["add", "pyproject.toml"]);
    commit(dir);
    let errors = audit(dir, "", 1);
    assert_eq!(errors["S13"][0], "error");
    assert_eq!(errors["S11"][2], "gitleaks is not installed");
    let target = dir.join("export");
    assert_eq!(
        run(dir, &["--audit", "--write-release-tree", "export"], true)
            .status
            .code(),
        Some(2)
    );
    assert!(!target.exists());
}

fn binaries(dir: &Path, case: &str) {
    let script = r#"
from pathlib import Path
import hashlib,struct,sys,zlib
inventory=Path('docs/proof')/'public-readiness-binaries.d'
inventory.mkdir(parents=True,exist_ok=True)
def add(name,data,source='synthetic',generator='-',digest=None):
    path=Path('public')/name
    path.write_bytes(data)
    if not source: return
    row=inventory/(str(path)+'.tsv')
    row.parent.mkdir(parents=True,exist_ok=True)
    row.write_text(f'{source}\t{digest or hashlib.sha256(data).hexdigest()}\t{generator}\n')
def chunk(key,body):
    return struct.pack('>I',len(body))+key+body+struct.pack('>I',zlib.crc32(key+body))
def png(extra=b'', pixels=zlib.compress(b'\0'*4),colour=2,width=1,height=1,interlace=0):
    header=struct.pack('>IIBBBBB',width,height,8,colour,0,0,interlace)
    return b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',header)+extra+chunk(b'IDAT',pixels[:3])+chunk(b'IDAT',pixels[3:])+chunk(b'IEND',b'')
def wave(part=b'data'):
    payload=b'WAVE'+part+struct.pack('<I',3)+b'abc\0'
    return b'RIFF'+struct.pack('<I',len(payload))+payload
if sys.argv[1]=='good':
    add('plain.PNG',png(),'generated','pyproject.toml')
    add('interlace.png',png(interlace=1))
    add('large.png',png(pixels=zlib.compress(bytes(3001*30)),width=1000,height=30))
    add('palette.png',png(chunk(b'PLTE',bytes(3))+chunk(b'tRNS',b'\0'),zlib.compress(bytes(2)),3))
    add('sound.wav',wave(),'own-recording')
    add('other.jpg',b'opaque','third-party-licensed')
elif sys.argv[1]=='bad':
    add('metadata.png',png(chunk(b'tEXt',b'note')))
    add('checksum.png',png()[:-1]+b'x')
    add('extra.png',png()+b'x')
    add('short.png',png(pixels=zlib.compress(bytes(3))))
    add('two.png',png(pixels=zlib.compress(bytes(4))*2))
    add('truncated.png',png(pixels=zlib.compress(bytes(4))[:-1]))
    add('transparent.png',png(chunk(b'tRNS',b'\0')))
    add('duplicate.png',png(chunk(b'PLTE',bytes(3))*2))
    add('huge.png',png(width=0xffffffff))
    add('note.wav',wave(b'LIST'))
    add('tail.wav',wave()+b'x')
else:
    add('no-row',bytes(3),None)
    add('unknown',bytes(3),'unknown')
    add('bad-generator',bytes(3),'generated','missing')
    add('future',bytes(3),'pending')
    add('old',bytes(3),digest='different')
    add('wide',b'\xff\xfeWide')
    add('media',b'GIF8')
    add('foreign',b'RIFFabcdWEBP')
    add('removed',bytes(3))
    Path('public/removed').unlink()
    (inventory/'bad.tsv').write_text('two\tcells\n')
    (inventory/'extra.tsv').write_text('three\tbut\tlines\n\n')
    (inventory.parent/'public-readiness-binaries.tsv').write_text('obsolete')
"#;
    let result = reference::with_files(dir, &[case], &["docs", "public"], script, || {
        Command::new(reference::pinned().join(".venv/bin/python"))
            .current_dir(dir)
            .arg("-c")
            .arg(script)
            .arg(case)
            .output()
            .unwrap()
    });
    assert!(result.status.success(), "{result:?}");
    git(dir, &["add", "docs"]);
    commit(dir);
}

#[test]
fn binary_inventory_verifies_provenance_and_payloads() {
    for (case, count) in [("good", 0), ("bad", 11), ("inventory", 12)] {
        let tmp = fixture();
        binaries(tmp.path(), case);
        let out = audit(tmp.path(), "clean", i32::from(count > 0));
        assert_eq!(out["S7"][1], count, "{out}");
    }
}

#[test]
fn identity_counts_committed_files_once_across_unicode_and_binary_boundaries() {
    let tmp = fixture();
    let dir = tmp.path();
    for (name, body) in [
        ("text", "HÉLÈNE and writer@example.invalid"),
        ("multiple", "DEMO-HANDLE, demo-handle"),
        ("account", "case-account"),
        ("ÅNGSTRASSE.txt", "clean"),
        ("decomposed", "A\u{30a}NGSTRASSE"),
        ("not-words", "xcase-account and Ångstraßes and demo-handle3"),
        ("binary", "demo-handle\0"),
        ("writer@example.invalid.bin", "\0"),
        ("omit/hidden", "demo-handle"),
        ("allowed", "case-account"),
    ] {
        fs::write(dir.join("public").join(name), body).unwrap();
    }
    for prefix in ["Users", "home"] {
        fs::write(dir.join("public").join(prefix), format!("/{prefix}/sample")).unwrap();
    }
    fs::write(
        dir.join(ALLOW),
        "  # comment\npyproject.toml\npublic/allowed\nS3 public/text reason\n",
    )
    .unwrap();
    commit(dir);
    fs::write(dir.join("public/text"), "clean working copy").unwrap();
    for (account, hits) in [("", 7), ("case-account", 8)] {
        let got = audit_with_account(dir, "clean", 1, account);
        assert_eq!(got["S3"], serde_json::json!(["fail", hits, ""]));
    }
}

#[test]
fn identity_checks_every_project_link_and_refuses_ambiguous_rules() {
    let tmp = fixture();
    let dir = tmp.path();
    fs::write(
        dir.join("INSTALL.md"),
        "github.com:second-handle/fixture.tools\n",
    )
    .unwrap();
    git(dir, &["add", "INSTALL.md"]);
    fs::write(dir.join("public/note"), "second-handle").unwrap();
    for (rule, status, count) in [
        ("S3 public/note reason", "fail", 1),
        ("S3 public/note", "error", 0),
        ("S3  public/note reason", "error", 0),
        ("S3\tpublic/note reason", "error", 0),
        ("S22 public/note", "fail", 1),
        ("S22  public/note reason", "error", 0),
        ("public/note", "pass", 0),
    ] {
        fs::write(
            dir.join(ALLOW),
            format!("pyproject.toml\nINSTALL.md\n{rule}\n"),
        )
        .unwrap();
        commit(dir);
        let got = audit(dir, "clean", i32::from(status != "pass"));
        assert_eq!(got["S3"][0], status);
        assert_eq!(got["S3"][1], count);
    }
}

#[test]
fn identity_requires_an_author_and_verifiable_markers() {
    let tmp = fixture();
    let dir = tmp.path();
    assert_eq!(audit_with_account(dir, "clean", 1, "xy")["S3"][0], "error");
    for (project, status) in [
        (PROJECT.replace("Hélène", "Al"), "error"),
        (PROJECT.replace("github.com/", "example.invalid/"), "error"),
        ("[project]\nname='fixture.tools'\n".to_owned(), "fail"),
    ] {
        fs::write(dir.join("pyproject.toml"), project).unwrap();
        git(dir, &["add", "pyproject.toml"]);
        commit(dir);
        let result = audit(dir, "clean", i32::from(status != "pass"));
        assert_eq!(result["S3"][0], status);
        assert_eq!(result["S3"][1], 0);
    }
}
