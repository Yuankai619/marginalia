"""The `export` job: one course as a complete read-only website in a ZIP, without needing the command line.

Same output as `pnpm build` for one course, but built in a private folder so it never touches apps/web/dist.

One rule keeps private content out: a ZIP only ever holds what the user confirmed. They are shown `contents` and get
its `version`; the job is refused when the course has another version by then, freezes that version before anything
slow starts, and a finished ZIP is handed out only while the course would still give exactly the same site.
"""

from __future__ import annotations

import json
import logging
import os
import re
import shutil
import subprocess
import tempfile
import zipfile
from collections.abc import Callable
from datetime import datetime
from pathlib import Path, PurePosixPath

from pydantic import (
    BaseModel,
    ConfigDict,
    ValidationError,
    field_validator,
)

from . import config, export, programs
from .errors import JobError
from .store import (
    Course,
    atomic_output,
    read_json,
    read_pinned,
    unlink_output,
    write_json,
)

Progress = Callable[[float, str], None]
log = logging.getLogger(__name__)
PLACEHOLDER = "/__marginalia_base__/"  # apps/desktop/scripts/build-reader.mjs
READER_FILES = "files.json"  # written by the same script: what the reader consists of
BASE = re.compile(r"/(?:[A-Za-z0-9._~-]+/)*")


def zip_path(course: Course, job: str) -> Path:
    return course.path(config.GENERATED, "export", f"{job}.zip")


def _record(course: Course, job: str) -> Path:
    return zip_path(course, job).with_suffix(".json")


class Exclude(BaseModel):
    """What the user left out. Unknown keys are refused: ignoring one would publish what it was meant to keep back."""

    model_config = ConfigDict(extra="forbid", strict=True)
    transcripts: bool = False
    speakerNotes: bool = False
    edited: bool = False
    editedSections: bool = False
    exams: list[str] = []


class Options(BaseModel):
    """An export job's options: exactly what the user confirmed (`version` and `videoUrls` as GET …/export gave them)."""

    model_config = ConfigDict(extra="forbid", strict=True)
    version: str
    videoUrls: dict[str, str] = {}
    base: str = "/"
    exclude: Exclude = Exclude()

    @field_validator("base")
    @classmethod
    def _folder(cls, value: str) -> str:
        if not BASE.fullmatch(value):
            raise ValueError("base must be / or plain folder names between slashes")
        return value

    def agreed(self) -> tuple[str, dict]:
        return self.version, export.public_urls(self.videoUrls)


def confirm(course: Course, options: object) -> None:
    """Raises export.Changed unless the course is still what the user agreed to publish."""
    if export.look(course).offer() != Options.model_validate(options).agreed():
        raise export.Changed(export.RECONFIRM)


def latest(course: Course) -> dict | None:
    """The last export that may still be handed out: {job, createdAt, base, size}. One that is no longer what an export
    with the same choices would give (anything in it was edited, hidden or deleted) is removed here."""
    folder = course.path(config.GENERATED, "export")
    records = [r for p in folder.glob("*.json") if isinstance(r := read_json(p), dict)] if folder.is_dir() else []
    kept = None
    for record in sorted(records, key=lambda r: r["createdAt"], reverse=True):
        path = zip_path(course, record["job"])
        if kept is None and path.is_file() and _current(course, record):
            kept = {**{k: record[k] for k in ("job", "createdAt", "base")}, "size": path.stat().st_size}
        else:
            unlink_output(path)
            unlink_output(_record(course, record["job"]))
    return kept


def _current(course: Course, record: dict) -> bool:
    try:
        skip = export.Skip.of(Exclude.model_validate(record["exclude"]).model_dump())
        return export.look(course, skip).content() == record["content"]
    except (KeyError, ValueError, TypeError, OSError) as exc:  # can't be checked, so it isn't handed out
        log.warning("dropping export %s: %s", record.get("job"), exc)
        return False


def _reader_files(built: Path) -> list[PurePosixPath]:
    """What the reader's build says it consists of. Raises ValueError when that, or its folder, could hold more."""
    courses = config.COURSES_DIR.resolve()
    if built.is_relative_to(courses) or courses.is_relative_to(built):
        raise ValueError("the reader and the courses overlap")
    # Course content goes there: from anywhere but `export.freeze` it was not confirmed by the user.
    if any(os.path.lexists(built / name) for name in ("data", "files")):
        raise ValueError("the reader already has course content")
    listed = json.loads(read_pinned(built / READER_FILES) or b"{}")
    names = [PurePosixPath(name) for name in listed.get("files", [])]
    for name in names:
        if name.is_absolute() or not name.parts or any(part == ".." or set(part) & set('\\:') for part in name.parts):
            raise ValueError(f"not a file of the reader: {name}")
    if PurePosixPath("index.html") not in names:
        raise ValueError("the reader has no list of its files")
    return names


