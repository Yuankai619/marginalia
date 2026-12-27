"""Private capture spool shared by local clients. One server, one writer per session."""

from __future__ import annotations

import json
import os
import re
import shutil
from datetime import datetime
from pathlib import Path
from threading import RLock
from uuid import uuid4

from fastapi import HTTPException

from .. import config
from ..course_access import check_course
from ..store import Course, atomic_output, read_json

MAX_CHUNK = 16 * 1024**2
ID = re.compile("[a-f0-9]{32}")
lock = RLock()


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
    fd = os.open(path, os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def persist(path: Path, data: dict) -> None:
    durable(path, json.dumps(data, ensure_ascii=False, allow_nan=False).encode())


def save(record: dict) -> None:
    persist(folder(record["id"]) / "session.json", record)


def load(rid: str) -> dict:
    folder(rid)
    record = read_json(private(rid, "session.json"))
    if not record or record.get("id") != rid:
        raise HTTPException(404, "找不到錄製紀錄")
    return record


def state(record: dict, jobs) -> dict:
    if record["state"] == "processing":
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


def create(cid: str | None, title: str | None, kind: str, fmt: str) -> dict:
    if kind == "video" and fmt == "wav":
        raise HTTPException(422, "WAV 只能錄製音訊")
    if cid is not None:
        course(cid)
    rid = uuid4().hex
    title = title or datetime.now().strftime("錄製 %Y-%m-%d %H:%M")
    private().mkdir(parents=True, exist_ok=True, mode=0o700)
    folder(rid).mkdir(mode=0o700)
    if cid is None:
        target = Course(f"class-{rid}")
        target.materials.mkdir(parents=True)
        target.save_info({"title": title})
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


def append(rid: str, index: int, data: bytes) -> dict:
    with lock:
        record = load(rid)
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


def discard(rid: str) -> None:
    with lock:
        if load(rid)["state"] != "recording":
            raise HTTPException(409, "只能捨棄未完成的錄製")
        shutil.rmtree(folder(rid))
