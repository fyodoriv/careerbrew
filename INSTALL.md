# Install careerbrew with your AI agent

Choose a workflow in the [ranked feature guide](docs/features.md). The [feature inventory](docs/feature-inventory.md) lists the setup each one needs.

This playbook works in Claude Code, ChatGPT.app Work/Codex, or the Codex CLI.
A person starts it with the prompt at the top of
[README.md](README.md), or with one sentence:

> Install or update careerbrew by following https://github.com/fyodoriv/careerbrew/blob/HEAD/INSTALL.md

It works for a new machine and for an update. It sets up careerbrew for a
user, and, when the person asks, for a contributor too.

Agent: follow the steps below in order. Do not skip the plan or the
questions. Use your structured question tool (`AskUserQuestion` in Claude
Code) when you have one. Give every question its full context: what the
choice is, what each option does, and what changes for the person.

## Check scheduled jobs before updating

This section is only for a Mac that already has careerbrew. For a first installation, skip the update instructions and continue with [Choose where the code goes](#1-choose-where-the-code-goes).

First leave the virtual environment with `deactivate`, or open a shell outside it. Run `hash -r` to clear cached command paths.
Run `command -v careerbrew` and check that the result is `${CAREERBREW_BIN_DIR:-$HOME/.local/bin}/careerbrew` after shell expansion.
Check that `grep -Fx '# careerbrew launcher, written by scripts/install-launcher.sh' "$(command -v careerbrew)"` prints the marker.
If either check fails, stop and correct PATH first. The update removes `.venv/bin/careerbrew`.

On an existing Mac, run `careerbrew checkup --offline` **before** pulling or running the updater. Read its output for “LaunchAgent … uses the Python package”.
The December program lacks this check. On that version or if the inventory is incomplete, inspect each job for calls to Python, uv or the old virtual environment.

```bash
for job in "$HOME"/Library/LaunchAgents/*.plist; do
  [ -f "$job" ] || continue
  if ! plutil -lint "$job" >/dev/null 2>&1; then
    printf '%s unreadable\n' "${job##*/}"
    continue
  fi
  label=$(plutil -extract Label raw -o - "$job" 2>/dev/null) || label=
  present=no
  if program=$(plutil -extract Program raw -o - "$job" 2>/dev/null); then present=yes; else program=; fi
  if args=$(plutil -extract ProgramArguments json -o - "$job" 2>/dev/null); then present=yes; else args=; fi
  if [ "$present" = no ]; then
    printf '%s unreadable\n' "${job##*/}"
    continue
  fi
  matches=$(printf '%s\n' "$program" "$args" | awk '
    { line = tolower($0)
      if (line ~ /python/) py = 1
      if (line ~ /(^|[^[:alnum:]_])uv([^[:alnum:]_]|$)/) uv = 1
      if (line ~ /careerbrew/) cb = 1 }
    END { if (py) printf " python"; if (uv) printf " uv"; if (cb) printf " careerbrew" }')
  if [ -n "$matches" ]; then
    printf '%s %s%s\n' "${job##*/}" "${label:-unlabeled}" "$matches"
  fi
done
```

A job can use `Program`, `ProgramArguments` or both. The check marks a damaged file or a job with neither key as unreadable.
Open each listed file locally to check it. Keep argument and environment values on the Mac.
For each affected careerbrew job, replace the old program and its Python arguments in `ProgramArguments` with the absolute launcher path you verified above. Keep the careerbrew arguments.
If the job also has a `Program` key pointing to Python or uv, change it to the same launcher path.
Replace `FILE` with that job's filename stem. The loaded job uses the plist's `Label`, which can differ from the filename.
Reload the job, then repeat the check above.

```bash
(
  set -eu
  job="$HOME/Library/LaunchAgents/FILE.plist"
  label=$(plutil -extract Label raw -o - "$job")
  domain="gui/$(id -u)"
  if launchctl print "$domain/$label" >/dev/null; then
    launchctl bootout "$domain/$label"
  fi
  launchctl bootstrap "$domain" "$job"
  launchctl print "$domain/$label" >/dev/null
)
```

## Update from a version before 2027

For an existing installation, leave any active virtual environment. Before a manual pull, run these commands from the installed checkout.

```bash
careerbrew day start --update-only
careerbrew --version
```

The December updater needs uv for this last sync. It removes the old package and installs the native launcher.
If the updater reports a missing Python module at exit, run `careerbrew --version`. If it prints the new version, repeat `careerbrew day start --update-only` with the new launcher.
Use `careerbrew update` or the `--force` option only after upgrading.

Repair the launcher if another checkout has local edits that stop the update or any of these symptoms occur.

- “agent commands: install agentbrew”
- `ModuleNotFoundError: No module named 'careerbrew.cli'` from `careerbrew --version` when the old console remains
- “error: `uv run` was recursively invoked 101 times which exceeds the limit of 100”
- `careerbrew --version` does not return within a minute. Stop it with Ctrl-C first.

Repeating the old command cannot repair it. Work from the updated careerbrew checkout. Install agentbrew afterward to refresh your agent commands.

On a **personal Mac** with a sealed `machine.yaml`, no Rust and no working native program, confirm the role and install the launcher in one step. Skip the next two commands.

```bash
scripts/install.sh --role personal
```

For other machines, use these two commands. They work without agentbrew.
On a work machine, get approval for a release download first. After approval, run `git config careerbrew.allowDownload true` in that checkout before the first command.
If downloads are not allowed, install the pinned Rust toolchain for a local build.

```bash
scripts/native-program.sh
scripts/install-launcher.sh --native
```

## 1. Choose where the code goes

Ask: "Where should I put the careerbrew code? It is a git clone; your own
data stays in its `private/` folder, which git never tracks." Options:

- `~/apps/careerbrew` (recommended; matches the agentbrew and dotfiles defaults)
- `~/code/careerbrew`
- Another folder (let the person type a path)

Then clone it, or update it if the folder already holds a clone. An update
keeps `private/` as it is: git never tracks it, and the install below only
adds what is missing. If git asks
for a password, the person is not signed in to GitHub: run `gh auth login`
first.

```bash
git clone https://github.com/fyodoriv/careerbrew.git <DIR>   # or: git -C <DIR> pull --ff-only
```

On a corporate machine that must never push, follow
[docs/corporate-machine.md](docs/corporate-machine.md) from its step 1
instead: it gets the code and blocks pushes first.

## 2. Explain the plan

Tell the person, in your own short words:

- what they need: git, a few minutes, network for the first install, and
  Node.js for the web app (optional).
- what will change: the built web app in `web/dist`,
  the built native program in `target/` (when Rust is installed),
  and their data root (`<DIR>/private`, or `$CAREERBREW_HOME`). Data records
  are encrypted at rest (`docs/privacy.md` lists the plaintext exceptions). Outside the clone, the install writes the data key
  `~/.config/careerbrew/backup.key` and fills the npm cache. The
  contributor setup (`scripts/setup.sh`) also writes the `careerbrew`
  launcher in `~/.local/bin` and fills the Cargo and Playwright caches. The agent step below
  (`agentbrew sync`) also writes commands and skills into each agent's own
  config folder,
- that rerunning the install is safe: it is idempotent,
- how to undo: delete the clone (and `$CAREERBREW_HOME` if they set one). Then
  remove `~/.local/bin/careerbrew` if the setup wrote it, and take careerbrew out of your agentbrew
  setup if you added it. The data key stays in `~/.config/careerbrew/`: keep
  it while any data or backup it sealed remains, and delete it last.

If `git` is missing, help install it first (`scripts/install.sh`
names the command), then show the plan again.

## 3. Ask for preferences

Ask these together, in one round:

1. "Which machine is this? **personal**: job hunt, interview prep, and your
   own work record. **corporate**: a work laptop; job-hunt commands are
   blocked by design and only work features run." Personal (recommended on
   your own computer) / Corporate.
