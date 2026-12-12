"""Issue #417. Exercise release selection and signer trust through the plugin CLI."""

import json
import subprocess
from pathlib import Path

from careerbrew import plugins
from careerbrew.cli import main


def test_signed_release_lifecycle(home, tmp_path, monkeypatch, capsys):
    # Use only test-owned Git configuration, identity and signing keys.
    monkeypatch.setenv("GIT_CONFIG_NOSYSTEM", "1")
    monkeypatch.setenv("GIT_CONFIG_GLOBAL", str(tmp_path / "gitconfig"))
    repo = tmp_path / "repo"
    repo.mkdir()

    def git(*args):
        subprocess.run(["git", *args], cwd=repo, check=True, capture_output=True)

    def keypair(name):
        key = tmp_path / name
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", "fixture", "-f", str(key)], check=True, capture_output=True)
        return key

    trusted = keypair("trusted")
    other = keypair("other")
    signers = tmp_path / "allowed_signers"
    signers.write_text("fixture " + trusted.with_suffix(".pub").read_text())
    git("init")
    git("config", "user.name", "fixture")
    git("config", "user.email", "fixture@example.invalid")
    git("config", "gpg.format", "ssh")
    git("config", "user.signingKey", str(trusted))
    manifest = repo / "careerbrew-plugin.yaml"
    manifest.write_text("name: demo\nversion: '1'\n")
    git("add", manifest.name)
    git("commit", "-m", "first fixture")
    git("tag", "-s", "v1", "-m", "first release")
    manifest.write_text("name: demo\nversion: '2'\n")
    git("commit", "-am", "second fixture")
    git("tag", "-s", "v2", "-m", "second release")
    git("tag", "-a", "unsigned", "-m", "unsigned release")
    git("-c", f"user.signingKey={other}", "tag", "-s", "other", "-m", "other signer")

    def install(tag):
        return main(["plugin", "add", f"{repo.as_uri()}@{tag}", "--signer", str(signers)])

    assert install("v1") == 0
    assert plugins.installed()[0]["version"] == "1"
    capsys.readouterr()
    assert main(["plugin", "list"]) == 0
    assert "v1" in capsys.readouterr().out
    before = plugins.installed()[0]
    for tag in ("unsigned", "other"):
        assert install(tag) != 0
        captured = capsys.readouterr()
        assert "fix:" in captured.out + captured.err
        assert plugins.installed()[0] == before
    assert main(["plugin", "refresh"]) == 0
    assert plugins.installed()[0]["version"] == "1"
    assert main(["plugin", "update", "demo", "v2"]) == 0
    assert plugins.installed()[0]["version"] == "2"


def test_the_live_catalog_equals_the_signed_release_successor(tmp_path, monkeypatch):
    from careerbrew import actions

    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path))
    live = json.loads(json.dumps(actions.catalog()))
    assert live == json.loads((Path(__file__).resolve().parents[2] / "xtask/tests/fixtures/capture/actions-reference-signed-releases-v15.json").read_text())
