//! The leak check's own program (#3179): `privacy scan` and nothing else. It
//! answers only a scan that finishes. For everything else (help, a wrong
//! word, an unreadable input, `--show` with no terminal) it exits `FULL`
//! before it prints, and `scan_cache.rs` runs `careerbrew-native`, so those
//! texts and exit codes have one source.
use careerbrew_setup::{entry, scan};
use std::io::Write;

/// Also named in `crates/cbcli/src/scan_cache.rs`.
const FULL: i32 = 75;

#[derive(Default)]
struct Words {
    files: Vec<String>,
    repo: Option<String>,
    staged: bool,
    show: bool,
}

/// The exact forms only: anything else is the full program's to read.
fn words(args: &[String]) -> Option<Words> {
    let [privacy, verb, rest @ ..] = args else {
        return None;
    };
    if privacy != "privacy" || verb != "scan" {
        return None;
    }
    let mut out = Words::default();
    let mut rest = rest.iter();
    while let Some(word) = rest.next() {
        let (flag, value) = match word.split_once('=') {
            Some((flag, value)) => (flag, Some(value.to_owned())),
            None => (word.as_str(), None),
        };
        match (flag, value) {
            ("--staged", None) => out.staged = true,
            ("--show", None) => out.show = true,
            ("--repo" | "--file", value) => {
                let value = match value {
                    Some(value) => value,
                    None => rest.next().filter(|next| !next.starts_with('-'))?.clone(),
                };
                if flag == "--repo" {
                    out.repo = Some(value);
                } else {
                    out.files.push(value);
                }
            }
            _ => return None,
        }
    }
    Some(out)
}

fn run() -> Option<i32> {
    let started = std::time::Instant::now();
    // The same start as `careerbrew-native`, in the same order.
    entry::drop_unmarked_switches();
    careerbrew_vault::checkout::exe();
    entry::fold_dot_steps();
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|word| word.into_string())
        .collect::<Result<_, _>>()
        .ok()?;
    if args == ["--version"] {
        println!("careerbrew {}", entry::version());
        return Some(0);
    }
    let words = words(&args)?;
    if std::env::var_os("CAREERBREW_OWNER_PROOF").is_some() {
        return None;
    }
    let caps = entry::Caps::from_env(|key| std::env::var(key).ok());
    if let Some(home) = &caps.home {
        // No thread has started.
        std::env::set_var("CAREERBREW_HOME", home);
    }
    let root = caps.data_root()?;
    if std::env::var_os("CAREERBREW_HOME").as_deref() != Some(root.as_os_str()) {
        return None;
    }
    let (answer, warnings) = careerbrew_vault::settings::with_repairs(|| {
        let (terms, ties) = scan::all_terms(&root)?;
        let request = scan::Request {
            files: &words.files,
            repo: words.repo.as_deref(),
            staged: words.staged,
            show: words.show,
        };
        scan::run(&request, &root, &terms, ties).ok()
    });
    let answer = answer?;
    let mut stdout = std::io::stdout().lock();
    if stdout
        .write_all(answer.stdout.as_bytes())
        .and_then(|()| stdout.flush())
        .is_err()
    {
        return Some(1);
    }
    let _ = std::io::stderr().write_all(warnings.as_bytes());
    let ms = started.elapsed().as_millis() as u64;
    entry::emit_command(&caps, "privacy.scan", answer.code == 0, ms);
    Some(answer.code)
}

fn main() {
    std::process::exit(run().unwrap_or(FULL));
}
