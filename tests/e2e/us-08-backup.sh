#!/usr/bin/env bash
# US-08: encrypted, verified backups I can restore.
source "$(dirname "$0")/lib.sh"
source "$ROOT/scripts/checksum.sh"
seed_jobs
# The app gives restic the resolved path; on a Mac, /var is a link to /private/var.
export RESTIC_PASSWORD_FILE="$(cd "$SCRATCH" && pwd -P)/repository-password"
export RESTIC_REPOSITORY="$SCRATCH/backups"
printf 'synthetic-fixture-only\n' > "$RESTIC_PASSWORD_FILE"
chmod 600 "$RESTIC_PASSWORD_FILE"

if ! command -v restic >/dev/null; then
  case "$(uname -s):$(uname -m)" in
    Linux:x86_64) asset=linux_amd64 digest=0ccd9fa7885074a24603b051e01bf9bd8b5e45d6a1791e9d9887e9e9372107f7 ;;
    Darwin:arm64) asset=darwin_arm64 digest=0962c515acd9fb6937a658e9d8505200f72a6a0c6a2d334c0290b8002377dfb7 ;;
    Darwin:x86_64) asset=darwin_amd64 digest=21f0070ef2bc6f3da2e33c070628e3e026e5237ba5fcddb1f9e0e8cabdd809d5 ;;
    *) fail "install restic for this platform" ;;
  esac
  curl --fail --silent --show-error --location --retry 3 --max-time 90 \
    "https://github.com/restic/restic/releases/download/v0.20.0/restic_0.20.0_${asset}.bz2" -o "$SCRATCH/restic.bz2"
  printf '%s  %s\n' "$digest" "$SCRATCH/restic.bz2" | "${sha256_cmd[@]}" -c -
  bunzip2 -c "$SCRATCH/restic.bz2" > "$SCRATCH/bin/restic"
  chmod 700 "$SCRATCH/bin/restic"
fi

