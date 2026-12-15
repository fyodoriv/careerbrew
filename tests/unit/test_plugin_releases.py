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
    import hashlib

    from careerbrew import actions

    fixtures = Path(__file__).resolve().parents[2] / "xtask/tests/fixtures/capture"
    pins = {
        "actions-reference-signed-releases-v15.json": "d9b2a89b0b78e7acd1ac66ff3da6786195fc295a63eba87833e478b7c3fc7b35",
        "http-reference-signed-releases-v15.json": "1da406ba808dd211db6596e42550cb6426a13abf05d3a300edcd61169a052914",
        "actions-reference-team-settings-v18.json": "4deb47d6a9fc7cbc78ffb78765791e98446ddf4fd0adfda4606a5535281aa3ba",
        "http-reference-team-settings-v18.json": "260a075d36117e2d34ab6fda966ecd13e7190440950fc3c66a0f4be91cbf1ab6",
    }
    for name, digest in pins.items():
        assert hashlib.sha256((fixtures / name).read_bytes()).hexdigest() == digest

    previous = json.loads((fixtures / "actions-reference-team-settings-v18.json").read_text())
    current = json.loads((fixtures / "actions-reference-signed-releases-v19.json").read_text())
    added = [a["name"] for a in current if a["name"] not in {o["name"] for o in previous}]
    assert added == ["plugin.update"]
    assert [a["name"] for a in current if a["name"] not in added] == [o["name"] for o in previous]
    changed = [a["name"] for b, a in zip(previous, [a for a in current if a["name"] not in added], strict=True) if b != a]
    assert changed == ["plugin.add"]
    add = next(a for a in current if a["name"] == "plugin.add")
    assert [arg["flag"] for arg in add["args"]].count("--signer") == 1

    old_http = json.loads((fixtures / "http-reference-team-settings-v18.json").read_text())
    new_http = json.loads((fixtures / "http-reference-signed-releases-v19.json").read_text())
    assert len(old_http) == len(new_http)
    for index, (before, after) in enumerate(zip(old_http, new_http, strict=True)):
        if index in (0, 4):
            expected = json.loads(json.dumps(before))
            expected["body"]["actions"] = current
            expected["headers"]["content-length"] = str(len(json.dumps(expected["body"]).encode()))
            assert after == expected
        else:
            assert after == before

    # A later successor may change other actions; the live catalog as a whole is checked by the newest successor test.
    monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path))
    live = {a["name"]: a for a in json.loads(json.dumps(actions.catalog()))}
    assert [live[a["name"]] for a in current if a["name"] in ("plugin.add", "plugin.update")] == [a for a in current if a["name"] in ("plugin.add", "plugin.update")]
