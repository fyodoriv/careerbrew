"""Record what scripts/public-readiness.sh answers for each planted fault.

Run it from the repo root: `.venv/bin/python tests/oracles/record_readiness.py`.
It reads xtask/tests/fixtures/readiness/faults.json and writes verdicts.json beside it.
xtask/tests/public_readiness_faults.rs builds the same repos and holds the Rust tool to these answers.
It runs only the script, on made-up repos in a temporary folder. It goes with the script.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "xtask" / "tests" / "fixtures" / "readiness"
REVIEW = ("S4", "S5", "S6", "S7", "S8", "S9", "S18")
SIGNATURES = "docs/proof/public-readiness.md"
HEADER = """# Public readiness review signatures

One line per review surface: `<surface> <reviewer> <date> <findings-left> <tree-hash>`.
`scripts/public-readiness.sh --tree-hash` prints the hash. No other text may follow this header.

"""


def joined(text: str | list[str]) -> str:
    return "".join(text)


def put(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(text.encode())
    path.chmod(0o755 if text.startswith("#!") else 0o644)


def run(spec: dict, case: dict, tmp: Path) -> list:
    repo = tmp / "repo"
    release = case.get("release", False)
    layers = [spec, *([spec["owner"]] if release else []), case]
    env = {k: v for k, v in os.environ.items() if not k.startswith(("GIT_", "OSS_READINESS", "PUBLIC_READINESS")) and k not in ("BASH_ENV", "ENV", "CAREERBREW_HOME")}
    files: dict[str, str] = {}
    outside: dict[str, str] = {}
    for layer in layers:
        files.update({name: joined(text) for name, text in layer.get("repo", {}).items()})
        outside.update({name: joined(text) for name, text in layer.get("outside", {}).items()})
        for key, value in layer.get("env", {}).items():
            if value is None:
                env.pop(key, None)
            else:
                env[key] = value.replace("{tmp}", str(tmp))
    for name in ("public-readiness.sh", "public-readiness.py"):
        files[f"scripts/{name}"] = (ROOT / "scripts" / name).read_text(encoding="utf-8")
    files[SIGNATURES] = HEADER
    for name, text in files.items():
        put(repo / name, text)
    for name, text in outside.items():
        put(tmp / name, text)
    env.update(GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1")
    env["PATH"] = os.pathsep.join([*([str(tmp / "dotfiles" / "bin")] if release else []), str(Path(sys.executable).parent), env["PATH"]])

    def git(*args: str) -> None:
        identity = ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "core.hooksPath=/dev/null", "-c", "commit.gpgsign=false"]
        subprocess.run(["git", *identity, *args], cwd=repo, env=env, capture_output=True, check=True)

    def readiness(*args: str) -> subprocess.CompletedProcess[str]:
        return subprocess.run(["bash", "scripts/public-readiness.sh", *args], cwd=repo, env=env, capture_output=True, text=True, check=False)

    def commit() -> None:
        git("add", "-A")
        git("commit", "-q", "--allow-empty", "-m", "fixture")

    git("init", "-q", "--template=")
    put(repo / ".git" / "info" / "exclude", ".venv/\n")
    if release:
        git("config", "core.hooksPath", str(tmp / "hooks"))
    commit()
    if release:
        signed = {**dict.fromkeys(REVIEW, 0), **case.get("sign", {})}
        tree = readiness("--tree-hash").stdout.strip()
        lines = "".join(f"{sid} judge-1 2026-11-10 {left} {tree}\n" for sid, left in signed.items() if left is not None)
        put(repo / SIGNATURES, HEADER + lines)
        commit()
    result = readiness(*(["--release"] if release else []))
    output = result.stdout
    lowered = output.lower()
    assert not any(word in lowered for word in spec["planted"]), f"{case['id']}: the output holds planted text"
    verdicts = {}
    for line in output.splitlines()[:-1]:
        sid, _kind, status, count, label = line.split(" ", 4)
        note = label.rsplit(" (", 1)[1][:-1] if label.endswith(")") else ""
        verdicts[sid] = [status, int(count), note]
    assert len(verdicts) == 22, f"{case['id']}: {output}"
    return [result.returncode, verdicts if case.get("all") else {case["surface"]: verdicts[case["surface"]]}]


def main() -> None:
    spec = json.loads((FIXTURES / "faults.json").read_text(encoding="utf-8"))
    recorded = {}
    for case in spec["cases"]:
        with tempfile.TemporaryDirectory() as tmp:
            recorded[case["id"]] = run(spec, case, Path(tmp).resolve())
    lines = ",\n".join(f"  {json.dumps(name)}: {json.dumps(verdicts, sort_keys=True)}" for name, verdicts in recorded.items())
    (FIXTURES / "verdicts.json").write_text("{\n" + lines + "\n}\n", encoding="utf-8")
    print(f"recorded {len(recorded)} case(s)")


if __name__ == "__main__":
    main()
