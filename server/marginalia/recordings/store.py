"""Private capture spool shared by local clients. One server, one writer per session."""

from __future__ import annotations

import hashlib
import json
import os
import re
import time
from datetime import datetime
from pathlib import Path
from threading import RLock
from typing import Literal
from uuid import uuid4

from fastapi import HTTPException
from pydantic import BaseModel, ConfigDict, ValidationError

from .. import config, trash
from ..course_access import check_course
from ..store import Course, atomic_output, read_file, read_json

MAX_CHUNK = 16 * 1024**2
ID = re.compile("[a-f0-9]{32}")
lock = RLock()
ACTIVE_SECONDS = 90
STARTUP_SECONDS = 15


class Session(BaseModel):
    model_config = ConfigDict(strict=True)
    id: str
    title: str
    course: str
    kind: Literal["audio", "video"]
    format: Literal["webm", "mp4", "wav"]
    createdAt: str
    nextChunk: int
    bytes: int
    job: str | None
    video: str | None
    mediaUrl: str | None
    state: Literal["recording", "processing", "ready", "failed"]


def now() -> str:
    return datetime.now().astimezone().isoformat(timespec="seconds")


def private(*parts: str) -> Path:
    root = config.COURSES_DIR.resolve()
    path = root.joinpath(".recordings", *parts)
    if path.resolve() != path or not path.is_relative_to(root / ".recordings"):
        raise HTTPException(409, "錄製資料路徑不正確")
    return path


def folder(rid: str) -> Path:
    if not ID.fullmatch(rid):
        raise HTTPException(404, "找不到錄製紀錄")
    return private(rid)


def durable(path: Path, data: bytes) -> None:
    with atomic_output(path) as f:
        f.write(data)
        f.flush()
        os.fsync(f.fileno())
    sync_dir(path.parent)


