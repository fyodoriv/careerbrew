# 0009: Web sign-in survives restarts and stays on its port

Date: 2026-10-22. Status: accepted. Issue #141. Changes the "per-run token" of [0006-web-app-on-python-core](0006-web-app-on-python-core.md).

## Context

The web app made a new random token on every start. A start happens on each careerbrew update, so every open tab and bookmark showed "missing or wrong token" many times a day, and users read that as a broken app. The token check must stay: any web page in the browser can send requests to `127.0.0.1`, and the token is what keeps other sites from reading private data.

## Decision

- Before an authenticated ping, `open` and `start` check that the expected process owns the loopback listener, belongs to this user and runs the server. They repeat the check on each retry.
- One token, kept in `day/web-token.json` (encrypted at rest, like every data file), is reused by every start. A new one comes only from `careerbrew web rotate-token` (confirm-to-run) or after `web_token_max_days` (default 30). A running server reads the file again when it changes, so a rotation signs tabs out without a restart. The server reads the token from the file, never from its environment.
- Every API route still needs the `X-Careerbrew-Token` header. A custom header makes any cross-origin request a CORS preflight, which the server never answers, so no other page can call the API.
- A tab with the token sends it to `POST /api/session`. The server returns a host-only HttpOnly, SameSite=Strict cookie limited to `/api/session` on 127.0.0.1 and a separate `X-Careerbrew-Proof` response header. The cookie lasts for the remaining token lifetime.
- Cookies ignore the port, so a page on another port of 127.0.0.1 is the same site and its requests carry the cookie. `GET /api/session` therefore refuses any request whose `Sec-Fetch-Site` is not `same-origin` (browsers set it; pages cannot forge it), and every response is `Cross-Origin-Resource-Policy: same-origin`.
- The sign-in page's button (`POST /api/session/open`) needs no token, only `Sec-Fetch-Site: same-origin`. It makes the server open the one-time link in the default browser, as `careerbrew open` does; the reply never holds the token.

## Port isolation (#3064)

Browsers send cookies to matching paths on every port of a host (RFC 6265 section 8.5).
A cookie alone must therefore be insufficient to restore a session.
The server derives two independent values with HMAC-SHA256 keyed by the random token.
Each input names the server port and a separate purpose, cookie or origin.
Neither value works as an API token.

The app saves the proof in localStorage for its origin (scheme, host and port) in this browser profile.
A new tab or bookmark sends it as a header on a same-origin request to `GET /api/session`.
The server checks both values against the same token snapshot.
A different port cannot read the proof. The restore request refuses redirects.
Restarting on the same port preserves both values. Rotation and expiry invalidate both.
The app removes a refused proof on a 401 response. Clearing site data removes both. If browser storage is unavailable, the current tab can still use its token.

A navigation to `/exercises` loads the app shell. It fetches the form and prompt with the tab's token first.
It restores the session only if the tab has no token or the request returns 401.
If site storage fails, a signed-in tab can keep working. The sign-in and exercise pages explain how to allow storage for new tabs.
An ordinary form submission goes through the same steps. No exercise cookie is needed.
The shared request deadline covers both sign-in and the exercise response body.
A timeout shows the retry advice. Other failures show only a known repair or a fixed next step for that status.

A browser with a pre-upgrade root cookie can still restore until expiry or rotation.
The first successful sign-in or legacy restore deletes that cookie and issues both new values.
Until migration, the browser may still send its old root credential to other ports.
This does not protect against a program taking over the app's own origin when the server stops.

## Consequences

- A token is valid for up to 30 days instead of one run, so a leaked token is worth more. It never prints to logs, to `careerbrew serve` without a terminal, or to any URL but the one-time open link, and `rotate-token` ends it at once.
- New sign-ins keep the token in the tab's sessionStorage. The cookie store holds only one half of the restore credentials.
- A browser that sends no `Sec-Fetch-Site` (older than 2023) still restores with both credentials: the same-origin policy and CORP keep the answer from other pages. Its sign-in page button does not work; the page names `careerbrew open`.
- `crates/cbcli/tests/web_sign_in.rs` restarts both a plaintext home and an encrypted home. It checks the old tab and the stored token before and after restart.
- `crates/cbcli/tests/step_map_c6_serve.rs` checks that concurrent first opens share one token and a refused listener leaves no server state.
- Browser coverage lives in `web/e2e/signin.spec.ts` and `tests/e2e/us-71-web-sign-in.sh`.
