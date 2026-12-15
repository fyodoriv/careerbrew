"""The hosted gate workflow keeps the pins the gate's frozen fixtures need."""

import re
import shlex
from pathlib import Path

import pytest

from .test_catalog_successor import current_revision, pair

ROOT = Path(__file__).resolve().parents[2]
WORKFLOW = ROOT / ".github/workflows/gate-part.yml"  # each part of ci.yml runs this workflow
_, REFERENCE = pair(ROOT, current_revision())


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
    assert story.index("check-stories.py") < off_linux and story.index("pw_total visual") < off_linux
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
