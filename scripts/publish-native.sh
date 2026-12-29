#!/usr/bin/env bash
# rust-tooling: publishes the executables built by build-native.sh.
# Sourced by build-native.sh. All state belongs to this build process.
build_identity="$$"
log=""
stage=""
replaced=()
cleanup() {
  trap '' HUP INT TERM
  local name
  rm -f "$log"
  for name in ${replaced[@]+"${replaced[@]}"}; do
    if [ -e "$stage/$name" ]; then
      [ "$stage/$name" -ef "target/release/$name" ] || mv -f "$stage/$name" "target/release/$name"
    else
      rm -f "target/release/$name"
    fi
  done
  [ -z "$stage" ] || rm -rf "$stage"
  if [ "$(readlink "$build_lock" 2>/dev/null)" = "$build_identity" ]; then rm -f "$build_lock"; fi
}
trap cleanup EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
unwritable() {
  echo "native program: cannot write target/release. For a permission error, run chmod u+w target/release, then retry scripts/build-native.sh"
  exit 1
}

# The checkout owns one publication lock, from the freshness check through
# rollback. As in open-work.sh, claim atomically and recheck before recovery.
build_lock=target/native-build.lock
build_start() {
  LC_ALL=C TZ=UTC0 ps -o lstart= -p "$1" 2>/dev/null
}

build_owner_live() {
  local pid="${1%%:*}" started created epoch
  kill -0 "$pid" 2>/dev/null || return 1
  # Keep a live owner when the sandbox blocks process inspection.
  started="$(build_start "$pid")" && [ -n "$started" ] || return 0
  if [ "$pid" != "$1" ]; then
    [ "$1" = "$pid:${started//[[:space:]]/}" ]
    return
  fi
  # For a PID-only lock, require proof that the process started later.
  created="$(stat -c %Y "$build_lock" 2>/dev/null || stat -f %m "$build_lock" 2>/dev/null)" || return 0
  epoch="$(LC_ALL=C date -u -d "$started" +%s 2>/dev/null ||
    LC_ALL=C date -ju -f '%a %b %e %T %Y' "$started" +%s 2>/dev/null)" || return 0
  [ "$epoch" -le "$created" ]
}

lock_build() {
  local owner dir link_error started misses=0 reported=0 deadline=$((SECONDS + 1800))
  if started="$(build_start "$$")" && [ -n "$started" ]; then
    build_identity="$$:${started//[[:space:]]/}"
  fi
  mkdir -p target || unwritable
  while ! link_error="$(LC_ALL=C ln -s "$build_identity" "$build_lock" 2>&1)"; do
    if (( SECONDS >= deadline )); then
      echo "native program: stopped waiting after 30 minutes for $build_lock" >&2
      echo "If no build is running, remove $build_lock and $build_lock.recover, then retry scripts/build-native.sh" >&2
      exit 1
    fi
    if ! owner="$(readlink "$build_lock")"; then
      # The owner may have just released it. Persistent failures mean
      # the filesystem cannot create a link, even in a writable directory.
      misses=$((misses + 1))
      if [ "$misses" -ge 3 ]; then
        echo "native program: cannot create $build_lock. $link_error"
        case "$link_error" in
          *"No space left on device"*) echo "Free disk space, then retry scripts/build-native.sh" ;;
        esac
        exit 1
      fi
      sleep 0.2
      continue
    fi
    misses=0
    [[ $owner =~ ^[1-9][0-9]*(:[a-zA-Z0-9:]+)?$ ]] || unwritable
    if ! build_owner_live "$owner" && mkdir "$build_lock.recover" 2>/dev/null; then
      # Remove the recovery directory even if the waiting process is interrupted.
      (
        trap 'rmdir "$build_lock.recover"' EXIT
        [ "$(readlink "$build_lock" 2>/dev/null)" != "$owner" ] || rm -f "$build_lock"
      )
      continue
    fi
    if [ "$reported" = 0 ]; then
      echo "native program: waiting for PID ${owner%%:*} to release $build_lock" >&2
      reported=1
    fi
    sleep 0.2
  done
  for dir in target/release/.publish.*; do
    [[ $dir =~ ^target/release/\.publish\.[0-9]+$ ]] || continue
    rm -rf "$dir"
  done
}

publish_native() {
  local built name dest names digest
  # Copy the entire set before replacing any executable or its source key.
  if [ -n "$moved" ]; then
    mv -f "$program.old" "$program" || unwritable
    aside="; the program you have stays"
  fi
  mkdir -p target/release && mkdir "target/release/.publish.$$" || unwritable
  stage="target/release/.publish.$$"
  names=()
  for built in "$out/$host"/release/*; do
    [ -f "$built" ] && [ -x "$built" ] || continue
    name="${built##*/}"
    cp "$built" "$stage/.$name.$$" || unwritable
    names+=("$name")
  done
  "$stage/.careerbrew-native.$$" --version >/dev/null 2>&1 </dev/null || {
    echo "native program build left no program that runs at $program; run scripts/build-native.sh$aside"
    exit 1
  }
  printf '%s\n' "$before" >"$stage/.careerbrew-native.key.$$" || unwritable
  names+=(careerbrew-native.key)
  if [ -n "$scan_before" ] && [ "$scan_before" = "$(scan_key)" ]; then
    digest="$("${sha256_cmd[@]}" <"$stage/.careerbrew-native.$$")"
    printf '%s %s\n' "$scan_before" "$digest" >"$stage/.careerbrew-native.scan.$$" || unwritable
    names+=(careerbrew-native.scan)
  fi
  # Keep the old inodes until the installed CLI starts. A failed rename rolls back too.
  for name in "${names[@]}"; do
    dest="target/release/$name"
    if [ -e "$dest" ]; then ln "$dest" "$stage/$name" || unwritable; fi
    replaced+=("$name")
    mv -f "$stage/.$name.$$" "$dest" || unwritable
  done
  "$program" --version >/dev/null 2>&1 </dev/null || {
    echo "native program build left no program that runs at $program; run scripts/build-native.sh$aside"
    exit 1
  }
  replaced=()
}
