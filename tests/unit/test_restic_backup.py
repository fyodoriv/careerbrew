"""Use the pinned restic executable and the shipped transport on synthetic data."""

import os
import subprocess
from pathlib import Path

import pytest

from careerbrew import backup, keyfile, store


@pytest.mark.skipif("CAREERBREW_TEST_RESTIC" not in os.environ, reason="hosted restic workflow supplies the executable")
def test_restic_commands_and_role_policy(home, tmp_path, monkeypatch):
    binary = Path(os.environ["CAREERBREW_TEST_RESTIC"])
    monkeypatch.setenv("PATH", str(binary.parent) + os.pathsep + os.environ["PATH"])
    target = tmp_path / "backups"
    home.mkdir()
    keyfile.load_key()
    subprocess.run([binary, "--no-cache", "--password-file", keyfile.key_path(), "--repo", target, "init"], check=True, capture_output=True)
    (home / "record").write_bytes(b"fixture")
    store.write_yaml(home / "machine.yaml", {"role": "personal"})
    (snapshot,) = backup.create()
    assert backup.latest() == snapshot
    assert backup.verify(snapshot) == 2
    dest = tmp_path / "restored"
    assert backup.restore(snapshot, dest) == 1
    assert (dest / "record").read_bytes() == b"fixture"
    assert not (dest / "machine.yaml").exists()
    (home / "jobs").mkdir()
    (home / "jobs" / "fixture").write_bytes(b"fixture")
    (restricted,) = backup.create()
    store.write_yaml(home / "machine.yaml", {"role": "corporate"})
    refused = tmp_path / "refused"
    with pytest.raises(RuntimeError):
        backup.restore(restricted, refused)
    assert not refused.exists()
    marked = tmp_path / "corporate-restore"
    assert backup.restore(snapshot, marked) == 1
    assert store.read_yaml(marked / "machine.yaml")["role"] == "corporate"
