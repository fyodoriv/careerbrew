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
import signal
import statistics
import subprocess
import sys
from collections.abc import Callable
from datetime import date, datetime
from pathlib import Path
from typing import Any
from urllib.parse import parse_qsl, urlencode, urlsplit, urlunsplit

import yaml

from .. import calendar, events, paths, store
from .node_runtime import REQUIREMENT, node_version, supported

STORY = "US-126"
MANIFEST = paths.REPO_ROOT / "config" / "career-ops.yaml"
FEATURES = paths.REPO_ROOT / "config" / "career-ops-features.txt"
VIAS = ("run", "mode", "skip")
# career-ops's resolver reads this file in the checkout when no env var names the data root
# (upstream modes/_shared.md "Data Root Resolution Order", path-resolver.mjs getCareerOpsRoot).
MARKER = ".career-ops-data"
# Upstream keeps shared context in `modes/_*.md`, but `_onboarding.md` is the first-run mode
# that writes `portals.yml` and `config/profile.yml` (issue #713). It is routed as `onboarding`.
PRIVATE_MODES = {"onboarding": "_onboarding.md"}
# A web Actions run holds a server thread until the script ends (issue #698). These scripts serve a page
# until stopped, so a web run refuses them; any other script is stopped, with its whole process group,
# after WEB_SECONDS. A run in a terminal has neither limit.
WEB_REFUSED = frozenset({"serve:dashboard", "ui", "capture:server"})
WEB_SECONDS = 900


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
    out.update(f"mode:{name}" for name, file in PRIVATE_MODES.items() if (modes / file).is_file())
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
        "node_ok": supported(nv),
    }


def install(runner: Callable[..., Any] = subprocess.run) -> dict[str, Any]:
    """Fetch the pinned commit, refuse any other commit, install its npm deps, and turn off its community asks."""
    from ..cli import say

    def step(what: str, cmd: list[str], **kw: Any) -> None:
        if _has_descriptor(sys.stdout):
            result = runner(cmd, check=False, **kw)
        else:
            result = _run_piped(runner, cmd, **kw)
            if result.stdout:
                say(result.stdout.removesuffix("\n"))
        if result.returncode != 0:
            raise CareerOpsError(f"{what} failed with exit {result.returncode}")

    m = manifest()
    h = home(m)
    for tool, package in (("git", "git"), ("npm", "node")):
        if not shutil.which(tool):
            raise CareerOpsError(f"career-ops needs {tool}. Run `brew install {package}`, then `careerbrew ops install` again")
    nv = node_version(runner)
    if not supported(nv):
        raise CareerOpsError(f"career-ops needs {REQUIREMENT}; found {nv and '.'.join(map(str, nv))}. Install it (brew install node) and run `careerbrew ops install` again")
    if not (h / "package.json").is_file():
        # Fetch the exact commit: the pin may be a fix that is ahead of the tag.
        h.mkdir(parents=True, exist_ok=True)
        git = ["git", "-C", str(h)]
        if not (h / ".git").exists():
            step("git init", [*git, "init", "--quiet"])
            step("git remote add", [*git, "remote", "add", "origin", m["upstream"]])
        step("git fetch", [*git, "fetch", "--quiet", "--depth", "1", "origin", m["commit"]])
        step("git checkout", [*git, "checkout", "--quiet", "FETCH_HEAD"])
    head = runner(["git", "-C", str(h), "rev-parse", "HEAD"], capture_output=True, text=True, check=False).stdout.strip()
    if head != m["commit"]:
        raise CareerOpsError(f"{h} is at {head[:12] or 'no commit'}, not the pinned {m['commit'][:12]} ({m['tag']}); remove that folder and run `careerbrew ops install` again")
    write_marker(h)
    step("npm install", ["npm", "install", "--no-audit", "--no-fund", "--loglevel=error"], cwd=h, env=env())
    asks = data_root() / "data" / ".community-asks"
    asks.mkdir(parents=True, exist_ok=True)
    (asks / "off").touch()
    return status(runner)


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
    if _has_descriptor(sys.stdout):
        return runner(cmd, cwd=h, env=env(), check=False).returncode
    # Captured output (the web Actions view): the child gets a pipe, and its text goes through
    # Python's stdout, or it would land in the server's terminal (issue #718).
    if script in WEB_REFUSED:
        raise CareerOpsError(f"`{script}` serves a page until you stop it, so the web app does not run it; run `careerbrew ops run {script}` in a terminal")
    piped = _run_in_group if runner is subprocess.run else runner
    try:
        r = _run_piped(piped, cmd, cwd=h, env=env(), timeout=WEB_SECONDS)
    except subprocess.TimeoutExpired as e:
        sys.stdout.write(e.output if isinstance(e.output, str) else (e.output or b"").decode(errors="replace"))
        sys.stdout.write(f"\nstopped `{script}` after {WEB_SECONDS} s; run `careerbrew ops run {script}` in a terminal for a longer run\n")
        return 124
    sys.stdout.write(r.stdout or "")
    return r.returncode