native="${CAREERBREW_NATIVE_BIN:-$ROOT/target/release/careerbrew-native}"
rc=0
PATH="$SCRATCH/empty-path" HOME="$CAREERBREW_CLIENT_HOME" "$native" backup create >"$SCRATCH/out" 2>"$SCRATCH/err" || rc=$?
[ "$rc" -eq 2 ] && [ ! -s "$SCRATCH/out" ] || fail "missing executable must exit 2 on stderr"
expect "$(cat "$SCRATCH/err")" "install restic" "missing executable has a next step"
expect "$(cat "$CAREERBREW_HOME/logs/events.jsonl")" '"error": "restic_missing"' "missing executable records failure"
[ ! -e "$RESTIC_REPOSITORY" ] || fail "missing executable wrote to the repository"
out="$(CAREERBREW_HOME="$SCRATCH/unavailable" cb backup create || true)"
expect "$out" "vault folder is missing" "unavailable vault is refused"
[ ! -e "$SCRATCH/unavailable" ] || fail "preflight wrote to a missing vault"
mkdir "$SCRATCH/empty"
out="$(CAREERBREW_HOME="$SCRATCH/empty" cb backup create || true)"
expect "$out" "no eligible files" "empty vault is refused"
[ ! -e "$RESTIC_REPOSITORY" ] || fail "empty vault wrote to the repository"
out="$(env -u HOME "$native" backup create || true)"
expect "$out" "set HOME" "missing HOME is refused"
out="$(RESTIC_REPOSITORY='~synthetic-user/backups' cb backup create || true)"
expect "$out" "use an absolute path or ~/" "named-user repository is refused"
(
  cd "$SCRATCH"
  for prefix in sftp s3 rest local rclone b2 gs azure swift; do
    out="$(RESTIC_REPOSITORY="$prefix:backend/folder" cb backup create || true)"
    expect "$out" "without a restic backend prefix" "reject $prefix before writing"
    [ ! -e "$prefix:backend" ] || fail "$prefix was interpreted as a local folder"
  done
  out="$(RESTIC_REPOSITORY_FILE="$SCRATCH/repository-file" cb backup create || true)"
  expect "$out" "unset RESTIC_REPOSITORY_FILE" "reject repository files"
  out="$(RESTIC_PASSWORD_COMMAND='echo synthetic' cb backup create || true)"
  expect "$out" "unset RESTIC_PASSWORD_COMMAND" "reject a password command with a reason"
  for list in "sftp:user@example.com:$SCRATCH/listed-sftp" "$SCRATCH/listed:s3:bucket/folder"; do
    out="$(env -u RESTIC_REPOSITORY HOME="$CAREERBREW_CLIENT_HOME" CAREERBREW_BACKUP_DIRS="$list" "$native" backup create || true)"
    expect "$out" "without a restic backend prefix" "reject a backend in a folder list"
  done
  [ ! -e sftp ] && [ ! -e s3 ] && [ ! -e "$SCRATCH/listed" ] && [ ! -e "$SCRATCH/listed-sftp" ] || fail "a split backend address was written as a folder"
  [ ! -e "$RESTIC_REPOSITORY" ] || fail "an unsupported setting wrote to the repository"
)
out="$(cb backup restore archive.cbk '~synthetic-user/restore' || true)"
expect "$out" "use an absolute path or ~/" "named-user destination is refused"
(
  unset RESTIC_REPOSITORY RESTIC_PASSWORD_FILE CAREERBREW_BACKUP_DIRS
  mkdir -p "$CAREERBREW_CLIENT_HOME/Backups/careerbrew"
  : > "$CAREERBREW_CLIENT_HOME/Backups/careerbrew/.DS_Store"
  : > "$CAREERBREW_CLIENT_HOME/Backups/careerbrew/careerbrew-old.cbk"
  cb backup create >/dev/null
  export RESTIC_PASSWORD_FILE="$CAREERBREW_KEY_FILE"
  restic --no-cache -r "$CAREERBREW_CLIENT_HOME/Backups/careerbrew" snapshots >/dev/null
)
mkdir "$SCRATCH/old-backups" "$SCRATCH/legacy-home"
printf note > "$SCRATCH/legacy-home/note.txt"
printf synthetic > "$SCRATCH/old-backups/careerbrew-legacy.cbk"
out="$(env -u RESTIC_PASSWORD_FILE HOME="$CAREERBREW_CLIENT_HOME" RESTIC_REPOSITORY="$SCRATCH/old-backups" \
  CAREERBREW_HOME="$SCRATCH/legacy-home" CAREERBREW_KEY_FILE="$SCRATCH/lost-vault-key" "$native" backup create || true)"
expect "$out" "restore the vault backup key" "existing archives prevent replacement of a lost key"
[ ! -e "$SCRATCH/lost-vault-key" ] || fail "backup replaced a missing historical key"
out="$(RESTIC_PASSWORD_FILE="$SCRATCH/absent-password" cb backup create || true)"
expect "$out" "set RESTIC_PASSWORD_FILE" "missing password has a next step"
refute "$out" "$SCRATCH/absent-password" "password path stays private"
[ ! -e "$RESTIC_REPOSITORY" ] || fail "preflight wrote to the repository"

# The X09 recording binary sees the production command. A failed verification
# must prevent retention and must not publish the destination.
mkdir "$SCRATCH/record" "$SCRATCH/damage-source"
printf good > "$SCRATCH/damage-source/matching-name"
cat > "$SCRATCH/record/restic" <<RECORDER
#!/bin/sh
printf '%s\n' "\$*" >> "$SCRATCH/restic-calls"
[ "\$RESTIC_PASSWORD_FILE" = "$RESTIC_PASSWORD_FILE" ] || exit 31
case " \$* " in
  *" backup "*) printf '%s\n' '{"message_type":"summary","snapshot_id":"a1234567890bcd12a1234567890bcd12a1234567890bcd12a1234567890bcd12"}' ;;
  *" restore "*) for target do :; done; /bin/mkdir -p "\$target"; printf bad! > "\$target/matching-name" ;;
esac
RECORDER
chmod 700 "$SCRATCH/record/restic"
out="$(PATH="$SCRATCH/record:$PATH" RESTIC_REPOSITORY="$SCRATCH/record-repo" CAREERBREW_HOME="$SCRATCH/damage-source" cb backup create || true)"
expect "$out" "restored files differ" "restored bytes and paths must match the source"
expect "$(cat "$SCRATCH/restic-calls")" " backup " "production invokes restic"
expect "$(cat "$SCRATCH/restic-calls")" " restore " "backup attempts verification"
refute "$(cat "$SCRATCH/restic-calls")" " forget " "failed verification never prunes"
refute "$(cat "$SCRATCH/restic-calls")" " tag " "failed verification never marks a snapshot"
refute "$(cat "$SCRATCH/restic-calls")" "$RESTIC_PASSWORD_FILE" "password file is passed in the environment"

