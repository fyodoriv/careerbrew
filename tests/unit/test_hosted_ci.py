"""The hosted gate workflow keeps the pins the gate's frozen fixtures need."""

import hashlib
import io
import re
import shlex
import shutil
import subprocess
import tarfile
from pathlib import Path

import pytest
import yaml

ROOT = Path(__file__).resolve().parents[2]
WORKFLOW = ROOT / ".github/workflows/gate-part.yml"  # each part of ci.yml runs this workflow
# The first entry of the catalog chain names the current frozen pair.
CHAIN = ROOT / "xtask/tests/fixtures/capture/catalog-chain.in"
REVISION = CHAIN.read_text().split('"')[1]
REFERENCE = CHAIN.with_name(f"http-reference-{REVISION}.json")


def test_the_runner_python_is_the_one_in_the_frozen_http_reference():
    frozen = set(re.findall(r"Python/(\d+\.\d+\.\d+)", REFERENCE.read_text()))
    assert len(frozen) == 1, frozen
    pinned = re.findall(r'python-version: "([^"]+)"', WORKFLOW.read_text())
    assert pinned == [frozen.pop()]


def test_the_linux_pictures_are_the_only_set_and_are_compared_only_on_the_hosted_runner():
    story = (ROOT / "tests/e2e/us-75-visual-stories.sh").read_text()
    off_linux = story.index('if [ "$platform" != linux ]; then')
    not_hosted = story.index('if [ "${CAREERBREW_VISUAL_PICTURES:-}" != hosted ]; then')
    # The story checker and the test count run on every OS; the comparison runs only on the hosted Linux runner.
    assert story.index("xtask_tool check-stories") < off_linux and story.index("pw_total visual") < off_linux
    assert off_linux < not_hosted < story.index('--reporter=line 2>&1)" || {')
    assert "darwin" not in story
    assert "CAREERBREW_VISUAL_PICTURES: hosted" in WORKFLOW.read_text()
    assert "scripts/visual-pictures.sh fetch" in (ROOT / "docs/web.md").read_text()
    # Off Linux the visual config refuses every run but a listing, so a Mac never compares or redraws a picture.
    config = (ROOT / "web/playwright.visual.config.ts").read_text()
    assert 'if (process.platform !== "linux" && !process.argv.includes("--list")) {' in config
    pictures = list((ROOT / "web/visual/__screenshots__").rglob("*.png"))
    assert pictures and all(p.name.endswith("-linux.png") for p in pictures)


def test_no_playwright_config_lets_playwright_fetch_into_the_checkout():
    # On GitHub Actions, in a pull request, Playwright 1.59 runs `git fetch origin <base> --depth=1`
    # to record a diff. That makes the checkout shallow, and US-40 then bundles a `main` with no parents.
    configs = sorted(p for p in (ROOT / "web").rglob("playwright*.config.ts") if "node_modules" not in p.parts)
    assert len(configs) >= 4, configs
    for config in configs:
        assert "captureGitInfo: { commit: false, diff: false }" in config.read_text(), config.relative_to(ROOT)


def test_every_playwright_browser_install_has_a_time_limit_and_retries():
    # A hung `playwright install --with-deps` held a gate part for its whole
    # 60-minute job limit (2026-11-19). Each try is bounded, and a failed or
    # stuck first try runs once more.
    for name in ("gate-part.yml", "visual-pictures.yml"):
        text = (ROOT / ".github" / "workflows" / name).read_text(encoding="utf-8")
        assert text.count("run: npx playwright install --with-deps chromium") == 2, name
        assert text.count("timeout-minutes: 10") >= 2, name
        assert "continue-on-error: true" in text, name
        assert "if: steps.browser.outcome != 'success'" in text, name


@pytest.mark.parametrize("workflow", ["gate-part.yml", "public-readiness.yml"])
def test_gitleaks_download_retries_all_errors(workflow):
    lines = (WORKFLOW.parent / workflow).read_text().splitlines()
    downloads = [shlex.split(line) for line in lines if line.lstrip().startswith("curl ") and "github.com/gitleaks/gitleaks/releases/download/" in line]
    assert len(downloads) == 1
    args = downloads[0]
    assert "--retry-all-errors" in args
    assert args[args.index("--retry") + 1] == "5"
    assert args[args.index("--retry-delay") + 1] == "5"


def _gitleaks_steps(workflow: str) -> tuple[dict, dict]:
    doc = yaml.safe_load((WORKFLOW.parent / workflow).read_text())
    steps = doc["jobs"][next(iter(doc["jobs"]))]["steps"]
    cache = [step for step in steps if step.get("name") == "Cache gitleaks release tarball"]
    install = [step for step in steps if step.get("name") == "gitleaks (pinned release, checked SHA-256)"]
    assert len(cache) == 1 and len(install) == 1, workflow
    return cache[0], install[0]