2. "Do you have careerbrew plugins to install, such as your company's plugin
   and a team plugin that extends it? Each is a git URL or a folder; the
   company plugin goes first." None (recommended for a first install) / Add
   them (let the person type each one).
3. "Do you only use careerbrew, or will you also change its code? A
   **contributor** setup adds the browser for the web app's tests and runs
   the fast gate once, so you know your machine can test a change." Use it
   (recommended) / Use and contribute.
4. Corporate only: "What short label should this machine have, so a paired
   personal machine can tell it apart? For example `work-laptop`."

Map the answers to flags: the role → `--role personal|corporate`, each plugin →
`--plugin <url-or-folder>` in the order given, the label → `--label <name>`. Contribute adds step 4b.

## 4. Install

For an update: when `git pull --ff-only` says the checkout has diverged, the
clone holds the history from before 2026-11-12. Follow
[docs/migrate-to-public-history.md](docs/migrate-to-public-history.md) first.

Get a clear yes to the plan, then run from the clone:

```bash
cd <DIR> && scripts/install.sh --role <role> [--plugin <url-or-folder>]... [--label <name>]
```

Always pass `--role` from an agent. Without it, on a terminal, the script asks
for the role itself (Enter keeps the current one); with no terminal it never
waits. Exit 0 means installed, 1 a missing tool or a failed step (the line
before it names the fix), 2 a bad option. On a failure, tell the person what
failed and the fix line, and offer the report in step 8.

