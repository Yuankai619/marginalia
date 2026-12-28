"""Stream one mux through FFmpeg. Publish an indexed, seekable course material."""

from __future__ import annotations

import os
import shutil
import subprocess
from contextlib import ExitStack, contextmanager, suppress
from pathlib import Path

import av
from fastapi import HTTPException

from .. import activity, config, media, programs
from ..store import Course, atomic_output, read_json, unlink_output, write_json
from . import store


def remux(record: dict, output: Path) -> None:
    video = record["kind"] == "video"
    container = {"webm": "matroska", "mp4": "mov", "wav": "wav"}[record["format"]]
    cmd = [
        media.ffmpeg_exe(),
        "-nostdin",
        "-v",
        "error",
        "-protocol_whitelist",
        "pipe",
        "-f",
        container,
        "-i",
        "pipe:0",
        "-map",
        "0:a:0",
        "-map_metadata",
        "-1",
    ]
    if video:
        cmd += ["-map", "0:v:0", "-c", "copy", "-f", record["format"]]
    else:
        cmd += ["-c:a", "aac", "-threads", "1", "-b:a", "128k", "-f", "mp4"]
    # A seekable file descriptor lets the muxer write duration and cues.
    with atomic_output(output) as dest:
        fd = dest.fileno()
        posix = os.name == "posix"
        with subprocess.Popen(
            [*cmd, "-y", f"/dev/fd/{fd}" if posix else dest.name],
            stdin=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            cwd=programs.CWD,
            pass_fds=(fd,) if posix else (),
        ) as process:
            with process.stdin as pipe:
                for index in range(record["nextChunk"]):
                    with store.chunk(record["id"], index).open("rb") as part:
                        shutil.copyfileobj(part, pipe)
            if process.wait():
                raise ValueError("Cannot finalize recording")
        os.fsync(fd)
    with av.open(str(output)) as container:
        if (
            not container.streams.audio
            or (video and not container.streams.video)
            or not container.duration
        ):
            raise ValueError("Recording has no playable media")


def register(course: Course, video: dict) -> None:
    with course.locked():
        manifest = course.manifest()
        existing = course.video(video["id"])
        if existing and existing["source"] != video["source"]:
            raise HTTPException(409, "課程內已有相同代號的影片")
        manifest["videos"] = [
            v for v in manifest["videos"] if v["id"] != video["id"]
        ] + [video]
        course.save_manifest(manifest)


def unregister(course: Course, vid: str) -> None:
    with course.locked():
        manifest = course.manifest()
        manifest["videos"] = [v for v in manifest["videos"] if v["id"] != vid]
        course.save_manifest(manifest)


def extension(record):
    return record["format"] if record["kind"] == "video" else "m4a"


def reclaim(rid, staged):
    unlink_output(staged)
    chunks = store.private(rid, "chunks")
    if chunks.exists():
        shutil.rmtree(chunks)


def publish(course: Course, record: dict) -> str:
    rid = record["id"]
    ext = extension(record)
    staged = store.private(rid, f"output.{ext}")
    if record["video"]:
        entry = course.video(record["video"])
        if not entry or course.fingerprint(entry) != {
            k: entry.get(k) for k in ("source", "size", "mtimeNs")
        }:
            raise ValueError("Recording source has changed")
        reclaim(rid, staged)
        return record["video"]
    vid = f"rec-{rid}"
    dest = course.materials / f"{vid}.{ext}"
    # Remux outside the manifest lock. A retry can reuse a published hard link.
    if not dest.exists():
        remux(record, staged)
    duration = round(media.duration(staged), 2)
    with course.locked():
        if not dest.exists():
            course.materials.mkdir(exist_ok=True)
            os.link(staged, dest)
        elif dest.is_symlink() or not dest.samefile(staged):
            raise ValueError("Recording file already exists")
        store.sync_dir(course.materials)
        source = dest.relative_to(course.dir).as_posix()
        fingerprint = course.fingerprint({"source": source})
        store.persist(store.private(rid, "source.json"), fingerprint)
        register(
            course,
            {
                "id": vid,
                "title": record["title"],
                "date": record["createdAt"][:10],
                "kind": record["kind"],
                "duration": duration,
                **fingerprint,
            },
        )
        store.update(record, video=vid, mediaUrl=f"/files/{course.id}/{source}")
    reclaim(rid, staged)
    return vid


@contextmanager
def editing(record, jobs, cid=None, *, deleting=False):
    """Fail immediately if a scan, another edit or a job owns this material."""
    with ExitStack() as stack:
        for course_id in sorted({record["course"], cid or record["course"]}):
            if course_id == f"class-{record['id']}" and store.original(record):
                course = Course(course_id)
            else:
                course = store.course(course_id)
            stack.enter_context(activity.hold(course_id))
            lock = course.locked()
            if not lock.acquire(blocking=False):
                raise HTTPException(409, "課程清單更新中，請稍後再試")
            stack.callback(lock.release)
            if deleting or (cid and cid != record["course"]):
                for job in jobs.all(course_id):
                    if job["state"] not in ("queued", "running"):
                        continue
                    params = job["params"]
                    if (
                        job["kind"] == "recording"
                        and params.get("recording") != record["id"]
                    ):
                        continue
                    if (
                        job["kind"] == "transcribe"
                        and params.get("videos")
                        and record["video"] not in params["videos"]
                    ):
                        continue
                    raise HTTPException(409, "課程工作正在使用這筆錄製，請等工作完成")
        yield


def remove_empty(directory):
    with suppress(OSError):
        directory.rmdir()


