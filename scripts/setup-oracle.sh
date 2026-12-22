#!/usr/bin/env bash
# Only the recorder needs Python. Replay reads the JSON in setup_contracts.rs.
set -euo pipefail
pin=714a16396b702d7c1fb19af69495a15b56d1f092
scratch=$(mktemp -d)
trap 'rm -r "$scratch"' EXIT
git archive "$pin" -- src/careerbrew pyproject.toml uv.lock README.md LICENSE | tar -xf - -C "$scratch"
uv sync --quiet --locked --no-dev --directory "$scratch"
mkdir "$scratch/home"
env -i HOME="$scratch/home" PATH=/usr/bin:/bin "$scratch/.venv/bin/python" -I - "$pin" >"$scratch/answers" <<'PY'
import hashlib
import json
import os
import pwd
import sys
from pathlib import Path
from unittest.mock import patch

from careerbrew import machine, msauth, plugins

home = Path.home()
os.chdir(home)
user = pwd.getpwuid(os.getuid())
cases = []
for location, path, flag in [
    ("fixture", "~/.setup-marker", ""),
    ("fixture", "~/.setup-marker", "1"),
    ("fixture", "", ""),
    ("fixture", "~//.setup-marker", ""),
    ("fixture", "~/.setup-marker", ""),
    ("fixture", "~/.setup-marker/", ""),
    ("fixture", ".setup-marker/", ""),
    ("fixture", "~/.setup-marker/.", ""),
    ("fixture", ".setup-marker/.", ""),
    ("fixture", "~/./.setup-marker", ""),
    ("fixture", ".//.setup-marker", ""),
    ("fixture", "~@account/.", ""),
    ("fixture", "~@account/missing-marker-303", ""),
    ("fixture", "~unknown-setup-account-303/x", "1"),
    ("absent", "~", ""),
    ("empty", "~", ""),
    ("empty", "~/tmp", ""),
]:
    if path == "~//.setup-marker":
        (home / ".setup-marker").touch()
    if location == "absent":
        os.environ.pop("HOME")
    else:
        os.environ["HOME"] = "" if location == "empty" else str(home)
    os.environ["SETUP_FLAG"] = flag
    marker = path.replace("@account", user.pw_name)
    manifest = {"name": "sample", "version": "0.1.0", "detect": {"paths": [marker], "env": ["SETUP_FLAG"]}}
    with patch.object(plugins, "installed", return_value=[{"manifest": manifest}]):
        try:
            answer = machine.suggest()
        except RuntimeError:
            answer = "refuse"
    cases.append(dict(home=location, path=path, flag=flag, present=(home / ".setup-marker").exists(), answer=answer))
outside = "temporarily_unavailable"
assert outside not in msauth.ENDED
refusal = msauth.classify_refresh({"error": outside})
print(json.dumps({
    "pin": sys.argv[1],
    "markers": cases,
    "guard": machine.guard_decision("jobs", "corporate"),
    "outside": {"reason": outside, "refusal_sha256": hashlib.sha256(refusal.encode()).hexdigest()},
    "ended": {reason: msauth.classify_refresh({"error": reason}) for reason in msauth.ENDED},
}, indent=2))
PY
cp "$scratch/answers" crates/setup/tests/setup_answers.json
