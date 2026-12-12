"""career-ops: the job-search engine careerbrew wraps (https://github.com/career-ops-hq/career-ops).

careerbrew never rebuilds a career-ops feature (docs/VISION.md). It installs one pinned
release outside this repo, keeps that release's data under the careerbrew data root
(`<data root>/career-ops`, through career-ops's own `CAREER_OPS_ROOT`), and runs its npm
scripts and agent modes. careerbrew adds only what career-ops lacks.

Two tracked files hold the contract, like a lockfile:

- `config/career-ops.yaml`: the pinned release (tag and commit) and, for every upstream
  feature, how careerbrew exposes it (`run`, `mode`, or `skip` with a reason), and
  `extra:` where careerbrew adds something on top.
- `config/career-ops-features.txt`: the feature list of the pinned release, one per line.

`tests/unit/test_career_ops.py` fails when the two disagree, and
`.github/workflows/career-ops-drift.yml` files a task when a newer release adds a feature.

The daily scan (issue #644) is careerbrew's `extra:` on `script:scan`: with `jobs_scan_daily` on,
the day watcher runs `scan --json` once per local day and keeps a content-free record (counts
only) in `<data root>/jobs/daily-scan.json` (encrypted); `careerbrew ops status` shows it.
Docs: docs/career-ops.md.
"""

from __future__ import annotations

import json
import os
import re
import shutil
import statistics
import subprocess
from collections.abc import Callable
from datetime import date, datetime
from pathlib import Path
from typing import Any

import yaml

from .. import calendar, events, paths, store

STORY = "US-126"
MANIFEST = paths.REPO_ROOT / "config" / "career-ops.yaml"
FEATURES = paths.REPO_ROOT / "config" / "career-ops-features.txt"
VIAS = ("run", "mode", "skip")
MIN_NODE = (22, 13)


class CareerOpsError(RuntimeError):
    pass


def manifest(path: Path | None = None) -> dict[str, Any]:
    data = yaml.safe_load((path or MANIFEST).read_text(encoding="utf-8")) or {}
    if not isinstance(data, dict) or not isinstance(data.get("features"), dict):
        raise CareerOpsError("config/career-ops.yaml needs a `features:` map")
    return data


def locked_features(path: Path | None = None) -> list[str]:
    lines = (path or FEATURES).read_text(encoding="utf-8").splitlines()
    return [ln.strip() for ln in lines if ln.strip() and not ln.startswith("#")]


def upstream_features(checkout: Path) -> list[str]:
    """Every user-facing feature of a career-ops checkout: npm scripts, routable modes, language mode sets."""
    pkg = json.loads((checkout / "package.json").read_text(encoding="utf-8"))
    out = {f"script:{name}" for name in pkg.get("scripts") or {}}
    modes = checkout / "modes"
    for f in modes.glob("*.md"):
        if not f.name.startswith("_") and f.name != "README.md":
            out.add(f"mode:{f.stem}")
    for sub in ("interview", "regional"):
        for f in (modes / sub).glob("*.md"):
            if f.name != "README.md":
                out.add(f"mode:{f.stem}" if sub == "regional" else f"mode:{sub}/{f.stem}")
    for d in modes.iterdir():
        if d.is_dir() and d.name not in {"interview", "regional", "heuristics", "oferta-signals", "pdf"}:
            out.add(f"lang:{d.name}")
    return sorted(out)


def coverage(features: list[str], m: dict[str, Any]) -> dict[str, Any]:
    """Pure: which upstream features the manifest maps, which it misses, and which it maps but upstream dropped."""
    mapped = m["features"]
    bad = sorted(k for k, v in mapped.items() if not isinstance(v, dict) or v.get("via") not in VIAS or (v.get("via") == "skip" and not v.get("why")))
    unmapped = sorted(set(features) - set(mapped))
    stale = sorted(set(mapped) - set(features))
    reachable = sum(1 for f in features if isinstance(mapped.get(f), dict) and mapped[f].get("via") in {"run", "mode"})
    return {"total": len(features), "mapped": len(features) - len(unmapped), "reachable": reachable, "unmapped": unmapped, "stale": stale, "invalid": bad}


