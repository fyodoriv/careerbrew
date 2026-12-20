"""The weekly dotfiles maintenance trigger at work-session start (issue #1167, US-124).

`/work`, `/work setup` and `careerbrew day run` all pass through `day run`, so they share this one gate:

- Personal machine only: a corporate role refuses before any binary is looked up.
- Asynchronous: `dotfiles maintenance work-session` is spawned with no wait and all streams closed,
  so session start never waits on profile reads, locking or maintenance.
- One entry point only: careerbrew never calls `retry`, an update, a finance task or an app deploy.
  Dotfiles (`work-session-maintenance.py`, dotfiles #1388) owns the macOS and chezmoi profile check,
  the per-user lock, the seven-day receipt, and the bounded step list. Concurrent starts may both
  spawn it; its lock runs one pass.
- No retry after a failure: a failed receipt is left alone until seven days have elapsed; the
  one-line summary names dotfiles' explicit `dotfiles maintenance retry` command.

Only dotfiles' small plain-JSON receipt (`receipt.json`: timestamps and a status word) is read, never
its HTML report. Nothing personal or company-named is logged.
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import time
from pathlib import Path
from typing import Any

from .. import events

ENTRY_POINT = "dotfiles"
ARGS = ("maintenance", "work-session")
COMMAND = "dotfiles maintenance work-session"
STATUS_COMMAND = "dotfiles maintenance status"
RETRY_COMMAND = "dotfiles maintenance retry"
REPORT = "~/.local/state/dotfiles/maintenance/latest.html"
WEEK_SECONDS = 7 * 24 * 60 * 60
RECEIPT_STATUSES = ("running", "succeeded", "failed")


def state_dir() -> Path | None:
    """Dotfiles' maintenance state folder (`$XDG_STATE_HOME/dotfiles/maintenance` or `~/.local/state/...`)."""
    root = Path(os.environ.get("XDG_STATE_HOME", ""))
    if not root.is_absolute():
        home = os.environ.get("HOME", "")
        if not home:
            return None
        root = Path(home) / ".local" / "state"
    return root / "dotfiles" / "maintenance"


def receipt() -> dict[str, Any]:
    """The last pass's timestamps and status from dotfiles' receipt; `{}` when absent or unreadable."""
    directory = state_dir()
    if directory is None:
        return {}
    try:
        data = json.loads((directory / "receipt.json").read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}
    if not isinstance(data, dict):
        return {}
    out: dict[str, Any] = {}
    for key in ("attempted", "successful", "next_eligible"):
        if type(data.get(key)) is int and 0 <= data[key] <= 2**63 - 1:
            out[key] = data[key]
    if data.get("status") in RECEIPT_STATUSES:
        out["status"] = data["status"]
    return out


def _result(status: str, event_status: str, line: str, **extra: Any) -> dict[str, Any]:
    events.emit("workday.maintenance", status=event_status)
    return {"status": status, "line": line, **extra}


def _in_days(seconds: int) -> str:
    return f"{max(1, (seconds + 86399) // 86400)}d"


def start(role: str) -> dict[str, Any]:
    """Trigger the weekly pass when eligible; return the content-free summary `day run` shows."""
    if role == "corporate":
        return _result("refused", "refused", "maintenance: weekly dotfiles pass is personal-only; skipped on this corporate machine")
    exe = shutil.which(ENTRY_POINT)
    if not exe:
        return _result("missing", "skipped", "maintenance: dotfiles is not installed; weekly pass skipped")
    previous = receipt()
    now = int(time.time())
    attempted = previous.get("attempted", 0)
    next_eligible = previous.get("next_eligible", attempted + WEEK_SECONDS if attempted else 0)
    if attempted and now < next_eligible:
        left = _in_days(next_eligible - now)
        if previous.get("status") == "failed":
            return _result(
                "failed",
                "skipped",
                f"maintenance: last dotfiles pass failed; next eligible in {left} (retry: `{RETRY_COMMAND}`)",
                next_eligible=next_eligible,
                retry=RETRY_COMMAND,
            )
        return _result(
            "recent",
            "skipped",
            f"maintenance: weekly dotfiles pass already recorded; next eligible in {left} (report: {REPORT})",
            next_eligible=next_eligible,
            report=REPORT,
        )
    try:
        subprocess.Popen(  # noqa: S603 -- fixed argv of the installed dotfiles weekly entry point
            [exe, *ARGS],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            start_new_session=True,
        )
    except OSError:
        return _result("error", "failed", f"maintenance: could not start `{COMMAND}` in the background; run it by hand if needed")
    return _result(
        "started",
        "ok",
        f"maintenance: weekly dotfiles pass started in the background (status: `{STATUS_COMMAND}`; report: {REPORT})",
        command=COMMAND,
        report=REPORT,
    )