def sync_dir(path: Path) -> None:
    if os.name != "posix":  # Windows cannot open a directory, and NTFS journals its entries
        return
    fd = os.open(path, os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def persist(path: Path, data: dict) -> None:
    durable(path, json.dumps(data, ensure_ascii=False, allow_nan=False).encode())


def save(record: dict) -> None:
    persist(folder(record["id"]) / "session.json", record)


def update(record: dict, **changes) -> None:
    """Save only these changes, for a caller whose copy may be old: the title can be edited while a job runs."""
    with lock:
        record.update({**load(record["id"]), **changes})
        save(record)


def load(rid: str) -> dict:
    folder(rid)
    try:
        record = Session.model_validate_json(
            read_file(private(rid, "session.json"))
        ).model_dump()
    except FileNotFoundError:
        raise HTTPException(404, "找不到錄製紀錄") from None
    except ValidationError:
        raise HTTPException(404, "錄製紀錄損壞") from None
    if record["id"] != rid or record["video"] not in (None, f"rec-{rid}"):
        raise HTTPException(404, "找不到錄製紀錄")
    return record


def active(record: dict) -> bool:
    # Before the second chunk a crash can leave a nearly empty session.
    lease = STARTUP_SECONDS if record["nextChunk"] < 2 else ACTIVE_SECONDS
    try:
        modified = private(record["id"], "session.json").stat().st_mtime
    except FileNotFoundError:
        raise HTTPException(404, "找不到錄製紀錄") from None
    return time.time() - modified < lease


def unfinished() -> str | None:
    """Says so while any recording is neither finished nor discarded, also when nothing has come in for long: the device
    may be offline and send the rest at any moment."""
    for path in private().glob("*/session.json"):
        try:
            record = load(path.parent.name)
            if record["state"] == "recording":
                return "還有錄製沒有結束"
        except (HTTPException, OSError):  # damaged or just discarded: nobody is writing to it
            continue
    return None


def original(record: dict) -> dict | None:
    rid = record["id"]
    cid = f"class-{rid}"
    # A deleted course that can still be restored keeps its id.
    if record["course"] != cid and not Course(cid).exists() and cid not in trash.reserved_courses():
        marker = read_json(private(rid, "auto.json"))
        if marker and marker.get("course") == cid:
            return marker
    return None


def describe(record: dict) -> dict:
    if record["state"] == "recording":
        rid = record["id"]
        return {
            **record,
            "active": active(record),
            "protected": private(rid, "writer.sha256").exists(),
        }
    if record["state"] == "ready" and (marker := original(record)):
        return {**record, "originalCourse": marker}
    return record


def check_writer(record: dict, writer: str | None, force: bool = False) -> None:
    if record["state"] != "recording":
        return
    rid = record["id"]
    digest = private(rid, "writer.sha256")
    if (
        writer
        and digest.exists()
        and hashlib.sha256(writer.encode()).digest() == digest.read_bytes()
    ):
        return
    if force and not active(record):
        return
    raise HTTPException(409, "另一台裝置正在錄製。請回到原本的裝置儲存。")


def state(record: dict, jobs) -> dict:
    if record["state"] == "ready":
        # The durable result can precede job completion. Until the runner
        # releases this recording, a move or delete would still return 409.
        job = jobs.get(record["job"])
        if job and job["state"] in ("queued", "running"):
            record["state"] = "processing"
    elif record["state"] == "processing":
        job = jobs.get(record["job"])
        if not job or job["state"] in ("failed", "cancelled"):
            record["state"] = "failed"
        elif job["state"] == "done":
            record["state"] = "ready"
    return record


def course(cid: str) -> Course:
    try:
        result = Course(cid)
        check_course(result)
        if result.exists():
            return result
    except ValueError:
        pass
    raise HTTPException(404, "找不到課程")


def create(
    cid: str | None, title: str | None, kind: str, fmt: str, writer: str | None = None
) -> dict:
    if writer is not None and not ID.fullmatch(writer):
        raise HTTPException(422, "錄製寫入者格式不正確")
    if kind == "video" and fmt == "wav":
        raise HTTPException(422, "WAV 只能錄製音訊")
    if cid is not None:
        course(cid)
    rid = uuid4().hex
    title = title or datetime.now().strftime("錄製 %Y-%m-%d %H:%M")
    private().mkdir(parents=True, exist_ok=True, mode=0o700)
    folder(rid).mkdir(mode=0o700)
    if writer:
        durable(private(rid, "writer.sha256"), hashlib.sha256(writer.encode()).digest())
    if cid is None:
        target = Course(f"class-{rid}")
        target.materials.mkdir(parents=True)
        target.save_info({"title": title, "uid": uuid4().hex})
        persist(private(rid, "auto.json"), {"course": target.id, "title": title})
        cid = target.id
    record = {
        "id": rid,
        "title": title,
        "course": cid,
        "kind": kind,
        "format": fmt,
        "createdAt": now(),
        "nextChunk": 0,
        "bytes": 0,
        "job": None,
        "video": None,
        "mediaUrl": None,
        "state": "recording",
    }
    save(record)
    sync_dir(private())
    sync_dir(config.COURSES_DIR.resolve())
    return record


def chunk(rid: str, index: int) -> Path:
    folder(rid)
    return private(rid, "chunks", str(index))


def append(rid: str, index: int, data: bytes, writer: str | None = None) -> dict:
    with lock:
        record = load(rid)
        if private(rid, "writer.sha256").exists():
            check_writer(record, writer)
        if record["state"] != "recording" or index > record["nextChunk"]:
            raise HTTPException(409, "錄製已結束或分段順序不正確")
        path = chunk(rid, index)
        if index < record["nextChunk"]:
            if path.read_bytes() != data:
                raise HTTPException(409, "已儲存的分段內容不同")
        else:
            durable(path, data)
            record["nextChunk"] += 1
            record["bytes"] += len(data)
            save(record)
        return {"nextChunk": record["nextChunk"], "bytes": record["bytes"]}
