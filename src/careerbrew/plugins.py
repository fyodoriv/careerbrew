"""Corporate plugin (overlay) system.

A plugin is a folder or git repo with `careerbrew-plugin.yaml` at its root.
It layers company content on top of the generic base: a promotion ladder,
job sources, rules, prompts, skills, evidence sources, sensitive terms, and a
data policy. The base repo never holds company content; plugins install into
`<data root>/plugins/<name>/`, which git never tracks.

Compared with agentbrew team overlays, this adds:
- several plugins at once, with conflict detection on resource ids;
- a lock file with a content hash per plugin, and `verify` to detect tampering;
- declarative only: install never runs plugin code; a `command` evidence source
  runs only after the user passes `--allow-exec` for that plugin;
- policies merge to the strictest value (allowed model routes intersect,
  encryption requirements OR together);
- clean removal: every resource and record carries `origin: plugin:<name>`,
  and `remove --purge-data` deletes the records that plugin produced.

Lifecycle: state lives in `<data root>/plugins.lock.json` (one file per data
root); nothing is cached in process memory.
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import shutil
import stat
import subprocess
import tempfile
from pathlib import Path
from typing import Any

import yaml

from . import __version__, events, paths, store
from .agent_workflows import command_report_ready, primary_agent_roots

MANIFEST = "careerbrew-plugin.yaml"
_NAME = re.compile(r"^[a-z][a-z0-9-]{1,39}$")
RESOURCE_KINDS = ("ladders", "job_sources", "rules", "prompts", "skills", "evidence_sources", "knowledge", "rubrics", "commands", "proofs")


class PluginError(RuntimeError):
    pass


def lock_path() -> Path:
    return paths.sub("plugins.lock.json")


def plugins_dir() -> Path:
    d = paths.sub("plugins", ".keep").parent
    d.mkdir(parents=True, exist_ok=True)
    return d


def commands_dir() -> Path:
    """Legacy output location, inspected only for verified migration or owner collisions."""
    env = os.environ.get("CAREERBREW_COMMANDS_DIR")
    return Path(env).expanduser() if env else paths.REPO_ROOT / ".claude" / "commands"


def _command_files(manifest: dict[str, Any], root: Path) -> list[Path]:
    rel = (manifest.get("provides") or {}).get("commands")
    out: list[Path] = []
    for item in (rel if isinstance(rel, list) else [rel]) if rel else []:
        for match in sorted(root.glob(str(item))):
            out.extend(sorted(match.glob("*.md")) if match.is_dir() else [match] if match.suffix == ".md" else [])
    return out


def _check_commands(name: str, manifest: dict[str, Any], root: Path, lock: dict[str, Any]) -> None:
    """Never overwrite a command this plugin does not own."""
    owned = {f: other for other, e in lock["plugins"].items() for f in e.get("commands", [])}
    for f in _command_files(manifest, root):
        if (owned.get(f.name) not in (None, name)) or ((commands_dir() / f.name).exists() and owned.get(f.name) != name):
            raise PluginError(f"command /{f.stem} already exists and plugin {name} does not own it (fix: rename {f.name} in the plugin)")


def _install_commands(name: str, manifest: dict[str, Any], root: Path, lock: dict[str, Any]) -> list[str]:
    """Record selected canonical source names; agentbrew alone renders host outputs."""
    return [f.name for f in _command_files(manifest, root)]


def _migrate_legacy_commands(name: str, lock: dict[str, Any]) -> None:
    """Archive only old-source-identical owned leaves; archive lifecycle is data-root scoped."""
    owned = lock["plugins"].get(name, {}).get("commands", [])
    old_root = plugins_dir() / name
    old_manifest = store.read_yaml(old_root / MANIFEST, {}) if (old_root / MANIFEST).is_file() else {}
    originals = {p.name: p for p in _command_files(old_manifest or {}, old_root)}
    leaves = [(commands_dir() / filename, originals.get(filename)) for filename in owned]
    for leaf, original in leaves:
        if not leaf.exists() and not leaf.is_symlink():
            continue
        if leaf.is_symlink() or original is None or not original.is_file() or leaf.read_bytes() != original.read_bytes():
            raise PluginError("legacy command edited or prior source unavailable; preserve it and adopt changes into its source before refresh")
    for leaf, original in leaves:
        if not leaf.is_file() or original is None:
            continue
        content = leaf.read_bytes()
        digest = hashlib.sha256(content).hexdigest()
        archive = paths.data_root() / "command-archive" / name / digest / leaf.name
        if archive.exists() and (store.read_text(archive) or "").encode("utf-8") != content:
            raise PluginError("legacy command archive verification failed; existing archive preserved")
        if not archive.exists():
            store.write_text(archive, content.decode("utf-8"))
        if (store.read_text(archive) or "").encode("utf-8") != content:
            raise PluginError("legacy command archive verification failed; original preserved")
        receipt = {"sha256": digest, "archive": str(archive), "restore_target": str(leaf), "source": str(original)}
        receipt_path = archive.with_suffix(".receipt.json")
        store.write_json(receipt_path, receipt)
        if store.read_json(receipt_path, {}) != receipt:
            raise PluginError("legacy command archive receipt verification failed; original preserved")
        leaf.unlink()


def _run_agentbrew(folder: Path) -> None:
    """Run the existing command deployer in one private fragment's ownership scope."""
    command = shutil.which("agentbrew")
    if not command:
        raise PluginError("command source saved, but agentbrew is missing; install agentbrew and run careerbrew plugin refresh")
    try:
        result = subprocess.run([command, "sync", "--only", "commands"], cwd=folder, capture_output=True, text=True, timeout=120, check=False)  # noqa: S603
    except (OSError, subprocess.TimeoutExpired) as exc:
        raise PluginError("common command sync unavailable; run careerbrew plugin refresh after repairing agentbrew") from exc
    if result.returncode:
        raise PluginError("common command sync failed; source and owner files preserved; inspect agentbrew status, then careerbrew plugin refresh")
    fragment = yaml.safe_load((folder / "Agentfile.yaml").read_text()) or {}
    requested = [str(Path(value).resolve()) for value in fragment.get("commands", [])]
    required = set(primary_agent_roots())
    if not requested or not required:
        return
    try:
        readiness = subprocess.run([command, "commands", "list", "--json"], cwd=folder, capture_output=True, text=True, timeout=120, check=False)  # noqa: S603
        report = json.loads(readiness.stdout) if readiness.returncode == 0 else None
    except (OSError, ValueError, subprocess.TimeoutExpired):
        report = None
    if not command_report_ready(report, requested, required):
        raise PluginError("requested command readiness failed or unavailable; owner files preserved; update agentbrew, inspect command readiness, then careerbrew plugin refresh")


