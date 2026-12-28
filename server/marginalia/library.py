"""Managing what is in a course from the UI: rename, delete and undo for courses, decks, videos and exams."""

from __future__ import annotations

from collections.abc import Callable, Iterator
from contextlib import contextmanager
from typing import Literal

from fastapi import APIRouter, HTTPException, Request
from pydantic import BaseModel, Field

from . import site_export, trash
from .activity import CHAT, GRADE, exclusive
from .exam.store import Exam
from .recordings import sync
from .store import Course, validate_id

Kind = Literal["deck", "video"]
ACTIVE = {"queued", "running"}


class Rename(BaseModel):
    title: str = Field(min_length=1, max_length=200)


def router(course_of: Callable[[str], Course]) -> APIRouter:
    api = APIRouter(prefix="/api")

    @contextmanager
    def quiet(request: Request, course_id: str, allow: tuple[str, ...] = ()) -> Iterator[None]:
        """Nobody else is writing: a job, upload or reply that lost its files halfway would lose the user's work."""
        with exclusive(course_id, allow):
            if any(job["state"] in ACTIVE for job in request.app.state.jobs.all(course_id)):
                raise HTTPException(409, "這門課還有工作在進行，請先取消或等它完成")
            yield

    def entry_of(course: Course, kind: Kind, item: str) -> tuple[dict, dict]:
        manifest = course.manifest()
        entry = next((e for e in manifest[f"{kind}s"] if e["id"] == item), None)
        if entry is None:
            raise HTTPException(404, "找不到教材")
        return manifest, entry

    def rename(kind: Kind, course_id: str, item: str, body: Rename):
        course = course_of(course_id)
        with course.locked():
            manifest, entry = entry_of(course, kind, item)
            if not body.title.strip():
                raise HTTPException(422, "名稱不能是空的")
            entry["title"] = body.title.strip()
            course.save_manifest(manifest)
            if kind == "video":
                sync.rename(course, item, entry["title"])
        return entry

    def delete_material(kind: Kind, request: Request, course_id: str, item: str):
        course = course_of(course_id)
        with quiet(request, course.id, (CHAT, GRADE)), course.locked():
            _, entry = entry_of(course, kind, item)
            token = trash.discard(course, kind, entry["title"], item, entry=entry)
            site_export.latest(course)  # drops a finished export that still contains it
            return {"trash": token}

    # Spelled out per kind: a {kind} path parameter would also swallow /alignment/segments and /exams/{exam}.
    @api.put("/courses/{course_id}/decks/{item}")
    def rename_deck(course_id: str, item: str, body: Rename):
        return rename("deck", course_id, item, body)

    @api.put("/courses/{course_id}/videos/{item}")
    def rename_video(course_id: str, item: str, body: Rename):
        return rename("video", course_id, item, body)

    @api.delete("/courses/{course_id}/decks/{item}")
    def delete_deck(request: Request, course_id: str, item: str):
        return delete_material("deck", request, course_id, item)

    @api.delete("/courses/{course_id}/videos/{item}")
    def delete_video(request: Request, course_id: str, item: str):
        return delete_material("video", request, course_id, item)

    @api.delete("/courses/{course_id}/exams/{exam_id}")
    def delete_exam(request: Request, course_id: str, exam_id: str):
        course = course_of(course_id)
        try:
            exam = Exam(course, validate_id(exam_id))
        except ValueError as exc:
            raise HTTPException(404, "找不到考試") from exc
        with quiet(request, course.id, (CHAT,)):
            if not exam.exists():
                raise HTTPException(404, "找不到考試")
            token = trash.discard(course, "exam", exam.info()["title"], exam.id)
            site_export.latest(course)
            return {"trash": token}

    @api.delete("/courses/{course_id}")
    def delete_course(request: Request, course_id: str):
        course = course_of(course_id)
        with quiet(request, course.id):
            token = trash.discard(course, "course", course.info()["title"])
            for job in request.app.state.jobs.all(course.id):
                request.app.state.jobs.jobs.pop(job["id"], None)
        return {"trash": token}

    @api.get("/trash")
    def deleted():
        listed = [{k: m.get(k) for k in ("token", "kind", "title", "course", "courseTitle", "deletedAt")} for m in trash.entries()]
        return [*listed, *({"token": token, "damaged": True} for token in trash.damaged())]

    @api.post("/trash/{token}/restore")
    def restore(request: Request, token: str):
        meta = next((m for m in trash.entries() if m["token"] == token), None)
        if meta is None:
            raise HTTPException(404, "找不到要復原的項目")
        with quiet(request, meta["course"], () if meta["kind"] == "course" else (CHAT, GRADE)):
            try:
                trash.restore(token)
            except trash.RestoreError as exc:
                raise HTTPException(409, str(exc)) from exc
            except (LookupError, ValueError) as exc:
                raise HTTPException(404, "找不到要復原的項目") from exc
            if meta["kind"] == "course":
                request.app.state.jobs.load(Course(meta["course"]))
        return {k: meta.get(k) for k in ("kind", "title", "course")}

    return api
