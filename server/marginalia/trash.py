"""Deleting from the UI moves things to `courses/.trash/<token>/`, so a wrong click can be undone for KEEP_DAYS.

Everything that belongs to the deleted thing goes along (a deck takes its notes, note images, slides, reviews and
alignment ranges, a video its recording session under `.recordings/`), so nothing of it can turn up under a new file with the same name, and purging frees all of it.

A move is a list of renames, written to `journal.json` first and undone in reverse if any of them fails. New versions
of manifest.json and alignment.json are written into the token folder beforehand and renamed into place, so once the
renames start no disk space is needed. `meta.json` is renamed into place last: an entry without it does not exist.
"""

from __future__ import annotations

import logging
import re
import shutil
import threading
import uuid
from datetime import datetime, timedelta
from pathlib import Path

from . import config
from .store import (
    Course,
    confined_path,
    list_courses,
    move_output,
    read_json,
    unlink_output,
    validate_id,
    write_json,
)

KEEP_DAYS = 30
KINDS = {"course", "deck", "video", "exam", "upload"}
_TOKEN = re.compile(r"[0-9a-f]{32}")
_lock = threading.RLock()
log = logging.getLogger(__name__)
Moves = list[tuple[Path, Path]]


class RestoreError(RuntimeError):
    """Why something can't go back right now; the message is written for the user."""


def _root() -> Path:
    return confined_path(config.COURSES_DIR, config.COURSES_DIR / ".trash")


def _entry(token: str) -> Path:
    if not isinstance(token, str) or not _TOKEN.fullmatch(token):
        raise ValueError("bad trash token")
    return confined_path(_root(), _root() / token)


def _folders() -> list[Path]:
    root = _root()
    return [p for p in root.iterdir() if _TOKEN.fullmatch(p.name) and p.is_dir() and not p.is_symlink()] if root.is_dir() else []


# moving
def _undo(moves: Moves) -> None:
    for source, target in reversed(moves):
        if target.exists() and not source.exists():
            move_output(target, source)


def _run(folder: Path, moves: Moves) -> None:
    base = config.COURSES_DIR.resolve()
    journal = folder / "journal.json"
    write_json(journal, [[str(p.relative_to(base)) for p in move] for move in moves])
    try:
        for source, target in moves:
            move_output(source, target)
        unlink_output(journal)
    except BaseException:
        _undo(moves)
        unlink_output(journal)
        raise


def _journal(folder: Path) -> Moves:
    base, trash = config.COURSES_DIR.resolve(), _root()
    moves = []
    for source, target in read_json(folder / "journal.json", []):
        pair = confined_path(base, base / source), confined_path(base, base / target)
        # Every rename has the token folder on at least one side and nothing else of the trash on the other.
        if not any(p.is_relative_to(folder) for p in pair) or any(
            p.is_relative_to(trash) and not p.is_relative_to(folder) for p in pair
        ):
            raise ValueError(f"unexpected path in {folder.name}/journal.json")
        moves.append(pair)
    return moves


def recover() -> None:
    """Undo moves cut short by a crash and drop leftovers that never became an entry."""
    with _lock:
        for folder in _folders():
            try:
                if (folder / "journal.json").exists():
                    _undo(_journal(folder))
                    unlink_output(folder / "journal.json")
                if not (folder / "meta.json").exists():
                    shutil.rmtree(folder)
            except (OSError, ValueError, TypeError) as exc:
                log.error("trash entry %s needs a look: %s", folder.name, exc)


def purge() -> None:
    limit = datetime.now().astimezone() - timedelta(days=KEEP_DAYS)
    with _lock:
        for entry in entries():
            if datetime.fromisoformat(entry["deletedAt"]) < limit:
                try:
                    shutil.rmtree(_entry(entry["token"]))
                except OSError as exc:  # stays listed, and is tried again next time
                    log.error("cannot remove expired trash entry %s: %s", entry["token"], exc)


# entries
def _meta(folder: Path) -> dict | None:
    """The entry's record, or None when it can't be trusted to say what this is and where it belongs."""
    try:
        meta = read_json(folder / "meta.json")
        if (
            isinstance(meta, dict) and meta.get("token") == folder.name and meta.get("kind") in KINDS
            and isinstance(meta.get("title"), str) and datetime.fromisoformat(meta["deletedAt"]).tzinfo
        ):
            _slots(meta)
            return meta
    except (KeyError, TypeError, ValueError, OSError):
        pass
    return None


def entries() -> list[dict]:
    """What can still be restored, newest first."""
    found = [m for m in map(_meta, _folders()) if m]
    return sorted(found, key=lambda m: m["deletedAt"], reverse=True)