def _sync_command_sources(lock: dict[str, Any]) -> None:
    """Private source-path config is plaintext metadata; Careerbrew records stay encrypted."""
    files = []
    for name, entry in sorted(lock["plugins"].items()):
        root = plugins_dir() / name
        manifest = store.read_yaml(root / MANIFEST, {}) or {}
        files.extend(str(p.resolve()) for p in _command_files(manifest, root))
        if entry.get("commands") and not any(p.is_file() for p in _command_files(manifest, root)):
            raise PluginError("plugin command source missing; run careerbrew plugin refresh")
    folder = paths.data_root() / "agentbrew"
    fragment = folder / "Agentfile.yaml"
    if not files and not fragment.exists():
        return
    folder.mkdir(mode=0o700, parents=True, exist_ok=True)
    if folder.is_symlink() or not folder.is_dir():
        raise PluginError("unsafe agent metadata directory; inspect the plugin data folder")
    folder.chmod(0o700)
    fd, name = tempfile.mkstemp(prefix=".Agentfile.", suffix=".tmp", dir=folder)
    temp = Path(name)
    owner = None
    try:
        owner = os.fstat(fd)
        with os.fdopen(fd, "w", encoding="utf-8", closefd=False) as stream:
            yaml.safe_dump({"commands": sorted(set(files))}, stream)
        current = temp.lstat()
        if not stat.S_ISREG(current.st_mode) or (current.st_dev, current.st_ino) != (owner.st_dev, owner.st_ino):
            raise PluginError("agent metadata temporary ownership changed; inspect the plugin data folder")
        temp.replace(fragment)
    finally:
        try:
            if owner is not None:
                current = temp.lstat()
                if stat.S_ISREG(current.st_mode) and (current.st_dev, current.st_ino) == (owner.st_dev, owner.st_ino):
                    temp.unlink()
        except FileNotFoundError:
            pass
        finally:
            os.close(fd)
    _run_agentbrew(folder)


def _lock() -> dict[str, Any]:
    return store.read_json(lock_path(), {"plugins": {}})


def _save_lock(lock: dict[str, Any]) -> None:
    store.write_json(lock_path(), lock)


def tree_hash(root: Path) -> str:
    h = hashlib.sha256()
    for path in sorted(p for p in root.rglob("*") if p.is_file() and ".git" not in p.parts):
        h.update(path.relative_to(root).as_posix().encode())
        h.update(b"\0")
        h.update(path.read_bytes())
    return h.hexdigest()


def _version_tuple(v: str) -> tuple[int, ...]:
    return tuple(int(x) for x in re.findall(r"\d+", v)[:3])


def validate_manifest(data: Any, root: Path) -> dict[str, Any]:
    """Probe the plugin folder, then decide with `validate_manifest_data` (rust-07b)."""
    from .workday import steps  # local: steps reads the installed plugins

    def step_error(work_steps: Any, label: str) -> str | None:
        try:
            steps.validate(work_steps, label)
        except steps.StepError as e:
            return str(e)
        return None

    return validate_manifest_data(data, manifest_facts(data, root), __version__, step_error)


def read_team_settings(root: Path, rel: Any) -> dict[str, dict[str, Any]] | None:
    if not isinstance(rel, str) or not rel or "\0" in rel or Path(rel).is_absolute() or ".." in Path(rel).parts:
        return None
    file = root / rel
    try:
        if not file.resolve().is_relative_to(root.resolve()) or not file.is_file():
            return None
        with file.open(encoding="utf-8") as stream:
            teams = yaml.safe_load(stream)
    except (OSError, UnicodeError, yaml.YAMLError):
        return None
    if not isinstance(teams, dict):
        return None
    for name, defaults in teams.items():
        if not isinstance(name, str) or not name.strip() or not isinstance(defaults, dict):
            return None
        if any(not isinstance(key, str) or not key.strip() for key in defaults):
            return None
    return teams