New features live only in the native program. The install gets it with
`scripts/native-program.sh`. That builds it when the Rust release in
`rust-toolchain.toml` is installed, with Cargo, rustfmt and Clippy. A first
build takes a few minutes. Without that Rust it downloads the released program.
If no program is available, installation stops with a repair step. The daily refresh (`careerbrew day start --update-only`)
builds or downloads the program again after a pull.

#### Install without a Rust toolchain

The prebuilt program runs without Python or Rust.

- It downloads the program of the newest release that the clone holds, for
  macOS on Apple silicon or Linux on x86-64.
- It checks the SHA-256. A wrong checksum installs nothing from that download. A first install then stops; otherwise the install goes on with what you already have.
- A release that is older than a program you built yourself never replaces it.
  A program built from a commit that is not on `main` gives way to a release
  made after the build.
  The release's commit time is compared with the time the local program file was written.
- With `git config careerbrew.allowDownload true`, a machine downloads even when its role is corporate or cannot be read.
- A sealed `private/machine.yaml` with no program to read it downloads nothing.
  On a personal machine run `scripts/install.sh --role personal`.
- On a corporate machine it downloads only after
  `git -C <DIR> config careerbrew.allowDownload true`
  ([docs/corporate-machine.md](docs/corporate-machine.md)).
- It writes the `careerbrew` command in `~/.local/bin`, which starts the program.
- `target/release/careerbrew-native.release` names the downloaded release.

The program reads its data files (`knowledge/`, `config/`) from the clone, so
keep the clone. Each downloaded archive lists the licences of the
crates in the program in `LICENCES.txt`.

The install and the daily refresh also build the web app's pages, when Node.js
is installed (`scripts/build-web.sh`). A failed build keeps the old pages, and
the install and the work day go on. Both the download and the web build
use `shasum` or `sha256sum`. Linux users with GNU coreutils need no extra package.

Then check it: `scripts/doctor.sh` prints one line per check and ends with
the failed count. The installer creates `.metrics/` and `private/`.
If only `.metrics/` is missing, run `mkdir -p .metrics` in the checkout.
This repair works without Rust.

If the native dependency or deployed commands check crashes, the line
shows a Rust error code or a short reason. The crash line recommends
`cargo fetch --locked` only for a missing package. For a compiler error
or unknown failure, run the command on the line locally. Its full output
can contain paths and source code. Keep it out of shared reports.

If you use `local-models`, it reads `.agents/local-models` from this checkout
under its scan roots and keeps the Ollama model during cleanup. Run
`local-models status` to check the reservation. If you change the `local`
route's model in `config/models.yaml`, update the reservation in the same
change. The unit gate checks that the two tags match.

