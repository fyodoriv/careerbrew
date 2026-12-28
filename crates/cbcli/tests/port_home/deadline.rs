//! Run the same CLI dispatcher in an isolated test process. Only the test
//! executable understands the extra libtest filter or supplies a short wait.
use super::port_home::{Home, Ran};
use std::process::Command;
use std::time::Duration;

const CHILD: &str = "short-wait-child";

/// Re-enter the current test with the CLI's synthetic home and environment.
pub fn command(source: Command) -> Command {
    let mut child = Command::new(std::env::current_exe().unwrap());
    child.env_clear();
    for (name, value) in source.get_envs() {
        if let Some(value) = value {
            child.env(name, value);
        }
    }
    child.args(["--exact", std::thread::current().name().unwrap(), CHILD]);
    child
}

/// Check the real budget at the wait site before substituting a shorter one.
pub fn in_child(args: &[&str], shorten: fn(Duration) -> Duration) {
    if !std::env::args().any(|arg| arg == CHILD) {
        return;
    }
    let env = careerbrew_cli::Env {
        columns: None,
        stdout_is_terminal: false,
        caps: careerbrew_cli::events::Caps::from_env(|key| std::env::var(key).ok()),
    };
    let argv = args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
    let outcome = careerbrew_workday::with_wait_limit(shorten, || careerbrew_cli::run(&argv, &env));
    let result = (outcome.code, outcome.stdout, outcome.stderr);
    let path = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
    std::fs::write(
        path.join("cli-result.json"),
        serde_json::to_vec(&result).unwrap(),
    )
    .unwrap();
    std::process::exit(0);
}

pub fn result(home: &Home) -> Ran {
    let bytes = std::fs::read(home.base.join("cli-result.json")).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[allow(dead_code)]
pub fn run(home: &Home, now: &str, envs: &[(&str, &str)]) -> Ran {
    let output = command(home.command(now, envs, &[])).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    result(home)
}
