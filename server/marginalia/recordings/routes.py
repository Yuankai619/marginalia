"""Local recording and voiceprint API. Clients upload media, never embeddings."""

from __future__ import annotations

import asyncio
from contextlib import contextmanager
from typing import Annotated, Literal

from fastapi import APIRouter, Header, HTTPException, Path, Request, Response
from pydantic import BaseModel, ConfigDict, Field, StringConstraints

from .. import activity
from ..store import path_lock
from . import analyze, library, publish, store

Name = Annotated[
    str, StringConstraints(strip_whitespace=True, min_length=1, max_length=120)
]


class Body(BaseModel):
    model_config = ConfigDict(extra="forbid")


class Edit(Body):
    title: Name | None = None
    course: str | None = None


class Create(Edit):
    kind: Literal["audio", "video"]
    format: Literal["webm", "mp4", "wav"]


class Finish(Body):
    chunks: int = Field(gt=0, strict=True)


class Correction(Body):
    name: Name | None = None
    role: str | None = Field(None, max_length=40)
    enroll: bool = False
    add_to: Name | None = Field(None, alias="addTo")


class ConfirmSuggestion(Body):
    confirm: Name = Field(alias="confirmSuggestion")
    enroll: Literal[True]


class DismissSuggestion(Body):
    dismiss: Name = Field(alias="dismissSuggestion")


class UndoConfirmation(Body):
    undo: Name = Field(alias="undoConfirmation")


class Rename(Body):
    name: Name


class Merge(Body):
    source: Name


def router(jobs) -> APIRouter:
    api = APIRouter(prefix="/api")
    finish_lock = asyncio.Lock()

    def current(rid: str):
        return store.state(store.load(rid), jobs)

    @contextmanager
    def changing(rid: str):
        lock = path_lock(store.folder(rid))
        if not lock.acquire(blocking=False):
            raise HTTPException(409, "錄製正在更新，請稍後再試")
        try:
            yield
        finally:
            lock.release()

    def ready(rid: str):
        record = current(rid)
        if record["state"] != "ready":
            raise HTTPException(409, "錄製尚未處理完成")
        return record

    @api.post("/recordings")
    def create(body: Create, x_recording_writer: Annotated[str, Header()]):
        with activity.hold(body.course or ".recordings", activity.RECORD), store.lock:
            return store.describe(
                store.create(
                    body.course,
                    body.title,
                    body.kind,
                    body.format,
                    x_recording_writer,
                )
            )

    @api.get("/recordings")
    def recordings(response: Response, course: str | None = None):
        records = []
        damaged = 0
        for path in store.private().glob("*/session.json"):
            if store.ID.fullmatch(path.parent.name):
                try:
                    record = store.describe(current(path.parent.name))
                except (HTTPException, OSError):
                    if path.exists():
                        damaged += 1
                    continue
                if course is None or course == record["course"]:
                    records.append(record)
        response.headers["X-Damaged-Recordings"] = str(damaged)
        return sorted(records, key=lambda r: r["createdAt"], reverse=True)

    @api.get("/recordings/{rid}")
    def get(rid: str):
        return store.describe(current(rid))

    @api.put("/recordings/{rid}/chunks/{index}")
    async def put(rid: str, index: Annotated[int, Path(ge=0)], request: Request):
        # Small JSON bodies may use the disk reserve (disk.py); a recording must not pass as one.
        kind = request.headers.get("Content-Type", "").split(";")[0].strip().lower()
        if kind == "application/json":
            raise HTTPException(415, "錄製分段必須以二進位格式傳送")
        data = bytearray()
        async for part in request.stream():
            if len(data) + len(part) > store.MAX_CHUNK:
                raise HTTPException(413, "每段不能超過 16 MiB")
            data.extend(part)
        if not data:
            raise HTTPException(422, "錄製分段不能是空的")
        try:
            # Not under its course's name: deleting that course has its own check for recordings.
            with activity.hold(".recordings", activity.RECORD):
                return await asyncio.to_thread(
                    store.append,
                    rid,
                    index,
                    data,
                    request.headers.get("X-Recording-Writer"),
                )
        except OSError as exc:
            raise HTTPException(507, "分段寫入失敗，請檢查磁碟空間") from exc

    @api.delete("/recordings/{rid}", status_code=204)
    async def discard(
        rid: str, request: Request, force: bool = False, pending: bool = False
    ):
        async with finish_lock:
            with changing(rid), store.lock:
                record = current(rid)
                if record["state"] == "processing" or (
                    pending and record["state"] != "recording"
                ):
                    raise HTTPException(409, "錄製已開始處理，無法捨棄")
                store.check_writer(
                    record, request.headers.get("X-Recording-Writer"), force
                )
                with publish.editing(record, jobs, deleting=True):
                    publish.delete(record)
        return Response(status_code=204)

    @api.post("/recordings/{rid}/finish")
    async def finish(rid: str, body: Finish, request: Request, force: bool = False):
        async with finish_lock:
            with store.lock:
                record = current(rid)
                store.check_writer(
                    record, request.headers.get("X-Recording-Writer"), force
                )
                if record["nextChunk"] != body.chunks:
                    raise HTTPException(409, "分段數量不符，請先完成上傳")
                if record["state"] in ("processing", "ready"):
                    return record
            # From here to the queued job, which keeps the course from being deleted by itself.
            with activity.hold(record["course"]):
                with store.lock:
                    course = store.course(record["course"])
                    record.update(state="processing", job=None)
                    store.save(record)
                job = await jobs.create(course, "recording", recording=rid)
                store.update(record, job=job["id"])
            return record

    @api.patch("/recordings/{rid}")
    async def edit(rid: str, body: Edit):
        with changing(rid), store.lock:
            record = ready(rid)
            with publish.editing(record, jobs, body.course):
                return publish.edit(record, body.title, body.course)

    @api.get("/recordings/{rid}/result")
    def result(rid: str):
        ready(rid)
        with library.lock:
            return analyze.public(analyze.result(rid))

    @api.patch("/recordings/{rid}/speakers/{sid}")
    def correct(
        rid: str,
        sid: str,
        body: Correction | ConfirmSuggestion | DismissSuggestion | UndoConfirmation,
    ):
        with changing(rid):
            return analyze.correct(ready(rid), sid, **body.model_dump())

    @api.get("/voiceprints")
    def voiceprints():
        return [library.public(e) for e in library.read().values()]

    @api.get("/voiceprints/{pid}/samples")
    def samples(pid: str):
        return library.samples(pid)

    @api.delete("/voiceprints/{pid}/samples/{sample}", status_code=204)
    def remove_sample(pid: str, sample: str):
        library.remove_sample(pid, sample)
        return Response(status_code=204)

    @api.patch("/voiceprints/{pid}")
    def rename(pid: str, body: Rename):
        return library.update(pid, name=body.name)

    @api.post("/voiceprints/{pid}/merge")
    def merge(pid: str, body: Merge):
        return library.update(pid, source=body.source)

    @api.delete("/voiceprints/{pid}", status_code=204)
    def delete(pid: str):
        library.delete(pid)
        return Response(status_code=204)

    return api
