"""Scan a course's materials folder and register every deck and video.

Users can drop anything into materials/: loose pptx/pdf/mp4 files, sub-folders,
or the zip files a course platform hands out. Zips are unpacked once into
materials/_extracted/<zip name>/.
"""

from __future__ import annotations

import errno
import logging
import re
import shutil
import zipfile
import zlib
from datetime import datetime
from pathlib import Path

from . import config, media, names, trash
from .store import Course, confined_path, move_output, slugify

log = logging.getLogger(__name__)
DISK_FULL = {errno.ENOSPC, errno.EDQUOT}
MATERIAL_EXTS = config.DECK_EXTS | config.VIDEO_EXTS | config.AUDIO_EXTS


def zip_problem(file) -> str | None:
    """Why a ZIP can't be imported, in the user's words; None when it can. Reads all of it, so a bad CRC is found."""
    try:
        with zipfile.ZipFile(file) as archive:
            members = archive.infolist()
            if any(m.flag_bits & 1 for m in members):
                return "ZIP 檔設了密碼，請解壓縮後再加入"
            if archive.testzip():
                return "ZIP 檔有損壞，請重新下載或壓縮一次"
    except (zipfile.BadZipFile, zlib.error, RuntimeError, OSError, EOFError, NotImplementedError):
        return "ZIP 檔打不開，可能沒有下載完整"
    try:
        for member in members:
            names.relative(member.orig_filename)
    except ValueError:
        return "ZIP 檔裡有不安全的檔案路徑，請重新壓縮一次"
    paths = [Path(m.filename) for m in members if not m.is_dir()]
    if not any(p.suffix.lower() in MATERIAL_EXTS and not any(part.startswith(".") for part in p.parts) for p in paths):
        return "ZIP 檔裡沒有投影片或錄影"
    return None

DATE_PATTERNS = [
    (re.compile(r"(?<!\d)(20\d{2})(\d{2})(\d{2})(?!\d)"), lambda m: (int(m[1]), int(m[2]), int(m[3]))),
    (re.compile(r"(?<!\d)(\d{2})(\d{2})(\d{2})(?!\d)"), lambda m: (2000 + int(m[1]), int(m[2]), int(m[3]))),
]


def guess_date(name: str, fallback: float) -> str:
    for pat, conv in DATE_PATTERNS:
        for m in pat.finditer(name):
            y, mo, d = conv(m)
            try:
                return datetime(y, mo, d).date().isoformat()
            except ValueError:
                continue
    return datetime.fromtimestamp(fallback).date().isoformat()


def natural_key(s: str):
    return [int(t) if t.isdigit() else t.lower() for t in re.split(r"(\d+)", s)]


def _safe_extract(zf: zipfile.ZipFile, dest: Path) -> None:
    for member in zf.infolist():
        try:
            # As it is in the archive: on Windows `filename` has had its backslashes replaced.
            names.relative(member.orig_filename)
            confined_path(dest, dest / member.filename)
        except ValueError as exc:
            raise RuntimeError(f"unsafe path in the ZIP: {member.orig_filename!r}") from exc
    zf.extractall(dest)


def unpack_zips(course: Course) -> list[str]:
    done = []
    for z in sorted(course.materials.rglob("*.zip")):
        z = confined_path(course.materials, z)
        if "_extracted" in z.parts:
            continue
        dest = course.path(config.MATERIALS, "_extracted", z.stem)
        if dest.exists():
            continue
        part = dest.with_name(f".part-{z.stem}")  # a scan skips dot folders, and a half-unpacked bundle never counts as done
        shutil.rmtree(part, ignore_errors=True)
        try:
            with zipfile.ZipFile(z) as zf:
                _safe_extract(zf, part)
            part.mkdir(parents=True, exist_ok=True)  # an empty archive creates nothing
            move_output(part, dest)
        except (zipfile.BadZipFile, zlib.error, RuntimeError, OSError, NotImplementedError) as exc:
            shutil.rmtree(part, ignore_errors=True)
            if getattr(exc, "errno", None) in DISK_FULL:
                raise
            # One damaged or password-protected bundle must not keep every other file out of the course.
            log.warning("skipped %s: %s", z.name, exc)
            continue
        done.append(z.name)
    return done