mkdir -p "$CAREERBREW_HOME/deep/cache" "$CAREERBREW_HOME/.staging"
printf omitted > "$CAREERBREW_HOME/deep/cache/omitted"
printf omitted > "$CAREERBREW_HOME/.staging/omitted"
printf '\000\377\012' > "$CAREERBREW_HOME/deep/"$'binary\nfixture'
ln -s "$RESTIC_PASSWORD_FILE" "$CAREERBREW_HOME/deep/link"
mkdir "$SCRATCH/expected"
cp -R "$CAREERBREW_HOME/." "$SCRATCH/expected/"
rm -rf "$SCRATCH/expected/deep/cache" "$SCRATCH/expected/.staging"
rm -f "$SCRATCH/expected/deep/link" "$SCRATCH/expected/machine.yaml" "$SCRATCH/expected/.encryption.lock"
find "$SCRATCH/expected" -depth -type d -empty -delete
out="$(cb backup create)"
expect "$out" "backup written and verified" "backup create verifies"
refute "$out" "$RESTIC_PASSWORD_FILE" "password path stays private"
f="$(printf '%s\n' "$RESTIC_REPOSITORY"/snapshots/*)"
expect "$(cb backup verify)" "restores and verifies" "verify latest"
# A doubled separator after ~ stays under HOME. The rest is a path in the test
# folder, so a broken expansion cannot write outside it.
out="$(RESTIC_REPOSITORY="~/$SCRATCH/tilde-backups" cb backup create)"
expect "$out" "backup written and verified: $(cd "$CAREERBREW_CLIENT_HOME" && pwd -P)/${SCRATCH#/}/tilde-backups/" "~// stays under HOME"
# A parent step after a link into the vault would land inside the vault.
ln -s "$CAREERBREW_HOME/deep" "$SCRATCH/into-vault"
out="$(cb backup restore "$f" "$SCRATCH/into-vault/../escaped" || true)"
expect "$out" "error:" "refuse a parent step after a link"
[ ! -e "$CAREERBREW_HOME/escaped" ] && [ ! -e "$SCRATCH/escaped" ] || fail "restore followed a parent step"
# An old archive named by path ignores restic settings.
mkdir "$SCRATCH/real-archive"
# An archive is a Fernet token of a tar.gz: a sealed vault file without its 5-byte header.
mkdir "$SCRATCH/pack"
printf note > "$SCRATCH/note.txt"
tar -czf "$SCRATCH/pack/bundle.tar.gz" -C "$SCRATCH" note.txt
digest="$("${sha256_cmd[@]}" "$SCRATCH/pack/bundle.tar.gz" | cut -c1-12)"
CAREERBREW_HOME="$SCRATCH/pack" cb data encrypt >/dev/null
archive="$SCRATCH/real-archive/careerbrew-20260101T000000-$digest.cbk"
tail -c +6 "$SCRATCH/pack/bundle.tar.gz" > "$archive"
unrelated=(RESTIC_REPOSITORY=s3:bucket/folder RESTIC_REPOSITORY_FILE=absent RESTIC_PASSWORD=synthetic
  RESTIC_PASSWORD_COMMAND=false 'RESTIC_PASSWORD_FILE=~synthetic-user/password')
out="$(env "${unrelated[@]}" HOME="$CAREERBREW_CLIENT_HOME" "$native" backup verify "$archive")"
expect "$out" "decrypts, hash matches" "verify an old archive beside unrelated restic settings"
env "${unrelated[@]}" HOME="$CAREERBREW_CLIENT_HOME" "$native" backup restore "$archive" "$SCRATCH/legacy-restored" >/dev/null
[ "$(cat "$SCRATCH/legacy-restored/note.txt")" = note ] || fail "restore the old archive"
# Old archives beside only unverified snapshots are still the backup to check.
only_old="$SCRATCH/only-old"
restic --no-cache --repo "$only_old" init >/dev/null
(cd "$SCRATCH/real-archive" && restic --no-cache --repo "$only_old" backup --host vault . >/dev/null)
cp "$archive" "$only_old/"
out="$(RESTIC_REPOSITORY="$only_old" cb backup verify)"
expect "$out" "ok: ${archive##*/} decrypts" "name the old archive, not a missing backup"
expect "$out" "a newer snapshot is not verified" "say that the newer snapshot is not verified"

