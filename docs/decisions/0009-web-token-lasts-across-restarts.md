# 0009: The web token lasts across restarts; a separate cookie restores sign-in

Date: 2026-10-22. Status: accepted. Issue #141. Changes the "per-run token" of [0006-web-app-on-python-core](0006-web-app-on-python-core.md).

## Context

The web app made a new random token on every start. A start happens on each careerbrew update, so every open tab and bookmark showed "missing or wrong token" many times a day, and users read that as a broken app. The token check must stay: any web page in the browser can send requests to `127.0.0.1`, and the token is what keeps other sites from reading private data.

## Decision

- One token, kept in `day/web-token.json` (encrypted at rest, like every data file), is reused by every start. A new one comes only from `careerbrew web rotate-token` (confirm-to-run) or after `web_token_max_days` (default 30). A running server reads the file again when it changes, so a rotation signs tabs out without a restart. The server reads the token from the file, never from its environment.
- Every API route still needs the `X-Careerbrew-Token` header. A custom header makes any cross-origin request a CORS preflight, which the server never answers, so no other page can call the API.
- Before an authenticated ping, `open` and `start` check the listener on the connected loopback port. The expected process must belong to this user and run `serve`. Each retry repeats that check.
- A tab that sends the header gets a cookie (`POST /api/session`): host-only for 127.0.0.1, HttpOnly, SameSite=Strict, Path=/, Max-Age until the token expires, named per port. The cookie holds an HMAC-SHA256 value derived from the random token, a purpose label and the server port (#3064). It cannot serve as an API header. A restart on that port preserves it. Rotation or expiry ends it.
- `GET /api/session` restores sign-in for the app’s own pages. The exercises form also accepts the cookie on a same-origin request or a direct browser navigation. These routes share only the root path.
- Cookies ignore the port, so a page on another port of 127.0.0.1 is the same site and its requests carry the cookie. `GET /api/session` therefore refuses any request whose `Sec-Fetch-Site` is not `same-origin` (browsers set it; pages cannot forge it), and every response is `Cross-Origin-Resource-Policy: same-origin`.
- The sign-in page's button (`POST /api/session/open`) needs no token, only `Sec-Fetch-Site: same-origin`. It makes the server open the one-time link in the default browser, as `careerbrew open` does; the reply never holds the token.

## Consequences

- A token is valid for up to 30 days instead of one run, so a leaked token is worth more. It never prints to logs, to `careerbrew serve` without a terminal, or to any URL but the one-time open link, and `rotate-token` ends it at once.
- The request token stays in the tab’s sessionStorage. Older cookies containing the request token are refused. Use `careerbrew open` once to replace one. Browsers without Fetch Metadata cannot restore a bookmark from the cookie.
- The cookie is still sensitive. Browser request metadata does not authenticate a native program. Full isolation requires the browser client to keep a separate restore credential in origin-scoped storage. The Rust change alone does not provide this guarantee.
- `crates/cbcli/tests/web_sign_in.rs` restarts both a plaintext home and an encrypted home. It checks the old tab and the stored token before and after restart.
- `crates/cbcli/tests/step_map_c6_serve.rs` checks that concurrent first opens share one token and a refused listener leaves no server state.
- Browser coverage lives in `web/e2e/signin.spec.ts` and `tests/e2e/us-71-web-sign-in.sh`.