def home(m: dict[str, Any] | None = None) -> Path:
    """Where the pinned release's code lives: outside the repo and outside the data root."""
    env = os.environ.get("CAREERBREW_CAREER_OPS_DIR")
    if env:
        return Path(env).expanduser()
    m = m or manifest()
    base = Path(os.environ.get("XDG_DATA_HOME") or Path.home() / ".local" / "share")
    return base / "careerbrew" / "career-ops" / f"{m['tag']}-{m['commit'][:12]}"


def data_root() -> Path:
    return paths.sub("career-ops")


def env() -> dict[str, str]:
    """The child environment: career-ops reads and writes only `<data root>/career-ops`."""
    e = dict(os.environ)
    e["CAREER_OPS_ROOT"] = str(data_root())
    return e


def node_version(runner: Callable[..., Any] = subprocess.run) -> tuple[int, int] | None:
    if not shutil.which("node"):
        return None
    r = runner(["node", "--version"], capture_output=True, text=True, check=False)
    try:
        major, minor = r.stdout.strip().lstrip("v").split(".")[:2]
        return int(major), int(minor)
    except ValueError:
        return None


def status(runner: Callable[..., Any] = subprocess.run) -> dict[str, Any]:
    m = manifest()
    h = home(m)
    installed = (h / "package.json").is_file()
    head = ""
    if installed and (h / ".git").exists():
        head = runner(["git", "-C", str(h), "rev-parse", "HEAD"], capture_output=True, text=True, check=False).stdout.strip()
    nv = node_version(runner)
    return {
        "tag": m["tag"],
        "commit": m["commit"],
        "installed": installed,
        "head_matches": bool(head) and head == m["commit"],
        "home": str(h),
        "data_root": str(data_root()),
        "node": ".".join(map(str, nv)) if nv else None,
        "node_ok": bool(nv) and nv >= MIN_NODE,
    }


def install(runner: Callable[..., Any] = subprocess.run) -> dict[str, Any]:
    """Fetch the pinned commit, refuse any other commit, install its npm deps, and turn off its community asks."""
    m = manifest()
    h = home(m)
    nv = node_version(runner)
    if not nv or nv < MIN_NODE:
        raise CareerOpsError(f"career-ops needs Node {MIN_NODE[0]}.{MIN_NODE[1]} or newer; found {nv and '.'.join(map(str, nv))}. Install it (brew install node) and run `careerbrew ops install` again")
    if not (h / "package.json").is_file():
        # Fetch the exact commit: the pin may be a fix that is ahead of the tag.
        h.mkdir(parents=True, exist_ok=True)
        git = ["git", "-C", str(h)]
        if not (h / ".git").exists():
            _ok(runner([*git, "init", "--quiet"], check=False), "git init")
            _ok(runner([*git, "remote", "add", "origin", m["upstream"]], check=False), "git remote add")
        _ok(runner([*git, "fetch", "--quiet", "--depth", "1", "origin", m["commit"]], check=False), "git fetch")
        _ok(runner([*git, "checkout", "--quiet", "FETCH_HEAD"], check=False), "git checkout")
    head = runner(["git", "-C", str(h), "rev-parse", "HEAD"], capture_output=True, text=True, check=False).stdout.strip()
    if head != m["commit"]:
        raise CareerOpsError(f"{h} is at {head[:12] or 'no commit'}, not the pinned {m['commit'][:12]} ({m['tag']}); remove that folder and run `careerbrew ops install` again")
    _ok(runner(["npm", "install", "--no-audit", "--no-fund", "--loglevel=error"], cwd=h, env=env(), check=False), "npm install")
    asks = data_root() / "data" / ".community-asks"
    asks.mkdir(parents=True, exist_ok=True)
    (asks / "off").touch()
    return status(runner)


def _ok(r: Any, what: str) -> None:
    if r.returncode != 0:
        raise CareerOpsError(f"{what} failed with exit {r.returncode}")


def _require_installed(m: dict[str, Any]) -> Path:
    h = home(m)
    if not (h / "package.json").is_file():
        raise CareerOpsError("career-ops is not installed; run `careerbrew ops install`")
    return h