def manifest_facts(data: Any, root: Path) -> dict[str, Any]:
    """The filesystem facts `validate_manifest_data` needs, keyed by the manifest's own strings."""
    real = root.resolve()
    facts: dict[str, Any] = {
        "symlinks": sorted(p.relative_to(root).as_posix() for p in root.rglob("*") if p.is_symlink()),
        "provides": {},
        "live": {},
        "terms_inside": True,
    }
    if not isinstance(data, dict):
        return facts
    provides = data.get("provides")
    if isinstance(provides, dict):
        for rel in provides.values():
            for item in rel if isinstance(rel, list) else [rel]:
                text = str(item)
                fact: dict[str, Any] = {"inside": (root / text).resolve().is_relative_to(real), "exists": False}
                if not (Path(text).is_absolute() or ".." in Path(text).parts or not fact["inside"]):
                    try:
                        fact["exists"] = any(root.glob(text))
                    except (ValueError, NotImplementedError) as e:  # kept: raised where the old check globbed
                        fact["exists"] = e
                facts["provides"][text] = fact
    live = data.get("live")
    if isinstance(live, dict):
        for rel in live.values():
            target = (root / str(rel)).resolve()
            facts["live"][str(rel)] = {"inside": target.is_relative_to(real), "is_file": target.is_file()}
    if "team_settings" in data:
        facts["team_settings_valid"] = not facts["symlinks"] and read_team_settings(root, data["team_settings"]) is not None
    terms = data.get("sensitive_terms")
    if isinstance(terms, str) and terms and not Path(terms).is_absolute() and ".." not in Path(terms).parts:
        facts["terms_inside"] = (root / terms).resolve().is_relative_to(real)
    sink_path = ((data.get("policy") or {}).get("telemetry_sink") or {}).get("path")
    if isinstance(sink_path, str) and sink_path:
        from . import machine

        facts["telemetry_sink"] = {"cloud_synced": machine.cloud_synced(Path(sink_path).expanduser())}
    return facts


def validate_manifest_data(data: Any, facts: dict[str, Any], version: str, step_error: Any) -> dict[str, Any]:
    """Pure manifest decision over supplied facts (rust-07b): no file, clock or environment reads.

    `facts` comes from `manifest_facts`; `step_error(work_steps, label)` returns the step validator's refusal or None.
    """
    if not isinstance(data, dict):
        raise PluginError(f"{MANIFEST} must be a mapping")
    name = data.get("name")
    if not isinstance(name, str) or not _NAME.fullmatch(name):
        raise PluginError("plugin name must match ^[a-z][a-z0-9-]{1,39}$ (fix: set `name:` in the manifest)")
    if "version" not in data:
        raise PluginError("plugin manifest needs `version:`")
    _check_shapes(data, bool(facts["terms_inside"]))
    req = str(data.get("requires") or "").lstrip(">= ")
    if req and _version_tuple(version) < _version_tuple(req):
        raise PluginError(f"plugin needs careerbrew >= {req}; this is {version} (fix: update careerbrew)")
    provides = data.get("provides", {}) or {}
    unknown = set(provides) - set(RESOURCE_KINDS)
    if unknown:
        raise PluginError(f"unknown provides keys: {sorted(unknown)}; allowed: {list(RESOURCE_KINDS)}")
    links = facts["symlinks"]
    if links:
        raise PluginError(f"plugin contains a symlink ({links[0]}); plugins must be plain files")
    for kind, rel in provides.items():
        for item in rel if isinstance(rel, list) else [rel]:
            fact = facts["provides"][str(item)]
            if Path(str(item)).is_absolute() or ".." in Path(str(item)).parts or not fact["inside"]:
                raise PluginError(f"provides.{kind} escapes the plugin folder: {item}")
            if isinstance(fact["exists"], Exception):
                raise fact["exists"]
            if not fact["exists"]:
                raise PluginError(f"provides.{kind} points to a missing path: {item}")
    policy = data.get("policy", {}) or {}
    if not isinstance(policy, dict):
        raise PluginError("policy must be a mapping")
    _check_telemetry_sink(policy, facts)
    defaults = data.get("connector_defaults") or {}
    if not isinstance(defaults, dict) or any(not isinstance(v, dict) for v in defaults.values()):
        raise PluginError("connector_defaults maps a connector kind to its fields, e.g. {jira: {base_url: ...}}")
    agent_reads = data.get("agent_reads") or []
    if not isinstance(agent_reads, list) or any(not isinstance(k, str) for k in agent_reads):
        raise PluginError("agent_reads is a list of connector kinds the agent reads itself, e.g. [slack, gdocs]")
    live = data.get("live") or {}
    if not isinstance(live, dict) or set(live) - {"sources", "team"}:
        raise PluginError("live maps sources and team to files in the plugin, e.g. {sources: live/sources.yaml, team: live/team.yaml}")
    for key, rel in live.items():
        fact = facts["live"][str(rel)]
        if Path(str(rel)).is_absolute() or not fact["inside"] or not fact["is_file"]:
            raise PluginError(f"live.{key} must be a file inside the plugin folder: {rel}")
    if "team_settings" in data and not facts.get("team_settings_valid"):
        raise PluginError("team_settings must name a YAML file inside the plugin that maps team names to settings mappings")
    err = step_error(data.get("work_steps"), f"plugin:{name}")
    if err is not None:
        raise PluginError(f"{err} (fix: list names like /standup under `work_steps:`)")
    return data