def clean_course(course, rid):
    """Remove only the untouched course created for this recording."""
    if course.id != f"class-{rid}":
        return
    marker = read_json(store.private(rid, "auto.json"))
    if not marker or marker["course"] != course.id:
        return
    info = course.dir / "course.json"
    if info.is_symlink() or {**(read_json(info) or {}), "uid": None} != {"title": marker["title"], "uid": None}:
        return
    if course.manifest() != {"decks": [], "videos": []}:
        return
    for path in store.private().glob("*/session.json"):
        if path.parent.name != rid:
            try:
                other = store.load(path.parent.name)
            except (OSError, HTTPException):
                return
            if other["course"] == course.id:
                return
    # Retain unexpected files (including notes, chats and hand-added materials).
    manifest = course.gen / "manifest.json"
    owned = {info, manifest}
    for job in (course.gen / "jobs").glob("*.json"):
        data = read_json(job, {})
        if (
            data.get("kind") == "recording"
            and data.get("params", {}).get("recording") == rid
        ):
            owned.add(job)
    directories = {
        course.materials,
        course.gen,
        course.gen / "videos",
        course.gen / "jobs",
    }
    if any(
        p.is_symlink() or p not in owned | directories for p in course.dir.rglob("*")
    ):
        return
    for path in owned - {info}:
        unlink_output(path)
    for directory in sorted(directories, key=lambda p: -len(p.parts)):
        remove_empty(directory)
    if set(course.dir.iterdir()) == {info}:
        unlink_output(info)
        remove_empty(course.dir)


def edit(record: dict, title: str | None, cid: str | None) -> dict:
    if record["state"] != "ready":
        raise HTTPException(409, "請等錄製處理完成")
    src = store.course(record["course"])
    vid = record["video"]
    video = src.video(vid)
    if (
        not video
        or not src.source_path(video["source"]).exists()
        or not src.transcript_current(vid)
    ):
        raise HTTPException(409, "原始錄製檔已變更")
    previous = video.copy()
    if title:
        video["title"] = record["title"] = title
    if not cid or cid == src.id:
        register(src, video)
        try:
            store.save(record)
        except Exception:
            register(src, previous)
            raise
        return record

    if any(s["video"] == vid for s in src.alignment().get("segments", [])):
        raise HTTPException(409, "錄製已有投影片對應，無法移動")
    old = src.source_path(video["source"])
    if old.parent != src.materials or old.stem != f"rec-{record['id']}":
        raise HTTPException(409, "原始錄製檔已變更")
    original = store.original(record)
    if original and cid == original["course"]:
        dst = Course(cid)
        dst.materials.mkdir(parents=True)
        dst.save_info({"title": original["title"]})
    else:
        dst = store.course(cid)
    new = dst.materials / old.name
    if (
        dst.video(vid)
        or (dst.video_dir(vid).exists() and any(dst.video_dir(vid).iterdir()))
        or new.exists()
        or new.is_symlink()
    ):
        raise HTTPException(409, "目標課程已有相同的錄製")
    dst.materials.mkdir(exist_ok=True)
    transcript = dst.video_output_path(vid, "transcript.json")
    # Both courses share a data root. Link first, commit the destination before
    # removing the source. A crash can leave a duplicate but cannot lose media.
    try:
        os.link(old, new)
    except OSError as exc:
        raise HTTPException(409, "兩門課須在同一個可寫入的磁碟區") from exc
    try:
        store.sync_dir(dst.materials)
        write_json(transcript, src.transcript(vid))
        register(dst, video)
        unregister(src, vid)
        record.update(course=dst.id, mediaUrl=f"/files/{dst.id}/{video['source']}")
        store.save(record)
    except Exception:
        register(src, previous)
        unregister(dst, vid)
        unlink_output(transcript)
        remove_empty(transcript.parent)
        unlink_output(new)
        raise
    unlink_output(old)
    unlink_output(src.video_output_path(vid, "transcript.json"))
    remove_empty(src.video_dir(vid))
    clean_course(src, record["id"])
    return record


def delete(record):
    rid = record["id"]
    course = store.course(record["course"])
    vid = f"rec-{rid}"
    ext = extension(record)
    media_path = course.materials / f"{vid}.{ext}"
    staged = store.private(rid, f"output.{ext}")
    # Also handle a crash after link() and before the publication checkpoint.
    linked = staged.exists() and media_path.exists() and staged.samefile(media_path)
    if record["video"] or linked:
        entry = course.video(vid)
        relative = media_path.relative_to(course.dir).as_posix()
        expected = read_json(store.private(rid, "source.json"))
        if not expected:
            expected = read_json(store.private(rid, "result.json"), {}).get(
                "fingerprint"
            )
        if not expected and entry:
            expected = {k: entry.get(k) for k in ("source", "size", "mtimeNs")}
        if (
            media_path.is_symlink()
            or (entry and entry["source"] != relative)
            or (
                media_path.exists()
                and not linked
                and course.fingerprint({"source": relative}) != expected
            )
        ):
            raise HTTPException(409, "原始錄製檔已變更，無法刪除")
        path = course.path(config.GENERATED, "alignment.json")
        alignment = {"segments": [], **(read_json(path) or {})}  # as stored: course.alignment() leaves ranges out
        if vid in alignment.get("videos", {}) or any(
            s.get("video") == vid for s in alignment["segments"]
        ):
            alignment.get("videos", {}).pop(vid, None)
            alignment["segments"] = [
                s for s in alignment["segments"] if s.get("video") != vid
            ]
            write_json(path, alignment)
        if entry:
            unregister(course, vid)
        unlink_output(media_path)
        if course.video_dir(vid).exists():
            shutil.rmtree(course.video_dir(vid))
    clean_course(course, rid)
    shutil.rmtree(store.folder(rid))
    store.sync_dir(store.private())