def run(script: str, args: list[str], runner: Callable[..., Any] = subprocess.run) -> int:
    """Run one career-ops npm script on the careerbrew data root and return its exit code."""
    m = manifest()
    entry = m["features"].get(f"script:{script}")
    if not isinstance(entry, dict):
        raise CareerOpsError(f"`{script}` is not a career-ops script in config/career-ops.yaml; see `careerbrew ops coverage`")
    if entry.get("via") == "skip":
        raise CareerOpsError(f"careerbrew does not run `{script}`: {entry.get('why')}")
    h = _require_installed(m)
    cmd = ["npm", "run", "--silent", script] + (["--", *args] if args else [])
    return runner(cmd, cwd=h, env=env(), check=False).returncode


def mode_file(name: str) -> Path:
    """The prompt file an agent reads to run one career-ops mode (modes are agent workflows, not programs)."""
    m = manifest()
    entry = m["features"].get(f"mode:{name}")
    if not isinstance(entry, dict) or entry.get("via") == "skip":
        raise CareerOpsError(f"`{name}` is not a career-ops mode careerbrew runs; see `careerbrew ops coverage`")
    h = _require_installed(m)
    sub = "regional" if (h / "modes" / "regional" / f"{name}.md").is_file() else ""
    f = h / "modes" / sub / f"{name}.md"
    if not f.is_file():
        raise CareerOpsError(f"{f} is missing; run `careerbrew ops install`")
    return f


# ---------- readers of career-ops data (reports, tracker, calibrate) ----------
# careerbrew reads career-ops files; it never writes them (career-ops's own scripts do).

_HEAD = re.compile(r"^#\s+(?:[^:\n—–]*:\s*)?(.+?)\s+[—–]\s+(.+?)\s*$")
_FIELD = re.compile(r"^\*\*(Date|URL|Score|Decision):\*\*\s*(.+?)\s*$")
_SCORE = re.compile(r"(\d+(?:\.\d+)?)\s*/\s*5")


def report_id(value: str) -> str:
    """A report or tracker number without its padding: `007` and `7` name the same row (career-ops DATA_CONTRACT)."""
    v = str(value).strip().lstrip("#")
    return str(int(v)) if v.isdigit() else v


def parse_report(name: str, text: str) -> dict[str, Any] | None:
    """Pure: one `reports/{###}-*.md` evaluation report, or None when it has no number or no company."""
    num = re.match(r"^(\d+)-", name)
    if not num:
        return None
    row: dict[str, Any] = {"id": report_id(num.group(1)), "company": "", "role": "", "score": None, "url": "", "date": "", "decision": ""}
    for line in text.splitlines()[:40]:
        if not row["company"] and (h := _HEAD.match(line)):
            row["company"], row["role"] = h.group(1).strip(), h.group(2).strip()
        elif f := _FIELD.match(line):
            key, value = f.group(1).lower(), f.group(2)
            if key == "score":
                s = _SCORE.search(value)
                row["score"] = float(s.group(1)) if s else None
            else:
                row[key] = value
    return row if row["company"] else None


def reports(root: Path | None = None) -> list[dict[str, Any]]:
    """Every evaluation report under `<data root>/career-ops/reports`, by number."""
    folder = (root or data_root()) / "reports"
    out = [r for f in sorted(folder.glob("*.md")) if (r := parse_report(f.name, f.read_text(encoding="utf-8", errors="replace")))]
    return sorted(out, key=lambda r: int(r["id"]) if r["id"].isdigit() else 0)


_TRACKER_FIELDS = {"#": "num", "num": "num", "date": "date", "company": "company", "role": "role", "score": "score", "status": "status", "report": "report", "notes": "notes"}


def parse_tracker(text: str) -> list[dict[str, Any]]:
    """Pure: the rows of career-ops's markdown tracker (`data/applications.md`), mapped by header name."""
    cols: dict[int, str] = {}
    out: list[dict[str, Any]] = []
    for line in text.splitlines():
        if not line.strip().startswith("|"):
            continue
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if not cols:
            cols = {i: _TRACKER_FIELDS[c.lower()] for i, c in enumerate(cells) if c.lower() in _TRACKER_FIELDS}
            continue
        if all(set(c) <= set("-: ") for c in cells):
            continue
        row: dict[str, Any] = {field: cells[i] if i < len(cells) else "" for i, field in cols.items()}
        if not str(row.get("num", "")).strip().lstrip("#").isdigit():
            continue
        row["num"] = report_id(row["num"])
        s = _SCORE.search(str(row.get("score", "")))
        row["score"] = float(s.group(1)) if s else None
        out.append(row)
    return out


