//! Check, export or restore reviewed study cards.
use careerbrew_tutor::refresh::{self, Request};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn parse(args: &[String]) -> Option<Request<'_>> {
    let (command, mut flags) = args.split_first()?;
    match command.as_str() {
        "check" if flags.iter().all(|s| s == "--list") => Some(Request::Check {
            list: !flags.is_empty(),
        }),
        "reapply" if flags.iter().all(|s| s == "--dry-run") => Some(Request::Reapply {
            dry_run: !flags.is_empty(),
        }),
        "apply" => {
            let (mut plan, mut dry_run, mut keep) = (None, false, false);
            for arg in flags {
                match arg.as_str() {
                    "--dry-run" => dry_run = true,
                    "--keep" => keep = true,
                    path if plan.is_none() && !path.starts_with('-') => {
                        plan = Some(std::path::Path::new(path))
                    }
                    _ => return None,
                }
            }
            Some(Request::Apply {
                plan: plan?,
                dry_run,
                keep,
            })
        }
        "export" => {
            let (mut private, mut topic) = (None, None);
            let (mut needs, mut explanations) = (false, false);
            while let Some((flag, rest)) = flags.split_first() {
                flags = rest;
                match flag.as_str() {
                    "--needs" => needs = true,
                    "--explanations" => explanations = true,
                    _ => {
                        let (key, val) = match flag.split_once('=') {
                            Some(pair) => pair,
                            None => {
                                let (value, tail) = flags.split_first()?;
                                if value.starts_with("--") {
                                    return None;
                                }
                                flags = tail;
                                (flag.as_str(), value.as_str())
                            }
                        };
                        match (key, val) {
                            ("--deck", "private") => private = Some(true),
                            ("--deck", "public") => private = Some(false),
                            ("--topic", t) => topic = Some(t),
                            _ => return None,
                        }
                    }
                }
            }
            Some(Request::Export {
                private: private?,
                topic,
                needs,
                explanations,
            })
        }
        _ => None,
    }
}

fn data_home(repo: &Path, value: Option<std::ffi::OsString>) -> Option<PathBuf> {
    let Some(value) = value else {
        return Some(repo.join("private"));
    };
    if value.to_string_lossy().trim().is_empty() {
        return None;
    }
    let path = PathBuf::from(value);
    if let Ok(relative) = path.strip_prefix("~") {
        return Some(PathBuf::from(std::env::var_os("HOME")?).join(relative));
    }
    (!path.to_string_lossy().starts_with('~')).then_some(path)
}

#[test]
fn a_missing_override_uses_the_checkout_and_an_empty_one_is_refused() {
    let repo = Path::new("/synthetic/checkout");
    assert_eq!(data_home(repo, None), Some(repo.join("private")));
    assert_eq!(data_home(repo, Some("".into())), None);
    assert_eq!(
        data_home(repo, Some("/synthetic/notes".into())),
        Some(PathBuf::from("/synthetic/notes"))
    );
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if matches!(args.as_slice(), [cmd, flag] if cmd == "check" && matches!(flag.as_str(), "-h" | "--help"))
    {
        println!("usage: card-refresh check [-h] [--list]\n\noptions:\n  -h, --help  show this help message and exit\n  --list      list card ids and reasons (no card text)");
        return ExitCode::SUCCESS;
    }
    if matches!(args.as_slice(), [cmd, flags @ ..] if cmd == "apply" && flags.iter().any(|flag| matches!(flag.as_str(), "-h" | "--help")))
    {
        println!("usage: card-refresh apply [-h] [--dry-run] [--keep] plan\n\npositional arguments:\n  plan\n\noptions:\n  -h, --help  show this help message and exit\n  --dry-run\n  --keep      keep the plan file");
        return ExitCode::SUCCESS;
    }
    let Some(request) = parse(&args) else {
        eprintln!("usage: card-refresh check [--list] | export --deck public|private [--topic TOPIC] [--needs] [--explanations] | apply PLAN [--dry-run] [--keep] | reapply [--dry-run]");
        return ExitCode::from(2);
    };
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let Some(root) = data_home(&repo, std::env::var_os("CAREERBREW_HOME")) else {
        eprintln!("card-refresh: invalid CAREERBREW_HOME");
        return ExitCode::from(2);
    };
    // Set the home once, before opening the vault or starting any worker.
    std::env::set_var("CAREERBREW_HOME", root);
    match refresh::run(request) {
        Ok((clean, report)) => {
            print!("{report}");
            if clean {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(_) => {
            eprintln!("card-refresh: cannot process the deck, rules or review decisions");
            ExitCode::from(2)
        }
    }
}
