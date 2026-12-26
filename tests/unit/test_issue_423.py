"""Sealing cases Python still serves (#423). The native cases are in `sealing_boundary.rs`."""

import pytest

from careerbrew import vault
from careerbrew.work import projects


@pytest.fixture(autouse=True)
def encryption_on(monkeypatch):
    monkeypatch.setenv("CAREERBREW_ENCRYPT", "on")


@pytest.mark.parametrize("spelling", ["relative", "home", "dot-dot", "symlink"])
def test_research_log_in_a_folder_spelled_another_way_is_sealed(home, tmp_path, monkeypatch, spelling):
    folder = home / "work" / "synthetic-notes"
    folder.mkdir(parents=True)
    if spelling == "relative":
        monkeypatch.chdir(home / "work")
        typed = "synthetic-notes/"
    elif spelling == "home":
        monkeypatch.setenv("HOME", str(home))
        typed = "~/work/synthetic-notes/"
    elif spelling == "dot-dot":
        typed = f"{home}/work/../work/synthetic-notes/"
    else:
        link = tmp_path / "linked-notes"
        link.symlink_to(folder, target_is_directory=True)
        typed = f"{link}/"
    projects.memory_path("synthetic", typed)
    log = folder / "synthetic-research-log.md"
    assert vault.is_sealed(log.read_bytes())


def test_a_memory_index_is_refused_and_gets_no_log(home):
    folder = home / "work" / "notes"
    folder.mkdir(parents=True)
    with pytest.raises(projects.ProjectError, match="memory index"):
        projects.memory_path("synthetic", str(folder / "MEMORY.md"))
    assert list(folder.iterdir()) == []


def test_missing_key_for_sealed_replay_is_not_replaced(home):
    from careerbrew import keyfile

    checkout = home / "learn" / "synthetic" / "replay" / "7"
    (checkout / ".git").mkdir(parents=True)
    head = checkout / ".git" / "HEAD"
    head.write_bytes(vault.seal_bytes(b"ref: refs/heads/main\n"))
    key = keyfile.key_path()
    key.unlink()
    vault._fernet.cache_clear()
    with pytest.raises(vault.VaultError, match="missing"):
        vault.decrypt_all()
    assert not key.exists()
    assert vault.is_sealed(head.read_bytes())