def _copy_reader(built: Path, out: Path, base: str) -> None:
    """The desktop app has no Node.js: it brings a reader built for PLACEHOLDER, which only needs its address. Copies
    the listed files and nothing else that may be in the folder; `read_pinned` refuses links."""
    built = built.resolve()
    for name in _reader_files(built):
        data = read_pinned(built / name)
        if data is None:
            raise ValueError(f"missing from the reader: {name}")
        if name.suffix in {".html", ".js", ".css", ".json"}:
            data = data.replace(PLACEHOLDER.encode(), base.encode())
        target = out / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data)


def _build_reader(out: Path, base: str, progress: Progress) -> None:
    if built := os.environ.get("MARGINALIA_READER"):
        progress(0.1, "製作網站")
        try:
            _copy_reader(Path(built), out, base)
        except (OSError, ValueError, TypeError, AttributeError) as exc:
            log.error("reader refused: %s", exc)
            raise JobError("這個版本附的網站檔案不完整或被改過，請重新安裝 Marginalia 後再試") from exc
        return
    web = config.ROOT / "apps" / "web"
    vite = web / "node_modules" / "vite" / "bin" / "vite.js"
    node = programs.find("node")
    if not node or not vite.is_file():
        raise JobError("這台電腦缺少產生網站要用的元件（Node.js 或前端套件），請重新安裝 Marginalia 後再試")
    env = {**os.environ, "VITE_MARGINALIA_MODE": "static", "VITE_BASE_PATH": base}
    with tempfile.TemporaryFile() as output:
        build = subprocess.Popen(
            [node, str(vite), "build", "--outDir", str(out), "--emptyOutDir", "--logLevel", "error"],
            cwd=web, env=env, stdout=output, stderr=output,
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
            output.seek(0)
            raise RuntimeError(f"vite build failed: {output.read()[-2000:].decode(errors='replace')}")


def build_site(course: Course, job: str, options: dict | None = None, progress: Progress = lambda f, m: None) -> Path:
    """Freeze what the user confirmed, then build the reader around it. Nothing is read from the course after that."""
    try:
        chosen = Options.model_validate(options)
    except ValidationError as exc:
        raise JobError("這個匯出沒有確認過的內容清單，請從「匯出網站」重新開始") from exc
    exclude = chosen.exclude.model_dump()
    # Outside the courses folder: export refuses to write into its own source.
    with tempfile.TemporaryDirectory(prefix="marginalia-export-") as tmp:
        # Its real path: on macOS $TMPDIR is behind a link, and writing through one is refused.
        private = Path(tmp).resolve()
        frozen, site = private / "frozen", private / "site"
        frozen.mkdir()
        progress(0.02, "整理筆記和投影片")
        try:
            published = export.freeze(course, frozen, export.Skip.of(exclude), confirmed=chosen.agreed())
        except export.Changed as exc:
            raise JobError(str(exc)) from exc
        export.write_courses(frozen, [published.line])
        _build_reader(site, chosen.base, progress)
        shutil.copyfile(site / "index.html", site / "404.html")
        files = sorted((p, root) for root in (frozen, site) for p in root.rglob("*") if p.is_file())
        target = zip_path(course, job)
        with atomic_output(target, root=course.gen) as output, zipfile.ZipFile(output, "w", zipfile.ZIP_DEFLATED) as archive:
            for n, (path, root) in enumerate(files, 1):
                if n % 20 == 0:
                    progress(0.7 + 0.3 * n / len(files), "壓縮檔案")
                archive.write(path, path.relative_to(root))
        write_json(_record(course, job), {
            "job": job, "createdAt": datetime.now().astimezone().isoformat(timespec="seconds"), "base": chosen.base,
            "exclude": exclude, "content": published.content(),
        })  # fmt: skip
    # This one replaces the others because it was made last, not because its clock says so.
    for other in target.parent.glob("*.json"):
        if other.stem != job:
            unlink_output(zip_path(course, other.stem))
            unlink_output(other)
    if latest(course) is None:
        raise JobError("製作期間課程內容有變動，這份網站已經過期，請重新匯出")
    return target