@pytest.mark.parametrize(
    ("workflow", "sha_expr"),
    [("gate-part.yml", "${{ inputs.gitleaks_sha256 }}"), ("public-readiness.yml", "${{ env.GITLEAKS_SHA256 }}")],
)
def test_gitleaks_tarball_is_cached_by_version_and_hash(workflow, sha_expr):
    cache, install = _gitleaks_steps(workflow)
    uses = cache["uses"]
    assert re.fullmatch(r"actions/cache@[0-9a-f]{40}", uses)
    assert f"uses: {uses} # v" in (WORKFLOW.parent / workflow).read_text()
    assert cache["with"]["path"] == "~/.cache/careerbrew/gitleaks"
    key = cache["with"]["key"]
    assert "${{ runner.os }}" in key and "${{ runner.arch }}" in key
    assert "${{ env.GITLEAKS_VERSION }}" in key and sha_expr in key
    if workflow == "gate-part.yml":
        assert cache["if"] == "${{ !inputs.cold }}"
    assert "if:" not in install, "the SHA-256 check must run on cache hits too"
    script = install["run"]
    assert script.index("shasum -a 256 -c -") < script.index("tar -xzf")


@pytest.mark.parametrize("workflow", ["gate-part.yml", "public-readiness.yml"])
def test_gitleaks_install_checks_hash_on_cache_miss_and_hit(workflow, tmp_path):
    _, install = _gitleaks_steps(workflow)
    script = install["run"]
    binary = b"#!/bin/sh\necho synthetic-gitleaks\n"
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w:gz") as archive:
        info = tarfile.TarInfo("gitleaks")
        info.mode = 0o755
        info.size = len(binary)
        archive.addfile(info, io.BytesIO(binary))
    payload = buf.getvalue()
    digest = hashlib.sha256(payload).hexdigest()
    filename = "gitleaks_8.30.1_linux_x64.tar.gz"

    tools = tmp_path / "tools"
    tools.mkdir()
    calls = tmp_path / "curl-calls"
    release = tmp_path / "release.tar.gz"
    release.write_bytes(payload)
    curl = tools / "curl"
    curl.write_text(f'#!/bin/sh\necho "$@" >> "{calls}"\nif [ -f "{tmp_path}/offline" ]; then exit 99; fi\nwhile [ $# -gt 0 ]; do if [ "$1" = -o ]; then cp "{release}" "$2"; shift 2; else shift; fi; done\n')
    curl.chmod(0o755)

    home = tmp_path / "home"
    runner_temp = tmp_path / "runner-temp"
    github_path = tmp_path / "github-path"
    github_path.write_text("")
    hash_env = {"ASSET": "linux_x64", "SHA256": digest} if workflow == "gate-part.yml" else {"GITLEAKS_SHA256": digest}
    env = {
        "PATH": f"{tools}:/usr/bin:/bin",
        "HOME": str(home),
        "RUNNER_TEMP": str(runner_temp),
        "GITHUB_PATH": str(github_path),
        "GITLEAKS_VERSION": "8.30.1",
        **hash_env,
    }
    cached = home / ".cache/careerbrew/gitleaks" / filename
    installed = runner_temp / "bin/gitleaks"

    miss = subprocess.run(["bash", "-ec", script], env=env, capture_output=True, text=True, check=False)
    assert miss.returncode == 0, miss.stderr
    args = shlex.split(calls.read_text().strip())
    assert "--retry-all-errors" in args and args[args.index("--retry") + 1] == "5"
    assert cached.read_bytes() == payload
    assert installed.read_bytes() == binary
    assert str(runner_temp / "bin") in github_path.read_text().splitlines()

    calls.unlink()
    (tmp_path / "offline").touch()
    shutil.rmtree(runner_temp)
    github_path.write_text("")
    hit = subprocess.run(["bash", "-ec", script], env=env, capture_output=True, text=True, check=False)
    assert hit.returncode == 0, hit.stderr
    assert ": OK" in hit.stdout, "a cache hit must still check the SHA-256"
    assert not calls.exists(), "a cache hit must not download"
    assert installed.read_bytes() == binary

    cached.write_bytes(b"tampered")
    shutil.rmtree(runner_temp)
    tampered = subprocess.run(["bash", "-ec", script], env=env, capture_output=True, text=True, check=False)
    assert tampered.returncode != 0
    assert "FAILED" in tampered.stdout + tampered.stderr
    assert not installed.exists()
    assert not calls.exists(), "a tampered cache must fail closed, not silently re-download"

    cached.unlink()
    (tmp_path / "offline").unlink()
    bad_hash = {"SHA256": "0" * 64} if workflow == "gate-part.yml" else {"GITLEAKS_SHA256": "0" * 64}
    rejected = subprocess.run(["bash", "-ec", script], env={**env, **bad_hash}, capture_output=True, text=True, check=False)
    assert rejected.returncode != 0
    assert not cached.exists(), "an unverified download must never enter the cache"
    assert not installed.exists()
