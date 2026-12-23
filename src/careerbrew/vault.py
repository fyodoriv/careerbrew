"""Encryption at rest for the data root.

Every data record careerbrew writes under the data root goes through `seal` (in `store`)
and, with encryption on (the default), is stored as `MAGIC + Fernet token` (AES-128-CBC + HMAC-SHA256). The key is
the backup key (`keyfile.key_path()`, outside the data root, mode 600), so a
copied `private/` folder, a stray sync, or a tool that greps the disk sees ciphertext
for those records (the plaintext folders are listed below), and one key in your password manager opens both data and backups.

Reads accept plaintext too (`open_`), so hand-written files and older data keep
working; `careerbrew data encrypt` seals what is still plaintext.

Not sealed, by design: `logs/` (content-free events), `out/` (reports you open
in a browser or editor; delete them when done), `plugins/` (installed copies
mirror the plaintext plugin source folder; the lock hashes the plaintext and the
term scan reads it, issue #25), `career-ops/` (career-ops reads and writes it directly, issue #712), and replay Git checkouts. `careerbrew data decrypt` turns
encryption off for the data root and writes the `.plaintext` marker.
"""

from __future__ import annotations

import base64
import binascii
import errno
import os
import re
import stat
from functools import lru_cache
from pathlib import Path

from cryptography.fernet import Fernet, InvalidToken

from . import paths

MAGIC = b"CBV1\n"
PLAIN_DIRS = {"logs", "out", ".edit", "plugins", "career-ops"}  # .edit: the short-lived plaintext copy `data edit` opens; plugins, career-ops: see below
MARKER = ".plaintext"


class VaultError(RuntimeError):
    pass


@lru_cache(maxsize=4)
def _fernet(key_file: str) -> Fernet:
    from . import keyfile

    return Fernet(keyfile.load_key(create=True, path=Path(key_file)))


def _key() -> Fernet:
    from . import keyfile

    path = keyfile.key_path()
    paths.require_outside_data_root(path, "backup key")
    if not path.exists() and _has_sealed_data():
        # A new key would split the data in two: old files under the lost key, new ones under the new key.
        raise VaultError(f"the key at {path} is missing but data files are encrypted (fix: restore the key from your password manager)")
    return _fernet(str(path))


def enabled() -> bool:
    if os.environ.get("CAREERBREW_ENCRYPT", "on") == "off":
        return False
    return not (paths.data_root() / MARKER).exists()


def sealable(path: Path) -> bool:
    """True for files under the data root that are not in a plaintext-by-design folder."""
    try:
        rel = path.resolve().relative_to(paths.data_root().resolve())
    except ValueError:
        return False
    return bool(rel.parts) and rel.parts[0] not in PLAIN_DIRS and rel.name != MARKER and not _replay_checkout(rel)


def _replay_checkout(rel: Path) -> bool:
    parts = rel.parts
    if len(parts) < 5 or parts[0] != "learn" or parts[2] != "replay" or not parts[3].isascii() or not parts[3].isdigit() or parts[3].startswith("0"):
        return False
    git = paths.data_root().joinpath(*parts[:4], ".git")
    return not git.is_symlink() and git.is_dir() and not (git / "HEAD").is_symlink() and (git / "HEAD").is_file()


def is_sealed(raw: bytes) -> bool:
    return raw.startswith(MAGIC)


def seal_bytes(raw: bytes) -> bytes:
    return MAGIC + _key().encrypt(raw)


def open_bytes(raw: bytes, *, create_key: bool = True) -> bytes:
    if not is_sealed(raw):
        return raw
    try:
        if create_key:
            cipher = _key()
        else:
            from . import keyfile

            cipher = Fernet(keyfile.load_key(create=False))
        return cipher.decrypt(raw[len(MAGIC) :])
    except InvalidToken as e:
        from . import keyfile

        raise VaultError(f"cannot decrypt a data file: the key at {keyfile.key_path()} is not the one it was written with (fix: restore the key from your password manager)") from e


def encode(path: Path, text: str) -> bytes:
    raw = text.encode("utf-8")
    return seal_bytes(raw) if enabled() and sealable(path) else raw


def decode(raw: bytes, *, create_key: bool = True, path: Path | None = None) -> str:
    if path is None:
        return open_bytes(raw, create_key=create_key).decode("utf-8")
    return open_file_bytes(path, raw, create_key=create_key).decode("utf-8")


def open_file_bytes(path: Path, raw: bytes, *, create_key: bool = True) -> bytes:
    """Open bytes from a file, including any terms appended after a sealed token."""
    if _terms_file(path, raw):
        return _terms_bytes(raw, create_key=create_key)
    return open_bytes(raw, create_key=create_key)


TERMS_FILE = "sensitive-terms.txt"
_TOKEN = re.compile(rb"[A-Za-z0-9_-]*={0,2}")


def _terms_file(path: Path, raw: bytes) -> bool:
    """True for the data root's sealed `sensitive-terms.txt`.

    careerbrew tells people to add a name to that file, which `init` writes sealed. The vault decoder drops
    text after a padded token without an error, so an appended term would be ignored and could leak.
    File reads and bulk decryption both use `_terms_bytes`. The Rust store's `open_terms` does the same.
    """
    return path.name == TERMS_FILE and is_sealed(raw) and path.parent.resolve() == paths.data_root().resolve()


