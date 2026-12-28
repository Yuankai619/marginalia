"""The local-only HTTP API used by the Marginalia development UI."""

from __future__ import annotations

import asyncio
import hashlib
import json
import logging
import mimetypes
import os
import re
import secrets
import threading
import uuid
from contextlib import aclosing, asynccontextmanager
from datetime import UTC, datetime
from pathlib import Path
from typing import Annotated, Any
from urllib.parse import unquote, urlsplit

import yaml
from anyio import CancelScope
from fastapi import FastAPI, File, Form, HTTPException, Query, Request, UploadFile
from fastapi.encoders import jsonable_encoder
from fastapi.responses import FileResponse, JSONResponse, StreamingResponse
from pydantic import BaseModel, Field, ValidationError
from starlette.middleware.trustedhost import TrustedHostMiddleware

from . import (
    activity,
    auth,
    config,
    disk,
    export,
    ingest,
    library,
    note_assets,
    site_export,
    trash,
    webapp,
)
from .agents import chat
from .course_access import check_course, confined
from .exam import routes as exam_routes
from .jobs import JobRunner, runner
from .llm.accounts import accounts
from .notes import notefile
from .recordings import library as recording_library
from .recordings import routes as recording_routes
from .recordings import store as recording_store
from .store import (
    Course,
    exclusive_output,
    list_courses,
    read_json,
    slide_name,
    slugify,
    write_json,
    write_text,
)

SVG_CSP = "default-src 'none'; style-src 'unsafe-inline'; img-src data:"
log = logging.getLogger(__name__)
_creating = threading.Lock()
_COURSE = re.compile(r"/api/courses/([^/]+)/(.+)")
DISK_FULL = "磁碟空間不足，這次沒有儲存。請清出空間後再試"
# Multipart routes capped by Content-Length before parsing: (path, max bytes, message when over).
_BODY_LIMITS = (
    (re.compile(r"/api/courses/[^/]+/(?:decks|exams)/[^/]+/assets"), note_assets.MAX_BYTES + 64 * 1024, "圖片不能超過 10 MB"),
    (re.compile(r"/api/courses/[^/]+/exams/[^/]+/uploads"), exam_routes.MAX_REQUEST, "一次上傳不能超過 40 MB"),
)


def _error(status: int, detail: str) -> HTTPException:
    return HTTPException(status, detail)


def _course(course_id: str) -> Course:
    try:
        course = Course(course_id)
        check_course(course)
    except ValueError as exc:
        raise _error(404, "找不到課程") from exc
    if not course.exists():
        raise _error(404, "找不到課程")
    return course


def _deck(course: Course, deck: str) -> dict[str, Any]:
    try:
        value = course.deck(deck)
    except ValueError as exc:
        raise _error(404, "找不到簡報") from exc
    if not value:
        raise _error(404, "找不到簡報")
    return value


def _parse_note(path: Path) -> tuple[dict[str, Any], str]:
    try:
        raw = path.read_text("utf-8")
    except FileNotFoundError:
        raise _error(404, "找不到筆記")
    match = re.match(r"^---\s*\n(.*?)\n---\s*\n?(.*)$", raw, re.DOTALL)
    if not match:
        return {}, raw
    try:
        meta = yaml.safe_load(match.group(1)) or {}
    except yaml.YAMLError as exc:
        raise _error(500, "筆記 frontmatter 格式錯誤") from exc
    return meta, match.group(2)


def _version(markdown: str) -> str:
    """What the editor sends back so a save made on top of an older text is noticed."""
    return notefile.digest(markdown)


def _conflict(exc: notefile.Conflict) -> JSONResponse:
    meta, markdown = exc.current or ({}, "")
    return JSONResponse(
        # The front matter may hold what JSON cannot, such as an unquoted date.
        jsonable_encoder({"detail": "這份內容在別的地方改過了", "current": {
            "markdown": markdown, "meta": meta, "version": _version(markdown)} if exc.current else None}),
        status_code=409,
    )  # fmt: skip