mkdir "$SCRATCH/fresh-home"
out="$(HOME="$SCRATCH/fresh-home" CAREERBREW_HOME="$SCRATCH/fresh-vault" "$native" backup verify)"
expect "$out" "${f##*/}" "discover the verified snapshot on a machine with no vault ID"
mkdir "$SCRATCH/fresh-config-vault"
printf 'synthetic phrase\n' > "$SCRATCH/fresh-config-vault/sensitive-terms.txt"
: > "$SCRATCH/fresh-config-vault/.plaintext"
for attempt in 1 2; do
  out="$(HOME="$SCRATCH/fresh-home" CAREERBREW_HOME="$SCRATCH/fresh-config-vault" "$native" backup verify)"
  expect "$out" "${f##*/}" "fresh-machine discovery works with setup files on attempt $attempt"
done
mkdir "$SCRATCH/other-vault"
printf 'unbacked vault\n' > "$SCRATCH/other-vault/note.txt"
for file in '' "$f"; do
  args=()  # a Mac has bash 3.2: an empty "${args[@]}" is an error there
  [ -z "$file" ] || args+=("$file")
  rc=0
  out="$(CAREERBREW_HOME="$SCRATCH/other-vault" cb backup verify ${args[@]+"${args[@]}"})" || rc=$?
  [ "$rc" -eq 2 ] || fail "another vault's snapshot must fail verification"
  expect "$out" "this vault has no backup" "explain why verification refused"
  refute "$out" "ok:" "never report another vault's backup as healthy"
done
cb backup restore "$f" "$SCRATCH/recovered/nested/vault" >/dev/null
diff -rq "$SCRATCH/expected" "$SCRATCH/recovered/nested/vault"
mkdir "$SCRATCH/finder-only"
printf 'synthetic Finder metadata' > "$SCRATCH/finder-only/.DS_Store"
cb backup restore "$f" "$SCRATCH/finder-only" >/dev/null
diff -rq -x .DS_Store "$SCRATCH/expected" "$SCRATCH/finder-only"
[ "$(cat "$SCRATCH/finder-only/.DS_Store")" = 'synthetic Finder metadata' ] ||
  fail "restore did not preserve Finder metadata"
cb backup restore "$f" "$SCRATCH/restored" >/dev/null
diff -rq "$SCRATCH/expected" "$SCRATCH/restored"
for excluded in deep/cache .staging deep/link machine.yaml; do
  [ ! -e "$SCRATCH/restored/$excluded" ] || fail "excluded entry was restored"
done
printf keep > "$SCRATCH/restored/keep"
rc=0
out="$(cb backup restore "$f" "$SCRATCH/restored")" || rc=$?
[ "$rc" -eq 2 ] || fail "an existing destination must exit 2"
expect "$out" "destination already exists" "refuse an existing folder"
[ "$(cat "$SCRATCH/restored/keep")" = keep ] || fail "restore overwrote a file"
expect "$(cb backup restore "$f" "$CAREERBREW_HOME/new-restore" || true)" "outside the active vault" "refuse restore inside active vault"
[ ! -e "$CAREERBREW_HOME/new-restore" ] || fail "restore wrote inside the active vault"
printf 'wrong-fixture-password\n' > "$SCRATCH/wrong-password"
expect "$(RESTIC_PASSWORD_FILE="$SCRATCH/wrong-password" cb backup verify "$f" || true)" "verification failed" "wrong password fails verification"
printf 'synthetic phrase\n' > "$CAREERBREW_HOME/sensitive-terms.txt"
out="$(cb backup restore "$f" "$SCRATCH/"$'synthetic\nphrase')"
expect "$out" "[REDACTED]" "CLI redacts a phrase that spans lines"
refute "$out" 'synthetic' "CLI keeps the whole sensitive phrase private"
out="$(CAREERBREW_NATIVE_VIA=ui cb backup restore "$f" "$SCRATCH/ui-"$'synthetic\nphrase')"
expect "$out" $'synthetic\nphrase' "owner action keeps the full restore path"