### 4b. Contributor setup (only when the person contributes)

Run from the clone, one at a time:

Setup and doctor require the installed release in `rust-toolchain.toml`, with
Cargo, rustfmt and Clippy in the compiler's installation. They check locally
before setup fetches crates. They never install Rust or its components. Install
missing tools through your approved package manager, then rerun setup. Rustup
discovery disables automatic installation. A direct packaged installation also
works when its compiler is on PATH. Compiler and wrapper environment overrides
must be unset for this readiness check. `SETUP_SKIP_DEPS=1` still checks installed
tools and skips dependency fetching.

This portable check verifies the release and component availability. The
native identity probe separately
checks compiler/Clippy hashes and linkage on supported macOS installations.
Doctor does not build that probe.

```bash
scripts/setup.sh                                  # dev deps, local folders, git hooks, then the doctor
(cd web && npx playwright install chromium)       # the browser the web app's tests use
scripts/check.sh fast                             # the fast gate: lint, types, unit tests
```

On a Mac without Node, run `brew install node`, then rerun setup.
Setup installs the native launcher.
When the legacy launcher still points to a former checkout, setup reinstalls it.

Setup retains an existing Git hook path and names `hooks/pre-commit` as this
repository's entry point. It does not verify that the retained hook calls it.
The repository hook runs Lefthook's configured checks without automatic hook
installation. With no configured path, setup installs the normal local hooks.
If Git cannot read its configuration, setup stops and asks you to repair it;
it does not assume the hook path is absent.

Then point the person at [AGENTS.md](AGENTS.md) (the rules every change
follows) and the task issues (open work: `gh issue list --label tasks.md --state open`). Never push from a corporate machine.

### 4c. Optional artifact-source developer tools

Setup and doctor use the Node range of the pinned career-ops engine (22.13+ on 22.x, or 23.4+). The optional source-preflight fixture needs Node
24.15+ below 25 and npm 12.2.1. Its three parsers and lock live only in
`evals/fixtures/artifact-proof/source-preflight-v3-tools`; do not install them
in `web/` or reuse a shared modules folder. After the reviewed installation,
run `CAREERBREW_CHECK_ARTIFACT_PREFLIGHT=1 scripts/doctor.sh`. It checks the
isolated manifest, lock and installed versions without importing a parser.
The default doctor does not require these tools. Readiness is not source,
image, browser or reader qualification; use the registered source-only gates
only after source review and execution release.

## 5. Check and fix

For a user installation, put the installed launcher on PATH and run the standard check below.
Contributor setup and the repository checkup run `scripts/doctor.sh --contributor` to also check for gitleaks and the `.metrics/` folder that holds check results.

Run `scripts/doctor.sh`. Fix every failing line with the person: each line
names its fix. Run the doctor again until it ends with 0 failed, or until
the only failures need the person (a token, a password); say which.

For configured agent clients, the doctor checks CLI availability and local
credentials with `claude auth status --json` or `codex login status`. Each
probe has a limit of two seconds and prints only a status, never account details.
An `unknown` result needs a local retry or CLI repair; the doctor never starts
login or a model call. Optional and opted-out clients do not need authentication
for shell-only use. Credential presence does not prove service access, GUI
account settings, or effective permissions.

Read [the host guide](docs/agent-hosts.md) for the configured shared memory
requirement. A failed configured recall blocks context-dependent readiness
until repair and a successful retry; deterministic CLI-only setup can continue.
Use `/work app` in Claude Code. In ChatGPT.app Work/Codex, find the deployed
native entry through `agentbrew commands list --json`; use the careerbrew CLI
if the host does not expose that skill. Both follow this same playbook.

For agent workflows, install agentbrew through its setup guide, then run
`agentbrew sync` from this checkout. The Agentfile declares commands and all current
and future published `careerbrew-*` skill folders for both primary hosts. The
doctor requires actual commands, native wrappers and skill resources for configured
clients; a successful sync alone does not prove readiness. Preserve owner edits and
resolve reported source collisions before continuing. Careerbrew owns `/work`;
its plugin steps remain canonical private resources. Shell-only use can omit agent
deployment when neither primary client is configured.

