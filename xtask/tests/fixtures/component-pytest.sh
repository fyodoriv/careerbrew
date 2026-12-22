#!/bin/sh
# Only the toy project's pytest subprocess. Each checkout gets a fresh log.
set -eu
dir=${0%/*}
n=0
while test -f "$dir/$n.code"; do n=$((n + 1)); done
# Check the real test, source, search path and argument order before replay.
test "${PYTHONPATH#/private}" = "${PWD#/private}/src:${PYTHONPATH##*:}" || exit 125
last=${PYTHONPATH##*:}
test "${last#/private}" = "${PWD#/private}" || exit 125
{
    printf '%s\0' "$@" | shasum -a 256
    shasum -a 256 src/toy/__init__.py tests/test_double.py
} > "$dir/$n.inputs"
if test -f "$dir/python"; then
    IFS= read -r python < "$dir/python"
    code=0
    "$python" "$@" || code=$?
else
    IFS= read -r expected < "$dir/$n.expected"
    actual=$(shasum -a 256 < "$dir/$n.inputs")
    test "${actual%% *}" = "$expected" || exit 125
    IFS= read -r code < "$dir/$n.replay"
fi
printf '%s\n' "$code" > "$dir/$n.code"
exit "$code"