restic_repo() { restic --no-cache --repo "$RESTIC_REPOSITORY" "$@"; }
tag="$(restic_repo cat snapshot "${f##*/}" | jq -r '.tags[] | select(startswith("careerbrew-vault-"))')"
printf pending > "$SCRATCH/pending"
pending="$(cd "$SCRATCH" && restic_repo --json backup --host vault --tag "$tag" pending | jq -r 'select(.message_type == "summary").snapshot_id')"
expect "$(cb backup verify)" "${f##*/}" "latest skips the newer unverified snapshot"
for verb in verify restore; do
  dest=()
  [ "$verb" = verify ] || dest=("$SCRATCH/from-pending")
  expect "$(cb backup "$verb" "$RESTIC_REPOSITORY/snapshots/$pending" ${dest[@]+"${dest[@]}"} || true)" "unverified" "explicit $verb refuses an unverified snapshot"
done
[ ! -e "$SCRATCH/from-pending" ] || fail "pending snapshot was published"

export CAREERBREW_ICLOUD_DIR="$SCRATCH/icloud/careerbrew"
[ ! -e "$CAREERBREW_ICLOUD_DIR" ] || fail "iCloud backup is opt-in"
cb config set backup_icloud true >/dev/null
cb backup create >/dev/null
g="$(printf '%s\n' "$CAREERBREW_ICLOUD_DIR"/snapshots/*)"
mkdir "$SCRATCH/corporate"
printf 'role: corporate\n' > "$SCRATCH/corporate/machine.yaml"
printf 'synthetic\n' > "$SCRATCH/corporate/.plaintext"
out="$(CAREERBREW_HOME="$SCRATCH/corporate" RESTIC_REPOSITORY="$CAREERBREW_CLIENT_HOME/Dropbox/repository" cb backup create || true)"
expect "$out" "cloud-synced folder" "corporate backup stays out of cloud folders"
[ ! -e "$CAREERBREW_CLIENT_HOME/Dropbox" ] || fail "corporate backup wrote to a cloud folder"
out="$(CAREERBREW_HOME="$SCRATCH/corporate" cb backup restore "$f" "$SCRATCH/corporate-restore" || true)"
expect "$out" "job-hunt data" "corporate restore refuses a snapshot with job-hunt data"
[ ! -e "$SCRATCH/corporate-restore" ] || fail "corporate restore published refused data"
mkdir -p "$CAREERBREW_CLIENT_HOME/Dropbox"
out="$(CAREERBREW_HOME="$SCRATCH/corporate" cb backup restore "$f" "$CAREERBREW_CLIENT_HOME/Dropbox/restore" || true)"
expect "$out" "restore destination is in a cloud-synced folder" "corporate restore refuses a cloud destination"
[ ! -e "$CAREERBREW_CLIENT_HOME/Dropbox/restore" ] || fail "corporate restore wrote to the cloud"
cb backup restore "$g" "$SCRATCH/from-icloud" >/dev/null
cmp "$CAREERBREW_HOME/profile.yaml" "$SCRATCH/from-icloud/profile.yaml"
chmod u+w "$f"
printf 'x' > "$f"
out="$(cb backup verify "$f" || true)"
expect "$out" "error:" "tampered snapshot is caught"
# Remove the fixture corruption before measuring retention.
rm "$f"
cb config set backup_icloud false >/dev/null
printf 'synthetic work note\n' > "$SCRATCH/corporate/note.txt"
peer="$(CAREERBREW_HOME="$SCRATCH/corporate" cb backup create)"
peer="${peer#backup written and verified: }"
rc=0
out="$(cb backup verify "$peer")" || rc=$?
[ "$rc" -eq 2 ] || fail "a backed-up vault must also refuse a peer's explicit snapshot"
expect "$out" "belongs to another vault" "name the foreign snapshot refusal"
CAREERBREW_HOME="$SCRATCH/corporate" cb backup restore "$peer" "$SCRATCH/work-only" >/dev/null
cmp "$SCRATCH/corporate/note.txt" "$SCRATCH/work-only/note.txt"
expect "$(cat "$SCRATCH/work-only/machine.yaml")" "role: corporate" "restored work-only vault keeps the corporate role"
for version in {1..11}; do
  printf '%s\n' "$version" > "$CAREERBREW_HOME/version"
  cb backup create >/dev/null
done
count="$(restic_repo --json snapshots --tag "$tag,careerbrew-verified" | jq length)"
[ "$count" -eq 10 ] || fail "expected ten verified snapshots of this vault"
[ -f "$peer" ] || fail "retention removed the peer vault snapshot"
[ -f "$RESTIC_REPOSITORY/snapshots/$pending" ] || fail "retention included an unverified snapshot"

# Make one source write between the source scan and the real backup.
real_restic="$(command -v restic)"
mkdir "$SCRATCH/live-change-bin" "$SCRATCH/changing-vault"
printf old > "$SCRATCH/changing-vault/note.txt"
cat > "$SCRATCH/live-change-bin/restic" <<RECORDER
#!/bin/sh
case " \$* " in
  *" backup "*) if [ ! -e "$SCRATCH/changed-once" ]; then
    printf new > "$SCRATCH/changing-vault/note.txt"
    : > "$SCRATCH/changed-once"
  fi ;;