def damaged() -> list[str]:
    """Tokens of entries whose record is unreadable: left alone, but the user should know they are there."""
    return [f.name for f in _folders() if (f / "meta.json").exists() and not _meta(f)]


def reserved(course: Course, kind: str, exam: str | None = None) -> set[str]:
    """Ids (upload names for `upload`) that entries of this course would need back."""
    uid = course.info().get("uid")
    return {m["id"] for m in entries() if m["kind"] == kind and m.get("courseUid") == uid and m.get("exam") == exam}


def retired(manifest: dict, kind: str) -> set[str]:
    """Ids of removed material. Kept per kind: what was made from a deleted deck may not be public (export.Allowed),
    while a deleted recording says nothing about that."""
    ids = manifest.get("retired") or {}
    return set(ids) if isinstance(ids, list) else set(ids.get(kind, []))  # a list: written before kinds were kept


def reserved_sources(course: Course) -> set[str]:
    uid = course.info().get("uid")
    return {m["entry"]["source"] for m in entries() if m.get("entry") and m.get("courseUid") == uid}


def reserved_courses() -> set[str]:
    return {m["course"] for m in entries() if m["kind"] == "course"}


def _recording(rid: str) -> Path:
    if not _TOKEN.fullmatch(rid):
        raise ValueError("bad recording id")
    root = config.COURSES_DIR / ".recordings"
    return confined_path(root, root / rid)


def _slots(meta: dict) -> dict[str, Path]:
    """Where each part of an entry belongs, derived from what it is; a path in the record itself is never followed."""
    kind, course = meta["kind"], Course(meta["course"])
    recordings = {f"recording-{r}": _recording(r) for r in meta.get("recordings") or []}
    if kind == "course":
        return {"course": course.dir, **recordings}
    item = meta["id"]
    if kind in {"deck", "video"}:
        if meta["entry"]["id"] != item:
            raise ValueError("entry does not match its id")
        source = {"source": course.source_path(meta["entry"]["source"])}
        if kind == "video":
            return {**source, "generated": course.video_dir(item), **recordings}
        return {
            **source, "generated": course.deck_dir(item), "notes": course.path(config.NOTES, validate_id(item)),
            "reviews": course.path(config.GENERATED, "reviews", item),
        }  # fmt: skip
    from .exam.store import Exam

    return {"exam": Exam(course, item).dir} if kind == "exam" else {"upload": Exam(course, meta["exam"]).upload_path(item)}


# delete and restore
def _staged(folder: Path, course: Course, name: str, data: dict) -> Moves:
    """Moves that swap in a new version of a file in generated/, written now while failing is still harmless."""
    stamp = uuid.uuid4().hex[:8]  # a deletion's old copy may still be here when the entry is restored
    live, fresh = course.path(config.GENERATED, name), folder / f"new-{stamp}-{name}"
    write_json(fresh, data)
    return [*([(live, folder / f"old-{stamp}-{name}")] if live.exists() else []), (fresh, live)]


def _raw_alignment(course: Course) -> dict | None:
    data = read_json(course.path(config.GENERATED, "alignment.json"))
    return data if isinstance(data, dict) else None


def discard(course: Course, kind: str, title: str, item: str | None = None, *, entry: dict | None = None,
            exam: str | None = None) -> str:  # fmt: skip
    """Move something of `course` (or the course itself) to the trash and return the token that restores it."""
    from .recordings import sync

    recordings = sync.owned(course, item) if kind in {"course", "video"} else []
    with _lock, course.locked(), sync.held(recordings):
        recover()
        purge()
        token = uuid.uuid4().hex
        folder = _entry(token)
        meta = {
            "token": token, "kind": kind, "title": title, "id": item or course.id, "course": course.id,
            "courseUid": course.uid(), "courseTitle": course.info()["title"], "entry": entry, "exam": exam,
            "recordings": recordings,
            "deletedAt": datetime.now().astimezone().isoformat(timespec="seconds"),
        }  # fmt: skip
        if exam is not None:
            from .exam.store import Exam

            meta.update(examUid=Exam(course, exam).uid(), examTitle=Exam(course, exam).info()["title"])
        try:
            moves: Moves = [(path, folder / slot) for slot, path in _slots(meta).items() if path.exists()]
            if kind in {"deck", "video"}:
                manifest = course.manifest()
                manifest[f"{kind}s"] = [e for e in manifest[f"{kind}s"] if e["id"] != item]
                manifest["retired"] = {
                    **{k: sorted(retired(manifest, k)) for k in ("deck", "video")},
                    kind: sorted(retired(manifest, kind) | {item}),
                }
                moves += _staged(folder, course, "manifest.json", manifest)
                if alignment := _raw_alignment(course):
                    segments = alignment.get("segments", [])
                    meta["alignment"] = {"segments": [s for s in segments if s.get(kind) == item]}
                    if kind == "video" and item in (alignment.get("videos") or {}):
                        meta["alignment"]["video"] = alignment["videos"].pop(item)
                    alignment["segments"] = [s for s in segments if s.get(kind) != item]
                    moves += _staged(folder, course, "alignment.json", alignment)
            write_json(folder / "new-meta.json", meta)
            _run(folder, [*moves, (folder / "new-meta.json", folder / "meta.json")])
        except BaseException:
            if not (folder / "journal.json").exists():  # otherwise the undo itself failed: recover() still needs it
                shutil.rmtree(folder, ignore_errors=True)
            raise
        return token


