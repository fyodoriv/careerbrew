# Rust crates, one file per crate

Each Rust workspace crate has one file here, named after its folder
(`crates/vault/` is `vault.md`). A step that adds a crate adds its own file
and edits no shared table, so parallel step pull requests do not conflict
(issue #350). `Cargo.toml` takes every folder under `crates/` as a member
(`crates/*`), so a new crate does not edit it either.

The root `.gitignore` is an allowlist and leaves a new crate out. Stage the
crate's files by name with `git add -f <file>...` instead of adding lines to
it (`crates/feed/`, `crates/live/` and later crates are tracked that way).

A file has a `#` heading with the crate's path, then three fields:

```markdown
# `crates/example/`

- **Package**: `careerbrew-example`
- **What it is**: the rust-NN component that ...
- **Production use**: none: component parity only
```

"Production use" starts with `none` until the crate ships. A crate whose
production use is anything else must be on `scripts/rust-shipped-crates.txt`,
so that setup rebuilds it after a pull (`tests/unit/test_rust_shipped_crates.py`).

Read every crate at once: `cat docs/rust-crates.d/[!R]*.md`.

A folder under `crates/` with no `Cargo.toml` (for example one left behind
after you switch away from a branch that added a crate) stops every `cargo`
command with "failed to load manifest for workspace member". Remove the
folder.
