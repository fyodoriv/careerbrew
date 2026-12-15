# `crates/workexec/`

- **Package**: `careerbrew-workexec`
- **What it is**: the rust-16 step proofs, timeouts and retries, step timing, loop records, pass lock, self-rearming watch loop with supplied plan and live result, catch-up claim, wrap-up control and goal/cron warning, and the synthetic `workexec-component` transport
- **Production use**: none: the standalone `workexec-component` binary is for synthetic comparisons only.
- **Library use**: setup rebuilds this library as a dependency of `crates/cbcli`. The CLI uses the executor for the startup probe, loop records and shutdown, busy passes, current catch-up checks, history, step checks and wrap-up controls. Python runs due passes and signals active watchers.
