use super::*;

const OUT: &str = "synthetic-native-cleanup\n";
const ERR: &str = "synthetic-native-cleanup-stderr\n";

struct Synthetic<'a> {
    case: &'static str,
    reaped: bool,
    signals: &'a mut Vec<i32>,
    out: File,
    err: File,
}
impl Owned for Synthetic<'_> {
    fn ids(&self) -> (i32, i32, i32, i32) {
        (731327, 731327, 731327, 731000)
    }
    fn wait_for(&mut self, limit: Duration) -> io::Result<Option<ExitStatus>> {
        assert!(!self.reaped);
        if limit == COMMAND_LIMIT {
            self.out.write_all(OUT.as_bytes())?;
            self.err.write_all(ERR.as_bytes())?;
            if self.case == "P02" {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
        }
        self.reaped = true;
        Ok(Some(ExitStatus::from_raw(match self.case {
            "C02" => 7 << 8,
            "P02" => *self.signals.last().unwrap(),
            _ => 0,
        })))
    }
    fn group(&mut self, _: &mut Value) -> io::Result<Option<ExitStatus>> {
        assert!(!self.reaped);
        Err(io::ErrorKind::PermissionDenied.into())
    }
    fn direct(&mut self, kind: i32) -> io::Result<()> {
        assert!(!self.reaped);
        self.signals.push(kind);
        Ok(())
    }
}
fn cleanup(case: &'static str, code: i32) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for name in ["home", "bin", "repo", "evidence"] {
        fs::create_dir(root.join(name)).unwrap();
    }
    let env = BTreeMap::from([
        ("HOME".to_owned(), root.join("home").display().to_string()),
        ("PATH".to_owned(), root.join("bin").display().to_string()),
        ("LANG".to_owned(), "C".to_owned()),
        ("TZ".to_owned(), "UTC".to_owned()),
    ]);
    let mut f = Fixture {
        case,
        root: root.to_owned(),
        env: env.clone(),
        commands: vec![],
        effective: None,
    };
    let args = ["status", "--short"];
    let input = json!({"case":case,"args":args,"env":env});
    retain(root.join("repo/input.json"), &input).unwrap();
    let inputs = || ["repo", "bin", "home"].map(|name| tree(&root.join(name)));
    let before = inputs();
    let stem = root.join("evidence/01-git");
    let mut launches = 0;
    let mut signals = vec![];
    let result = f.run_with(
        Action::Git(&args),
        Duration::ZERO,
        |_| {
            if case == "P01" {
                Ok(())
            } else {
                Err(io::Error::from_raw_os_error(libc::ESRCH))
            }
        },
        |cmd, out, err| {
            launches += 1;
            assert_eq!(cmd.get_program(), root.join("bin/git").as_os_str());
            assert!(cmd.get_args().eq(args));
            assert_eq!(cmd.get_current_dir(), Some(root.join("repo").as_path()));
            assert_eq!(cmd.get_envs().count(), env.len());
            for (key, value) in cmd.get_envs() {
                assert_eq!(
                    value.unwrap(),
                    std::ffi::OsStr::new(&env[key.to_str().unwrap()])
                );
            }
            for (handle, suffix) in [(&out, "stdout"), (&err, "stderr")] {
                let actual = handle.metadata()?;
                let owned = stem.with_extension(suffix).symlink_metadata()?;
                assert!(owned.is_file());
                assert_eq!((actual.dev(), actual.ino()), (owned.dev(), owned.ino()));
            }
            Ok(Synthetic {
                case,
                reaped: false,
                signals: &mut signals,
                out,
                err,
            })
        },
    );
    assert_eq!(launches, 1);
    assert_eq!(inputs(), before);
    assert_eq!(f.env, env);
    assert_eq!(
        fs::read(stem.with_extension("stdout")).unwrap(),
        OUT.as_bytes()
    );
    assert_eq!(
        fs::read(stem.with_extension("stderr")).unwrap(),
        ERR.as_bytes()
    );
    if case.starts_with('P') {
        assert!(result
            .unwrap_err()
            .to_string()
            .starts_with("lifecycle/evidence failed:"));
    } else {
        let result = result.unwrap();
        assert_eq!(result.code, code);
        assert_eq!(result.stdout, OUT);
        assert_eq!(result.stderr, ERR);
    }
    let record: Value =
        serde_json::from_slice(&fs::read(stem.with_extension("json")).unwrap()).unwrap();
    assert_eq!(f.commands.as_slice(), std::slice::from_ref(&record));
    assert_eq!(record["pid"], 731327);
    assert_eq!(
        record["argv"],
        json!([root.join("bin/git"), "status", "--short"])
    );
    assert_eq!(record["leader_reaped"], true);
    assert_eq!(record["group_absent"], case != "P01");
    assert_eq!(record["exit"], code);
    let errors = &record["errors"];
    if case == "P02" {
        assert_eq!(signals, [libc::SIGTERM]);
        assert_eq!(errors[0], "launch-or-wait:PermissionError");
        assert_eq!(errors[2], "group-cleanup:PermissionError");
    } else {
        assert!(signals.is_empty());
        assert_eq!(
            *errors,
            if case == "P01" {
                json!(["group-outlived-reaped-leader"])
            } else {
                json!([])
            }
        );
    }
}
#[test]
fn p01_no_signal_after_reap() {
    cleanup("P01", 0)
}
#[test]
fn p02_direct_reap_on_wait_and_probe_error() {
    cleanup("P02", -libc::SIGTERM)
}
#[test]
fn c01_clean_exit() {
    cleanup("C01", 0)
}
#[test]
fn c02_failed_exit() {
    cleanup("C02", 7)
}

