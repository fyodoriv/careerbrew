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
out="$(PATH="$SCRATCH/empty-path" HOME="$CAREERBREW_CLIENT_HOME" "$native" backup create || true)"
expect "$out" "install restic" "missing executable has a next step"
[ ! -e "$RESTIC_REPOSITORY" ] || fail "missing executable wrote to the repository"
out="$(env -u RESTIC_REPOSITORY -u CAREERBREW_BACKUP_DIRS CAREERBREW_HOME="$SCRATCH/unconfigured" \
  HOME="$CAREERBREW_CLIENT_HOME" "$native" backup create || true)"
expect "$out" "configure a local repository" "missing configuration has a next step"
[ ! -e "$SCRATCH/unconfigured" ] || fail "preflight wrote to the vault"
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
case " \$* " in
  *" backup "*) printf '%s\n' '{"message_type":"summary","snapshot_id":"a1234567890bcd12a1234567890bcd12a1234567890bcd12a1234567890bcd12"}' ;;
  *" restore "*) exit 1 ;;
esac
RECORDER
chmod 700 "$SCRATCH/record/restic"
PATH="$SCRATCH/record:$PATH" RESTIC_REPOSITORY="$SCRATCH/record-repo" cb backup create && fail "failed verification passed"
expect "$(cat "$SCRATCH/restic-calls")" " backup " "production invokes restic"
expect "$(cat "$SCRATCH/restic-calls")" " restore " "backup attempts verification"
refute "$(cat "$SCRATCH/restic-calls")" " forget " "failed verification never prunes"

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
expect "$(cb backup restore "$f" "$SCRATCH/restored" || true)" "destination already exists" "refuse an existing folder"
[ "$(cat "$SCRATCH/restored/keep")" = keep ] || fail "restore overwrote a file"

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
cb backup restore "$g" "$SCRATCH/from-icloud" >/dev/null
cmp "$CAREERBREW_HOME/profile.yaml" "$SCRATCH/from-icloud/profile.yaml"
chmod u+w "$f"
printf 'x' > "$f"
out="$(cb backup verify "$f" || true)"
expect "$out" "restic verification failed" "tampered snapshot is caught"
# Remove the fixture corruption before measuring retention.
rm "$f"
cb config set backup_icloud false >/dev/null
for version in {1..11}; do
  printf '%s\n' "$version" > "$CAREERBREW_HOME/version"
  cb backup create >/dev/null
done
retained=("$RESTIC_REPOSITORY"/snapshots/*)
[ "${#retained[@]}" -eq 10 ] || fail "expected ten retained snapshots"
event_seen "backup.create"
event_seen "backup.restore"
echo "ok US-08 backup"