def _run_piped(runner: Callable[..., Any], cmd: list[str], **kw: Any) -> subprocess.CompletedProcess[str]:
    """Keep both streams in order for a web action instead of inheriting the server terminal."""
    return runner(cmd, check=False, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace", **kw)


def _run_in_group(cmd: list[str], *, timeout: float, check: bool = False, **kw: Any) -> subprocess.CompletedProcess[str]:
    """subprocess.run for a web run: on timeout, stop the child and every process it started, not only npm."""
    with subprocess.Popen(cmd, start_new_session=True, **kw) as p:  # its own process group, owned by this call
        try:
            out, _ = p.communicate(timeout=timeout)
        except subprocess.TimeoutExpired:
            try:
                os.killpg(p.pid, signal.SIGKILL)
            except (ProcessLookupError, PermissionError):  # the group is gone, or only the leader is left to stop
                p.kill()
            out, _ = p.communicate()
            raise subprocess.TimeoutExpired(cmd, timeout, output=out) from None
    return subprocess.CompletedProcess(cmd, p.returncode, out)


def _has_descriptor(stream: Any) -> bool:
    try:
        stream.fileno()
    except (AttributeError, OSError, ValueError):  # io.UnsupportedOperation is both an OSError and a ValueError
        return False
    return True


def mode_files(name: str) -> list[Path]:
    """Resolve a named mode or list the runnable prompts in a language set."""
    m = manifest()
    language = m["features"].get(f"lang:{name}")
    if not isinstance(language, dict) or language.get("via") != "mode":
        return [mode_file(name)]
    checkout = _require_installed(m)
    write_marker(checkout)
    directory = checkout / "modes" / name
    prompts = sorted(p for p in directory.rglob("*.md") if p.is_file() and p.name != "README.md" and not p.name.startswith("_"))
    if not prompts:
        raise CareerOpsError(f"{directory} has no prompts; run `careerbrew ops install`")
    return prompts


def mode_file(name: str) -> Path:
    """Resolve the prompt for a named career-ops mode."""
    m = manifest()
    entry = m["features"].get(f"mode:{name}")
    if not isinstance(entry, dict) or entry.get("via") == "skip":
        raise CareerOpsError(f"`{name}` is not a career-ops mode careerbrew runs; see `careerbrew ops coverage`")
    h = _require_installed(m)
    write_marker(h)  # an install made before the marker existed
    if name in PRIVATE_MODES:
        f = h / "modes" / PRIVATE_MODES[name]
    else:
        sub = "regional" if (h / "modes" / "regional" / f"{name}.md").is_file() else ""
        f = h / "modes" / sub / f"{name}.md"
    if not f.is_file():
        raise CareerOpsError(f"{f} is missing; run `careerbrew ops install`")
    return f


# ---------- readers of career-ops data (reports, tracker, calibrate) ----------
# careerbrew reads career-ops files; it never writes them (career-ops's own scripts do).

# `# Evaluation: {Company} — {Role}`. The fr, nl, it, id, ja, ko, pl, da, nb and hi templates write ` -- `
# (issue #833). Like career-ops's own reader (`add-entry.mjs`), a spaced dash of one or two characters splits.
# The kinds are tried in this order, so `Acme — Staff Engineer - Platform` keeps the role's own hyphen.
_HEADS = tuple(re.compile(rf"^#\s+(?:[^:\n—–]*:\s*)?(.+?)\s+{sep}\s+(.+?)\s*$") for sep in ("[—–]", "--", "-"))
_FIELD = re.compile(r"^\*\*(Date|URL|Score|Decision):\*\*\s*(.+?)\s*$")
# A dot or a comma is the decimal mark: career-ops writes `4,2/5` in its nl, de and fr modes (issue 832).
# The score starts the value, so `pending — compare with 3/5` and `-1/5` are no score, and `4.2/50` is
# not out of 5 (issue 834). Full-width digits and marks read as ASCII, as career-ops's `parseScore` does.
_SCORE = re.compile(r"^\s*(\d+(?:[.,]\d+)?)\s*/\s*5(?![.,]?\d)")
_FULLWIDTH = str.maketrans({**{chr(0xFF10 + i): str(i) for i in range(10)}, "\uff0e": ".", "\uff0c": ","})


def _score(value: object) -> float | None:
    """Pure: the score out of 5 in a report line or tracker cell, or None when it has none.
    Only 0 to 5 counts: career-ops reads any other value as no score (issue 834)."""
    s = _SCORE.match(str(value).translate(_FULLWIDTH).replace("**", ""))
    score = float(s.group(1).replace(",", ".")) if s else None
    return score if score is not None and 0 <= score <= 5 else None


def report_id(value: str) -> str:
    """A report or tracker number without its padding: `007` and `7` name the same row (career-ops DATA_CONTRACT)."""
    v = str(value).strip().lstrip("#")
    return str(int(v)) if v.isdigit() else v


def _heading(line: str) -> re.Match[str] | None:
    """Pure: the company and role of a report's `#` heading, by the first separator kind it holds."""
    return next((m for pattern in _HEADS if (m := pattern.match(line))), None)


def parse_report(name: str, text: str) -> dict[str, Any] | None:
    """Pure: one `reports/{###}-*.md` evaluation report, or None when it has no number or no company."""
    num = re.match(r"^(\d+)-", name)
    if not num:
        return None
    row: dict[str, Any] = {"id": report_id(num.group(1)), "company": "", "role": "", "score": None, "url": "", "date": "", "decision": ""}
    for line in text.splitlines()[:40]:
        if not row["company"] and (h := _heading(line)):
            row["company"], row["role"] = h.group(1).strip(), h.group(2).strip()
        elif f := _FIELD.match(line):
            key, value = f.group(1).lower(), f.group(2)
            if key == "score":
                row["score"] = _score(value)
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


def duplicate_reports(root: Path | None = None) -> dict[str, list[str]]:
    """Report numbers that two or more report files share, with their file names (issue 836).

    career-ops keeps numbers unique only when its reserve script names them, and `jobs choose` takes a number.
    """
    folder = (root or data_root()) / "reports"
    files: dict[str, list[str]] = {}
    for f in sorted(folder.glob("*.md")):
        if r := parse_report(f.name, f.read_text(encoding="utf-8", errors="replace")):
            files.setdefault(r["id"], []).append(f.name)
    return {rid: names for rid, names in files.items() if len(names) > 1}


# A scan writes no report: it appends new postings to the inbox `data/pipeline.md` and every posting it saw to
# `data/scan-history.tsv` (upstream scan.mjs PIPELINE_PATH and SCAN_HISTORY_PATH). The `pipeline` mode then
# evaluates each `- [ ]` inbox line and checks it off; a struck-out `- [ ] ~~...~~` line is an expired posting.
SCAN_FILES = ("scan-history.tsv", "pipeline.md")
_PENDING = re.compile(r"^- \[ \]\s+(?!~~)")


def pending_postings(text: str) -> int:
    """Pure: the inbox lines the `pipeline` mode has yet to evaluate (modes/pipeline.md: `- [ ] ` lines)."""
    return sum(1 for line in text.splitlines() if _PENDING.match(line))


def scan_state(root: Path | None = None) -> dict[str, Any]:
    """When career-ops last scanned (the newest mtime of its scan files, or None) and the inbox postings left to evaluate."""
    folder = (root or data_root()) / "data"
    files = [f for name in SCAN_FILES if (f := folder / name).is_file()]
    inbox = folder / "pipeline.md"
    return {
        "mtime": max((f.stat().st_mtime for f in files), default=None),
        "pending": pending_postings(inbox.read_text(encoding="utf-8", errors="replace")) if inbox.is_file() else 0,
    }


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
        row["score"] = _score(row.get("score", ""))
        out.append(row)
    return out


def _tracker_file(base: Path) -> Path | None:
    for f in (base / "data" / "applications.md", base / "applications.md"):
        if f.is_file():
            return f
    return None


def tracker(root: Path | None = None) -> list[dict[str, Any]]:
    """The tracker rows; career-ops reads `data/applications.md` first, then `applications.md`."""
    f = _tracker_file(root or data_root())
    return parse_tracker(f.read_text(encoding="utf-8", errors="replace")) if f else []


# career-ops states (`templates/states.yml` at the pin) as careerbrew's stages (`strategy.STAGES`).
# Evaluated, Speculative and SKIP are not applications, so they map to nothing.
# A reply counts as a screen: careerbrew's applied-to-screen rate is the reply rate.
STATE_STAGES = {
    "applied": "applied",
    "responded": "screen",
    "assessment": "screen",
    "interview": "onsite",
    "offer": "offer",
    "hired": "offer",
    "rejected": "rejected",
    "discarded": "withdrawn",
}
# The English and Spanish aliases of `states.yml`; career-ops's `normalize-statuses` script rewrites the rest.
STATE_ALIASES = {
    "sent": "applied",
    "aplicado": "applied",
    "aplicada": "applied",
    "enviada": "applied",
    "respondido": "responded",
    "respondida": "responded",
    "contestada": "responded",
    "screening": "assessment",
    "online assessment": "assessment",
    "online screening": "assessment",
    "entrevista": "interview",
    "oferta": "offer",
    "accepted": "hired",
    "accept": "hired",
    "contratado": "hired",
    "contratada": "hired",
    "rechazado": "rejected",
    "rechazada": "rejected",
    "descartado": "discarded",
    "descartada": "discarded",
    "lapsed": "discarded",
}
_APPLIED_OR_LATER = {"applied", "screen", "onsite", "offer", "rejected"}


def stage(status: str) -> str | None:
    """Pure: careerbrew's stage for one career-ops status, or None when the row is not an application."""
    key = " ".join(str(status).replace("*", "").split()).casefold()
    return STATE_STAGES.get(STATE_ALIASES.get(key, key))


def parse_status_log(text: str) -> list[dict[str, str]]:
    """Pure: career-ops's status ledger (`status-log.tsv`: tracker#, date, from, to, source, note)."""
    out = []
    for line in text.splitlines():
        cells = line.split("\t")
        if len(cells) >= 4 and cells[0].strip().isdigit():
            out.append({"num": report_id(cells[0]), "date": cells[1].strip(), "from": cells[2].strip(), "to": cells[3].strip()})
    return out


_REPORT_LINK = re.compile(r"\[#?(\d+)\]|reports/(\d+)-")


def applications(root: Path | None = None) -> list[dict[str, Any]]:
    """The tracker as careerbrew application rows (issue 715): one row per stage a tracker row reached.

    The status ledger next to the tracker dates each stage; the row's own date is the fallback. Each row:
    `company`, `stage` (a careerbrew stage), `at` (YYYY-MM-DD), `num` (tracker#), `report` (report# or "").
    A row careerbrew cannot count is left out: not applied yet (Evaluated, Speculative, SKIP, an unknown
    status), or Discarded when the ledger shows it never reached Applied."""
    base = root or data_root()
    f = _tracker_file(base)
    if f is None:
        return []
    ledger: dict[str, list[dict[str, str]]] = {}
    log = f.parent / "status-log.tsv"
    if log.is_file():
        for e in parse_status_log(log.read_text(encoding="utf-8", errors="replace")):
            ledger.setdefault(e["num"], []).append(e)
    out: list[dict[str, Any]] = []
    for r in parse_tracker(f.read_text(encoding="utf-8", errors="replace")):
        now = stage(str(r.get("status") or ""))
        if now is None:
            continue
        events = sorted(ledger.get(r["num"], []), key=lambda e: e["date"])
        seen = {s for e in events for s in (stage(e["from"]), stage(e["to"])) if s}
        if now == "withdrawn" and events and not seen & _APPLIED_OR_LATER:
            continue  # discarded before it was ever sent: no application
        link = _REPORT_LINK.search(str(r.get("report") or ""))
        company = str(r.get("company") or "").strip()
        base_row = {
            "company": company if company and company != "?" else f"? #{r['num']}",  # `?`: the agency has not named the employer yet
            "num": r["num"],
            "report": report_id(link.group(1) or link.group(2)) if link else "",
        }
        rows = [{**base_row, "stage": s, "at": e["date"]} for e in events if (s := stage(e["to"]))]
        last = max([str(r.get("date") or ""), *(e["date"] for e in events)])
        if not rows or rows[-1]["stage"] != now:
            rows.append({**base_row, "stage": now, "at": last})
        out.extend(rows)
    return out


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
