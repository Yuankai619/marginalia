"""The read-only reader, built ahead of time, for exporting a course where there is no Node.js to build it.

The container image and the desktop app each bring one static build made for the placeholder address BASE. Installing it
means copying the files its build listed and writing the real address in BASE's place. MARGINALIA_STATIC_DIST points at
that build; without it, callers use Vite.

The copy ends up in a ZIP the user publishes, so nothing may come along by accident: not a leftover in the folder, not
what a link points to, and no course content that `export.freeze` did not put there.
"""

from __future__ import annotations

import json
import os
import shutil
from pathlib import Path, PurePosixPath

from . import config
from .store import read_pinned

BASE = "/__MARGINALIA_BASE__/"  # VITE_BASE_PATH of the prebuilt reader
FILES = "files.json"  # what the reader consists of, written after its build by scripts/list-files.mjs


def _listed(built: Path) -> list[PurePosixPath]:
    """The reader's files. Raises ValueError when the list, or the folder, could bring anything else."""
    courses = config.COURSES_DIR.resolve()
    if built.is_relative_to(courses) or courses.is_relative_to(built):
        raise ValueError("the reader and the courses overlap")
    if any(os.path.lexists(built / name) for name in ("data", "files")):
        raise ValueError("the reader already has course content")
    listed = json.loads(read_pinned(built / FILES) or b"{}")
    names = [PurePosixPath(name) for name in listed.get("files", [])]
    for name in names:
        if name.is_absolute() or not name.parts or any(part == ".." or set(part) & set("\\:") for part in name.parts):
            raise ValueError(f"not a file of the reader: {name}")
    if PurePosixPath("index.html") not in names:
        raise ValueError("the reader has no list of its files")
    return names


def install(out: Path, base: str) -> bool:
    """Write a reader served from `base` to `out`, replacing it; False when this installation has no prebuilt one.

    `base` goes into HTML and JavaScript as it is: the caller must only pass a plain URL path such as /my-course/.
    Raises when the prebuilt reader is incomplete or holds anything it should not.
    """
    value = os.environ.get("MARGINALIA_STATIC_DIST")
    if not value:
        return False
    built = Path(value).resolve()
    names = _listed(built)
    shutil.rmtree(out, ignore_errors=True)
    for name in names:
        data = read_pinned(built / name)  # refuses links
        if data is None:
            raise ValueError(f"missing from the reader: {name}")
        if name.suffix in {".html", ".js", ".css", ".json"}:
            data = data.replace(BASE.encode(), base.encode())
        target = out / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data)
    return True