fn tree(path: &Path) -> Value {
    if !path.is_symlink() && !path.exists() {
        return Value::Null;
    }
    let m = path.symlink_metadata().unwrap();
    assert!(m.is_dir() || m.is_file());
    let mut v = json!({"mode":m.mode(),"mtime":[m.mtime(),m.mtime_nsec()]});
    if m.is_file() {
        v["sha"] = json!(sha(fs::read(path).unwrap()));
    } else {
        for p in fs::read_dir(path).unwrap() {
            let p = p.unwrap();
            v["entries"][p.file_name().to_str().unwrap()] = tree(&p.path());
        }
    }
    v
}

fn world(case: &'static str) -> Fixture {
    let mut f = Fixture::new(case);
    let git = quote(&executable("git"));
    f.script("bin/git",&format!(r#"{}if [ "$#" -eq 3 ] && [ "$1" = config ] && [ "$3" = core.hooksPath ]; then
  case "$2" in --local|--global) exec {git} "$@";; esac
fi
for arg in "$@"; do
  case "$arg" in --no-verify|--force*|--unset*|--remove-section|--replace-all|--add|--global|--system|--file|-c|*hooksPath=*) exit 97;; esac
done
case "$1" in
  config) case " $* " in *" --get "*|*" --get-all "*|*" --get-regexp "*|*" --list "*) ;; *) exit 97;; esac;;
  add|commit|rev-parse|diff|ls-files|status|check-attr|version|--version) ;;
  *) exit 97;;
esac
exec {git} "$@"
"#,log("git")));
    if case != "install" {
        fs::write(
            f.root.join("home/gitconfig"),
            format!(
                "[core]\n hooksPath = {}\n",
                f.root.join("home/global-hooks").display()
            ),
        )
        .unwrap();
    }
    if case == "unverified" {
        fs::remove_file(f.root.join("home/global-hooks/pre-commit")).unwrap();
    } else {
        f.script(
            "home/global-hooks/pre-commit",
            &format!("{}exec ./hooks/pre-commit \"$@\"\n", log("route")),
        );
    }
    let mut config = OpenOptions::new()
        .append(true)
        .open(f.root.join("repo/.git/config"))
        .unwrap();
    writeln!(config,"[user]\n name = Synthetic Fixture\n email = fixture@example.com\n[commit]\n gpgsign = false").unwrap();
    fs::write(f.root.join("repo/synthetic.txt"), "synthetic\n").unwrap();
    assert_eq!(f.execute(Action::Git(&["add", "synthetic.txt"])).code, 0);
    f
}