def tracker(root: Path | None = None) -> list[dict[str, Any]]:
    """The tracker rows; career-ops reads `data/applications.md` first, then `applications.md`."""
    base = root or data_root()
    for f in (base / "data" / "applications.md", base / "applications.md"):
        if f.is_file():
            return parse_tracker(f.read_text(encoding="utf-8", errors="replace"))
    return []


CALIBRATE_TIMEOUT = 30


def calibrate(runner: Callable[..., Any] = subprocess.run, timeout: float = CALIBRATE_TIMEOUT) -> dict[str, Any] | None:
    """`calibrate.mjs --json` on the careerbrew data root, or None when career-ops has no data, is not
    installed, or the run fails or times out. None means no data, never zero (review.py)."""
    if not data_root().is_dir():
        return None
    try:
        h = home()
        if not (h / "calibrate.mjs").is_file() or not shutil.which("node"):
            return None
        r = runner(["node", "calibrate.mjs", "--json"], cwd=h, env=env(), capture_output=True, text=True, check=False, timeout=timeout)
    except (CareerOpsError, OSError, subprocess.TimeoutExpired):
        return None
    if r.returncode != 0:
        return None
    try:
        data = json.loads(r.stdout)
    except ValueError:
        return None
    return data if isinstance(data, dict) else None


def score_separation(result: dict[str, Any] | None) -> float | None:
    """Pure: interview rate of the highest rated score band minus the lowest, in percentage points.
    None when calibrate says the data is insufficient (fewer than two bands with a rate)."""
    if not result or (result.get("verdict") or {}).get("kind") in (None, "insufficient"):
        return None
    rated = [b for b in result.get("bands") or [] if isinstance(b, dict) and isinstance(b.get("interviewRate"), int | float)]
    if len(rated) < 2:
        return None
    return float(rated[-1]["interviewRate"] - rated[0]["interviewRate"])


# ---------- the daily scan (issue #644): careerbrew's extra on `script:scan` ----------
# career-ops leaves scheduling to the OS (its docs/AUTOMATION.md). careerbrew's day watcher already
# runs all day, so with `jobs_scan_daily` on it runs the scan itself, once per local day.

SCAN_SETTING = "jobs_scan_daily"
SCAN_TIMEOUT = 20 * 60  # a full scan reads 180+ boards; the watcher waits at most this long
SCAN_KEEP = 14  # runs kept: two weeks covers the 7-day success window
SCAN_WINDOW = 7
_RECEIPT_COUNTS = ("scanned", "found", "filtered", "duplicates", "added")


def scan_record_path() -> Path:
    return paths.sub("jobs", "daily-scan.json")


def scan_record() -> dict[str, Any]:
    data = store.read_json(scan_record_path(), {}) if scan_record_path().exists() else {}
    runs = data.get("runs") if isinstance(data, dict) else None
    return {"runs": [r for r in runs or [] if isinstance(r, dict) and r.get("day")]}


def parse_receipt(stdout: str) -> dict[str, Any] | None:
    """Pure: the counts of career-ops's `scan --json` receipt (`careerops.scan.receipt@1`), or None.
    It keeps numbers only: never a URL, a company, or an error text."""
    for line in reversed(stdout.splitlines()):
        line = line.strip()
        if not line.startswith("{"):
            continue
        try:
            data = json.loads(line)
        except ValueError:
            continue
        if not isinstance(data, dict) or not str(data.get("version", "")).startswith("careerops.scan.receipt@"):
            continue
        out: dict[str, Any] = {k: data[k] if isinstance(data.get(k), int) and not isinstance(data.get(k), bool) else None for k in _RECEIPT_COUNTS}
        out["errors"] = len(data["errors"]) if isinstance(data.get("errors"), list) else 0
        out["boards_failed"] = len(data["failed_boards"]) if isinstance(data.get("failed_boards"), list) else 0
        return out
    return None


