# Move an old checkout to the public history

careerbrew moved to a new history on 2026-11-12, to get ready for open source.
The repository now starts at one new commit. A checkout made before that day holds the old private history, and
git cannot fast-forward it.

## How to tell

Any one of these means the checkout is old:

- `careerbrew day start --update-only` reports the careerbrew checkout as `diverged`.
- `git pull --ff-only` says the branches have diverged, or "refusing to merge unrelated histories".
- `git fetch origin main && git merge-base HEAD origin/main` prints nothing.

## Agents: what to do

Stop the work that needs careerbrew. Tell the person in one line that careerbrew
moved to a public history and that you will move this checkout. Then run the
steps below. Do not `git pull`, `git reset`, `git merge` or push from the old
checkout.

## Steps

Run them in the checkout (`careerbrew where` prints its folder).

1. Get the script from the public history and run it:

   ```bash
   git fetch origin main && git show origin/main:scripts/migrate-history.sh > "${TMPDIR:-/tmp}/migrate-history.sh" && bash "${TMPDIR:-/tmp}/migrate-history.sh"
   ```

2. If it stops, do what its last line says, then run it again. It stops when:
   - a tracked file has uncommitted changes: commit them on a branch first;
   - a file is marked assume-unchanged or skip-worktree: clear the mark first;
   - a file on disk is in the way of a file the new history tracks: move it out first;
   - `HEAD` is detached: check out a branch first;
   - a linked worktree exists: finish or remove it first (`git worktree prune` for a folder that is gone);
   - `origin` is not the public careerbrew repository.

   If a scheduled job may have pulled before you ran the script, check that the
   old work was kept: `git reflog main` lists where `main` was, and each old tip
   the script recovered is listed by `git for-each-ref refs/pre-public/ refs/pre-public-reflog/`.

3. Set up and check the checkout:

   ```bash
   scripts/setup.sh
   ```

   ```bash
   scripts/doctor.sh
   ```

4. On a corporate machine, also check the company plugin:

   ```bash
   careerbrew machine ready
   ```

   The summary line must say `corporate readiness: N/N`, with the same N as before the move.

## What the script does

