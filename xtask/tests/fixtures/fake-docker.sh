#!/bin/sh
# HOME is the synthetic Docker client's per-test home.
exec "${0%/*}/../../../.venv/bin/python" "$HOME/../unit-transport" "$@"