esac
exec "$real_restic" "\$@"
RECORDER
chmod 700 "$SCRATCH/live-change-bin/restic"
out="$(PATH="$SCRATCH/live-change-bin:$PATH" CAREERBREW_HOME="$SCRATCH/changing-vault" RESTIC_REPOSITORY="$SCRATCH/change-repo" cb backup create)"
changed="${out#backup written and verified: }"
cb backup restore "$changed" "$SCRATCH/changed-restored" >/dev/null
cmp "$SCRATCH/changing-vault/note.txt" "$SCRATCH/changed-restored/note.txt"

# A file that leaves during the restic read gets one more try.
mkdir "$SCRATCH/vanish-bin" "$SCRATCH/vanishing-vault"
printf stays > "$SCRATCH/vanishing-vault/note.txt"
printf leaves > "$SCRATCH/vanishing-vault/gone.txt"
cat > "$SCRATCH/vanish-bin/restic" <<RECORDER
#!/bin/sh
case " \$* " in
  *" backup "*) rm -f "$SCRATCH/vanishing-vault/gone.txt" ;;
esac
exec "$real_restic" "\$@"
RECORDER
chmod 700 "$SCRATCH/vanish-bin/restic"
out="$(PATH="$SCRATCH/vanish-bin:$PATH" CAREERBREW_HOME="$SCRATCH/vanishing-vault" RESTIC_REPOSITORY="$SCRATCH/vanish-repo" cb backup create)"
expect "$out" "backup written and verified" "retry after a file leaves"
cb backup restore "${out#backup written and verified: }" "$SCRATCH/vanish-restored" >/dev/null
diff -rq -x logs "$SCRATCH/vanishing-vault" "$SCRATCH/vanish-restored" # the run logs its event after the snapshot

# Interrupt a real restic backup while it holds the repository lock.
mkdir "$SCRATCH/slow-bin" "$SCRATCH/slow-vault"
dd if=/dev/urandom of="$SCRATCH/slow-vault/record.bin" bs=1048576 count=1 2>/dev/null
cat > "$SCRATCH/slow-bin/restic" <<RECORDER
#!/bin/sh
case " \$* " in
  *" backup "*) exec "$real_restic" --limit-upload 1 "\$@" ;;
  *) exec "$real_restic" "\$@" ;;