def _fetch(source: str, dest: Path) -> None:
    src = Path(source).expanduser()
    if src.is_dir():
        shutil.copytree(src, dest, symlinks=True, ignore=shutil.ignore_patterns(".git"))
        return
    res = subprocess.run(["git", "clone", "--depth", "1", source, str(dest)], capture_output=True, text=True, check=False)
    if res.returncode != 0:
        raise PluginError(f"could not clone plugin source (fix: check the URL and your git access): {res.stderr.strip()[:200]}")


def _fetch_release(source: str, tag: str, signer: str, dest: Path, scratch: Path) -> dict[str, str]:
    """Fetch one tag, verify its signed name and check out exactly that object."""
    failure = "release verification failed (fix: supply an SSH-signed tag and its trusted public key or allowed-signers file)"
    if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._/-]*", tag):
        raise PluginError(failure)
    key = re.fullmatch(r"((?:ssh-|ecdsa-|sk-)[^\s]+ [A-Za-z0-9+/]+=*)(?: [^\r\n]*)?", signer)
    if key:
        signer_path = scratch / "allowed_signers"
        signer_path.write_text("release " + key[1] + "\n")
        signer = key[1]
    else:
        signer_path = Path(signer).expanduser().resolve()
        if not signer_path.is_file():
            raise PluginError(failure)
        signer = str(signer_path)

    def git(*args: str) -> subprocess.CompletedProcess[bytes]:
        result = subprocess.run(["git", "-c", "core.hooksPath=/dev/null", *args], cwd=dest, capture_output=True, env={**os.environ, "LC_ALL": "C", "GIT_NO_REPLACE_OBJECTS": "1"})
        if result.returncode:
            raise PluginError(failure)
        return result

    dest.mkdir()
    ref = f"refs/tags/{tag}"
    git("check-ref-format", ref)
    git("init", "--quiet")
    git("-c", "protocol.allow=never", "-c", "protocol.file.allow=always", "-c", "protocol.https.allow=always", "-c", "protocol.ssh.allow=always", "fetch", "--depth=1", "--no-tags", "--", source, f"{ref}:{ref}")
    fields = git("for-each-ref", "--format=%(objecttype)%00%(tag)%00%(objectname)", ref).stdout.rstrip().split(b"\0")
    if len(fields) != 3 or fields[:2] != [b"tag", tag.encode()]:
        raise PluginError(failure)
    oid = fields[2].decode("ascii")
    verified = git("-c", f"gpg.ssh.allowedSignersFile={signer_path}", "-c", "gpg.openpgp.program=false", "-c", "gpg.x509.program=false", "-c", "gpg.ssh.program=ssh-keygen", "verify-tag", oid)
    fingerprint = re.search(rb'^Good "git" signature for [^\r\n]+ with [^\s]+ key (SHA256:[A-Za-z0-9+/]+)$', verified.stderr, re.MULTILINE)
    if not fingerprint:
        raise PluginError(failure)
    git("checkout", "--detach", oid + "^{commit}")
    shutil.rmtree(dest / ".git")
    return {"tag": tag, "tag_oid": oid, "signer": signer, "signer_fingerprint": fingerprint[1].decode("ascii")}


def add(source: str, allow_exec: bool = False, *, signer: str | None = None) -> dict[str, Any]:
    if signer is None:
        return _install(source, allow_exec)
    url, separator, tag = source.rpartition("@")
    if not separator or not url:
        raise PluginError("missing release tag (fix: use <git-url>@<tag> with --signer)")
    return _install(url, allow_exec, tag=tag, signer=signer)


def _install(source: str, allow_exec: bool, *, tag: str = "", signer: str | None = None, expected_name: str | None = None, expected_oid: str | None = None) -> dict[str, Any]:
    with tempfile.TemporaryDirectory(dir=plugins_dir()) as temporary:
        scratch = Path(temporary)
        staging = scratch / "plugin"
        release = {}
        if signer is None:
            _fetch(source, staging)
        else:
            release = _fetch_release(source, tag, signer, staging, scratch)
            if expected_oid and release["tag_oid"] != expected_oid:
                raise PluginError("installed release tag moved (fix: choose a new signed tag with plugin update)")
        return _install_staged(source, allow_exec, staging, release, expected_name)