def _canonical(token: bytes) -> bool:
    return len(token) % 4 == 0 and _TOKEN.fullmatch(token) is not None


def _terms_bytes(raw: bytes, *, create_key: bool) -> bytes:
    """The sealed text plus any plain text appended after the sealed part."""
    body = raw[len(MAGIC) :]
    if _canonical(body):
        try:
            return open_bytes(raw, create_key=create_key)
        except VaultError:
            found = _appended(body, create_key=create_key)
            if found is None:
                raise
            return found
    found = _appended(body, create_key=create_key)
    return open_bytes(raw, create_key=create_key) if found is None else found


def _appended(body: bytes, *, create_key: bool) -> bytes | None:
    """The sealed text and the bytes appended after it, or None when no shorter sealed part opens.

    A Fernet token holds 57 + 16k bytes, so only those lengths are tried, longest first; the token's
    MAC proves which one is the sealed part.
    """
    lengths = []
    k = 0
    while (n := 4 * -(-(57 + 16 * k) // 3)) < len(body):
        lengths.append(n)
        k += 1
    for n in reversed(lengths):
        head = body[:n]
        if not _canonical(head):
            continue
        try:
            text = open_bytes(MAGIC + head, create_key=create_key)
        except VaultError:
            continue
        tail = body[n:]
        joined = not text or text.endswith(b"\n") or tail.startswith((b"\n", b"\r"))
        return text + (b"" if joined else b"\n") + tail
    return None


def _files(*, include_replay: bool = False) -> list[Path]:
    root = paths.data_root()
    result = []
    for p in root.rglob("*"):
        if not p.is_file() or p.is_symlink() or p.name.endswith((".lock", ".tmp")):
            continue
        try:
            rel = p.resolve().relative_to(root.resolve())
        except ValueError:
            continue
        if sealable(p) or (include_replay and _replay_checkout(rel)):
            result.append(p)
    return result


def files() -> list[Path]:
    return _files()


def _has_sealed_data() -> bool:
    """Follow links for the key check only. Visit each file or folder once."""
    pending = [paths.data_root(create=False)]
    seen: set[tuple[int, int]] = set()
    while pending:
        path = pending.pop()
        try:
            info = path.stat()
        except OSError as exc:
            if exc.errno in (errno.ENOENT, errno.ELOOP):
                continue
            raise
        identity = info.st_dev, info.st_ino
        if identity in seen:
            continue
        seen.add(identity)
        if stat.S_ISDIR(info.st_mode):
            pending.extend(path.iterdir())
        elif stat.S_ISREG(info.st_mode) and info.st_size >= len(MAGIC):
            with path.open("rb", buffering=0) as stream:
                if is_sealed(stream.read(len(MAGIC))):
                    return True
    return False


def status() -> dict[str, int | bool]:
    fs = files()
    sealed = sum(1 for p in fs if is_sealed(p.read_bytes()[: len(MAGIC)]))
    return {"enabled": enabled(), "files": len(fs), "sealed": sealed, "plaintext": len(fs) - sealed}


def _rewrite(path: Path, raw: bytes) -> None:
    # rust-05b: a name unique to this writer (like `store._tmp_for`), removed again when the swap fails.
    tmp = path.with_name(f".{path.name}.{os.getpid()}.{os.urandom(4).hex()}.vault.tmp")
    try:
        tmp.write_bytes(raw)
        os.chmod(tmp, 0o600)
        tmp.replace(path)
    except BaseException:
        tmp.unlink(missing_ok=True)
        raise


def seal_files(targets: list[Path]) -> int:
    """Seal the given plaintext files when encryption is on (for files other tools wrote, like an import bundle)."""
    if not enabled():
        return 0
    n = 0
    for p in targets:
        if not (p.is_file() and sealable(p)):
            continue
        raw = p.read_bytes()
        if not is_sealed(raw):
            _rewrite(p, seal_bytes(raw))
            n += 1
    return n


def encrypt_all() -> int:
    """Seal every plaintext file and turn encryption on. Returns the number of files sealed."""
    targets = files()
    if any(p.suffix.lower() in {".cbk", ".cbsync"} or _is_fernet_token(p) for p in targets):
        raise VaultError("move backup and sync bundles outside the data folder before encryption")
    (paths.data_root() / MARKER).unlink(missing_ok=True)
    n = 0
    for p in targets:
        raw = p.read_bytes()
        if not is_sealed(raw):
            _rewrite(p, seal_bytes(raw))
            n += 1
    return n


def _is_fernet_token(path: Path) -> bool:
    with path.open("rb") as stream:
        first = stream.read(1)
        if first != b"g":
            return False
        raw = first + stream.read()
    try:
        decoded = base64.b64decode(raw, altchars=b"-_", validate=True)
    except (ValueError, binascii.Error):
        return False
    return len(decoded) >= 73 and decoded[0] == 0x80


def decrypt_all() -> int:
    """Open every sealed file and turn encryption off. Returns the number of files opened."""
    n = 0
    for p in _files(include_replay=True):
        raw = p.read_bytes()
        if is_sealed(raw):
            _rewrite(p, open_file_bytes(p, raw))
            n += 1
    (paths.data_root() / MARKER).write_text("encryption at rest is off for this data root; `careerbrew data encrypt` turns it on\n", encoding="utf-8")
    return n