esac
RECORDER
chmod 700 "$SCRATCH/slow-bin/restic"
PATH="$SCRATCH/slow-bin:$PATH" HOME="$CAREERBREW_CLIENT_HOME" CAREERBREW_HOME="$SCRATCH/slow-vault" RESTIC_REPOSITORY="$SCRATCH/slow-repo" "$native" backup create >"$SCRATCH/out" 2>"$SCRATCH/err" &
slow_pid=$!
locked=0
for attempt in {1..100}; do
  for lock in "$SCRATCH/slow-repo"/locks/*; do
    if [ -f "$lock" ]; then locked=1; break; fi
  done
  [ "$locked" -eq 0 ] || break
  sleep 0.1
done
[ "$locked" -eq 1 ] || fail "the real restic backup never acquired its lock"
# Ctrl-C ends a second backup that waits for the first one.
HOME="$CAREERBREW_CLIENT_HOME" CAREERBREW_HOME="$SCRATCH/slow-vault" RESTIC_REPOSITORY="$SCRATCH/slow-repo" "$native" backup create >"$SCRATCH/waiter-out" 2>"$SCRATCH/waiter-err" &
waiter_pid=$!
sleep 3
kill -0 "$waiter_pid" || fail "the second backup did not wait for the first"
kill -INT "$waiter_pid"
for attempt in {1..100}; do
  kill -0 "$waiter_pid" 2>/dev/null || break
  sleep 0.1
done
if kill -0 "$waiter_pid" 2>/dev/null; then
  kill -KILL "$waiter_pid"
  kill -INT "$slow_pid"
  fail "Ctrl-C did not end the waiting backup"
fi
rc=0
wait "$waiter_pid" || rc=$?
[ "$rc" -eq 130 ] || fail "the interrupted waiting backup must exit 130"
kill -0 "$slow_pid" || fail "the first backup must keep running"
kill -INT "$slow_pid"
rc=0
wait "$slow_pid" || rc=$?
[ "$rc" -eq 130 ] || fail "the interrupted real backup must exit 130"
for lock in "$SCRATCH/slow-repo"/locks/*; do
  [ ! -f "$lock" ] || fail "restic left a stale lock behind"
done
CAREERBREW_HOME="$SCRATCH/slow-vault" RESTIC_REPOSITORY="$SCRATCH/slow-repo" cb backup create >/dev/null

mkdir "$SCRATCH/locked-bin" "$SCRATCH/non-repository"
printf 'synthetic unrelated file\n' > "$SCRATCH/non-repository/keep"
printf '#!/bin/sh\nexit 11\n' > "$SCRATCH/locked-bin/restic"
chmod 700 "$SCRATCH/locked-bin/restic"
out="$(PATH="$SCRATCH/locked-bin:$PATH" cb backup verify "$peer" || true)"
expect "$out" "restic unlock" "a locked repository has a recovery command"
rc=0
out="$(env -u RESTIC_REPOSITORY HOME="$CAREERBREW_CLIENT_HOME" CAREERBREW_BACKUP_DIRS="$SCRATCH/first-success:$SCRATCH/non-repository" "$native" backup create)" || rc=$?
[ "$rc" -eq 2 ] || fail "a partial backup must exit 2"
expect "$out" "backup written and verified: $(cd "$SCRATCH" && pwd -P)/first-success" "report the earlier verified target"
expect "$out" "choose an empty restic repository folder" "also report the later target failure"

# A restic child holds the stage open until the parent stops the process group.
mkdir "$SCRATCH/interrupt"
cat > "$SCRATCH/interrupt/restic" <<RECORDER
#!/bin/sh
case " \$* " in
  *" snapshots "*) printf '%s\n' '[{"id":"${peer##*/}","time":"2026-12-23T12:00:00Z","tags":["careerbrew-verified","$tag"]}]' ;;
  *" restore "*)
    for target do :; done
    /bin/mkdir -p "\$target"
    printf stage > "\$target/plaintext"
    printf '%s\n' "\$target" "\$\$" > "$SCRATCH/child-stage"
    /bin/sleep 30
    ;;
