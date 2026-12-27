"""Deleting from the UI moves things to `courses/.trash/<token>/` so a wrong click can be undone.

Each entry holds `meta.json` and the moved file or folder as `item`. Entries older than KEEP_DAYS are removed the next
time something is deleted. `list_courses` skips dot folders, so the trash never shows up as a course.
"""

from __future__ import annotations

import re
import shutil
import uuid
from datetime import datetime, timedelta
from pathlib import Path
from typing import Any

from . import config
from .store import Course, confined_path, read_json, write_json

KEEP_DAYS = 30
_TOKEN = re.compile(r"[0-9a-f]{32}")


def _root() -> Path:
    return confined_path(config.COURSES_DIR, config.COURSES_DIR / ".trash")


def _entry(token: str) -> Path:
    if not isinstance(token, str) or not _TOKEN.fullmatch(token):
        raise ValueError("bad trash token")
    return confined_path(_root(), _root() / token)


def _purge() -> None:
    limit = datetime.now().astimezone() - timedelta(days=KEEP_DAYS)
    for entry in entries():
        if datetime.fromisoformat(entry["deletedAt"]) < limit:
            shutil.rmtree(_entry(entry["token"]), ignore_errors=True)


def discard(path: Path, kind: str, title: str, course: str | None = None, **extra: Any) -> str:
    """Move `path` (already confined to the courses folder) to the trash and return the token that restores it."""
    source = confined_path(config.COURSES_DIR, path)
    _purge()
    token = uuid.uuid4().hex
    folder = _entry(token)
    write_json(folder / "meta.json", {
        "token": token, "kind": kind, "title": title, "course": course,
        "path": str(source.relative_to(config.COURSES_DIR.resolve())),
        "deletedAt": datetime.now().astimezone().isoformat(timespec="seconds"), **extra,
    })  # fmt: skip
    if source.exists():
        shutil.move(source, folder / "item")
    return token


def entries() -> list[dict]:
    """What can still be restored, newest first."""
    root = _root()
    found = [read_json(p / "meta.json") for p in root.iterdir() if _TOKEN.fullmatch(p.name)] if root.is_dir() else []
    return sorted((m for m in found if isinstance(m, dict)), key=lambda m: m["deletedAt"], reverse=True)


def restore(token: str) -> dict:
    """Put an entry back where it was. FileNotFoundError: no such entry; FileExistsError: something took its place."""
    folder = _entry(token)
    meta = read_json(folder / "meta.json")
    if not isinstance(meta, dict):
        raise FileNotFoundError(token)
    target = confined_path(config.COURSES_DIR, config.COURSES_DIR / meta["path"])
    course = Course(meta["course"]) if meta.get("course") else None
    if course and not course.exists():
        raise FileNotFoundError(meta["course"])
    if target.exists():
        raise FileExistsError(meta["path"])
    if (folder / "item").exists():
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.move(folder / "item", target)
    if course and meta.get("entry"):
        manifest = course.manifest()
        manifest[f"{meta['kind']}s"].append(meta["entry"])
        course.save_manifest(manifest)
    shutil.rmtree(folder, ignore_errors=True)
    return meta