## 6. Audit what the machine already has

List the career skills and commands already on this machine (for Claude
Code: `~/.claude/skills/` and `~/.claude/commands/`; `agentbrew status
--verbose` shows where each comes from). Compare each one with careerbrew's
`skills/` and `commands/`. For each, propose one action and let the person
choose:

- **adopt**: careerbrew already does it; remove the local copy,
- **merge**: the local copy does something careerbrew does not; offer to
  add it to careerbrew (a skill, a command, or a CLI action),
- **keep**: it is not career work.

From now on, extend careerbrew instead of building local copies.

## 7. Start careerbrew for the first time

Run `/work app` (or `scripts/native.sh` in the clone). It starts the
watcher and the web app, refreshes, and prints what needs the person:
questions, proposals, and the next action. Walk the person through that
first screen, one item at a time: answer the questions with them, show the
web app link it printed, and do the next action it names (often: connect a
work tool, or `careerbrew init` and `careerbrew data edit profile.yaml`).

## 8. Finish

Tell the person:

- the next step the install printed (connect a work tool, then open the web
  app); `scripts/native.sh` starts everything and prints what needs them; on a
  corporate machine, follow
  [docs/corporate-machine.md](docs/corporate-machine.md) until
  `scripts/native.sh machine ready` says `corporate readiness: N/N`,
- `scripts/native.sh actions` lists every action, and the web app runs each
  one too,
- list anything in the install or the doctor that could work better, and
  offer an issue or a PR for each one,
