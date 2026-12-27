"""Local recording and voiceprint API. Clients upload media, never embeddings."""

from __future__ import annotations

import asyncio
from typing import Annotated, Literal

from fastapi import APIRouter, HTTPException, Path, Request, Response
from pydantic import BaseModel, ConfigDict, Field, StringConstraints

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


class Rename(Body):
    name: Name


class Merge(Body):
    source: Name


def router(jobs) -> APIRouter:
    api = APIRouter(prefix="/api")
    finish_lock = asyncio.Lock()

    def current(rid: str):
        return store.state(store.load(rid), jobs)

    def ready(rid: str):
        record = current(rid)
        if record["state"] != "ready":
            raise HTTPException(409, "錄製尚未處理完成")
        return record

    @api.post("/recordings")
    def create(body: Create):
        return store.create(body.course, body.title, body.kind, body.format)

    @api.get("/recordings")
    def recordings(course: str | None = None):
        records = []
        for path in store.private().glob("*/session.json"):
            if store.ID.fullmatch(path.parent.name):
                record = current(path.parent.name)
                if course is None or course == record["course"]:
                    records.append(record)
        return sorted(records, key=lambda r: r["createdAt"], reverse=True)

    @api.get("/recordings/{rid}")
    def get(rid: str):
        return current(rid)

    @api.put("/recordings/{rid}/chunks/{index}")
    async def put(rid: str, index: Annotated[int, Path(ge=0)], request: Request):
        data = bytearray()
        async for part in request.stream():
            if len(data) + len(part) > store.MAX_CHUNK:
                raise HTTPException(413, "每段不能超過 16 MiB")
            data.extend(part)
        if not data:
            raise HTTPException(422, "錄製分段不能是空的")
        try:
            return await asyncio.to_thread(store.append, rid, index, data)
        except OSError as exc:
            raise HTTPException(507, "分段寫入失敗，請檢查磁碟空間") from exc

    @api.delete("/recordings/{rid}", status_code=204)
    def discard(rid: str):
        store.discard(rid)
        return Response(status_code=204)

    @api.post("/recordings/{rid}/finish")
    async def finish(rid: str, body: Finish):
        async with finish_lock:
            with store.lock:
                record = current(rid)
                if record["nextChunk"] != body.chunks:
                    raise HTTPException(409, "分段數量不符，請先完成上傳")
                if record["state"] in ("processing", "ready"):
                    return record
                course = store.course(record["course"])
                record.update(state="processing", job=None)
                store.save(record)
            job = await jobs.create(course, "recording", recording=rid)
            record["job"] = job["id"]
            store.save(record)
            return record

    @api.patch("/recordings/{rid}")
    async def edit(rid: str, body: Edit):
        async with jobs.cpu:
            with store.lock:
                return publish.edit(ready(rid), body.title, body.course)

    @api.get("/recordings/{rid}/result")
    def result(rid: str):
        ready(rid)
        return analyze.public(analyze.result(rid))

    @api.patch("/recordings/{rid}/speakers/{sid}")
    def correct(rid: str, sid: str, body: Correction):
        return analyze.correct(ready(rid), sid, body.name, body.role, body.enroll)

    @api.get("/voiceprints")
    def voiceprints():
        return [library.public(e) for e in library.read().values()]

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
