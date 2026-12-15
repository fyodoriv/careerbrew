# `crates/workexec/`

- **Package**: `careerbrew-workexec`
- **What it is**: the rust-16 step proofs, timeouts and retries, step timing, loop records, pass lock, supplied watch pass, catch-up claim, wrap-up control and goal/cron warning, and the synthetic `workexec-component` transport
- **Production use**: the CLI uses the executor for loop records and shutdown, busy passes, current catch-up checks, history, step checks and wrap-up controls. Python runs due passes and signals active watchers.
