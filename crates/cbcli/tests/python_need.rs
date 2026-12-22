//! The S15 census uses real argv from the step tests and the shipping binary.
mod common;
#[path = "python_need/home.rs"]
mod home;

use careerbrew_cli::{args, registry::Registry};
use careerbrew_web::server::{Owner, ROUTES};
use proc_macro2::{Delimiter, TokenStream, TokenTree};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::process::Command;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{Expr, Lit, Token};

type Cases = BTreeMap<String, Vec<String>>;

// The step tests use slices and vec! with both borrowed and owned
// strings. Bind their per-test paths and variables to a synthetic value.
fn word(expr: &Expr) -> String {
    match expr {
        Expr::Lit(syn::ExprLit {
            lit: Lit::Str(s), ..
        }) => s.value(),
        Expr::MethodCall(call) if call.method == "into" || call.method == "to_owned" => {
            word(&call.receiver)
        }
        _ => "sample".to_owned(),
    }
}

fn rank(words: &[String]) -> (usize, usize) {
    (
        words
            .iter()
            .filter(|w| w.as_str() == "sample" || w.trim().is_empty())
            .count(),
        words.len(),
    )
}

fn consider(words: Vec<String>, reg: &Registry, cases: &mut Cases) {
    if words.iter().any(|w| {
        w.contains("..") || w.starts_with(['/', '~']) || w.contains("://") || w.contains('\0')
    }) {
        return;
    }
    for n in (1..=words.len().min(3)).rev() {
        let name = words[..n].join(".");
        if let Some(best) = cases.get_mut(&name) {
            if name == "plugin.new" && !words.iter().any(|s| s == "--no-prompt") {
                return;
            }
            if words[..n].iter().all(|word| !word.contains('.'))
                && (best.is_empty() || rank(&words) < rank(best))
                && args::parse(reg, &name, &words[n..]).is_some()
            {
                *best = words;
            }
            break;
        }
    }
}

// Walk token groups instead of matching source text. This skips comments
// and handles both raw and escaped Rust strings.
fn collect(tokens: TokenStream, reg: &Registry, cases: &mut Cases) {
    for token in tokens {
        let TokenTree::Group(group) = token else {
            continue;
        };
        if group.delimiter() == Delimiter::Bracket {
            if let Ok(values) =
                Punctuated::<Expr, Token![,]>::parse_terminated.parse2(group.stream())
            {
                consider(values.iter().map(word).collect(), reg, cases);
            }
        }
        collect(group.stream(), reg, cases);
    }
}

fn commands() -> Cases {
    let reg = Registry::load().unwrap();
    let mut cases: Cases = common::routes()
        .into_iter()
        .filter(|(_, route)| route == "native")
        .map(|(name, _)| (name, vec![]))
        .collect();
    let repo = common::repo();
    let files = Command::new("git")
        .current_dir(&repo)
        .args(["ls-files", "--", "crates/cbcli/tests/step_*.rs"])
        .output()
        .unwrap();
    assert!(files.status.success());
    for path in String::from_utf8(files.stdout).unwrap().lines() {
        collect(
            fs::read_to_string(repo.join(path))
                .unwrap()
                .parse()
                .unwrap(),
            &reg,
            &mut cases,
        );
    }
    // These bare routes come from the parity loop, not from literal argv.
    for name in careerbrew_cli::routed::COMMANDS {
        if let Some(words) = cases.get_mut(*name) {
            *words = common::argv(name).into_iter().map(String::from).collect();
        }
    }
    // cli.rs exercises actions. step_rust04::scan pushes each file
    // separately. In step_rust15 /synth-missing names a step, not a path.
    for (name, args) in [
        ("actions", &["actions"][..]),
        ("privacy.scan", &["privacy", "scan", "--file", "sample"]),
        (
            "day.question.add",
            &["day", "question", "add", "/synth-missing", "q"],
        ),
    ] {
        if let Some(words) = cases.get_mut(name) {
            *words = args.iter().map(|s| s.to_string()).collect();
        }
    }
    assert!(!cases.is_empty(), "no native routes");
    for (name, words) in &cases {
        assert!(!words.is_empty(), "missing step argv for {name}");
        if name != "actions" {
            assert_eq!(
                careerbrew_cli::command_name(words),
                Some(name.as_str()),
                "invalid step argv for {name}"
            );
        }
    }
    cases
}

const TABLE: &str = "config/python-need.csv";

fn row(table: &mut String, command: &str, home: &str, reason: &str) -> usize {
    let needs = matches!(reason, "exit-64" | "python-exec" | "forwarded");
    let result = if needs { "python" } else { "native" };
    // Domain errors (for example, an absent record) are still native.
    // Their exit status can differ between platforms and installations.
    let reason = match reason {
        "ok" | "native-error" => "handled",
        other => other,
    };
    table.push_str(&format!("{command},{home},{result},{reason}\n"));
    usize::from(needs)
}