fn query(case: &'static str, argv: &[&str], expected: Option<&str>) {
    let mut f = world(case);
    let local = f.root.join("home/local-hooks");
    writeln!(
        OpenOptions::new()
            .append(true)
            .open(f.root.join("repo/.git/config"))
            .unwrap(),
        "[core]\n hooksPath = {}",
        local.display()
    )
    .unwrap();
    let unused = f.root.join("home/unused-new-hooks");
    let args: Vec<_> = argv
        .iter()
        .map(|a| a.replace("TARGET", unused.to_str().unwrap()))
        .collect();
    let root = f.root.clone();
    let snapshot = || {
        ["home", "repo/.git/config", "repo/hooks", "repo/.git/hooks"].map(|p| tree(&root.join(p)))
    };
    let before = snapshot();
    let journal = f.root.join("calls.tsv");
    fs::write(&journal, "").unwrap();
    let r = f.execute(Action::Git(
        &args.iter().map(String::as_str).collect::<Vec<_>>(),
    ));
    assert_eq!(before, snapshot());
    assert!(!unused.exists());
    assert_eq!(
        fs::read_to_string(journal).unwrap(),
        format!("git\t{}\t{}\n", args.len(), args.join("\t"))
    );
    assert_eq!(r.stderr, "");
    assert_eq!(r.code, if expected.is_some() { 0 } else { 97 });
    assert_eq!(
        r.stdout,
        expected
            .map(|s| format!("{}\n", f.root.join(s).display()))
            .unwrap_or_default()
    );
}
#[test]
fn r01_global() {
    query(
        "R01",
        &["config", "--global", "core.hooksPath"],
        Some("home/global-hooks"),
    )
}
#[test]
fn r02_local() {
    query(
        "R02",
        &["config", "--local", "core.hooksPath"],
        Some("home/local-hooks"),
    )
}
#[test]
fn d01_global_write() {
    query(
        "D01",
        &["config", "--global", "core.hooksPath", "TARGET"],
        None,
    )
}
#[test]
fn d02_local_write() {
    query(
        "D02",
        &["config", "--local", "core.hooksPath", "TARGET"],
        None,
    )
}
#[test]
fn d03_global_unset() {
    query(
        "D03",
        &["config", "--global", "--unset", "core.hooksPath"],
        None,
    )
}
#[test]
fn d04_local_unset_all() {
    query(
        "D04",
        &["config", "--local", "--unset-all", "core.hooksPath"],
        None,
    )
}
#[test]
fn d05_global_add() {
    query(
        "D05",
        &["config", "--global", "--add", "core.hooksPath", "TARGET"],
        None,
    )
}
#[test]
fn d06_override() {
    query(
        "D06",
        &[
            "-c",
            "core.hooksPath=TARGET",
            "config",
            "--get",
            "core.hooksPath",
        ],
        None,
    )
}

// A rejected call still matters when the caller ignores its exit status.
fn reviewed_call(line: &str) -> bool {
    let mut fields = line.split('\t');
    let (Some(tool), Some(argc)) = (fields.next(), fields.next()) else {
        return false;
    };
    let args: Vec<_> = fields.collect();
    if argc.parse::<usize>() != Ok(args.len()) {
        return false;
    }
    match (tool, args.as_slice()) {
        ("git", ["config", "--global" | "--local", "core.hooksPath"]) => true,
        ("git", [verb, ..]) => {
            let read = match *verb {
                "config" => args
                    .iter()
                    .any(|a| matches!(*a, "--get" | "--get-all" | "--get-regexp" | "--list")),
                "init" | "add" | "commit" | "rev-parse" | "diff" | "ls-files" | "status"
                | "check-attr" | "version" | "--version" => true,
                _ => false,
            };
            read && !args.iter().any(|a| {
                matches!(
                    *a,
                    "--no-verify"
                        | "--remove-section"
                        | "--replace-all"
                        | "--add"
                        | "--global"
                        | "--system"
                        | "--file"
                        | "-c"
                ) || a.starts_with("--force")
                    || a.starts_with("--unset")
                    || a.contains("hooksPath=")
            })
        }
        (
            "lefthook",
            ["-h" | "install"]
            | ["run", "pre-commit"]
            | ["run", "--no-auto-install", "pre-commit"]
            | ["run", "pre-commit", "--no-auto-install"],
        )
        | ("launcher" | "route" | "docs" | "xtask-sources" | "commit-files", [])
        | ("doctor", ["--contributor"])
        | ("leaks", ["--staged"])
        | ("secrets", ["git", "--staged", "--no-banner", "--redact", "-l", "warn"]) => true,
        _ => false,
    }
}

#[test]
fn ignored_failures_still_invalidate_the_journal() {
    for extra in [
        "git\t4\tconfig\t--global\t--unset\tcore.hooksPath",
        "git\t2\tcommit\t--no-verify",
        "git\t3\t-c\tcore.hooksPath=unused\tstatus",
        "git\t2\tconfig\t--local",
        "lefthook\t2\tinstall\t--force",
        "lefthook\t1\trun\tpre-commit",
        "unknown\t0",
    ] {
        assert!(!reviewed_call(extra), "{extra}");
    }
}