def _install_staged(source: str, allow_exec: bool, staging: Path, release: dict[str, str], expected_name: str | None) -> dict[str, Any]:
    manifest_path = staging / MANIFEST
    if not manifest_path.exists():
        shutil.rmtree(staging, ignore_errors=True)
        raise PluginError(f"no {MANIFEST} at the plugin root")
    try:
        manifest = validate_manifest(store.read_yaml(manifest_path), staging)
    except PluginError:
        shutil.rmtree(staging, ignore_errors=True)
        raise
    name = manifest["name"]
    if expected_name and name != expected_name:
        raise PluginError("release names a different plugin (fix: select a tag of the installed plugin)")
    lock = _lock()
    base = manifest.get("extends")
    if base and base not in lock["plugins"]:
        shutil.rmtree(staging, ignore_errors=True)
        raise PluginError(f"plugin {name} extends {base}, which is not installed (fix: `careerbrew plugin add <{base} repo>` first)")
    _check_conflicts(name, manifest, staging, lock)
    try:
        _check_commands(name, manifest, staging, lock)
    except PluginError:
        shutil.rmtree(staging, ignore_errors=True)
        raise
    _migrate_legacy_commands(name, lock)
    dest = plugins_dir() / name
    shutil.rmtree(dest, ignore_errors=True)
    staging.rename(dest)
    dest.chmod(0o700)
    commands = _install_commands(name, manifest, dest, lock)
    defaults = manifest.get("settings_defaults") or {}
    if defaults and "team_settings" not in manifest:
        settings_path = paths.data_root() / "settings.yaml"
        settings = store.read_yaml(settings_path, {}) or {}
        # Values the user has not chosen themselves: the generic ones, or the base plugin's own defaults.
        replaceable = {"ladder": {None, "generic-swe"}, "target_level": {None, "senior"}}
        if base:
            base_defaults = (store.read_yaml(plugins_dir() / base / MANIFEST, {}) or {}).get("settings_defaults") or {}
            for k in replaceable:
                replaceable[k].add(base_defaults.get(k))
        for k, v in defaults.items():
            if k in replaceable and isinstance(v, str) and settings.get(k) in replaceable[k]:
                settings[k] = v
        store.write_yaml(settings_path, settings)
    prior = lock["plugins"].get(name) or {}
    from .calendar import now_utc  # local: calendar reaches this module through connectors

    now_iso = now_utc().isoformat(timespec="seconds")  # the pinned clock, like the evidence that setup time counts to
    lock["plugins"][name] = {
        "name": name,
        "version": str(manifest["version"]),
        **release,
        "source": source if release or not Path(source).expanduser().is_dir() else "local-folder",
        # The folder stays in the private lock only, so `plugin refresh` can reinstall without printing it.
        "local_path": str(Path(source).expanduser().resolve()) if not release and Path(source).expanduser().is_dir() else None,
        "tree_sha256": tree_hash(dest),
        "installed_at": now_iso,
        # kept across `plugin refresh`, so setup time (US-22) is measured from the first install
        "first_installed_at": prior.get("first_installed_at") or prior.get("installed_at") or now_iso,
        "exec_allowed": bool(allow_exec),
        "extends": base,
        "commands": commands,
        "origin": f"plugin:{name}",
    }
    _save_lock(lock)
    _sync_command_sources(lock)
    events.emit("plugin.add", status="ok")
    return lock["plugins"][name]


def _resource_ids(manifest: dict[str, Any], root: Path) -> set[str]:
    ids = set()
    for kind, rel in (manifest.get("provides") or {}).items():
        for item in rel if isinstance(rel, list) else [rel]:
            for p in root.glob(str(item)):
                if kind == "ladders" and p.is_file():
                    data = store.read_yaml(p, {}) or {}
                    ids.add(f"ladder:{data.get('id', p.stem)}")
    return ids


def _check_conflicts(name: str, manifest: dict[str, Any], root: Path, lock: dict[str, Any]) -> None:
    mine = _resource_ids(manifest, root)
    for other in lock["plugins"]:
        if other == name:
            continue
        other_root = plugins_dir() / other
        other_manifest = store.read_yaml(other_root / MANIFEST, {}) or {}
        clash = mine & _resource_ids(other_manifest, other_root)
        if clash:
            raise PluginError(f"plugin {name} conflicts with {other} on {sorted(clash)} (fix: rename the ids or remove {other})")


def remove(name: str, purge_data: bool = False) -> dict[str, int]:
    lock = _lock()
    if name not in lock["plugins"]:
        raise PluginError(f"plugin {name} is not installed (see `careerbrew plugin list`)")
    dependents = [p["name"] for p in installed(check=False) if (p["manifest"].get("extends") == name)]
    if dependents:
        raise PluginError(f"plugin {name} is extended by {dependents}; remove those first")
    _migrate_legacy_commands(name, lock)
    shutil.rmtree(plugins_dir() / name, ignore_errors=True)
    del lock["plugins"][name]
    _save_lock(lock)
    _sync_command_sources(lock)
    purged = 0
    if purge_data:
        purged = purge_origin(f"plugin:{name}")
    # Derived outputs (docs, charts, strategy, cache) may quote this plugin's data, and its
    # sensitive terms stop protecting them after removal. They are rebuildable: delete them.
    clear_derived()
    events.emit("plugin.remove", status="ok", purged=purged)
    return {"removed": 1, "purged_records": purged}


def clear_derived() -> None:
    root = paths.data_root()
    for d in ("out", "cache"):
        shutil.rmtree(root / d, ignore_errors=True)
    (root / "jobs" / "strategy.json").unlink(missing_ok=True)