def scan_result(receipt: dict[str, Any] | None) -> str:
    """Pure: `ok` when the scan returned a receipt and read at least one board; else `failed`.
    career-ops's `--json` exits 2 when any one board errs, so the exit code alone would fail most runs."""
    if receipt is None:
        return "failed"
    scanned = receipt.get("scanned") or 0
    return "failed" if scanned and receipt.get("boards_failed", 0) >= scanned else "ok"


def daily_scan(now: datetime | None = None, runner: Callable[..., Any] = subprocess.run, timeout: float = SCAN_TIMEOUT) -> dict[str, Any] | None:
    """For the watcher: when `jobs_scan_daily` is on and today has no run yet, run `scan --json` once and record
    its counts. None when off, already run today, or on a corporate machine (job hunt is personal-only)."""
    from .. import config, machine

    if not config.get(SCAN_SETTING) or machine.guard_decision("jobs", machine.role()):
        return None
    now = now or calendar.now()
    day = now.date().isoformat()
    rec = scan_record()
    if rec["runs"] and rec["runs"][-1]["day"] == day:
        return None
    row: dict[str, Any] = {"day": day, "at": now.isoformat(timespec="seconds")}
    try:
        h = _require_installed(manifest())
        r = runner(["npm", "run", "--silent", "scan", "--", "--json"], cwd=h, env=env(), capture_output=True, text=True, check=False, timeout=timeout)
        receipt = parse_receipt(r.stdout or "")
        row.update(receipt or {}, exit=r.returncode, result=scan_result(receipt))
        if receipt is None:
            row["error"] = "no-receipt"
    except CareerOpsError:
        row.update(result="failed", error="not-installed")
    except subprocess.TimeoutExpired:
        row.update(result="failed", error="timeout")
    except OSError:
        row.update(result="failed", error="cannot-start")
    rec["runs"] = (rec["runs"] + [row])[-SCAN_KEEP:]
    store.write_json(scan_record_path(), rec)
    events.emit("jobs.scan.daily", status=row["result"], error=row.get("error"), added=row.get("added"), story=STORY.lower())
    return row


def _iso_day(text: str) -> date | None:
    try:
        return date.fromisoformat(text.strip()[:10])
    except ValueError:
        return None


def scan_lag(text: str, today: date, days: int = SCAN_WINDOW) -> dict[str, Any]:
    """Pure: from career-ops's `data/scan-history.tsv`, the median days from a posting's `posted_at` to its
    `first_seen`, over `added` rows first seen in the last `days` days. Rows with no posted date are left out."""
    cols = {"first_seen": 1, "status": 5, "posted_at": 8}  # career-ops SCAN_HISTORY_COLUMNS order
    lags: list[int] = []
    for i, line in enumerate(text.splitlines()):
        cells = line.split("\t")
        if i == 0 and cells[0].strip() == "url":
            cols = {k: cells.index(k) for k in cols if k in cells}
            continue
        cell = {k: cells[c] if c < len(cells) else "" for k, c in cols.items()}
        if (cell.get("status", "").strip() or "added") != "added":
            continue
        seen, posted = _iso_day(cell.get("first_seen", "")), _iso_day(cell.get("posted_at", ""))
        if seen and posted and 0 <= (today - seen).days < days:
            lags.append(max((seen - posted).days, 0))
    return {"postings": len(lags), "median_days": statistics.median(lags) if lags else None}


def scan_status(today: date | None = None) -> dict[str, Any]:
    """The daily scan for `ops status`: on or off, the last run, ok and failed days in the last 7, and the lag."""
    from .. import config

    today = today or calendar.now().date()
    runs = scan_record()["runs"]
    week = [r for r in runs if (d := _iso_day(r["day"])) and 0 <= (today - d).days < SCAN_WINDOW]
    history = data_root() / "data" / "scan-history.tsv"
    text = history.read_text(encoding="utf-8", errors="replace") if history.is_file() else ""
    return {
        "on": bool(config.get(SCAN_SETTING)),
        "last": runs[-1] if runs else None,
        "ok_days": sum(1 for r in week if r.get("result") == "ok"),
        "failed_days": sum(1 for r in week if r.get("result") != "ok"),
        "lag": scan_lag(text, today),
    }