- It saves every branch, tag and stash in one bundle file under `~/.local/state/careerbrew-cutover/`.
- It moves each old branch to `refs/pre-public/<name>` and each old tag to `refs/pre-public-tags/<name>` in the same clone. `git push` and `git push --tags` do not send those. A branch that merged both histories counts as old.
- It keeps your stashes, and a copy of each one under `refs/pre-public-stash/`.
- For a branch on public history, it checks the roots of all reflog entries in one Git walk. If the public commit is their only root, the branch needs no recovery.
- It saves an old branch tip that only a local branch's reflog still holds. A reset of an old branch is one case. This happens when a scheduled job or an agent ran `git pull --rebase` and moved `main` onto the public history before the script ran. It saves the newest such tip as `refs/pre-public/<branch>` (or `refs/pre-public/<branch>-reflog` when that name is taken). If both names are blocked, it saves the tip at `refs/pre-public-reflog/<stamp>/<branch>`. It puts it in the bundle, and prints `recovered old <branch> tip from the reflog`.
- It does not look at commits that only the `HEAD` reflog, a deleted branch or an older reflog entry holds. They are not in the bundle. A scan of the `HEAD` reflog would save one ref for each amend and rebase: 23 refs for a test reflog of 499 entries (issue #332). The script prints this limit. To keep such a commit, find it with `git reflog`, run `git branch keep-old <commit>`, and run the script again.
- It puts `main` on the public history and sets its upstream. A local `main` that is already on the public history stays as it is.
- A second run finishes a move that stopped half way.
- It leaves `private/`, the plugin folders and every other ignored file as they are. Your data and settings do not move.

## What stays the same

- The data folder, its encryption key, and all settings.
- Company plugins: a plugin lives in its own repository and its interface did not change.
- Commands: `careerbrew`, `/careerbrew`, `/work`.

## What changed

- Issue and pull request numbers restart. Old numbers point to nothing in the public repository.
- The work journals (`docs/plans/`, `docs/learnings/`) are not in the public tree. The bundle holds your old copy.
- Old branches hold the private history. Never push one to the public repository. To continue old work, make a new branch from `main` and apply the change there:

  ```bash
  git diff refs/pre-public/main...refs/pre-public/<branch> | git apply --3way
  ```

### Native push context verification (#303)

- **Hypothesis**: Rust can validate bounded push records, reject unrelated history and scan the same commit ranges without disclosing remote data. The metric is agreement with the current scripts.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test push_context` on temporary Git repos comparing status, diagnostics and recorded privacy and secret checks for malformed records, new branches, deletions, wrong roots, scanner failures and updates.
- **Success**: 100% agreement and 0 lost negative controls.
- **Pivot**: 1 missed rejection or disagreement keeps the scripts in place and requires a revised port.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

Baseline at 2d2ba76c2e7ab4c8ec9c2ce239346ea36c6ade7a is `scripts/verify-push-context.py`. The hook now runs the native binary.
Resource measurements wait for the hosted migration batch.

The `verify-push-context` binary reads the hook's framed input on
standard input. It checks every local tip against the public root before
calling the existing privacy scan and checking each pushed range with
gitleaks. A shallow checkout still fails. The hook stops if the offline build fails.

### Native push range controls (#303)

- **Hypothesis**: The candidate hook rejects mixed roots, unreadable ranges, non-commit tags and redacted findings outside the last 20 commits. It accepts clean long pushes and deletions.
- **Measurement**: `heavy-run cargo test -p careerbrew-xtask --test hook_checks --test push_context` compares synthetic push streams with the fallback and checks long and merged histories with gitleaks. Compare verdicts and redaction for the real scanner because its diagnostics contain timestamps.
- **Success**: 100% expected verdicts, 0 rejected clean histories and 0 disclosed markers.
- **Pivot**: 1 missed rejection, false alarm or exposed marker keeps the current hook in place.
- **Anchor**: McKeeman (1998), [Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

The baseline at d758b421251fce030087cd76cc736e8ba22d3cf0 includes the Python root, secret range and context tests.

The [opt-in hook commands](privacy.md#native-hook-checks-303) share this
validator. Their tests run a local Git dry run against an empty temporary
remote. They verify the remote stays empty and check the complete ranges
with a synthetic gitleaks rule. No public remote or live key is needed.

### Push safety test retirement (#303, 2026-12-16)

- **Hypothesis**. Rust can retain all 21 tests in the three push modules
  at `b5a85750f` and lower the Python count from 585 to 582.
- **Measurement**. Run `heavy-run cargo test -p careerbrew-xtask --test push_context --test hook_checks`
  and `git ls-files '*.py' | wc -l`. Compare the verifier and the native
  implementation in per-test repositories. Check raw output, statuses,
  scanner calls, default roots and rejection before scans. Use real Git
  and Lefthook with a disposable local remote for the eight push shapes.
- **Success**. Cover 100% of cases with no exposed canaries and no missed
  rejections, including a change older than 20 commits and a merge-only change.
- **Pivot**. One missing rejection, leaked marker or lost case keeps the
  corresponding Python test module.
- **Anchor**. [McKeeman, 1998, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf).

`xtask/tests/push_context.rs` checks the recorded reference outputs and the exact scanner calls.
`xtask/tests/hook_checks.rs` exercises the wrapper, the installed hook
when Lefthook is available, and Gitleaks with both stock and synthetic
rules. Each test owns its checkout, local remote and scan logs until
the temporary directory drops. No network remote is used. At that stage
the hook used Python. The base advanced to `d789234ac`,
so removing the three test modules takes 584 Python files to 581.

### Native history safety checks (#303)

- **Hypothesis**: The native verifier and Rust migration tests can preserve rejection of mixed history, the exact ranges scanned and every recovery path in a temporary repository.
- **Measurement**: Run `heavy-run cargo test --locked -p careerbrew-xtask --test push_context --test hook_checks --test migrate_history`. Compare exit status, stdout, stderr and recorded calls with the reference before retirement. Check branch, stash, bundle and reflog recovery. Count `git ls-files '*.py' | wc -l`.
- **Success**: 0 missed refusals, 0 changed ranges, 0 disclosed remote markers, 0 lost recovery cases and 491 to 489 tracked Python files from `00a3c0297`.
- **Pivot**: Keep the affected Python file for 1 difference, disclosed marker or lost recovery case.
- **Anchor**: [McKeeman, Differential Testing for Software](https://www.cs.dartmouth.edu/~doug/diff.pdf) (1998).

The hook runs `cargo run --quiet --locked --offline -p careerbrew-xtask --bin verify-push-context`.
Run setup first to fetch the locked dependencies. An uncached build
adds time to the first push. Git sends the remote and ref records on
standard input. Both native entry points keep the summary in the
invocation until the scans finish when output is buffered.

The tests compare 31 saved reference outputs. Each history test owns
a temporary clone, file-only origin, refs and backup directory. It
checks recovery without changing the development checkout. The migration
command itself still runs `scripts/migrate-history.sh`.
