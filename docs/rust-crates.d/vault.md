# `crates/vault/`

- **Package**: `careerbrew-vault`
- **What it is**: the `CBV1` codec, key/atomic/lock providers, rust-05f storage readers/writers, receipt IO and adapter-driven `data edit`/`secret set`, rust-05g settings/general-event IO, rust-05h outline/digest/cache helpers, named-user key paths and component `data show`, and rust-05i bulk vault/status operations, boundary-fault controls and dynamic denied-host controls; synthetic `vault-store` transport only
- **Production use**: none: component parity only

The backup commands use `restic.rs` for local snapshots and `snapshots.rs` for target policy, verification, and staged publication. `backup.rs` reads older archives. The old Rust writer now runs only as a synthetic fixture.
