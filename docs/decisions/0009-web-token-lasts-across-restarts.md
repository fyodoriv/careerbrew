# 0009: The web token lasts across restarts; a cookie only gives it back

Date: 2026-10-22. Status: accepted. Issue #141. Changes the "per-run token" of [0006-web-app-on-python-core](0006-web-app-on-python-core.md).

## Context

The web app made a new random token on every start. A start happens on each careerbrew update, so every open tab and bookmark showed "missing or wrong token" many times a day, and users read that as a broken app. The token check must stay: any web page in the browser can send requests to `127.0.0.1`, and the token is what keeps other sites from reading private data.

## Decision

- Before an authenticated ping, `open` and `start` check that the expected process owns the loopback listener, belongs to this user and runs the server. They repeat the check on each retry.
- One token, kept in `day/web-token.json` (encrypted at rest, like every data file), is reused by every start. A new one comes only from `careerbrew web rotate-token` (confirm-to-run) or after `web_token_max_days` (default 30). A running server reads the file again when it changes, so a rotation signs tabs out without a restart. The server reads the token from the file, never from its environment.
- Every API route still needs the `X-Careerbrew-Token` header. A custom header makes any cross-origin request a CORS preflight, which the server never answers, so no other page can call the API.
- A tab that sends the header to `POST /api/session` gets host-only cookies for 127.0.0.1. They use HttpOnly, SameSite=Strict and the remaining token lifetime. A reload, new tab or bookmark restores the token from `GET /api/session`.
- Cookies ignore the port, so a page on another port of 127.0.0.1 is the same site and its requests carry the cookie. `GET /api/session` therefore refuses any request whose `Sec-Fetch-Site` is not `same-origin` (browsers set it; pages cannot forge it), and every response is `Cross-Origin-Resource-Policy: same-origin`.
- The sign-in page's button (`POST /api/session/open`) needs no token, only `Sec-Fetch-Site: same-origin`. It makes the server open the one-time link in the default browser, as `careerbrew open` does; the reply never holds the token.

## Browser fallback for #3064

A cookie shared by the restore route and the exercises form required `Path=/`.
Use two paths instead. The browser sends one credential under `/api/session` and a different one under `/exercises`.
Each value is an HMAC-SHA256 of the port and path keyed by the random token.
Neither works as an API header. The exercises value cannot restore a session.
Restarting on the same port preserves both. Rotation or expiry ends both.

An existing root cookie still works until expiry or rotation.
The next successful sign-in or restore on 127.0.0.1 replaces it with a fixed marker and sets the two limited cookies.
The marker grants no access. An old browser profile can still send the old value until it visits the app.

Cookie paths reduce exposure. They cannot isolate ports (RFC 6265 section 8.5).
A program on another port serving a matching path can still receive that credential.
Treat the restore cookie as sensitive as the token. A separate random cookie alone would have the same problem.
Full isolation needs proof from browser storage scoped to the app's origin on each restore and an authenticated way for the HTML exercises form to send that proof.
Keep existing bookmarks and old tabs working during that migration.

## Consequences

- A token is valid for up to 30 days instead of one run, so a leaked token is worth more. It never prints to logs, to `careerbrew serve` without a terminal, or to any URL but the one-time open link, and `rotate-token` ends it at once.
- New sign-ins keep the token in the tab's sessionStorage. The browser cookie store holds only the marker and the two path-specific values.
- A browser that sends no `Sec-Fetch-Site` (older than 2023) still restores from the cookie: the same-origin policy and CORP keep the answer from other pages. Its sign-in page button does not work; the page names `careerbrew open`.
- `crates/cbcli/tests/web_sign_in.rs` restarts both a plaintext home and an encrypted home. It checks the old tab and the stored token before and after restart.
- `crates/cbcli/tests/step_map_c6_serve.rs` checks that concurrent first opens share one token and a refused listener leaves no server state.
- Browser coverage lives in `web/e2e/signin.spec.ts` and `tests/e2e/us-71-web-sign-in.sh`.
