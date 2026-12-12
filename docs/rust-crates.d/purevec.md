# `crates/purevec/`

- **Package**: `careerbrew-purevec`
- **What it is**: the rust-02 pure value vector candidate: sets `clock` (`chrono` =0.4.45 without the `clock` feature, `chrono-tz` =0.10.4), `hash` (`changes._h` over `sha2 =0.10.9`), `paths` (std only) and `settings` (config validators, `DEFAULTS`, pure precedence); `--all` lists them, for `migration verify`, `baseline` and `measure --step rust-02`
- **Production use**: none: component parity only (decide `activate`, 2026-11-18)
