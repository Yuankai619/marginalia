"""The `export` job: one course as a complete read-only website in a ZIP, without needing the command line.

Same output as `pnpm build` for one course, but built in a private folder so it never touches apps/web/dist.
"""

from __future__ import annotations

import os
import re
import shutil
import subprocess
import tempfile
import zipfile
from collections.abc import Callable
from datetime import datetime
from pathlib import Path

from . import config, export
from .errors import JobError
from .exam.store import list_exams
from .store import Course, atomic_output, read_json, unlink_output, write_json

Progress = Callable[[float, str], None]
BASE = re.compile(r"/(?:[A-Za-z0-9._~-]+/)*")


def zip_path(course: Course, job: str) -> Path:
    return course.path(config.GENERATED, "export", f"{job}.zip")


def _record(course: Course, job: str) -> Path:
    return zip_path(course, job).with_suffix(".json")


def latest(course: Course) -> dict | None:
    """The last export that may still be handed out: {job, createdAt, base, size}. One holding anything that has been
    hidden or deleted since is removed here, so an old ZIP never leaks it."""
    folder = course.path(config.GENERATED, "export")
    records = [r for p in folder.glob("*.json") if isinstance(r := read_json(p), dict)] if folder.is_dir() else []
    now = _public(course)
    kept = None
    for record in sorted(records, key=lambda r: r["createdAt"], reverse=True):
        path = zip_path(course, record["job"])
        if kept is None and path.is_file() and all(set(record["holds"][k]) <= now[k] for k in now):
            kept = {**{k: record[k] for k in ("job", "createdAt", "base")}, "size": path.stat().st_size}
        else:
            unlink_output(path)
            unlink_output(_record(course, record["job"]))
    return kept


def _public(course: Course) -> dict[str, set[str]]:
    return {
        "decks": {d["id"] for d in course.visible_decks()}, "videos": {v["id"] for v in course.manifest()["videos"]},
        "exams": {e.id for e in list_exams(course) if not e.info().get("hidden")},
    }  # fmt: skip


def _build_reader(out: Path, base: str, progress: Progress) -> None:
    web = config.ROOT / "apps" / "web"
    vite = web / "node_modules" / "vite" / "bin" / "vite.js"
    node = shutil.which("node")
    if not node or not vite.is_file():
        raise JobError("這台電腦缺少產生網站要用的元件（Node.js 或前端套件），請重新安裝 Marginalia 後再試")
    env = {**os.environ, "VITE_MARGINALIA_MODE": "static", "VITE_BASE_PATH": base}
    with tempfile.TemporaryFile() as log:
        build = subprocess.Popen(
            [node, str(vite), "build", "--outDir", str(out), "--emptyOutDir", "--logLevel", "error"],
            cwd=web, env=env, stdout=log, stderr=log,
        )  # fmt: skip
        try:
            while build.poll() is None:
                progress(0.1, "製作網站")  # raises when the job was cancelled
                try:
                    build.wait(0.5)
                except subprocess.TimeoutExpired:
                    pass
        finally:
            if build.poll() is None:
                build.kill()
                build.wait()
        if build.returncode:
            log.seek(0)
            raise RuntimeError(f"vite build failed: {log.read()[-2000:].decode(errors='replace')}")


def build_site(course: Course, job: str, options: dict | None = None, progress: Progress = lambda f, m: None) -> Path:
    options = options or {}
    base = options.get("base") or "/"
    if not BASE.fullmatch(base):
        raise JobError("網址路徑要以 / 開頭和結尾，例如 /my-course/")
    # Outside the courses folder: export refuses to write into its own source.
    with tempfile.TemporaryDirectory(prefix="marginalia-export-") as tmp:
        site = Path(tmp) / "site"
        _build_reader(site, base, progress)
        shutil.copyfile(site / "index.html", site / "404.html")
        progress(0.6, "整理筆記和投影片")
        skip = export.Skip.of(options.get("exclude"))
        export.export_courses(site, [course.id], skip=skip)
        data = site / "data" / course.id
        published = read_json(data / "course.json")
        holds = {
            **{k: [e["id"] for e in published[k]] for k in ("decks", "videos")},
            "exams": [e["id"] for e in read_json(data / "exams.json")],
        }  # fmt: skip
        files = sorted(p for p in site.rglob("*") if p.is_file())
        target = zip_path(course, job)
        with atomic_output(target, root=course.gen) as output, zipfile.ZipFile(output, "w", zipfile.ZIP_DEFLATED) as archive:
            for n, path in enumerate(files, 1):
                if n % 20 == 0:
                    progress(0.7 + 0.3 * n / len(files), "壓縮檔案")
                archive.write(path, path.relative_to(site))
        write_json(_record(course, job), {
            "job": job, "createdAt": datetime.now().astimezone().isoformat(timespec="seconds"), "base": base, "holds": holds,
        })  # fmt: skip
    # This one replaces the others because it was made last, not because its clock says so.
    for other in target.parent.glob("*.json"):
        if other.stem != job:
            unlink_output(zip_path(course, other.stem))
            unlink_output(other)
    latest(course)  # and it goes too when something in it was hidden or deleted meanwhile
    return target
