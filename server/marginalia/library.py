"""Managing what is in a course from the UI: rename, delete and undo for courses, decks, videos and exams."""

from __future__ import annotations

from collections.abc import Callable
from typing import Literal

from fastapi import APIRouter, HTTPException, Request
from pydantic import BaseModel, Field

from . import trash
from .exam.store import Exam
from .store import Course, validate_id

Kind = Literal["decks", "videos"]
ACTIVE = {"queued", "running"}


class Rename(BaseModel):
    title: str = Field(min_length=1, max_length=200)


def router(course_of: Callable[[str], Course]) -> APIRouter:
    api = APIRouter(prefix="/api")

    def idle(request: Request, course: Course) -> None:
        """A running job reads and writes these files; moving them under it would lose its work."""
        if any(job["state"] in ACTIVE for job in request.app.state.jobs.all(course.id)):
            raise HTTPException(409, "這門課還有工作在進行，請先取消或等它完成")

    def entry_of(course: Course, kind: Kind, item: str) -> tuple[dict, dict]:
        manifest = course.manifest()
        entry = next((e for e in manifest[kind] if e["id"] == item), None)
        if entry is None:
            raise HTTPException(404, "找不到教材")
        return manifest, entry

    def rename(kind: Kind, course_id: str, item: str, body: Rename):
        course = course_of(course_id)
        manifest, entry = entry_of(course, kind, item)
        if not body.title.strip():
            raise HTTPException(422, "名稱不能是空的")
        entry["title"] = body.title.strip()
        course.save_manifest(manifest)
        return entry

    def delete_material(kind: Kind, request: Request, course_id: str, item: str):
        course = course_of(course_id)
        idle(request, course)
        manifest, entry = entry_of(course, kind, item)
        token = trash.discard(course.source_path(entry["source"]), kind[:-1], entry["title"], course.id, entry=entry)
        manifest[kind] = [e for e in manifest[kind] if e["id"] != item]
        course.save_manifest(manifest)
        return {"trash": token}

    # Spelled out per kind: a {kind} path parameter would also swallow /alignment/segments and /exams/{exam}.
    @api.put("/courses/{course_id}/decks/{item}")
    def rename_deck(course_id: str, item: str, body: Rename):
        return rename("decks", course_id, item, body)

    @api.put("/courses/{course_id}/videos/{item}")
    def rename_video(course_id: str, item: str, body: Rename):
        return rename("videos", course_id, item, body)

    @api.delete("/courses/{course_id}/decks/{item}")
    def delete_deck(request: Request, course_id: str, item: str):
        return delete_material("decks", request, course_id, item)

    @api.delete("/courses/{course_id}/videos/{item}")
    def delete_video(request: Request, course_id: str, item: str):
        return delete_material("videos", request, course_id, item)

    @api.delete("/courses/{course_id}/exams/{exam_id}")
    def delete_exam(request: Request, course_id: str, exam_id: str):
        course = course_of(course_id)
        idle(request, course)
        try:
            exam = Exam(course, validate_id(exam_id))
        except ValueError as exc:
            raise HTTPException(404, "找不到考試") from exc
        if not exam.exists():
            raise HTTPException(404, "找不到考試")
        return {"trash": trash.discard(exam.dir, "exam", exam.info()["title"], course.id)}

    @api.delete("/courses/{course_id}")
    def delete_course(request: Request, course_id: str):
        course = course_of(course_id)
        idle(request, course)
        token = trash.discard(course.dir, "course", course.info()["title"])
        for job in request.app.state.jobs.all(course.id):
            request.app.state.jobs.jobs.pop(job["id"], None)  # a new course may reuse this id
        return {"trash": token}

    @api.get("/trash")
    def deleted():
        return [{k: m.get(k) for k in ("token", "kind", "title", "course", "deletedAt")} for m in trash.entries()]

    @api.post("/trash/{token}/restore")
    def restore(token: str):
        try:
            meta = trash.restore(token)
        except FileExistsError as exc:
            raise HTTPException(409, "原本的位置已經有同名的檔案，沒有復原") from exc
        except (FileNotFoundError, ValueError) as exc:
            raise HTTPException(404, "找不到要復原的項目") from exc
        return {k: meta.get(k) for k in ("kind", "title", "course")}

    return api
