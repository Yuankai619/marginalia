"""Stream one mux through FFmpeg. Publish an indexed, seekable course material."""

from __future__ import annotations

import os
import shutil
import subprocess
from pathlib import Path

import av
from fastapi import HTTPException

from .. import media
from ..store import Course, atomic_output, unlink_output, write_json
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
        with subprocess.Popen(
            [*cmd, "-y", f"/dev/fd/{fd}"],
            stdin=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            pass_fds=(fd,),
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
    manifest = course.manifest()
    existing = course.video(video["id"])
    if existing and existing["source"] != video["source"]:
        raise HTTPException(409, "課程內已有相同代號的影片")
    manifest["videos"] = [v for v in manifest["videos"] if v["id"] != video["id"]] + [
        video
    ]
    course.save_manifest(manifest)


def unregister(course: Course, vid: str) -> None:
    manifest = course.manifest()
    manifest["videos"] = [v for v in manifest["videos"] if v["id"] != vid]
    course.save_manifest(manifest)


def publish(course: Course, record: dict) -> str:
    rid = record["id"]
    if record["video"]:
        entry = course.video(record["video"])
        if not entry or course.fingerprint(entry) != {
            k: entry.get(k) for k in ("source", "size", "mtimeNs")
        }:
            raise ValueError("Recording source has changed")
        return record["video"]
    vid = f"rec-{rid}"
    ext = record["format"] if record["kind"] == "video" else "m4a"
    dest = course.materials / f"{vid}.{ext}"
    staged = store.private(rid, f"output.{ext}")
    # Reuse our own hard link if interrupted between publication and checkpoint.
    if not dest.exists():
        remux(record, staged)
        course.materials.mkdir(exist_ok=True)
        os.link(staged, dest)
    elif dest.is_symlink() or not staged.exists() or not dest.samefile(staged):
        raise ValueError("Recording file already exists")
    store.sync_dir(course.materials)
    source = str(dest.relative_to(course.dir))
    video = {
        "id": vid,
        "title": record["title"],
        "date": record["createdAt"][:10],
        "kind": record["kind"],
        "duration": round(media.duration(dest), 2),
        **course.fingerprint({"source": source}),
    }
    register(course, video)
    record.update(video=vid, mediaUrl=f"/files/{course.id}/{source}")
    store.save(record)
    unlink_output(staged)
    shutil.rmtree(store.private(rid, "chunks"))
    return vid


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
    if title:
        video["title"] = record["title"] = title
    if not cid or cid == src.id:
        register(src, video)
        store.save(record)
        return record

    dst = store.course(cid)
    if any(s["video"] == vid for s in src.alignment().get("segments", [])):
        raise HTTPException(409, "錄製已有投影片對應，無法移動")
    old = src.source_path(video["source"])
    if old.parent != src.materials or old.stem != f"rec-{record['id']}":
        raise HTTPException(409, "原始錄製檔已變更")
    new = dst.materials / old.name
    if (
        dst.video(vid)
        or dst.video_dir(vid).exists()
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
        register(src, video)
        unregister(dst, vid)
        unlink_output(transcript)
        unlink_output(new)
        raise
    unlink_output(old)
    unlink_output(src.video_output_path(vid, "transcript.json"))
    return record
