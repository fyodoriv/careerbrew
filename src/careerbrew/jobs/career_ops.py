"""career-ops: the job-search engine careerbrew wraps (https://github.com/career-ops-hq/career-ops).

careerbrew never rebuilds a career-ops feature (docs/VISION.md). It installs one pinned
release outside this repo, keeps that release's data under the careerbrew data root
(`<data root>/career-ops`, through career-ops's own `.career-ops-data` marker file in the
checkout, with `CAREER_OPS_ROOT` as a second guard), and runs its npm scripts and agent
modes. careerbrew adds only what career-ops lacks.

Two tracked files hold the contract, like a lockfile:

- `config/career-ops.yaml`: the pinned release (tag and commit) and, for every upstream
  feature, how careerbrew exposes it (`run`, `mode`, or `skip` with a reason), and
  `extra:` where careerbrew adds something on top.
- `config/career-ops-features.txt`: the feature list of the pinned release, one per line.

`tests/unit/test_career_ops.py` fails when the two disagree, and
`.github/workflows/career-ops-drift.yml` files a task when a newer release adds a feature.
Docs: docs/career-ops.md.
"""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
from collections.abc import Callable
from datetime import datetime
from pathlib import Path
from typing import Any
from urllib.parse import parse_qsl, urlencode, urlsplit, urlunsplit

import yaml

from .. import calendar, paths

STORY = "US-126"
MANIFEST = paths.REPO_ROOT / "config" / "career-ops.yaml"
FEATURES = paths.REPO_ROOT / "config" / "career-ops-features.txt"
VIAS = ("run", "mode", "skip")
# career-ops's resolver reads this file in the checkout when no env var names the data root
# (upstream modes/_shared.md "Data Root Resolution Order", path-resolver.mjs getCareerOpsRoot).
MARKER = ".career-ops-data"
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


def marker_ok(h: Path) -> bool:
    """True when the checkout's marker names this data root, so every career-ops script and
    agent mode writes there even in a shell without `CAREER_OPS_ROOT` (issue #714)."""
    try:
        return (h / MARKER).read_text(encoding="utf-8").strip() == str(data_root())
    except OSError:
        return False


def write_marker(h: Path) -> None:
    """Point the checkout at `<data root>/career-ops`; career-ops's own .gitignore leaves the file out."""
    if not marker_ok(h):
        (h / MARKER).write_text(str(data_root()) + "\n", encoding="utf-8")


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
        "data_marker": installed and marker_ok(h),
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
    write_marker(h)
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
    if script == "liveness":
        args = args.copy()
        for i, arg in enumerate(args):
            prefix = "--file=" if arg.startswith("--file=") else ""
            if prefix or (i > 0 and args[i - 1] == "--file"):
                value = arg.removeprefix(prefix)
                if value.strip() and not value.startswith("--"):
                    args[i] = prefix + str(Path(value).absolute())
    cmd = ["npm", "run", "--silent", script] + (["--", *args] if args else [])
    return runner(cmd, cwd=h, env=env(), check=False).returncode


def mode_file(name: str) -> Path:
    """The prompt file an agent reads to run one career-ops mode (modes are agent workflows, not programs)."""
    m = manifest()
    entry = m["features"].get(f"mode:{name}")
    if not isinstance(entry, dict) or entry.get("via") == "skip":
        raise CareerOpsError(f"`{name}` is not a career-ops mode careerbrew runs; see `careerbrew ops coverage`")
    h = _require_installed(m)
    write_marker(h)  # an install made before the marker existed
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
    # The report can quote the job description before its final Machine Summary.
    _, heading, summary = text.rpartition("\n## Machine Summary\n")
    block = re.match(r"\s*```yaml\n(.*?)\n```(?:\n|$)", summary, re.DOTALL)
    if heading and block:
        for field in re.finditer(r"^(posting_location|advertised_comp):[ \t]*(.+)$", block[1], re.MULTILINE):
            try:
                value = yaml.safe_load(field[2])
            except yaml.YAMLError:
                continue
            if isinstance(value, str) and value.strip():
                row[field[1]] = value.strip()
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


# career-ops's own tracking-parameter list (`url-key.mjs`, TRACKING_PARAMS).
_TRACKING = re.compile(r"^(utm_.*|gh_src|fbclid|gclid|mc_cid|mc_eid|igshid|_hsenc|_hsmi|trk|trackingid|msclkid|gbraid|wbraid|yclid|ttclid|twclid|li_fat_id|mkt_tok)$", re.IGNORECASE)
_STAMP = re.compile(r"^\d{4}-\d{2}-\d{2}(T([01]\d|2[0-3]):[0-5]\d:[0-5]\d([+-]([01]\d|2[0-3]):[0-5]\d)?)?$")


def url_key(url: str) -> str:
    """Pure: the comparable form of a posting URL, the generic part of career-ops's `normalizeUrl`.

    https for http, a lowercase host, no fragment, no tracking parameters, the rest sorted, and no
    single trailing slash. It skips upstream's per-board rewrites, so a URL only a rewrite would
    match stays unmatched: the posting then keeps its rank, never loses it by mistake.
    """
    try:
        u = urlsplit(str(url).strip())
    except ValueError:
        return ""
    if u.scheme.lower() not in ("http", "https") or not u.hostname:
        return ""
    host = u.hostname.removesuffix(".") if not u.hostname.endswith("..") else u.hostname
    netloc = host + (f":{u.port}" if u.port else "")
    query = urlencode(sorted((k, v) for k, v in parse_qsl(u.query, keep_blank_values=True) if not _TRACKING.match(k)))
    path = u.path[:-1] if len(u.path) > 1 and u.path.endswith("/") else u.path or "/"
    return urlunsplit(("https", netloc, path, query, ""))


def liveness_path(root: Path | None = None) -> Path:
    return (root or data_root()) / "data" / "liveness-checks.tsv"


def _instant(stamp: str) -> float:
    at = datetime.fromisoformat(stamp)
    return (at if at.tzinfo else at.replace(tzinfo=calendar.local_tz())).timestamp()


def parse_liveness(text: str) -> dict[str, dict[str, str]]:
    """Pure: career-ops's `data/liveness-checks.tsv` (`url`, `checked_at`, `result`), newest verdict per URL key.

    Only `active` and `expired` rows count (career-ops records no other verdict); a bad row is skipped.
    """
    out: dict[str, dict[str, str]] = {}
    for line in text.splitlines():
        if not line.strip() or line.startswith("url\t"):
            continue
        url, stamp, result = ([*line.split("\t"), "", ""])[:3]
        key, stamp = url_key(url), stamp.strip()
        if not key or result not in ("active", "expired") or not _STAMP.match(stamp):
            continue
        try:
            at = _instant(stamp)
        except ValueError:
            continue
        old = out.get(key)
        if old is None or _instant(old["checked_at"]) <= at:
            out[key] = {"result": result, "checked_at": stamp}
    return out


def liveness(root: Path | None = None) -> dict[str, dict[str, str]]:
    """The newest liveness verdict per posting URL key; empty when career-ops has not checked any."""
    f = liveness_path(root)
    return parse_liveness(f.read_text(encoding="utf-8", errors="replace")) if f.is_file() else {}


def expired(url: str, checks: dict[str, dict[str, str]]) -> bool:
    """True when the newest liveness verdict for this posting URL is `expired`."""
    return (checks.get(url_key(url)) or {}).get("result") == "expired"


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