esac
RECORDER
chmod 700 "$SCRATCH/interrupt/restic"
for how in INT TERM KILL; do
  rm -f "$SCRATCH/child-stage"
  if [ "$how" = INT ]; then
    args=(verify "$peer")
  else
    args=(restore "$peer" "$SCRATCH/interrupted-restore")
  fi
  PATH="$SCRATCH/interrupt:$PATH" HOME="$CAREERBREW_CLIENT_HOME" "$native" backup "${args[@]}" >"$SCRATCH/out" 2>"$SCRATCH/err" &
  parent_pid=$!
  for attempt in {1..100}; do
    [ -s "$SCRATCH/child-stage" ] && break
    sleep 0.1
  done
  [ -s "$SCRATCH/child-stage" ] || fail "restore stage did not start"
  staged="$(sed -n '1p' "$SCRATCH/child-stage")"
  child_pid="$(sed -n '2p' "$SCRATCH/child-stage")"
  kill -s "$how" "$parent_pid"
  rc=0
  wait "$parent_pid" || rc=$?
  case "$how" in
    INT) [ "$rc" -eq 130 ] || fail "SIGINT did not exit 130" ;;
    TERM) [ "$rc" -eq 143 ] || fail "SIGTERM did not exit 143" ;;
    KILL)
      [ "$rc" -eq 137 ] && [ -f "$staged/plaintext" ] || fail "SIGKILL did not leave a stale-stage fixture"
      # The orphan still owns the lock, so a concurrent cleanup must skip it.
      cb backup verify "$SCRATCH/missing.cbk" >/dev/null || true
      [ -f "$staged/plaintext" ] || fail "cleanup raced an active restic stage"
      kill -KILL -- "-$child_pid"
      for attempt in {1..30}; do
        cb backup verify "$SCRATCH/missing.cbk" >/dev/null || true
        [ ! -e "${staged%/vault}" ] && break
        sleep 0.1
      done
      ;;
  esac
  [ ! -e "${staged%/vault}" ] || fail "interruption left a plaintext stage"
  [ ! -e "$SCRATCH/interrupted-restore" ] || fail "interrupted restore was published"
done

# A signal that reaches only the launcher's process still cleans the stage in that run.
launcher_root="$ROOT"
if [ "$native" != "$ROOT/target/release/careerbrew-native" ]; then
  # The focused job supplies a debug binary. Test that exact program without
  # creating or replacing a release in the source checkout.
  launcher_root="$SCRATCH/launcher-checkout"
  mkdir -p "$launcher_root/target/release"
  ln -s "$(cd "$(dirname "$native")" && pwd -P)/$(basename "$native")" "$launcher_root/target/release/careerbrew-native"
fi
CAREERBREW_LAUNCHER_FORCE=1 CAREERBREW_BIN_DIR="$SCRATCH/signal-launcher" \
  bash "$ROOT/scripts/install-launcher.sh" --native "$launcher_root" >/dev/null || fail "the launcher did not install"
for how in INT TERM; do
  rm -f "$SCRATCH/child-stage"
  PATH="$SCRATCH/interrupt:$PATH" HOME="$CAREERBREW_CLIENT_HOME" "$SCRATCH/signal-launcher/careerbrew" backup restore "$peer" "$SCRATCH/launcher-restore" >"$SCRATCH/out" 2>"$SCRATCH/err" &
  parent_pid=$!
  for attempt in {1..300}; do
    [ -s "$SCRATCH/child-stage" ] && break
    sleep 0.1
  done
  [ -s "$SCRATCH/child-stage" ] || fail "launcher restore stage did not start"
  staged="$(sed -n '1p' "$SCRATCH/child-stage")"
  kill -s "$how" "$parent_pid"
  rc=0
  wait "$parent_pid" || rc=$?
  want=130
  [ "$how" = INT ] || want=143
  [ "$rc" -eq "$want" ] || fail "the launcher must exit $want after $how, not $rc"
  [ ! -e "${staged%/vault}" ] || fail "$how through the launcher left a plaintext stage"
  [ ! -e "$SCRATCH/launcher-restore" ] || fail "an interrupted launcher restore was published"
done

mkdir "$SCRATCH/backup-policy"
cat > "$SCRATCH/backup-policy/careerbrew-plugin.yaml" <<POLICY
name: backup-policy
version: '1'
policy:
  backup_targets: ['$SCRATCH/allowed']
POLICY
cb plugin add "$SCRATCH/backup-policy" >/dev/null
env -u RESTIC_REPOSITORY HOME="$CAREERBREW_CLIENT_HOME" CAREERBREW_BACKUP_DIRS="$SCRATCH/denied:$SCRATCH/allowed" "$native" backup create >/dev/null
[ -f "$SCRATCH/allowed/config" ] && [ ! -e "$SCRATCH/denied" ] || fail "plugin allowlist did not filter targets"
event_seen "backup.create"
event_seen "backup.restore"
echo "ok US-08 backup"