def purge_origin(origin: str) -> int:
    """Delete every JSONL record under the data root that carries this origin, and the inbox items it made."""
    from .day import inbox  # local: the inbox reads the installed plugins

    n = inbox.purge_origin(origin)
    for path in paths.data_root().rglob("*.jsonl"):
        if "logs" in path.parts:
            continue
        rows = store.read_jsonl(path)
        keep = [r for r in rows if r.get("origin") != origin]
        if len(keep) != len(rows):
            n += len(rows) - len(keep)
            store.write_jsonl(path, keep)
    return n


def update(name: str, tag: str) -> dict[str, Any]:
    entry = _lock()["plugins"].get(name)
    if not entry or "tag" not in entry:
        raise PluginError("plugin has no signed release (fix: install it with --signer first)")
    return _install(entry["source"], bool(entry.get("exec_allowed")), tag=tag, signer=entry["signer"], expected_name=name, expected_oid=entry["tag_oid"] if tag == entry["tag"] else None)


def refresh() -> list[str]:
    """Reinstall every plugin from where it came from (after editing it). Base plugins go first."""
    lock = _lock()["plugins"]
    order = refresh_order(lock)
    for name in order:
        e = lock[name]
        src = e.get("local_path") or (e["source"] if e["source"] != "local-folder" else None)
        if not src:
            raise PluginError(f"plugin {name} was installed before refresh existed (fix: `careerbrew plugin add <its folder>` once)")
        if e.get("local_path") and not Path(src).is_dir():
            raise PluginError(f"plugin {name}: its source folder was moved or deleted (fix: `careerbrew plugin add <its new folder>`); the installed copy is unchanged")
        if "tag" in e:
            _install(src, bool(e.get("exec_allowed")), tag=e["tag"], signer=e["signer"], expected_name=name, expected_oid=e["tag_oid"])
        else:
            add(src, allow_exec=bool(e.get("exec_allowed")))
    if not order:
        _sync_command_sources(_lock())
    return order


def installed(*, read_root: Path | None = None, check: bool = True) -> list[dict[str, Any]]:
    """Every installed plugin. Each manifest is re-checked with `validate_manifest` (rust-07c).

    A manifest that no longer passes is refused with a fix line, never used: dropping it
    quietly could also drop a stricter policy. `check=False` is only for `remove`.
    """
    out = []
    lock = _lock() if read_root is None else store.read_json(read_root / "plugins.lock.json", {"plugins": {}}, create_key=False)
    for name, entry in sorted(lock["plugins"].items()):
        root = (plugins_dir() if read_root is None else read_root / "plugins") / name
        manifest = store.read_yaml(root / MANIFEST, {}, create_key=read_root is None) or {}
        if check:
            try:
                validate_manifest(manifest, root)
            except PluginError as e:
                raise PluginError(f"installed plugin {name} has an invalid manifest: {e} (fix: `careerbrew plugin add <its folder>` again, or `careerbrew plugin remove {name}`)") from e
        terms = manifest.get("sensitive_terms")
        out.append(
            {
                **entry,
                "root": str(root),
                "manifest": manifest,
                "sensitive_terms_path": str(root / terms) if terms else None,
            }
        )
    return out


def verify() -> list[tuple[str, bool]]:
    out = []
    for p in installed():
        out.append((p["name"], tree_hash(Path(p["root"])) == p["tree_sha256"]))
    return out


def resources(kind: str) -> list[tuple[str, Path]]:
    """(origin, path) for every resource of a kind: base first, then plugins."""
    if kind not in RESOURCE_KINDS:
        raise PluginError(f"unknown resource kind {kind}")
    out: list[tuple[str, Path]] = []
    base = paths.REPO_ROOT / "knowledge" / kind
    if base.is_dir():
        out.extend(("base", p) for p in sorted(base.glob("*")) if p.is_file())
    for p in installed():
        rel = (p["manifest"].get("provides") or {}).get(kind)
        if not rel:
            continue
        root = Path(p["root"])
        for item in rel if isinstance(rel, list) else [rel]:
            for match in sorted(root.glob(str(item))):
                files = sorted(match.rglob("*")) if match.is_dir() else [match]
                out.extend((p["origin"], f) for f in files if f.is_file())
    return out


def effective_policy(*, read_root: Path | None = None) -> dict[str, Any]:
    """Strictest merge of every plugin policy."""
    manifests = [p["manifest"] for p in installed(read_root=read_root)] if read_root is not None else [p["manifest"] for p in installed()]
    expansions = {t: os.path.expanduser(t) for m in manifests for t in ((m.get("policy") or {}).get("backup_targets") or [])}
    return merge_policy(manifests, expansions)


def detect() -> list[tuple[str, list[str]]]:
    """Which installed plugins' detect signals fire on this machine (env vars only)."""
    out = []
    for p in installed():
        det = p["manifest"].get("detect") or {}
        fired = [f"env:{e}" for e in det.get("env", []) if os.environ.get(e)]
        out.append((p["name"], fired))
    return out


