"""Keeps a recording's session (.recordings/<r>/) with the course material made from it when that is managed as part
of the course: renamed, deleted, restored. The voiceprint library is separate and never follows a course."""

from __future__ import annotations

import re
from collections.abc import Iterator
from contextlib import ExitStack, contextmanager

from fastapi import HTTPException

from ..activity import Busy
from ..store import Course, path_lock
from . import store

VIDEO = re.compile(r"rec-([a-f0-9]{32})")


def _sessions(course_id: str) -> list[dict]:
    found = []
    for path in store.private().glob("*/session.json"):
        try:
            record = store.load(path.parent.name)
        except (HTTPException, OSError):
            continue  # damaged: listed as such on the recordings page
        if record["course"] == course_id:
            found.append(record)
    return found


def owned(course: Course, video: str | None = None) -> list[str]:
    """Ids of the sessions that belong to this course, or to one video of it. A copied course folder owns none."""
    return [r["id"] for r in _sessions(course.id) if video is None or r["video"] == video]


@contextmanager
def held(ids: list[str]) -> Iterator[None]:
    """Nobody is editing these sessions or adding to them meanwhile."""
    with ExitStack() as stack:
        for rid in sorted(ids):
            lock = path_lock(store.folder(rid))
            if not lock.acquire(blocking=False):
                raise Busy("錄製正在更新，請稍後再試")
            stack.callback(lock.release)
        stack.enter_context(store.lock)
        if any(r["state"] == "recording" and store.active(r["id"]) for r in map(store.load, ids)):
            raise Busy("這門課正在錄製，請先停止錄製")
        yield


def rename(course: Course, video: str, title: str) -> None:
    for rid in owned(course, video):
        with held([rid]):
            store.save({**store.load(rid), "title": title})