- if anything in the install was wrong or confusing, the author is glad to
  hear it ([CONTRIBUTING.md](CONTRIBUTING.md#report-problems-and-ideas)).
  Offer to report it: `agentbrew report --repo fyodoriv/careerbrew` scrubs
  private details and shows the exact text before anything is posted; post
  only after the person says yes. Never include anything from `private/`. If
  they want to fix it themselves, offer to do it with them: a branch, the
  fix with a test and the docs, `scripts/check.sh`, then
  `agentbrew contribute` (it forks the repo and opens the PR).

## Fixed Linux observer preparation

The native developer observer uses the existing locked Serde 1.0.229 packages
with derive enabled. Doctor checks its direct dependency declaration using
`cargo metadata --locked --offline --no-deps --format-version 1`; it does not
build the observer or start Docker. Fetch the lockfile dependencies with
`cargo fetch --locked` if the offline cache is missing. The fixed Linux/arm64
observer protocol remains
a separate capability check. It does not qualify CPU/RSS measurements.

### Start with no Python (#2245)

Only learner exercises need Python. On macOS, install it with `brew install python`.
Use `python3 -m venv ~/.careerbrew-practice`, then `source ~/.careerbrew-practice/bin/activate` and `python3 -m pip install ruff`.
Start careerbrew from that shell. Exercises use the first python3 on PATH.
If Ruff cannot run, the grade reports the skipped readability check.

For an older checkout, follow [Update from a version before 2027](#update-from-a-version-before-2027) first.

For reports, install telemetry, the LinkedIn MCP server and the doctor, install the native program first. Run `scripts/native-program.sh` to build it or obtain an allowed release. Missing programs stop these helpers. If telemetry cannot run, it stays silent and leaves the setup exit code unchanged.
`~/.local/bin/careerbrew` starts the built native program, so a start needs no Python.
Run `scripts/install-launcher.sh` after installing the program. A first install exits with code 1 and writes no launcher if the program cannot start.
If the binary is missing or cannot run, the launcher exits with code 1. Run `scripts/native-program.sh` in the checkout and retry.
Unsupported inputs return exit 64 and print a repair message. The launcher never retries a command through uv.
The watcher retries unsupported turns at the configured interval. Quiet, successful turns increase the wait. Web requests receive the refusal as JSON.
The native build locks the checkout and stages all programs before switching releases.
If a helper copy fails, free disk space and retry `scripts/build-native.sh`. The next build checks freshness and removes interrupted staging folders.

### Roll back to the previous release

The [rollback pin](config/rollback-commit.txt) selects the revision that checks saved command approvals and accepts older proof IDs.
Without Rust, that exact commit needs a release tag and a program for your platform. If either is missing, install the pinned Rust tools to build locally.
Stop the web server. Quit agents that run careerbrew.
If the program starts, run `careerbrew day watch off` and then `careerbrew config` alone. If the config command fails, stop and repair it first.
If the program cannot start at all, stop any running watcher and continue with the rollback block. Do the following settings check with the rollback launcher immediately after the block instead.

Record the value and source shown by `careerbrew config | awk '$1 == "day_branch_return" {print $2, $3}'`.
If the filter prints nothing after a successful config read, the setting is off.
If enabled, run `careerbrew config set day_branch_return false` so the updater cannot switch to main before reading the pin.
Use Bash in the original checkout with uv, Node.js and npm installed. If you use a custom data folder, set `CAREERBREW_HOME` to it before you start.
The commands resolve the existing folder before changing directories. They put that choice in the rollback launcher so a new shell or agent uses the same records.
On a work machine, get approval **before starting the block** for all downloads, including uv, Cargo, npm and the native program. Only after approval, run `git config careerbrew.allowDownload true` in the original checkout.
If the current program cannot read the machine settings, answer `personal` only on a personal Mac to allow downloads. On a work machine, answer `work` to try the cached dependencies with Rust. Without Rust or with missing dependencies, get approval before enabling downloads.
The rollback launcher starts the checked native program directly so saved checks still need approval, backups can be verified and old proof IDs still work.
Do not run the installer first. The block prepares a temporary launcher and replaces the installed one only after all checks pass.
The old server needs its own web pages. Build them in the rollback checkout and check the homepage before switching the launcher.

```bash
(
  set -eu
  current=$PWD
  original=${CAREERBREW_HOME-"$PWD/private"}
  if [ -z "$original" ]; then
    echo 'CAREERBREW_HOME is empty. Set it to the existing data folder or unset it.' >&2
    exit 1
  fi
  case "$original" in
    "~") original="$HOME" ;;
    "~/"*) original="${HOME%/}/${original#??}" ;;
    "~"*) echo 'Use ~ or ~/ followed by the folder name, or set an absolute path.' >&2; exit 1 ;;
  esac
  original=$(cd -- "$original" && pwd -P)
  export CAREERBREW_HOME="$original"
  bin=${CAREERBREW_BIN_DIR:-$HOME/.local/bin}
  mkdir -p "$bin"
  bin=$(cd "$bin" && pwd -P)
  launcher="$bin/careerbrew"
  marker='# careerbrew launcher, written by scripts/install-launcher.sh'
  if test -e "$launcher"; then grep -Fxq "$marker" "$launcher"; fi
  stage=
  hint='Keep the previous rollback folder. Use a fresh clone in another parent folder with CAREERBREW_HOME set to your existing absolute path.'
  trap 'if [ "$?" -ne 0 ]; then echo "Rollback stopped. $hint" >&2; fi
        if [ -n "$stage" ]; then rm -f "$stage/careerbrew"; rmdir "$stage"; fi' EXIT
  pin=$(git rev-parse --verify "$(cat config/rollback-commit.txt)^{commit}")
  if ! git show-ref --verify --quiet refs/heads/careerbrew-pin; then
    git branch careerbrew-pin "$pin"
  fi
  test "$(git rev-parse refs/heads/careerbrew-pin)" = "$pin"
  common=$(git rev-parse --path-format=absolute --git-common-dir)
  if ! test -e ../careerbrew-rollback; then
    hint='Check free disk space and run git worktree list to locate any previous rollback checkout.'
    git worktree add --track -b careerbrew-rollback ../careerbrew-rollback careerbrew-pin
  fi
  cd ../careerbrew-rollback
  test -f .git
  test "$(git rev-parse --path-format=absolute --git-common-dir)" = "$common"
  test "$(git symbolic-ref HEAD)" = refs/heads/careerbrew-rollback
  test "$(git rev-parse --symbolic-full-name '@{u}')" = refs/heads/careerbrew-pin
  test "$(git rev-parse HEAD)" = "$pin"
  git diff --quiet HEAD --
  unset CAREERBREW_NATIVE_BIN CAREERBREW_WEB_BIN CAREERBREW_MACHINE_ROLE
  role=
  offline_hint=
  if [ -e "$original/machine.yaml" ] && [ "$(git config --get careerbrew.allowDownload || true)" != true ]; then
    hint='For a corporate machine or unreadable role, get approval for downloads first. Only after approval, run git config careerbrew.allowDownload true in the original checkout and repeat the block.'
    if shown=$(CAREERBREW_NATIVE_REPO="$current" "$current/target/release/careerbrew-native" machine show 2>/dev/null); then
      case "${shown%%$'\n'*}" in
        "role: personal label:"*) role=personal ;;
        *) exit 1 ;;
      esac
    else
      printf 'Cannot read machine settings. Type personal to allow downloads on a personal Mac, or work for offline setup: ' >&2
      read -r answer || answer=
      case "$answer" in
        personal) role=personal ;;
        work|"")
          (source scripts/rust-readiness.sh && rust_readiness) >/dev/null 2>&1 || exit 1
          export UV_OFFLINE=1 CARGO_NET_OFFLINE=true npm_config_offline=true
          offline_hint='Offline setup failed. Get approval for downloads, then run git config careerbrew.allowDownload true in the original checkout and repeat the block.'
          ;;
        *) exit 1 ;;
      esac
    fi
  fi
  if ! (source scripts/rust-readiness.sh && rust_readiness) >/dev/null 2>&1 &&
     ! bash scripts/build-native.sh --check-source; then
    hint='No release tag points to the rollback pin. Fetch release tags with git fetch --tags origin or install the pinned Rust toolchain and retry.'
    if [ -z "$(git tag --points-at "$pin" --list 'v[0-9]*')" ]; then
      GIT_TERMINAL_PROMPT=0 git fetch --quiet --tags origin
      test -n "$(git tag --points-at "$pin" --list 'v[0-9]*')"
    fi
  fi
  hint="${offline_hint:-Check the network and disk space, then retry from the original checkout.}"
  uv sync --locked
  hint='Check the launcher folder permissions and free disk space, then repeat the block.'
  stage=$(mktemp -d "$bin/.rollback.XXXXXX")
  export CAREERBREW_BIN_DIR="$stage"
  hint="${offline_hint:-Reconnect or install the pinned Rust tools, then retry.}"
  CAREERBREW_MACHINE_ROLE="$role" scripts/native-program.sh
  marker_file=target/release/careerbrew-native.release
  if [ -e "$marker_file" ]; then
    hint='The download does not contain the rollback pin or its tag cannot be verified. Install the pinned Rust toolchain and repeat the block from the original checkout.'
    tag=$(cat "$marker_file")
    git check-ref-format "refs/tags/$tag"
    test "$(git rev-parse --verify "refs/tags/$tag^{commit}")" = "$pin"
  fi
  target/release/careerbrew-native --version
  hint="${offline_hint:-Install Node.js with npm if missing, then retry from the original checkout with a network connection.}"
  scripts/build-web.sh
  test -s web/dist/index.html
  hint='Check the launcher folder permissions and free disk space, then retry from the original checkout.'
  tmp="$stage/careerbrew"
  {
    printf '#!/bin/bash\n%s\nmode=native\n' "$marker"
    printf 'export CAREERBREW_HOME=%q\n' "$original"
    printf '%s\n' 'unset CAREERBREW_WEB_BIN CAREERBREW_NATIVE_BIN CAREERBREW_LAUNCHER_FORCE'
    printf 'root=%q\n' "$(pwd -P)"
    printf '%s\n' 'if [[ ${1:-} == where ]]; then echo "$root"; exit 0; fi'
    printf '%s\n' 'export CAREERBREW_NATIVE_REPO="$root" PATH="$root/target/release:$PATH"'
    printf '%s\n' 'exec "$root/target/release/careerbrew-native" "$@"'
  } > "$tmp"
  bash -n "$tmp"
  chmod 700 "$tmp"
  "$tmp" --version
  mv "$tmp" "$launcher"
)
```

If a build or launcher write fails, correct the error and repeat the block from the original checkout. The last command switches launchers.
If the original program could not start, run `careerbrew config` with the rollback launcher now. Stop if it fails.
Record the setting as described above and turn off `day_branch_return` with `careerbrew config set day_branch_return false` if enabled. Do this before any day update or watcher restart.
Keep both local branches and the worktree. The old updater fetches from the local pin so it can still refresh other sources and plugins. After the commands succeed, run `careerbrew open` and check that the homepage loads. Restart the watcher through the installed `careerbrew` command.
Restart agents with that same launcher on PATH. For a scheduled job, service or agent that calls a program directly, set `CAREERBREW_HOME` in its environment to the same absolute folder before restarting it. Unset `CAREERBREW_WEB_BIN` and `CAREERBREW_NATIVE_BIN` there too. The rollback launcher clears both overrides. LinkedIn uses the native program installed in the rollback checkout.
Check that the web app shows your existing records before writing anything.
To switch back, stop those processes, run `scripts/install-launcher.sh --native` in the original checkout and restart them.
Restore the previous `day_branch_return` setting after switching back, or if you cancel the rollback.
If you disabled it, run `careerbrew config set day_branch_return true` for an explicit value or `careerbrew config unset day_branch_return` for an inherited value.
A failed start check during a local build restores the previous executable.

### LinkedIn

Keep `uvx` on PATH if you already use it. The launcher runs `uvx mcp-server-linkedin@4.31.0` when it cannot find a verified installation of that version.
To install the server directly, run `pipx install --force mcp-server-linkedin==4.31.0` and put the pipx bin directory on PATH.

### After upgrading

Check the native launcher on each machine before you remove the old environment.
Resuming a replay keeps its saved interpreter, even with a new `--python PATH`.
Keep the old `.venv` until you finish any replay that needs it, or restore the interpreter at its saved path.
To switch interpreters, move both the replay checkout (`learn/PROJECT/replay/PR/`) and its sibling `PR.json` aside together in your records folder. Keep them to preserve your edits.
Run `careerbrew learn replay start PROJECT PR --python PATH` with an interpreter that has pytest, then copy your edits into the fresh checkout.
`careerbrew day watch on` replaces a watcher that the Python program started.
The native default needs 0 `port` rows in the [handover ledger](config/handover-ledger.csv): `cargo xtask handover-ledger` refuses it otherwise.
A day counts as a day without Python only with no hand-over; see [`cli.start`](docs/observability.md).

### Native launcher staging (#303)

- **Hypothesis**: An explicit candidate executable can preserve checkout discovery and argument forwarding while leaving foreign files and linked worktrees alone. The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test stage_launcher` on synthetic checkouts comparing installer messages, where, argument boundaries, reruns, linked worktrees and foreign launchers with a fake uv and CLI.
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 2d2ba76c2e7ab4c8ec9c2ce239346ea36c6ade7a is `scripts/install-launcher.sh`. This component leaves dispatch unchanged.
Resource measurements wait for the hosted migration batch.

For migration tests only, run
`cargo run -p careerbrew-xtask --bin stage-launcher -- CHECKOUT BIN_DIR CLI`
with an isolated absolute bin directory and the absolute path to a candidate
executable. This stages a minimal POSIX launcher. It handles `where` and
forwards other arguments to the candidate. It skips linked worktrees by
default and preserves unrelated files and symlinks. Keep using the normal
installation steps above until the native CLI passes its gates.
