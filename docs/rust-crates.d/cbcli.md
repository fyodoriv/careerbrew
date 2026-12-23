# `crates/cbcli/`

- **Package**: `careerbrew-cli`
- **What it is**: the rust-03 native CLI pilot, binary `careerbrew-native`: `actions [name] [--json]` and static `-h/--help` from the compiled-in registry; exit 64 for anything else. It also builds `review-github-inventory`, the GitHub adapter of a `review_ask_cycle` step (`docs/plugins.md`)
- **Production use**: active since 2026-11-19: `cli.main` routes `actions` native by default (`config/native-routes.txt`); every other action defaults to Python. Rollback: `CAREERBREW_ROUTE_ACTIONS=python` or `CAREERBREW_NATIVE=off`. `setup.sh` rebuilds it after each pull (`scripts/rust-shipped-crates.txt`)