_LIST_POLICY = ("allowed_routes", "allowed_connectors", "allowed_hosts", "secret_backends", "backup_targets")
_BOOL_POLICY = ("agent_may_read_business", "require_encrypted_backup", "public_metrics")
_EXPORT_LEVELS = ("none", "aggregates", "redacted", "full")
# `policy.telemetry_sink` (issue #282): only a plugin may name a sink; the base
# repository never holds a company host, an index name or a token.
_SINK_KINDS = ("posthog", "splunk-hec", "file", "off")
_SINK_CONSENT = ("ask", "managed")
_SINK_FIELDS = ("kind", "url", "token", "index", "sourcetype", "path", "consent", "error_logs")
_SINK_TARGET_FIELDS = ("url", "token", "path")
_SECRET_REFS = ("keychain:", "op://", "env:")
_LOOPBACK_HOSTS = ("127.0.0.1", "localhost", "::1")


def _secret_reference(value: Any) -> bool:
    return isinstance(value, str) and value.startswith(_SECRET_REFS)


def _url_host(url: str) -> tuple[str, str] | None:
    """The (scheme, host) of an http(s) URL, or None."""
    if not isinstance(url, str) or "://" not in url:
        return None
    scheme, _, rest = url.partition("://")
    if scheme not in ("http", "https"):
        return None
    authority = re.split(r"[/?#]", rest, maxsplit=1)[0].rsplit("@", maxsplit=1)[-1]
    host = authority[1:].split("]", maxsplit=1)[0] if authority.startswith("[") else authority.rsplit(":", maxsplit=1)[0]
    return (scheme, host) if host else None


def _check_telemetry_sink(policy: dict[str, Any], facts: dict[str, Any]) -> None:
    """`policy.telemetry_sink` decision (issue #282): an invalid block refuses the install;
    every message names the field, never a token value."""
    sink = policy.get("telemetry_sink")
    if sink is None:
        return
    if not isinstance(sink, dict):
        raise PluginError("policy.telemetry_sink must be a mapping")
    for key, value in sink.items():
        if key not in _SINK_FIELDS:
            raise PluginError(f"policy.telemetry_sink.{key} is not a known field")
        if key == "error_logs" and not isinstance(value, bool):
            raise PluginError("policy.telemetry_sink.error_logs must be true or false")
        if key != "error_logs" and not isinstance(value, str):
            raise PluginError(f"policy.telemetry_sink.{key} must be a string")
    kind = sink.get("kind")
    if kind not in _SINK_KINDS:
        raise PluginError("policy.telemetry_sink.kind must be one of posthog, splunk-hec, file or off")
    consent = sink.get("consent", "ask")
    targeted = kind in ("splunk-hec", "file")
    if consent not in _SINK_CONSENT:
        raise PluginError("policy.telemetry_sink.consent must be ask or managed")
    if not targeted:
        for field in _SINK_TARGET_FIELDS:
            if field in sink:
                raise PluginError(f"policy.telemetry_sink.{field} is allowed only for splunk-hec or file")
        if consent == "managed":
            raise PluginError("policy.telemetry_sink.consent managed is allowed only for splunk-hec or file")
        if sink.get("error_logs") is True:
            raise PluginError("policy.telemetry_sink.error_logs true is allowed only for splunk-hec or file")
    if kind == "splunk-hec":
        url = sink.get("url", "")
        if not url:
            raise PluginError("policy.telemetry_sink.url is required for splunk-hec")
        parsed = _url_host(url)
        if parsed is None:
            raise PluginError("policy.telemetry_sink.url must be an http(s) URL")
        scheme, host = parsed
        if scheme != "https" and not (scheme == "http" and host in _LOOPBACK_HOSTS):
            raise PluginError("policy.telemetry_sink.url must use https (plain http only for 127.0.0.1, localhost or ::1)")
        token = sink.get("token", "")
        if not token:
            raise PluginError("policy.telemetry_sink.token is required for splunk-hec")
        if not _secret_reference(token):
            raise PluginError("policy.telemetry_sink.token must be a secret reference (keychain:, op:// or env:), never a literal")
    if kind == "file":
        path = sink.get("path", "")
        if not path:
            raise PluginError("policy.telemetry_sink.path is required for file")
        if not (Path(path).is_absolute() or path.startswith("~/")):
            raise PluginError("policy.telemetry_sink.path must be absolute or start with ~")
        from . import machine

        cloud = (facts.get("telemetry_sink") or {}).get("cloud_synced", "") or machine.cloud_synced(Path(path).expanduser())
        if cloud:
            raise PluginError(f"policy.telemetry_sink.path must not be inside a cloud-synced folder ({cloud})")


def _str_list(value: Any) -> bool:
    return isinstance(value, list) and all(isinstance(x, str) for x in value)