def _same_file(upload_file, path: Path) -> bool:
    """Whether an upload is byte for byte a file the course already has."""
    source = upload_file.file
    if upload_file.size != path.stat().st_size:
        return False
    source.seek(0)
    ours = hashlib.file_digest(source, "sha256").digest()
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").digest() == ours


def _note_response(course: Course, deck: str, index: int) -> dict[str, Any] | None:
    path = course.note_path(deck, index)
    if not path.exists():
        return None
    meta, _ = _parse_note(path)
    return {"status": meta.get("status"), "updatedAt": meta.get("updatedAt")}


def _safe_file(course: Course, path: str) -> Path:
    try:
        candidate = course.path(path)
    except ValueError as exc:
        raise _error(404, "找不到檔案") from exc
    if not candidate.is_file():
        raise _error(404, "找不到檔案")
    return candidate


def _range_response(path: Path, request: Request):
    size = path.stat().st_size
    value = request.headers.get("range")
    if not value:
        return FileResponse(path, headers={"Accept-Ranges": "bytes"})
    match = re.fullmatch(r"bytes=(\d*)-(\d*)", value.strip())
    if not match:
        return JSONResponse(
            {"detail": "不支援的 Range"},
            status_code=416,
            headers={"Content-Range": f"bytes */{size}"},
        )
    start = (
        int(match.group(1))
        if match.group(1)
        else max(0, size - int(match.group(2) or 0))
    )
    end = int(match.group(2)) if match.group(1) and match.group(2) else size - 1
    if start >= size or start > end:
        return JSONResponse(
            {"detail": "不支援的 Range"},
            status_code=416,
            headers={"Content-Range": f"bytes */{size}"},
        )
    end = min(end, size - 1)

    def body():
        with path.open("rb") as file:
            file.seek(start)
            remaining = end - start + 1
            while remaining:
                chunk = file.read(min(64 * 1024, remaining))
                if not chunk:
                    break
                remaining -= len(chunk)
                yield chunk

    return StreamingResponse(
        body(),
        status_code=206,
        media_type=mimetypes.guess_type(path.name)[0] or "application/octet-stream",
        headers={
            "Accept-Ranges": "bytes",
            "Content-Range": f"bytes {start}-{end}/{size}",
            "Content-Length": str(end - start + 1),
            "X-Content-Type-Options": "nosniff",
        },
    )


class CourseCreate(BaseModel):
    title: str = Field(min_length=1)
    id: str | None = None


class NoteUpdate(BaseModel):
    markdown: str
    version: str | None = None  # from the GET this was written on top of; null: there was no note


class SegmentUpdate(BaseModel):
    video: str
    start: float
    end: float
    deck: str | None = None
    slide: int | None = None


class JobRequest(BaseModel):
    kind: str
    decks: list[str] | None = None
    videos: list[str] | None = None
    slides: list[int] | None = None
    options: dict[str, Any] = Field(default_factory=dict)


@asynccontextmanager
async def _lifespan(app: FastAPI):
    recording_library.cleanup()
    await app.state.jobs.recover()
    await asyncio.to_thread(trash.recover)
    await asyncio.to_thread(trash.purge)
    yield


class ChatResponse(StreamingResponse):
    async def __call__(self, scope, receive, send):
        try:
            await super().__call__(scope, receive, send)
        finally:
            # Disconnects can occur while ASGI sends a yielded chunk.
            with CancelScope(shield=True):
                await self.body_iterator.aclose()


class RequireToken:
    """Refuse every HTTP request that lacks `Authorization: Bearer <token>` before anything reads its body."""

    def __init__(self, app, token: str):
        self.app = app
        self.expected = f"Bearer {token}".encode()

    async def __call__(self, scope, receive, send):
        if scope["type"] != "lifespan":
            given = dict(scope["headers"]).get(b"authorization", b"")
            if scope["type"] != "http" or not secrets.compare_digest(given, self.expected):
                response = JSONResponse({"detail": "未授權"}, status_code=401)
                return await response(scope, receive, send)
        return await self.app(scope, receive, send)


