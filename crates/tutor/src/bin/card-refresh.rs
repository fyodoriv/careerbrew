//! Check, export or restore reviewed study cards.
use careerbrew_tutor::refresh::{self, Request};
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

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let Some(request) = parse(&args) else {
        eprintln!("usage: card-refresh check [--list] | export --deck public|private [--topic TOPIC] [--needs] [--explanations] | reapply [--dry-run]");
        return ExitCode::from(2);
    };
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