def _unique(base: str, taken: set[str]) -> str:
    out, n = base, 2
    while out in taken:
        out, n = f"{base}-{n}", n + 1
    taken.add(out)
    return out


def _duration(path: Path) -> float | None:
    try:
        return round(media.duration(path), 2)
    except Exception as exc:  # noqa: BLE001 - PyAV raises many types; a damaged recording stays listed without a length
        log.warning("cannot read the length of %s: %s", path.name, exc)
        return None


def in_order(manifest: dict) -> dict:
    manifest["decks"].sort(key=lambda d: natural_key(d["title"]))
    manifest["videos"].sort(key=lambda v: (v["date"], natural_key(v["title"])))
    return manifest


def scan(course: Course, titles: dict[str, str] | None = None) -> dict:
    """Register everything under materials/. `titles` names new files by source path (default: the file name)."""
    with course.locked():
        return _scan(course, titles or {})


def _scan(course: Course, titles: dict[str, str]) -> dict:
    course.materials.mkdir(parents=True, exist_ok=True)
    unpack_zips(course)
    old = course.manifest()
    old_by_src = {e["source"]: e for e in old["decks"] + old["videos"]}

    # Ids in use, and ids of deleted material: notes, exams and exports refer to those, so a new file never gets one.
    retired = set().union(*(trash.retired(old, kind) | trash.reserved(course, kind) for kind in ("deck", "video")))
    kept = {e["id"] for e in old_by_src.values() if (course.dir / e["source"]).is_file()}
    moved = {e["id"]: e for e in old_by_src.values() if e["id"] not in kept}

    decks, videos = [], []
    taken = kept | retired
    files = []
    for path in course.materials.rglob("*"):
        course.source_path(str(path.relative_to(course.dir)))
        if path.is_file() and not any(part.startswith(".") for part in path.relative_to(course.materials).parts):
            files.append(path)
    for p in sorted(files, key=lambda p: natural_key(p.name)):
        ext = p.suffix.lower()
        rel = p.relative_to(course.dir).as_posix()
        p = course.source_path(rel)
        prev = old_by_src.get(rel, {})
        fresh = {} if prev else moved.get(slugify(p.stem), {})  # the same file in another folder keeps its settings
        extra = {"hidden": True} if (prev or fresh).get("hidden") else {}
        if ext in config.DECK_EXTS:
            if p.name.startswith("~$"):
                continue  # PowerPoint lock file
            entry = {
                "id": prev.get("id") or _unique(slugify(p.stem), taken),
                "title": prev.get("title") or titles.get(rel) or fresh.get("title") or p.stem,
                "source": rel,
                "date": guess_date(p.stem, p.stat().st_mtime),
                "size": p.stat().st_size,
                "mtimeNs": p.stat().st_mtime_ns,
                **extra,
            }
            taken.add(entry["id"])
            for k in ("slideCount", "width", "height", "rendered"):
                if k in prev and all(prev.get(key) == entry[key] for key in ("size", "mtimeNs")):
                    entry[k] = prev[k]
            decks.append(entry)
        elif ext in config.VIDEO_EXTS or ext in config.AUDIO_EXTS:
            entry = {
                "id": prev.get("id") or _unique(slugify(p.stem), taken),
                "title": prev.get("title") or titles.get(rel) or fresh.get("title") or p.stem,
                "source": rel,
                "date": guess_date(p.stem, p.stat().st_mtime),
                "size": p.stat().st_size,
                "mtimeNs": p.stat().st_mtime_ns,
                "kind": "audio" if ext in config.AUDIO_EXTS else "video",
                **extra,
            }
            taken.add(entry["id"])
            if re.fullmatch(r"rec-[0-9a-f]{32}", p.stem):
                entry["date"] = prev.get("date") or guess_date("", p.stat().st_mtime)
            unchanged = all(prev.get(key) == entry[key] for key in ("size", "mtimeNs"))
            entry["duration"] = prev.get("duration") if unchanged and prev.get("duration") else _duration(p)
            videos.append(entry)

    man = in_order({"decks": decks, "videos": videos})
    if old.get("retired"):
        man["retired"] = old["retired"]
    course.save_manifest(man)
    return man
