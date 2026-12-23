#!/usr/bin/env bash
# US-08: encrypted, verified backups I can restore.
source "$(dirname "$0")/lib.sh"
seed_jobs
export RESTIC_PASSWORD_FILE="$SCRATCH/repository-password"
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
  printf '%s  %s\n' "$digest" "$SCRATCH/restic.bz2" | shasum -a 256 -c -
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
out="$(cb backup restore archive.cbk '~synthetic-user/restore' || true)"
expect "$out" "use an absolute path or ~/" "named-user destination is refused"
(
  unset RESTIC_REPOSITORY RESTIC_PASSWORD_FILE CAREERBREW_BACKUP_DIRS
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
mkdir "$SCRATCH/record"
cat > "$SCRATCH/record/restic" <<RECORDER
#!/bin/sh
printf '%s\n' "\$*" >> "$SCRATCH/restic-calls"
[ "\$RESTIC_PASSWORD_FILE" = "$RESTIC_PASSWORD_FILE" ] || exit 31
case " \$* " in
  *" backup "*) printf '%s\n' '{"message_type":"summary","snapshot_id":"a1234567890bcd12a1234567890bcd12a1234567890bcd12a1234567890bcd12"}' ;;
  *" restore "*) for target do :; done; /bin/mkdir -p "\$target"; printf wrong > "\$target/wrong" ;;
esac
RECORDER
chmod 700 "$SCRATCH/record/restic"
out="$(PATH="$SCRATCH/record:$PATH" RESTIC_REPOSITORY="$SCRATCH/record-repo" cb backup create || true)"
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
rm -f "$SCRATCH/expected/deep/link" "$SCRATCH/expected/machine.yaml"
find "$SCRATCH/expected" -depth -type d -empty -delete
out="$(cb backup create)"
expect "$out" "backup written and verified" "backup create verifies"
refute "$out" "$RESTIC_PASSWORD_FILE" "password path stays private"
f="$(printf '%s\n' "$RESTIC_REPOSITORY"/snapshots/*)"
expect "$(cb backup verify)" "restores and verifies" "verify latest"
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
  expect "$(cb backup "$verb" "$RESTIC_REPOSITORY/snapshots/$pending" "${dest[@]}" || true)" "unverified" "explicit $verb refuses an unverified snapshot"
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

# A restic child holds the stage open until the parent stops the process group.
mkdir "$SCRATCH/interrupt"
cat > "$SCRATCH/interrupt/restic" <<RECORDER
#!/bin/sh
case " \$* " in
  *" snapshots "*) printf '%s\n' '[{"id":"${peer##*/}","time":"2026-12-23T12:00:00Z","tags":["careerbrew-verified","careerbrew-vault-1234567890abcdef1234567890abcdef"]}]' ;;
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
