"""Doctor checks native dependencies and career-ops prerequisites in synthetic environments."""

import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

import pytest


@pytest.mark.parametrize("case", ["good", "wrong-version", "missing-derive", "malformed", "cargo-error"])
def test_doctor_checks_locked_offline_serde_metadata(tmp_path, case):
    root = Path(__file__).resolve().parents[2]
    scripts = tmp_path / "scripts"
    scripts.mkdir()
    shutil.copy2(root / "scripts/doctor.sh", scripts / "doctor.sh")
    shutil.copy2(root / "scripts/rust-readiness.sh", scripts / "rust-readiness.sh")
    shutil.copy2(root / "rust-toolchain.toml", tmp_path / "rust-toolchain.toml")
    (scripts / "check-deployed-commands.py").write_text("print('ok    synthetic deployed commands')\n")
    for directory in [".metrics", "private", "config", "web/dist", "bin"]:
        (tmp_path / directory).mkdir(parents=True, exist_ok=True)
    for name in ["Cargo.toml", "pyproject.toml", "config/models.yaml", "web/dist/index.html", ".git"]:
        (tmp_path / name).touch()
    helper = Path("src/careerbrew/jobs/node_runtime.py")
    (tmp_path / helper.parent).mkdir(parents=True)
    shutil.copy2(root / helper, tmp_path / helper)
    bin_dir = tmp_path / "bin"
    (bin_dir / "python3").symlink_to(sys.executable)
    for command in ["git", "gitleaks", "uv", "node"]:
        script = bin_dir / command
        script.write_text("#!/bin/sh\necho v22.13.0\n" if command == "node" else "#!/bin/sh\nexit 0\n")
        script.chmod(0o755)
    curl = bin_dir / "curl"
    curl.write_text("#!/bin/sh\nexit 1\n")
    curl.chmod(0o755)
    for command, version in {
        "rustc": "rustc 1.100.1\nrelease: 1.100.1",
        "rustfmt": "rustfmt 1.10.0",
        "clippy-driver": "clippy 0.1.100",
    }.items():
        script = bin_dir / command
        script.write_text(f"#!/bin/sh\nprintf '%s\\n' '{version}'\n")
        script.chmod(0o755)
    dependency = {"name": "serde", "req": "=1.0.229", "features": ["derive"], "kind": None}
    if case == "wrong-version":
        dependency["req"] = "^1.0"
    if case == "missing-derive":
        dependency["features"] = []
    metadata = json.dumps({"packages": [{"name": "careerbrew-xtask", "dependencies": [dependency]}]})
    cargo = bin_dir / "cargo"
    cargo.write_text(
        f"#!{sys.executable}\nimport json, pathlib, sys\nif sys.argv[1:] == ['--version']:\n    print('cargo 1.100.1 (fixture)')\n    sys.exit(0)\npathlib.Path('cargo-args.json').write_text(json.dumps(sys.argv[1:]))\nprint({('not-json' if case == 'malformed' else metadata)!r})\nsys.exit({7 if case == 'cargo-error' else 0})\n"
    )
    cargo.chmod(0o755)
    env = {key: value for key, value in os.environ.items() if key not in {"BASH_ENV", "ENV", "RUSTC", "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "RUSTUP_TOOLCHAIN"}}
    env.update(PATH=f"{bin_dir}:/usr/bin:/bin", HOME=str(tmp_path), CAREERBREW_KEY_FILE=str(tmp_path / "absent-key"))
    result = subprocess.run(["bash", "scripts/doctor.sh"], cwd=tmp_path, env=env, capture_output=True, text=True, check=False)
    if case == "good":
        assert "ok    native Serde derive dependency (locked, offline)" in result.stdout, result.stdout
        assert result.returncode == 0, result.stdout
    else:
        assert "FAIL  native Serde derive dependency unavailable or incompatible -> fix:" in result.stdout, result.stdout
        assert "cargo fetch --locked" in result.stdout
        assert "doctor: 1 check(s) failed" in result.stdout, result.stdout
        assert result.returncode == 1
    assert json.loads((tmp_path / "cargo-args.json").read_text()) == ["metadata", "--locked", "--offline", "--no-deps", "--format-version", "1"]


@pytest.mark.parametrize(
    ("version", "role", "pdf", "status", "node_ok"),
    [
        ("v22.11.0", "personal", False, (False, False, False), False),
        ("v22.13.0", "personal", True, (True, True, True), True),
        ("v23.3.0", "personal", True, (True, True, False), False),
        ("v23.4.0", "personal", True, (True, False, True), True),
        ("v24.0.0", "personal", False, None, True),
        ("v22.13.0", "corporate", False, None, True),
    ],
)
def test_doctor_career_ops(tmp_path, version, role, pdf, status, node_ok):
    root = Path(__file__).resolve().parents[2]
    for name in ["scripts/doctor.sh", "src/careerbrew/jobs/node_runtime.py"]:
        target = tmp_path / name
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(root / name, target)
    for name in ["web/dist/index.html", "config/models.yaml", ".git"]:
        target = tmp_path / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.touch()
    for name in [".metrics", "private", "bin"]:
        (tmp_path / name).mkdir()
    binary = tmp_path / "bin"
    for name in ["dirname", "sed", "grep"]:
        (binary / name).symlink_to(shutil.which(name))
    (binary / "python3").symlink_to(sys.executable)
    (tmp_path / "scripts/check-deployed-commands.py").write_text("print('ok    synthetic')")
    reply = json.dumps(dict(zip(("installed", "head_matches", "node_ok"), status), home="PRIVATE_CANARY")) if status else "unavailable"
    status_code = int(not all(status)) if status is not None else 2
    stubs = {
        "node": f'[ "$1" = --version ] && echo {version}',
        "uv": f"""case "$*" in
'run --quiet careerbrew machine show') echo 'role: {role}' ;;
'run --quiet careerbrew ops status --json') : > ops-called; echo '{reply}'; exit {status_code} ;;
esac""",
        "git": "exit 0",
        "gitleaks": "exit 0",
        "curl": "exit 1",
    }
    if pdf:
        stubs["pdftotext"] = "exit 0"
    for name, body in stubs.items():
        (binary / name).write_text("#!/bin/sh\n" + body + "\n")
        (binary / name).chmod(0o755)
    result = subprocess.run(["/bin/bash", "scripts/doctor.sh"], cwd=tmp_path, env={"PATH": str(binary), "HOME": str(tmp_path)}, capture_output=True, text=True, timeout=15)
    assert result.returncode == (0 if node_ok else 1), result.stdout
    assert ("ok    Node 22.13+" if node_ok else "FAIL  Node missing or unsupported -> fix: install Node 22.13+") in result.stdout
    assert (tmp_path / "ops-called").exists() == (role == "personal")
    assert "PRIVATE_CANARY" not in result.stdout + result.stderr
    if role == "corporate":
        assert "pdftotext" not in result.stdout and "career-ops" not in result.stdout
    else:
        assert ("ok    pdftotext installed" if pdf else "pdftotext missing for PDF intake -> fix: brew install poppler") in result.stdout
        if status is None:
            assert "note  career-ops status unavailable" in result.stdout
        else:
            prefix = "ok    " if all(status) else "note  "
            assert prefix + "career-ops " + " ".join(f"{key}={str(value).lower()}" for key, value in zip(("installed", "head_matches", "node_ok"), status)) in result.stdout