def _parent(meta: dict) -> Course:
    """The very course (and exam) an entry was deleted from, not another one that has its name now."""
    course = Course(meta["course"])
    if not course.exists() or course.info().get("uid") != meta["courseUid"]:
        deleted = any(m["kind"] == "course" and m["courseUid"] == meta["courseUid"] for m in entries())
        name = meta["courseTitle"]
        raise RestoreError(f"請先復原課程「{name}」" if deleted else f"原本的課程「{name}」已經不在，無法復原")
    if meta["kind"] == "upload":
        from .exam.store import Exam

        exam = Exam(course, meta["exam"])
        if not exam.exists() or exam.info().get("uid") != meta["examUid"]:
            deleted = any(m["kind"] == "exam" and m["id"] == meta["exam"] and m["courseUid"] == meta["courseUid"] for m in entries())
            name = meta["examTitle"]
            raise RestoreError(f"請先復原考試「{name}」" if deleted else f"原本的考試「{name}」已經不在，無法復原")
    return course


def _merged(alignment: dict, saved: dict, video: str | None) -> dict:
    """Put an entry's ranges back, except automatic ones where a newer alignment already says something else."""
    segments = alignment.setdefault("segments", [])

    def overlaps(a: dict, b: dict) -> bool:
        return a["video"] == b["video"] and a["start"] < b["end"] and b["start"] < a["end"]

    for segment in saved.get("segments", []):
        if segment.get("manual"):
            segments[:] = [s for s in segments if s.get("manual") or not overlaps(s, segment)]
        if not any(overlaps(s, segment) for s in segments):
            segments.append(segment)
    if video and "video" in saved:
        alignment.setdefault("videos", {})[video] = saved["video"]
    segments.sort(key=lambda s: (s["video"], s["start"]))
    return alignment


def restore(token: str) -> dict:
    """Put an entry back where it was. LookupError: no such entry; RestoreError: not possible right now."""
    with _lock:
        recover()
        folder = _entry(token)
        meta = _meta(folder)
        if not meta:
            raise LookupError(token)
        kind, item = meta["kind"], meta["id"]
        course = Course(meta["course"]) if kind == "course" else _parent(meta)
        with course.locked():
            moves: Moves = [(folder / slot, path) for slot, path in _slots(meta).items() if (folder / slot).exists()]
            taken = any(path.exists() for path in _slots(meta).values())
            if kind in {"deck", "video"}:
                manifest = course.manifest()
                taken = taken or any(e["id"] == item for e in manifest["decks"] + manifest["videos"])
            if taken:
                raise RestoreError("原本的位置已經有同名的項目，請先把它改名或刪除再復原")
            if kind == "course":
                _distinct_title(folder / "course" / "course.json", meta["title"])
            elif kind in {"deck", "video"}:
                from .ingest import in_order

                manifest[f"{kind}s"].append(meta["entry"])
                manifest["retired"] = {
                    **{k: sorted(retired(manifest, k)) for k in ("deck", "video")},
                    kind: sorted(retired(manifest, kind) - {item}),
                }
                moves += _staged(folder, course, "manifest.json", in_order(manifest))
                if meta.get("alignment"):
                    merged = _merged(_raw_alignment(course) or {}, meta["alignment"], item if kind == "video" else None)
                    moves += _staged(folder, course, "alignment.json", merged)
            _run(folder, [*moves, (folder / "meta.json", folder / "restored.json")])
        shutil.rmtree(folder, ignore_errors=True)  # recover() finishes the job if this can't
        return meta


def _distinct_title(path: Path, title: str) -> None:
    """Two courses with one name are easy to mix up, so the one coming back says where it came from."""
    if title in {course.info()["title"] for course in list_courses()}:
        write_json(path, {**(read_json(path, {}) or {}), "title": f"{title}（復原）"})
