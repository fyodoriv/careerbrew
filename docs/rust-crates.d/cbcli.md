# `crates/cbcli/`

- **Package**: `careerbrew-cli`
- **What it is**: the native CLI, binary `careerbrew-native`. Unsupported inputs exit 64 with a repair on stderr. It also builds `review-github-inventory`, the GitHub adapter of a `review_ask_cycle` step (`docs/plugins.md`)
- **Production use**: the installed launcher runs the binary directly. `setup.sh` rebuilds it after each pull (`scripts/rust-shipped-crates.txt`)