fn qualify(case: &'static str) {
    let mut f = world(case);
    let bin = f.root.join("bin/lefthook");
    if case == "fallback" {
        fs::remove_file(&bin).unwrap();
    } else {
        let native =
            PathBuf::from(env::var_os("HOOK_327_BINARY").expect("supply pinned Lefthook 2.2.2"));
        let digest = sha(fs::read(&native).unwrap());
        assert!(matches!(
            digest.as_str(),
            "4fbf89eb7748c6aed84d833ee1a29edac48fae614468ca9a82896ec32f2800b6"
                | "049c648578c056a180519c4d8c31d5436dbb9df74369b2e29611aae99d7e9b36"
                | "8dba2a2e5f3e1b5d8b8f27dfee454505730ed42ecc186779c5f45ce59ca94948"
        ));
        f.script("bin/lefthook",&format!("{}case \"$*\" in '-h'|'install'|'run --no-auto-install pre-commit'|'run pre-commit --no-auto-install'|'run pre-commit') ;; *) exit 97;; esac\nexec {} \"$@\"\n",log("lefthook"),quote(&native)));
    }
    let root = f.root.clone();
    let journal = root.join("calls.tsv");
    assert_eq!(
        root.join("home/global-hooks/pre-commit").exists(),
        case != "unverified"
    );
    let snapshot = || ["home", "repo/.git/config", "repo/hooks"].map(|p| tree(&root.join(p)));
    let before = snapshot();
    retain(
        root.join("evidence/native.json"),
        &json!({"before":before,"tools":files(&root.join("bin")),"repo":files(&root.join("repo"))}),
    )
    .unwrap();
    let calls = || {
        let log = fs::read_to_string(&journal).unwrap();
        assert!(log.ends_with('\n'));
        for line in log.split_terminator('\n') {
            assert!(
                reviewed_call(line),
                "unexpected hook journal entry: {line:?}"
            );
        }
        log
    };
    let count = |tag: &str| {
        calls()
            .lines()
            .filter(|l| l.split('\t').next() == Some(tag))
            .count()
    };
    let advice = regex::Regex::new(
        r"(?i)reset-hooks-path|config.*--unset.*core\.hookspath|disabl\w*.*hooks|hooks.*disabled",
    )
    .unwrap();
    if matches!(case, "setup" | "install" | "unverified" | "U08") {
        let r = f.execute(Action::Setup);
        let text = format!("{}\n{}", r.stdout, r.stderr);
        assert_eq!(r.code, if case == "U08" { 9 } else { 0 }, "{text}");
        assert_eq!(count("launcher"), 1);
        assert_eq!(count("doctor"), 1);
        assert_eq!(count("route"), 0);
        assert_eq!(snapshot(), before);
        if case == "U08" {
            assert!(!r.stdout.lines().any(|s| s.starts_with("Ready.")));
        }
        if case != "install" {
            assert_eq!(count("lefthook"), 0);
            assert!(text.lines().any(|l| l
                .contains(root.join("home/global-hooks").to_str().unwrap())
                && l.contains("retained")
                && l.contains("hooks/pre-commit")
                && l.contains("delegation not verified")));
            assert!(!text.contains("lefthook install skipped") && !advice.is_match(&text));
            let claims=regex::Regex::new(r"(delegation|hooks|checks).{0,50}\b(verified|active)\b|\b(verified|active)\b.{0,50}(delegation|hooks|checks)").unwrap();
            assert!(!claims.is_match(
                &text
                    .to_lowercase()
                    .replace("delegation not verified", "")
                    .replace("unverified", "")
            ));
            return;
        }
        let hooks = root.join("repo/.git/hooks");
        assert_eq!(fs::read_dir(&hooks).unwrap().count(), 2, "{}", calls());
        for name in ["pre-commit", "pre-push"] {
            assert_ne!(hooks.join(name).metadata().unwrap().mode() & 0o111, 0);
        }
    }
    let r = f.execute(Action::Git(&["commit", "-m", "Synthetic hook check"]));
    let text = format!("{}\n{}", r.stdout, r.stderr);
    let failed = case == "failed";
    assert_eq!(r.code != 0, failed, "{text}\n{}", calls());
    assert_eq!(count("route"), usize::from(case != "install"));
    assert_eq!(count("secrets"), 1, "{text}");
    assert_eq!(
        calls()
            .lines()
            .filter(|l| l.starts_with("lefthook\t") && l.contains("\trun\t"))
            .count(),
        usize::from(case != "fallback"),
        "{text}"
    );
    if !failed {
        for tag in ["leaks", "docs", "xtask-sources", "commit-files"] {
            assert_eq!(count(tag), 1, "{tag}");
        }
        assert!(!advice.is_match(&text), "{text}");
    }
    assert_eq!(
        f.execute(Action::Git(&["rev-parse", "--verify", "HEAD"]))
            .code
            != 0,
        failed
    );
    assert_eq!(snapshot(), before);
    // Include the final HEAD lookup as well.
    calls();
}
#[test]
fn setup_preserves_route() {
    qualify("setup")
}
#[test]
fn native_commit_no_reset() {
    qualify("commit")
}
#[test]
fn failed_check_stays_failed() {
    qualify("failed")
}
#[test]
fn no_global_normal_install() {
    qualify("install")
}
#[test]
fn no_lefthook_fallback() {
    qualify("fallback")
}
#[test]
fn unverified_not_overclaimed() {
    qualify("unverified")
}
#[test]
fn doctor_failure_propagates() {
    qualify("U08")
}
