# `crates/web/`

- **Package**: `careerbrew-web`
- **What it is**: the rust-25 native web front, binary `web-component`: the host, token and cookie checks, `/api/session*`, security headers, `/api/changes`, `/api/tab-key`, static files and the ported views of `views.rs` (`/api/config`, `/api/agents` with its stored runs, `/api/notifications` with stored items while the feed holds no events, and `/api/feed/health` for feed tool sources and their direct receipt with no live adapters), with every other route forwarded to a private `careerbrew serve` through the per-route owner table `server::ROUTES`; `--all` runs the synthetic differential cases
- **Production use**: none: opt-in only, `export CAREERBREW_WEB_BIN=<checkout>/target/release/web-component` (without it a start uses `careerbrew-native`); setup does not rebuild it
