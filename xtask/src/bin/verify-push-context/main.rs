#[path = "../../push_context.rs"]
mod push_context;

use std::process::{Command, ExitCode, Stdio};

fn main() -> ExitCode {
    push_context::command(|| {
        let status = Command::new("scripts/leak-check.sh")
            .stdin(Stdio::null())
            .status()
            .map_err(|_| "pre-push privacy scan unavailable; repair the repository setup")?;
        Ok(ExitCode::from(status.code().unwrap_or(1) as u8))
    })
}
