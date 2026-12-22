#!/usr/bin/env bash
# Stop a commit that the hosted native part would refuse. Two checks: Git ignores
# no Rust source or Cargo.toml under crates/ or xtask/, and each added file that
# the migration inventory covers has a row. Runs on macOS /bin/bash 3.2.
set -euo pipefail
export LC_ALL=C

top=$(git rev-parse --show-toplevel)
cd "$top"
rule=xtask/src/inventory.rs
failed=0

# A name Git had to quote, or one that .gitignore would read as a pattern.
refuse() {
  printf 'Rename this file first, its name has special characters: %s\n' "$1" >&2
}

# The .gitignore lines that admit one file, parent directories first.
allow_lines() {
  local rest=$1 parent='' open=''
  while [[ $rest == */* ]]; do
    parent=${parent:+$parent/}${rest%%/*}
    rest=${rest#*/}
    # Below an ignored directory, each level needs its own pair of rules.
    if [[ -n $open ]] || git check-ignore -q --no-index -- "$parent"; then
      open=1
      printf '!/%s/\n/%s/*\n' "$parent" "$parent" >&2
    fi
  done
  printf '!/%s\n' "$1" >&2
}

ignored=$(git -c core.quotePath=false ls-files --others --ignored --exclude-standard \
  -- crates xtask ':(exclude,glob)**/target/**')
while IFS= read -r path; do
  case $path in
    *.rs | */Cargo.toml | *.rs\" | */Cargo.toml\") ;;
    *) continue ;;
  esac
  failed=1
  case $path in
    \"* | *[\*\?\[\]\\]*) refuse "$path" ;;
    *)
      printf 'Git ignores %s. Add to .gitignore, then stage both:\n' "$path" >&2
      allow_lines "$path"
      ;;
  esac
done <<<"$ignored"

# The strings of one constant in the inventory check, so both use one rule.
constant() {
  local values
  values=$(awk -v start="const $1: " '
    index($0, start) == 1 { found = 1; sub(/^[^=]*=/, "") }
    found {
      line = $0
      while (match(line, /"[^"]*"/)) {
        print substr(line, RSTART + 1, RLENGTH - 2)
        line = substr(line, RSTART + RLENGTH)
      }
      if ($0 ~ /;[ \t]*$/) exit
    }' "$rule")
  if [[ -z $values ]]; then
    echo "check-commit-files: cannot read $1 from $rule; update this script" >&2
    exit 1
  fi
  printf '%s\n' "$values"
}

# Added files as ":000000 <mode> <old> <new> A<tab><path>".
added=$(git -c core.quotePath=false diff --cached --raw --no-renames --diff-filter=A)
if [[ -n $added && -f $rule ]]; then
  inventory=$(constant INVENTORY)
  fragments=$(constant FRAGMENTS)
  config=$(constant NATIVE_CONFIG)
  extensions=$(constant SOURCE_EXTENSIONS)

  # macOS awk refuses a newline in a -v value, so the lists go through the environment.
  covered=$(CONFIG=$config EXTENSIONS=$extensions awk -F '\t' '
    BEGIN {
      split(ENVIRON["CONFIG"], c, "\n")
      for (i in c) named[c[i]] = 1
      count = split(ENVIRON["EXTENSIONS"], ext, "\n")
    }
    {
      split($1, meta, " ")
      bare = $2
      sub(/"$/, "", bare)
      hit = meta[2] == "100755" || bare in named
      for (i = 1; i <= count; i++)
        if (substr(bare, length(bare) - length(ext[i]) + 1) == ext[i]) hit = 1
      if (hit) print $2
    }' <<<"$added")

  if [[ -n $covered ]]; then
    # The staged inventory and its fragments, through one Git process.
    tables=$(git ls-files -- "$inventory" "$fragments" | awk -v main="$inventory" -v dir="$fragments" '
      $0 == main || (index($0, dir) == 1 && /\.csv$/ && index(substr($0, length(dir) + 1), "/") == 0) { print ":" $0 }')
    rows=$(git cat-file --batch <<<"$tables")
    missing=$(awk '
      NR == FNR {
        if (substr($0, 1, 1) == "\"") { split($0, quoted, "\""); named[quoted[2]] = 1 }
        else { split($0, plain, ","); named[plain[1]] = 1 }
        next
      }
      !($0 in named)' <(printf '%s\n' "$rows") <(printf '%s\n' "$covered"))

    while IFS= read -r path; do
      [[ -n $path ]] || continue
      failed=1
      case $path in
        \"* | *,*)
          refuse "$path"
          continue
          ;;
        *.rs | *.toml | *.lock) kind=keep-native,rust-00 ;;
        *) kind=port,rust-27 ;;
      esac
      printf 'No inventory row names %s.\n' "$path" >&2
      printf 'Add this row to %s<your-change>.csv (no header), then stage it:\n' "$fragments" >&2
      printf '%s,%s,What this file does\n' "$path" "$kind" >&2
    done <<<"$missing"
  fi
fi

exit "$failed"
