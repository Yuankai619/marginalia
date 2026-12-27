"""Who is writing to a course right now, so deleting it (or something in it) never pulls files out from under them.

Everything that writes into a course while the server runs holds it: the middleware in api.py covers every
POST/PUT below `/api/courses/{c}/`, chat holds it for the whole reply. Anything new that writes from elsewhere (a
recorder keeping its files outside the course, say) should wrap its work in `hold` too. Background jobs are not
listed here; library.py asks the job runner.
"""

from __future__ import annotations

import threading
import time
from collections import Counter
from collections.abc import Collection, Iterator
from contextlib import contextmanager

SAVE, UPLOAD, GRADE, CHAT = "儲存", "上傳檔案", "批改作答", "回答問題"
PATIENCE = 2.0  # seconds a deletion waits for short writes (an autosave) before giving up

_changed = threading.Condition()
_writers: dict[str, Counter[str]] = {}
_closed: set[str] = set()


class Busy(RuntimeError):
    """The course is in use; the message is written for the user."""


@contextmanager
def hold(course_id: str, what: str = SAVE) -> Iterator[None]:
    with _changed:
        if course_id in _closed:
            raise Busy("這門課正在刪除或復原，請稍後再試")
        _writers.setdefault(course_id, Counter())[what] += 1
    try:
        yield
    finally:
        with _changed:
            writers = _writers[course_id]
            writers[what] -= 1
            if not +writers:
                del _writers[course_id]
            _changed.notify_all()


@contextmanager
def exclusive(course_id: str, allow: Collection[str] = ()) -> Iterator[None]:
    """Keep new writers out and wait briefly for the current ones. `allow`: kinds of work this does not disturb."""

    def blocking() -> list[str]:
        return [what for what, count in _writers.get(course_id, {}).items() if count and what not in allow]

    with _changed:
        if course_id in _closed:
            raise Busy("這門課正在刪除或復原，請稍後再試")
        _closed.add(course_id)
        limit = time.monotonic() + PATIENCE
        while (busy := blocking()) and (left := limit - time.monotonic()) > 0:
            _changed.wait(left)
        if busy:
            _closed.discard(course_id)
            raise Busy(f"這門課正在{busy[0]}，請等它完成再試")
    try:
        yield
    finally:
        with _changed:
            _closed.discard(course_id)