def _add_pause(app: FastAPI, jobs: JobRunner) -> None:
    """The desktop app asks for this before an update ends the backend: either nothing is going on and nothing new
    starts from here on, or it is told what is and the update waits."""

    @app.post("/api/desktop/pause", status_code=204)
    async def pause():
        activity.pause()  # first, so that nothing slips in between the checks
        try:
            if work := jobs.busy() or recording_store.under_way():
                raise activity.Busy(f"{work}，完成後才能更新")
        except BaseException:
            activity.resume()
            raise

    @app.delete("/api/desktop/pause", status_code=204)
    async def resume():
        activity.resume()


def create_app(job_runner: JobRunner = runner, token: str | None = None) -> FastAPI:
    app = FastAPI(title="Marginalia local API", lifespan=_lifespan)
    allowed_origins = {
        value.strip()
        for value in os.environ.get(
            "MARGINALIA_ALLOWED_ORIGINS",
            "http://localhost:5173,http://127.0.0.1:5173",
        ).split(",")
        if value.strip()
    }
    allowed_hosts = {"127.0.0.1", "localhost", "testserver"}
    for origin in allowed_origins:
        try:
            parsed = urlsplit(origin)
            if (
                parsed.scheme not in {"http", "https"}
                or not parsed.hostname
                or "*" in parsed.netloc
                or parsed.username is not None
                or parsed.password is not None
                or parsed.path
                or parsed.query
                or parsed.fragment
            ):
                raise ValueError("invalid origin")
            # Validate the port even though TrustedHost checks only the hostname.
            _ = parsed.port
        except ValueError as exc:
            raise ValueError(
                "MARGINALIA_ALLOWED_ORIGINS 必須是逗號分隔的完整來源網址"
            ) from exc
        allowed_hosts.add(parsed.hostname)

    @app.middleware("http")
    async def check_origin(request: Request, call_next):
        if request.method not in {"GET", "HEAD", "OPTIONS"}:
            origin = request.headers.get("origin")
            same_origin = str(request.base_url).rstrip("/")
            if (
                origin is not None
                and origin != same_origin
                and origin not in allowed_origins
            ):
                return JSONResponse({"detail": "不允許此請求來源"}, status_code=403)
        return await call_next(request)

    @app.middleware("http")
    async def limit_asset_upload(request: Request, call_next):
        # The multipart parser spools a whole file part before the route sees it, so cap it by header.
        limit = next((rule for rule in _BODY_LIMITS if rule[0].fullmatch(request.url.path)), None)
        if request.method == "POST" and limit:
            try:
                size = int(request.headers.get("content-length", ""))
            except ValueError:
                return JSONResponse({"detail": "需要 Content-Length"}, status_code=411)
            if size > limit[1]:
                return JSONResponse({"detail": limit[2]}, status_code=413)
        return await call_next(request)

    @app.middleware("http")
    async def hold_course(request: Request, call_next):
        # Deleting a course waits for these; see activity.py. DELETE routes ask for the course themselves.
        found = _COURSE.fullmatch(request.url.path)
        if request.method not in {"POST", "PUT"} or not found:
            return await call_next(request)
        what = {"upload": activity.UPLOAD, "uploads": activity.UPLOAD, "grade": activity.GRADE}
        try:
            with activity.hold(unquote(found[1]), what.get(found[2].rsplit("/", 1)[-1], activity.SAVE)):
                return await call_next(request)
        except activity.Busy as exc:
            return JSONResponse({"detail": str(exc)}, status_code=409)

    disk.install(app)
    # Later middleware wraps earlier ones: Host check first, then the login (when enabled), then everything else.
    auth.install(app)
    app.add_middleware(TrustedHostMiddleware, allowed_hosts=sorted(allowed_hosts))

    @app.exception_handler(activity.Busy)
    async def busy(_: Request, exc: activity.Busy):
        return JSONResponse({"detail": str(exc)}, status_code=409)

    @app.exception_handler(notefile.Conflict)
    async def conflict(_: Request, exc: notefile.Conflict):
        return _conflict(exc)

    @app.exception_handler(OSError)
    async def disk_error(_: Request, exc: OSError):
        full = exc.errno in ingest.DISK_FULL
        log.error("request failed", exc_info=exc)
        return JSONResponse({"detail": DISK_FULL if full else "讀寫檔案時發生錯誤，請再試一次"}, status_code=507 if full else 500)

    if token is not None:  # added last, so it runs before every other middleware
        app.add_middleware(RequireToken, token=token)
        _add_pause(app, job_runner)
    app.state.jobs = job_runner
    app.include_router(exam_routes.router(_course))
    app.include_router(library.router(_course))
    app.include_router(recording_routes.router(job_runner))

    @app.get("/api/health")
    async def health():
        return {"mode": "local", "version": "0.1.0", "login": auth.enabled()}

    @app.get("/api/courses")
    async def courses():
        result = []
        for course in list_courses():
            try:
                course = _course(course.id)
            except HTTPException:
                continue
            manifest = course.manifest()
            result.append(
                {
                    "id": course.id,
                    "title": course.info()["title"],
                    "subtitle": course.info().get("subtitle", ""),
                    "deckCount": len(manifest["decks"]),
                    "videoCount": len(manifest["videos"]),
                    "updatedAt": course.info().get("updatedAt"),
                }
            )
        return result

    @app.post("/api/courses")
    def create_course(body: CourseCreate):
        with _creating:
            return new_course(body)

    def titled(title: str, other_than: str | None = None) -> bool:
        return any(c.info()["title"].strip() == title for c in list_courses() if c.id != other_than)

    def new_course(body: CourseCreate):
        title = body.title.strip()
        if not title:
            raise _error(422, "課程名稱不能是空的")
        course_id = body.id or slugify(title)
        if titled(title):
            raise _error(409, "已經有同名的課程")
        taken = {course.id for course in list_courses()} | trash.reserved_courses()  # a deleted one may come back
        if not body.id:
            # Different names can share a slug ("C++" and "C#"), and that is not the user's problem.
            base, n = course_id, 2
            while course_id in taken:
                course_id, n = f"{base}-{n}", n + 1
        try:
            course = Course(course_id)
            check_course(course)
        except ValueError as exc:
            raise _error(422, "課程 ID 格式不正確") from exc
        if course_id in taken or course.exists():
            raise _error(409, "課程已存在")
        course.materials.mkdir(parents=True)
        course.save_info(
            {
                "title": title,
                "uid": uuid.uuid4().hex,
                "language": "en+zh-TW",
                "videoUrls": {},
                "hiddenDecks": [],
            }
        )
        course.save_manifest({"decks": [], "videos": []})
        return course.info()

    @app.get("/api/courses/{course_id}")
    async def course_detail(course_id: str):
        course = _course(course_id)
        manifest = course.manifest()
        course.uid()  # browsers file their drafts under it, so an older course gets one now
        return {
            "info": course.info(),
            "decks": [
                {
                    **deck,
                    # Pages made from an earlier version of the file.
                    "stale": not course.slides_current(deck) and bool(course.slides(deck["id"])),
                    "noteCount": sum(1 for _ in course.path(config.NOTES, deck["id"]).glob("[0-9][0-9][0-9].md")),
                }
                for deck in manifest["decks"]
            ],
            "videos": [
                {**video, "transcriptStatus": "done" if course.transcript(video["id"]) else "pending"}
                for video in manifest["videos"]
            ],
            "status": course.status(),
        }

    @app.put("/api/courses/{course_id}")
    def update_course(course_id: str, body: dict[str, Any]):
        course = _course(course_id)
        allowed = {"title", "subtitle", "language", "videoUrls", "hiddenDecks"}
        if "title" in body and not (isinstance(body["title"], str) and body["title"].strip()):
            raise _error(422, "課程名稱不能是空的")
        if "title" in body:
            body["title"] = body["title"].strip()
        with _creating, course.locked():
            info = course.info()
            if "title" in body and body["title"] != info["title"] and titled(body["title"], course.id):
                raise _error(409, "已經有同名的課程")
            info.update({key: value for key, value in body.items() if key in allowed})
            info["updatedAt"] = datetime.now(UTC).astimezone().isoformat(timespec="seconds")
            course.save_info(info)
        return course.info()

    @app.post("/api/courses/{course_id}/upload")
    async def upload(
        course_id: str,
        files: Annotated[list[UploadFile] | None, File()] = None,
        # The web app's field name. Refusing it made the browser send a large recording twice.
        bracket_files: Annotated[list[UploadFile] | None, File(alias="files[]")] = None,
        folder: Annotated[str | None, Form()] = None,
    ):
        course = _course(course_id)
        uploads = [*(files or []), *(bracket_files or [])]
        if not uploads:
            raise _error(422, "沒有選擇檔案")
        parts = Path(folder or "").parts
        if (
            any(part in {"", ".", ".."} for part in parts)
            or Path(folder or "").is_absolute()
        ):
            raise _error(422, "資料夾路徑不正確")
        materials = course.materials
        target = materials.joinpath(*parts)
        try:
            confined(target, materials)
        except ValueError as exc:
            raise _error(422, "資料夾路徑不正確") from exc
        saved, rejected, unchanged, titles = [], [], [], {}
        reserved = trash.reserved_sources(course)  # a deleted file can still come back under its name
        for upload_file in uploads:
            raw_name = Path(upload_file.filename or "upload").name
            suffix = Path(raw_name).suffix.lower()
            if suffix not in ingest.MATERIAL_EXTS | {".zip"}:
                rejected.append({"name": raw_name, "reason": "不支援這種檔案"})
                continue
            if suffix == ".zip" and (problem := await asyncio.to_thread(ingest.zip_problem, upload_file.file)):
                rejected.append({"name": raw_name, "reason": problem})
                continue
            name = slugify(Path(raw_name).stem) + Path(raw_name).suffix.lower()
            if name in {"", ".", ".."}:
                raise _error(422, "檔名不正確")
            destination = target / name
            stem, suffix, count = destination.stem, destination.suffix, 2
            while True:
                try:
                    confined(destination, materials)
                    if destination.relative_to(course.dir).as_posix() in reserved:
                        raise FileExistsError(destination)
                    if destination.is_file() and await asyncio.to_thread(_same_file, upload_file, destination):
                        unchanged.append(raw_name)  # sending it again (say, after a lost answer) adds nothing
                        destination = None
                        break
                    await upload_file.seek(0)
                    with exclusive_output(destination, root=materials) as output:
                        while chunk := await upload_file.read(1024 * 1024):
                            output.write(chunk)
                    break
                except FileExistsError:
                    destination = target / f"{stem}-{count}{suffix}"
                    count += 1
                except (ValueError, OSError) as exc:
                    if getattr(exc, "errno", None) in ingest.DISK_FULL:
                        raise
                    raise _error(422, "檔案路徑不正確") from exc
            if destination is None:
                continue
            saved.append(destination.relative_to(course.dir).as_posix())
            titles[saved[-1]] = Path(raw_name).stem  # the file on disk is a slug; show the name the user gave it
        result = {"saved": saved, "rejected": rejected, "unchanged": unchanged}
        try:
            return {**result, "manifest": await asyncio.to_thread(ingest.scan, course, titles)}
        except Exception:
            # The files are in: say so, or the user sends them again. Reading them can be retried on its own.
            log.exception("scan after upload failed")
            return {**result, "manifest": course.manifest(), "scanFailed": True}

    @app.post("/api/courses/{course_id}/decks/{deck}/assets")
    async def upload_note_asset(
        course_id: str, deck: str, file: Annotated[UploadFile, File()]
    ):
        course = _course(course_id)  # save_asset checks the deck itself
        data = await file.read(note_assets.MAX_BYTES + 1)
        try:
            path = await asyncio.to_thread(
                note_assets.save_asset, course, deck, file.filename or "image", data
            )
        except LookupError as exc:
            raise _error(404, "找不到簡報") from exc
        except note_assets.AssetError as exc:
            raise _error(422, str(exc)) from exc
        except ValueError as exc:  # path checks; their messages carry absolute paths
            raise _error(422, "圖片路徑不正確") from exc
        return {"path": path}

    @app.post("/api/courses/{course_id}/scan")
    async def scan(course_id: str):
        return await asyncio.to_thread(ingest.scan, _course(course_id))

    @app.get("/api/courses/{course_id}/decks/{deck}")
    async def deck_detail(course_id: str, deck: str):
        course = _course(course_id)
        deck_info = _deck(course, deck)
        values = []
        from .align import deck_ranges

        ranges = deck_ranges(course, deck)

        for slide in course.slides(deck):
            index = slide.get("index")
            values.append(
                {
                    **slide,
                    "image": f"/files/{course.id}/generated/decks/{deck}/slides/{slide_name(index)}.webp",
                    "thumb": f"/files/{course.id}/generated/decks/{deck}/thumbs/{slide_name(index)}.webp",
                    "ranges": ranges.get(index, []),
                    "note": _note_response(course, deck, index),
                }
            )
        return {"deck": deck_info, "slides": values}

    @app.get("/api/courses/{course_id}/decks/{deck}/notes/{index}")
    async def get_note(course_id: str, deck: str, index: int):
        if index < 1:
            raise _error(422, "投影片頁碼不正確")
        course = _course(course_id)
        _deck(course, deck)
        meta, markdown = _parse_note(course.note_path(deck, index))
        return {
            "markdown": markdown,
            "version": _version(markdown),
            "meta": meta,
            "review": read_json(course.review_path(deck, index)),
        }

    @app.put("/api/courses/{course_id}/decks/{deck}/notes/{index}")
    def put_note(course_id: str, deck: str, index: int, body: NoteUpdate):
        if index < 1:
            raise _error(422, "投影片頁碼不正確")
        course = _course(course_id)
        _deck(course, deck)
        path = course.note_path(deck, index)
        with notefile.locked(path):
            current = _parse_note(path) if path.exists() else None
            notefile.expect(current, body.version if "version" in body.model_fields_set else ..., body.markdown)
            meta = current[0] if current else {"slide": index}
            meta.update(
                status="edited",
                updatedAt=datetime.now(UTC).astimezone().isoformat(timespec="seconds"),
            )
            write_text(
                path,
                "---\n"
                + yaml.safe_dump(meta, allow_unicode=True, sort_keys=False).strip()
                + "\n---\n\n"
                + body.markdown,
            )
        return {"meta": meta, "version": _version(body.markdown)}

    @app.get("/api/courses/{course_id}/videos/{video}/transcript")
    async def transcript(
        course_id: str,
        video: str,
        from_: float | None = Query(None, alias="from"),
        to: float | None = None,
    ):
        course = _course(course_id)
        try:
            value = course.video(video)
        except ValueError as exc:
            raise _error(404, "找不到影片") from exc
        if not value:
            raise _error(404, "找不到影片")
        complete = course.transcript(video)
        partial = complete is None
        data = complete or course.partial_transcript(video) or {"segments": []}
        segments = data.get("segments", [])
        if from_ is not None:
            segments = [segment for segment in segments if segment["end"] >= from_]
        if to is not None:
            segments = [segment for segment in segments if segment["start"] <= to]
        return {"segments": segments, "partial": partial}

    @app.get("/api/courses/{course_id}/alignment")
    async def alignment(course_id: str):
        return _course(course_id).alignment()

    @app.put("/api/courses/{course_id}/alignment/segments")
    def update_segment(course_id: str, body: SegmentUpdate):
        course = _course(course_id)
        try:
            valid_video = course.video(body.video)
            valid_deck = course.deck(body.deck) if body.deck else None
        except ValueError as exc:
            raise _error(422, "對齊片段不正確") from exc
        if body.start < 0 or body.end <= body.start or not valid_video:
            raise _error(422, "對齊片段不正確")
        if body.deck and not valid_deck:
            raise _error(422, "找不到簡報")
        with course.locked():
            data = course.alignment()
            # The correction replaces the automatic match for that stretch (align.align_course applies the same rule).
            data["segments"] = [
                s for s in data.get("segments", [])
                if not (s["video"] == body.video and s["start"] >= body.start and s["end"] <= body.end)
            ]  # fmt: skip
            data["segments"].append({**body.model_dump(), "manual": True})
            data["segments"].sort(key=lambda value: (value["video"], value["start"]))
            write_json(course.gen / "alignment.json", data)
        return data

    @app.get("/files/{course_id}/{path:path}")
    async def files(course_id: str, path: str, request: Request):
        course = _course(course_id)
        file = _safe_file(course, path)
        if file.is_relative_to(course.path(config.GENERATED, "export")):
            raise _error(404, "找不到檔案")  # only GET …/export/{job} checks that a finished site is still current
        headers = {"X-Content-Type-Options": "nosniff"}
        if file.suffix.lower() == ".svg":
            # Opened on its own, an SVG is a document: let it load nothing from anywhere.
            headers["Content-Security-Policy"] = SVG_CSP
        return (
            _range_response(file, request)
            if file.suffix.lower() in {".mp4", ".mkv", ".mov", ".webm", ".m4v", ".m4a"}
            else FileResponse(
                file,
                headers=headers,
                # Browsers download these instead of opening them. Starlette encodes names outside Latin-1.
                filename=file.name
                if file.suffix.lower() in {".htm", ".html", ".mjs", ".js", ".svg", ".xhtml", ".xml"}
                else None,
            )
        )

    @app.get("/api/courses/{course_id}/export")
    def export_info(course_id: str):
        course = _course(course_id)
        now = export.look(course)
        return {"contents": now.contents, "version": now.version, "latest": site_export.latest(course)}

    @app.get("/api/courses/{course_id}/export/{job}")
    def download_site(course_id: str, job: str):
        course = _course(course_id)
        latest = site_export.latest(course)
        if not latest or latest["job"] != job:
            raise _error(410, "這份網站已經過期，請重新匯出")
        path = site_export.zip_path(course, job)
        return FileResponse(path, filename=f"{course.info()['title']}.zip", headers={"X-Content-Type-Options": "nosniff"})

    @app.post("/api/courses/{course_id}/jobs")
    async def create_job(course_id: str, body: JobRequest):
        course = _course(course_id)
        if body.kind == "exam":
            await exam_routes.check_job(course, body.options)
        if body.kind == "export":
            try:
                await asyncio.to_thread(site_export.confirm, course, body.options)
            except ValidationError as exc:
                raise _error(422, "匯出的設定不正確") from exc
            except export.Changed as exc:
                raise _error(409, str(exc)) from exc
        if body.kind in {"generate", "review"}:
            # Asked for from a page that may be out of date: what the user wrote since is never overwritten.
            body.options.pop("force", None)
        job = await app.state.jobs.create(
            course,
            body.kind,
            decks=body.decks,
            videos=body.videos,
            slides=body.slides,
            options=body.options,
        )
        return {"id": job["id"]}

    @app.get("/api/jobs")
    async def jobs(course: str | None = None):
        return app.state.jobs.all(course)

    @app.get("/api/jobs/{job_id}")
    async def job(job_id: str):
        result = app.state.jobs.get(job_id)
        if not result:
            raise _error(404, "找不到工作")
        return result

    @app.post("/api/jobs/{job_id}/cancel")
    async def cancel_job(job_id: str):
        result = await app.state.jobs.cancel(job_id)
        if not result:
            raise _error(404, "找不到工作")
        return result

    @app.get("/api/events")
    async def events(request: Request):
        queue: asyncio.Queue[dict[str, Any]] = asyncio.Queue()

        async def listener(job: dict[str, Any]) -> None:
            await queue.put(job)

        async def body():
            app.state.jobs.listeners.add(listener)
            try:
                while not await request.is_disconnected():
                    try:
                        job = await asyncio.wait_for(queue.get(), timeout=15)
                        yield f"event: job\ndata: {json.dumps(job, ensure_ascii=False)}\n\n"
                    except TimeoutError:
                        yield ": keepalive\n\n"
            finally:
                app.state.jobs.listeners.discard(listener)

        return StreamingResponse(
            body(),
            media_type="text/event-stream",
            headers={"Cache-Control": "no-cache"},
        )

    @app.get("/api/agents/accounts")
    async def agent_accounts():
        return await asyncio.to_thread(accounts)

    @app.post("/api/agents/chat")
    async def agent_chat(body: dict[str, Any]):
        for key in ("course", "message"):
            if not isinstance(body.get(key), str) or not body[key].strip():
                raise _error(422, "聊天請求不完整")
        course = _course(body["course"])
        if (
            not isinstance(body.get("mode", "qa"), str)
            or body.get("mode", "qa") not in chat.MODES
        ):
            raise _error(422, "聊天模式不正確")
        context = body.get("context") or {}
        if not isinstance(context, dict):
            raise _error(422, "聊天情境格式不正確")
        deck = context.get("deck")
        if deck is not None:
            if not isinstance(deck, str):
                raise _error(422, "簡報情境格式不正確")
            _deck(course, deck)
        slide = context.get("slide")
        if slide is not None and (not isinstance(slide, int) or slide < 1):
            raise _error(422, "投影片情境格式不正確")
        region = context.get("region")
        if region is not None:
            try:
                coordinates = [float(region[key]) for key in ("x", "y", "w", "h")]
            except (KeyError, TypeError, ValueError):
                raise _error(422, "圈選範圍格式不正確") from None
            x, y, width, height = coordinates
            if (
                min(coordinates) < 0
                or width <= 0
                or height <= 0
                or x + width > 1
                or y + height > 1
            ):
                raise _error(422, "圈選範圍格式不正確")
        account_id = body.get("account", "claude")
        account = next(
            (
                item
                for item in await asyncio.to_thread(accounts)
                if item["id"] == account_id
            ),
            None,
        )
        if not account or not account.get("loggedIn"):
            raise _error(422, "指定的模型帳號未登入")
        if body.get("model") and body["model"] not in {
            model["id"] for model in account["models"]
        }:
            raise _error(422, "指定的模型不可用")
        if body.get("effort") and body["effort"] not in account["efforts"]:
            raise _error(422, "指定的推理強度不可用")

        async def body_events():
            try:
                async with aclosing(chat.stream(body)) as events:
                    async for event in events:
                        yield f"data: {json.dumps(event, ensure_ascii=False)}\n\n"
            except activity.Busy as exc:
                yield f"data: {json.dumps({'type': 'error', 'message': str(exc)}, ensure_ascii=False)}\n\n"
            except Exception:  # noqa: BLE001 - never expose raw CLI errors or credentials
                yield f"data: {json.dumps({'type': 'error', 'message': '助教執行失敗，請確認本機登入後重試'}, ensure_ascii=False)}\n\n"

        return ChatResponse(
            body_events(),
            media_type="text/event-stream",
            headers={"Cache-Control": "no-cache"},
        )

    @app.get("/api/courses/{course_id}/chats")
    async def chats(course_id: str):
        course = _course(course_id)
        result = []
        for path in course.chats_dir.glob("*.json"):
            data = read_json(path, {})
            if data:
                result.append(
                    {key: data.get(key) for key in ("id", "title", "mode", "updatedAt")}
                )
        return sorted(
            result, key=lambda item: item.get("updatedAt") or "", reverse=True
        )

    @app.get("/api/courses/{course_id}/chats/{chat_id}")
    async def get_chat(course_id: str, chat_id: str):
        if not re.fullmatch(r"[A-Za-z0-9_-]+", chat_id):
            raise _error(404, "找不到對話")
        data = read_json(_course(course_id).chats_dir / f"{chat_id}.json")
        if not data:
            raise _error(404, "找不到對話")
        return data

    webapp.install(app)
    return app


app = create_app()
