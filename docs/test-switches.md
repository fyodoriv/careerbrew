# Test switches

Some `CAREERBREW_*` environment switches exist only for tests.
A released program obeys them only in a marked test home (#1577).

## The rule

- The mark is an empty regular file `.<name>.careerbrew-test-owner` beside the data root `<name>`. The data root must not be a symlink.
- `careerbrew-native` and `careerbrew-sponsors-count` check the mark first. In an unmarked home they remove every test-only switch from their environment, and child programs do not get them.
- The list is `SWITCHES` in `crates/vault/src/test_home.rs`.
- Tests mark their home with `careerbrew_vault::test_home::marked`. Shell and browser fixtures write the empty file.
- `CAREERBREW_TEST_OWNER=1` needs the same mark, as before (#1462).
- Component, test and developer programs (`*-component`, exercise runners, `fake-judge`, `eval-cases`, `card-refresh`) do not check the mark. They are not installed entry points.
- A new switch that only a test sets goes into `SWITCHES` and into this table.

## Works only with the mark

| Switch (`CAREERBREW_` prefix) | Read in (`crates/`) | What it changes |
|---|---|---|
| `NOW` | `career`, `cbcli/steps` and others | The clock: dates that the program shows and saves |
| `TEST_LOCALTIME` | `projects/zone.rs` | The local time zone file |
| `TEST_SCREEN_DEADLINE` | `cbcli/src/steps/work_label.rs` | The value `short` sets a two-second task screening deadline in marked owner fixtures |
| `TEST_WATCH_CLOCK` | `cbcli/steps/rust16_watch.rs` | The day watcher's clock |
| `TEST_BUSINESS` | `day`, `sessions`, `workday` | Which text counts as business text, so what redaction and backup keep |
| `HTTP_FIXTURES` | `cbcli`, including `sponsors-count` | Network answers come from files |
| `SERVE_TOKEN` | `cbcli/steps/rust28a.rs`, `web/backend.rs` | A fixed web access token |
| `RELOAD_PRECHECK` | `cbcli/steps/watch_loop.rs` | The check before the watcher reloads |
| `TURN_LIMIT_S` | `cbcli/steps/watch_loop.rs` | The time limit of one watcher turn |
| `LINKEDIN_UPSTREAM` | `cbcli/linkedin_mcp.rs` | The program that serves LinkedIn requests |
| `LINKEDIN_MIN_GAP` | `cbcli/linkedin_mcp.rs` | The pause between LinkedIn requests |
| `LEVELS_URL` | `cbcli/steps/rust19levels.rs` | The pay-data address |
| `POSTHOG_API_URL` | `cbcli/steps/rust28g.rs` | The analytics read address |
| `MODEL_SERVERS` | `voice/http.rs`, `cbcli/steps/rust25.rs` | The model server addresses. With a nonempty list, the promotion comparison also gets the transport error class on stderr. |
| `PUBLIC_CARDS` | `cbcli/steps` | The folder of public study cards |
| `EXERCISES` | `cbcli/steps/rust22.rs`, `projects`, `teacher` | The exercise folder |
| `ICLOUD_DIR` | `vault/transfer.rs` | The iCloud backup folder |
| `RUST<n>_*` | the `synthetic.rs` of each crate, `cbcli`, `live`, `feed` | Planted writes, write traces, injected feed and transport failures, platform and address stand-ins |

## Documented settings (they work in every home)

| Switch (`CAREERBREW_` prefix) | Contract |
|---|---|
| `TELEMETRY_URL` | [observability.md](observability.md) |
| `LINKEDIN_STOP_WAIT` | [integrations.md](integrations.md): it can only shorten the waits |
| `READER` | [cashcast.md](cashcast.md), [privacy.md](privacy.md) |
| `CAREER_OPS_DIR` | [career-ops.md](career-ops.md) |
| `CLAUDE_CONFIG`, `CODEX_CONFIG`, `COMMANDS_DIR` | Where the program finds another tool's files ([plugins.md](plugins.md)) |
| `EXTRA_KNOWLEDGE` | [practice.md](practice.md) |
| `NOTIFY`, `BACKUP_DIRS`, `METRICS_DIR`, `PEER_ROOT` | User choices about where output goes |
| `ROUTE_*` | Sends one command back to the Python program |
| `HOME`, `EVENTS`, `KEY_FILE`, `PAIR_KEY_FILE`, `ENCRYPT`, `LLM`, `VERSION`, `POSTHOG_KEY`, `TELEMETRY` | Product settings |

## Set by the program for its own child programs

`CHECK_DAY`, `GROWTH_RANKED`, `NATIVE_*`, `OWNER_PROOF`, `REVIEW_GROUP_OWNER`, `WATCH_NATIVE`, `WATCH_PHASE`, `WATCH_RESUME_COUNT`, `WEB_PARENT_PIPE` stay as they are.
The Python day plan and log name their day in `CHECK_DAY`, which only `work check list` reads.

## Read only by a helper program

`DATA_FIXTURE`, `DATA_REPORT` and `DATA_OWNED` are read only by `vault-store` (`crates/vault/src/bin/vault-store.rs`), which is not an installed entry point.

## Removed

None.
