"""Read and write `notes/<deck>/NNN.md`: YAML frontmatter + markdown body (format in docs/architecture.md)."""

from __future__ import annotations

import hashlib
import os
import re
import tempfile
from collections.abc import Iterator
from contextlib import contextmanager
from datetime import datetime
from pathlib import Path
from types import EllipsisType

import yaml

from ..store import write_text

_FRONT = re.compile(r"\A---\n(.*?)\n---\n?", re.DOTALL)


def parse(text: str) -> tuple[dict, str]:
    m = _FRONT.match(text)
    if not m:
        return {}, text
    meta = yaml.safe_load(m.group(1)) or {}
    return (meta if isinstance(meta, dict) else {}), text[m.end() :].strip("\n")


def dump(meta: dict, body: str) -> str:
    front = yaml.safe_dump(meta, allow_unicode=True, sort_keys=False).strip()
    return f"---\n{front}\n---\n\n{body.strip()}\n"


def read(path: Path) -> tuple[dict, str] | None:
    try:
        return parse(path.read_text("utf-8"))
    except FileNotFoundError:
        return None


def protected(meta: dict) -> bool:
    """Whether a note belongs to the user. A note without a status counts as edited: hand-written files are safe."""
    return meta.get("status", "edited") == "edited"


def version(path: Path) -> str | None:
    """Hash of the file as it is on disk now, or None when it doesn't exist."""
    try:
        return hashlib.sha256(path.read_bytes()).hexdigest()
    except FileNotFoundError:
        return None


def digest(body: str) -> str:
    """Hash of a note body, used to tie a review record to the text it is about."""
    return hashlib.sha256(body.strip().encode()).hexdigest()[:16]


class Conflict(RuntimeError):
    """The text on disk is not the one the user was editing. `current` is (meta, body), None when it is gone."""

    def __init__(self, current: tuple[dict, str] | None):
        super().__init__("changed meanwhile")
        self.current = current


def expect(current: tuple[dict, str] | None, expected: str | None | EllipsisType, body: str) -> None:
    """Refuse a save made on top of another version. Call with the lock held. Sending the same text again is fine
    (the first answer may have been lost), and so is a change of frontmatter only."""
    found = digest(current[1]) if current else None
    if expected is not ... and found not in {expected, digest(body)}:
        raise Conflict(current)


def write(path: Path, meta: dict, body: str) -> None:
    with locked(path):
        write_text(path, dump(meta, body))


@contextmanager
def locked(path: Path) -> Iterator[None]:
    """Serialize check-then-write on one deck's notes across threads and processes. The lock is flock on the deck's
    notes folder itself, so no lock file lands among the user's notes. Held only around disk access, never across a
    model call."""
    path.parent.mkdir(parents=True, exist_ok=True)
    if os.name == "posix":
        import fcntl

        fd = os.open(path.parent, os.O_RDONLY)
        lock = lambda: fcntl.flock(fd, fcntl.LOCK_EX)
    else:
        # Windows cannot lock a folder: lock a file named after it in the temporary directory.
        import msvcrt

        name = hashlib.sha256(str(path.parent.resolve()).encode()).hexdigest()[:32]
        fd = os.open(os.path.join(tempfile.gettempdir(), f"marginalia-{name}.lock"), os.O_RDWR | os.O_CREAT)
        lock = lambda: _wait_lock(msvcrt, fd)
    try:
        lock()
        yield
    finally:
        os.close(fd)  # closing releases the lock


def _wait_lock(msvcrt, fd: int) -> None:
    while True:
        try:
            return msvcrt.locking(fd, msvcrt.LK_LOCK, 1)  # gives up with OSError after ten tries, one a second
        except OSError:
            continue


def commit(path: Path, meta: dict, body: str, expected: str | None, force: bool = False) -> bool:
    """Compare-and-swap. Write only if the file is still the version this job started from (`expected`, None for
    absent) and, unless `force`, not the user's. Anything else wrote it meanwhile (the user, another job): their
    version wins and this returns False."""
    with locked(path):
        if version(path) != expected:
            return False
        current = read(path)
        if not force and current is not None and protected(current[0]):
            return False
        write_text(path, dump(meta, body))
        return True


def now() -> str:
    return datetime.now().astimezone().isoformat(timespec="seconds")


def sources(ranges: list[dict]) -> list[str]:
    return [f"{r['video']}@{r['start']:.0f}-{r['end']:.0f}" for r in ranges]
