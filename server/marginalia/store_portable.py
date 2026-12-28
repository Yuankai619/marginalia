"""The file functions of store.py for systems without directory descriptors (Windows).

Every parent directory is checked for links before use. Unlike the POSIX version this leaves a window between
the check and the use, which needs another process of the same user to exploit.
"""

from __future__ import annotations

import os
import secrets
import time
from collections.abc import Callable, Iterator
from contextlib import contextmanager
from pathlib import Path
from typing import BinaryIO

_CREATE = os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_BINARY", 0)


def _is_link(path: Path) -> bool:
    return path.is_symlink() or path.is_junction()


def _check_parents(directory: Path, *, create: bool = True) -> None:
    """Create `directory` as needed and refuse a link in any component."""
    for part in [*reversed(directory.parents), directory]:
        if create:
            part.mkdir(exist_ok=True)
        elif not part.is_dir():
            raise FileNotFoundError(part)
        if _is_link(part):
            raise OSError(f"路徑不能經過符號連結：{part}")


def _destination(path: Path, root: Path | None) -> Path:
    destination = Path(os.path.abspath(path))
    if root is not None and not destination.is_relative_to(Path(os.path.abspath(root))):
        raise ValueError(f"路徑超出允許範圍：{path}")
    return destination


def _patiently[T](act: Callable[..., T], *paths: Path) -> T:
    """Windows refuses to replace or move a file while anything has it open: a reader, a virus scanner, a sync program.
    It also refuses to open one that is being replaced."""
    for wait in (0.01, 0.02, 0.05, 0.1, 0.2, 0.4, 0.8):
        try:
            return act(*paths)
        except PermissionError:
            time.sleep(wait)
    return act(*paths)


@contextmanager
def atomic_output(path: Path, *, root: Path | None = None) -> Iterator[BinaryIO]:
    if _is_link(path):
        raise ValueError(f"輸出檔案不能是符號連結：{path}")
    destination = _destination(path, root)
    _check_parents(destination.parent)
    temporary = destination.with_name(f".tmp-{secrets.token_hex(16)}")
    try:
        # Opened by path so that `output.name` can be handed to another program, which has no /dev/fd here.
        with open(temporary, "xb", opener=lambda name, flags: os.open(name, flags, 0o600)) as output:
            yield output
        _patiently(os.replace, temporary, destination)
    finally:
        temporary.unlink(missing_ok=True)


@contextmanager
def exclusive_output(path: Path, *, root: Path) -> Iterator[BinaryIO]:
    destination = _destination(path, root)
    _check_parents(destination.parent)
    # Windows creates the file a dangling link points at, even with O_EXCL.
    if _is_link(destination):
        raise FileExistsError(destination)
    fd = os.open(destination, _CREATE, 0o600)
    try:
        with os.fdopen(fd, "wb") as output:
            yield output
    except BaseException:
        destination.unlink(missing_ok=True)
        raise


def read_file(path: Path) -> bytes:
    return _patiently(Path.read_bytes, path)


def read_pinned(path: Path) -> bytes | None:
    try:
        _check_parents(path.parent.absolute(), create=False)
        if _is_link(path):
            raise OSError(f"路徑不能經過符號連結：{path}")
        return read_file(path)
    except FileNotFoundError:
        return None


def move_output(source: Path, target: Path) -> None:
    source, target = source.absolute(), target.absolute()
    _check_parents(source.parent, create=False)
    _check_parents(target.parent)
    if os.path.lexists(target):
        raise FileExistsError(target.name)
    _patiently(os.rename, source, target)


def unlink_output(path: Path) -> None:
    try:
        _check_parents(path.parent.absolute(), create=False)
        path.unlink()
    except FileNotFoundError:
        pass