def _check_shapes(data: dict[str, Any], terms_inside: bool) -> None:
    """Deny-by-default shape checks (rust-07a). Messages are fixed: they never echo input."""
    req = data.get("requires")
    if req not in (None, ""):
        text = str(req) if isinstance(req, (str, int, float)) and not isinstance(req, bool) else ""
        if not re.search(r"[0-9]", text) or any(c.isdigit() and not c.isascii() for c in text):
            raise PluginError("requires must name a version with ASCII digits, e.g. >=0.1.0")
    provides = data.get("provides")
    if provides is not None and not isinstance(provides, dict):
        raise PluginError("provides must be a mapping of resource kind to paths")
    policy = data.get("policy")
    if isinstance(policy, dict):
        for key in _LIST_POLICY:
            if key in policy and not _str_list(policy[key]):
                raise PluginError(f"policy.{key} must be a list of strings")
        for key in _BOOL_POLICY:
            if key in policy and not isinstance(policy[key], bool):
                raise PluginError(f"policy.{key} must be true or false")
        if "export_to_personal" in policy and policy["export_to_personal"] not in _EXPORT_LEVELS:
            raise PluginError(f"policy.export_to_personal must be one of {list(_EXPORT_LEVELS)}")
    terms = data.get("sensitive_terms")
    if terms is not None:
        bad = not isinstance(terms, str) or not terms or Path(terms).is_absolute() or ".." in Path(terms).parts
        if bad or not terms_inside:
            raise PluginError("sensitive_terms must be a relative file path inside the plugin folder")
    det = data.get("detect")
    if det is not None:
        if not isinstance(det, dict):
            raise PluginError("detect must be a mapping with env and paths lists")
        for key in ("env", "paths"):
            if key in det and not _str_list(det[key]):
                raise PluginError(f"detect.{key} must be a list of strings")


def refresh_order(lock: dict[str, Any]) -> list[str]:
    """Base plugins first: each plugin after the one it extends; unknown or cyclic bases are skipped (rust-07b)."""
    order: list[str] = []

    def visit(name: str, seen: tuple[str, ...] = ()) -> None:
        if name in order or name not in lock or name in seen:
            return
        visit(lock[name].get("extends") or "", (*seen, name))
        order.append(name)

    for name in sorted(lock):
        visit(name)
    return order


def merge_policy(manifests: list[dict[str, Any]], expansions: dict[str, str]) -> dict[str, Any]:
    """Pure strictest merge of the manifests' policies (rust-07b).

    `expansions` maps each `backup_targets` entry to its home-expanded path; the IO wrapper builds it.
    """
    policy: dict[str, Any] = {
        "allowed_routes": None,
        "allowed_connectors": None,
        "allowed_hosts": None,
        "secret_backends": None,
        "require_encrypted_backup": False,
        "backup_targets": None,
        "export_to_personal": None,
        "agent_may_read_business": False,
        "public_metrics": True,
        "telemetry_sink": {"kind": "posthog"},
    }
    # The telemetry_sink merge (issue #282): strictest wins; two different
    # non-off sinks merge to a conflict that refuses every send and says so.
    chosen_sink: tuple[str, dict[str, Any]] | None = None
    sink_conflict: set[str] | None = None
    off_plugin = ""
    sink_plugins: set[str] = set()
    export_order = ["none", "aggregates", "redacted", "full"]
    agent_votes: list[bool] = []
    for manifest in manifests:
        pol = manifest.get("policy") or {}
        name = str(manifest.get("name") or "")
        sink = pol.get("telemetry_sink")
        if isinstance(sink, dict):
            kind = sink.get("kind")
            if kind == "off":
                off_plugin = name
                continue
            canonical = {field: sink[field] for field in ("kind", "url", "token", "index", "sourcetype", "path", "consent", "error_logs") if field in sink}
            canonical.setdefault("consent", "ask")
            canonical.setdefault("error_logs", False)
            sink_plugins.add(name)
            if chosen_sink is None:
                chosen_sink = (name, canonical)
            elif chosen_sink[1] != canonical:
                sink_conflict = {chosen_sink[0], name}
        for key in ("allowed_routes", "allowed_connectors", "allowed_hosts", "secret_backends"):
            if key in pol:
                mine = set(pol[key])
                cur = policy[key]
                policy[key] = sorted(mine if cur is None else set(cur) & mine)
        if "export_to_personal" in pol:
            level = pol["export_to_personal"] if pol["export_to_personal"] in export_order else "none"
            cur = policy["export_to_personal"]
            policy["export_to_personal"] = level if cur is None else export_order[min(export_order.index(cur), export_order.index(level))]
        if pol.get("public_metrics") is False:
            policy["public_metrics"] = False
        if "agent_may_read_business" in pol:
            agent_votes.append(bool(pol["agent_may_read_business"]))
        if pol.get("require_encrypted_backup"):
            policy["require_encrypted_backup"] = True
        if "backup_targets" in pol:
            mine: set[Any] = {expansions.get(t, t) for t in pol["backup_targets"]}
            cur = policy["backup_targets"]
            policy["backup_targets"] = sorted(mine if cur is None else set(cur) & mine)
    # Agents may read business data only if some plugin allows it and none forbids it.
    policy["agent_may_read_business"] = bool(agent_votes) and all(agent_votes)
    if off_plugin:
        policy["telemetry_sink"] = {"kind": "off", "plugin": off_plugin}
    elif sink_conflict:
        plugins = sorted(sink_conflict)
        policy["telemetry_sink"] = {
            "kind": "conflict",
            "plugins": plugins,
            "why": f"plugins {' and '.join(plugins)} set different telemetry sinks; refuse both",
        }
    elif chosen_sink:
        plugin, sink = chosen_sink
        sink["plugin"] = plugin
        if len(sink_plugins) > 1:
            sink["plugins"] = sorted(sink_plugins)
        policy["telemetry_sink"] = sink
    return policy