fn measure(cases: &Cases) -> String {
    let mut table = String::from("command,home,result,reason\n");
    for kind in ["init", "plugin", "tty"] {
        let h = home::snapshot(kind == "plugin");
        let mut cli = 0;
        for (name, words) in cases {
            common::restore(&h);
            let reason = home::run(&h, Command::new(common::BIN).args(words), kind == "tty");
            cli += row(&mut table, name, kind, reason);
        }
        let mut web = 0;
        for route in ROUTES {
            let command = format!(
                "{} {}{}",
                route.method,
                route.path,
                if route.prefix { "*" } else { "" }
            );
            let reason = match route.owner {
                Owner::Python(_) => "forwarded",
                Owner::Ported(_) => "ported",
                Owner::Native => "native-route",
            };
            web += row(&mut table, &command, kind, reason);
        }
        // day.watch in the step tests asks for status. Starting the separate
        // loop is the operation in us-23-day-watch.sh.
        common::restore(&h);
        let reason = home::run(
            &h,
            Command::new(common::BIN).args(["day", "watch", "on", "--interval", "1"]),
            kind == "tty",
        );
        let watcher = row(&mut table, "watcher", kind, reason);
        println!(
            "{kind}: {cli}/{} CLI + {web}/{} web + {watcher} watcher = {} need Python",
            cases.len(),
            ROUTES.len(),
            cli + web + watcher
        );
    }
    table
}

fn refusals(table: &str) -> BTreeSet<(&str, &str)> {
    table
        .lines()
        .skip(1)
        .filter_map(|line| {
            let mut fields = line.split(',');
            let command = fields.next().unwrap();
            let home = fields.next().unwrap();
            (fields.next().unwrap() == "python").then_some((command, home))
        })
        .collect()
}

fn check(previous: &str, current: &str) -> Result<(), String> {
    let old = refusals(previous);
    let new = refusals(current);
    let added: Vec<_> = new.difference(&old).collect();
    if !added.is_empty() {
        return Err(format!("new Python dependencies: {added:?}"));
    }
    Ok(())
}

fn check_base(current: &str) {
    // A PR cannot raise the limit by editing its own table. The hosted
    // checkout has full history. The first census has no table on main.
    if std::env::var("GITHUB_BASE_REF").is_ok_and(|s| !s.is_empty()) {
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .current_dir(common::repo())
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "cannot read census base");
            String::from_utf8(out.stdout).unwrap()
        };
        let base = git(&["merge-base", "HEAD", "origin/main"]);
        if !git(&["ls-tree", "--name-only", base.trim(), "--", TABLE]).is_empty() {
            check(
                &git(&["show", &format!("{}:{TABLE}", base.trim())]),
                current,
            )
            .unwrap();
        }
    }
}

#[test]
fn census() {
    let start = std::time::Instant::now();
    let cases = commands();
    let current = measure(&cases);
    println!(
        "{} commands in three homes in {:.1}s",
        cases.len(),
        start.elapsed().as_secs_f64()
    );
    check_base(&current);
    let path = common::repo().join(TABLE);
    if std::env::var("CAREERBREW_WRITE_PYTHON_NEED").as_deref() == Ok("1") {
        assert!(
            std::env::var_os("GITHUB_ACTIONS").is_none(),
            "CI must check the committed table"
        );
        if path.exists() {
            check(&fs::read_to_string(&path).unwrap(), &current).unwrap();
        }
        fs::write(path, current).unwrap();
    } else {
        let expected = fs::read_to_string(path).unwrap();
        check(&expected, &current).unwrap();
        assert!(
            expected == current,
            "stale census: run cargo xtask python-need --write"
        );
    }
}

#[test]
fn planted_refusal_fails_even_if_another_disappears() {
    let header = "command,home,result,reason\n";
    let mut baseline = header.to_owned();
    row(&mut baseline, "actions", "init", "ok");
    row(&mut baseline, "init", "init", "exit-64");
    let mut planted = header.to_owned();
    let h = home::snapshot(false);
    let refusal = home::run(&h, Command::new("/bin/sh").args(["-c", "exit 64"]), false);
    row(&mut planted, "actions", "init", refusal);
    row(&mut planted, "init", "init", "ok");
    assert!(check(&baseline, &planted).unwrap_err().contains("actions"));
    assert!(check(&baseline, header).is_ok());
    assert!(check(header, &planted).is_err());
}

#[test]
fn successful_parent_cannot_hide_python() {
    let h = home::snapshot(false);
    for script in [
        "python3; exit 0",
        r#""$CAREERBREW_NATIVE_PYTHON" || exit 0"#,
    ] {
        let mut cmd = Command::new("/bin/sh");
        let reason = home::run(&h, cmd.args(["-c", script]), false);
        assert_eq!(reason, "python-exec");
        assert_eq!(row(&mut String::new(), "actions", "init", reason), 1);
    }
}
