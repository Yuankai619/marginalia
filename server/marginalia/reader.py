"""The read-only reader, built ahead of time, for exporting a course where there is no Node.js to build it.

The container image holds one static build made for the placeholder address BASE. Installing it means copying it and
writing the real address in its place. MARGINALIA_STATIC_DIST points at that build; without it, callers use Vite.
"""

from __future__ import annotations

import os
import shutil
from pathlib import Path

BASE = "/__MARGINALIA_BASE__/"  # VITE_BASE_PATH of the prebuilt reader, see deploy/Dockerfile


def install(out: Path, base: str) -> bool:
    """Write a reader served from `base` to `out`, replacing it; False when this installation has no prebuilt one.

    `base` goes into HTML and JavaScript as it is: the caller must only pass a plain URL path such as /my-course/.
    """
    value = os.environ.get("MARGINALIA_STATIC_DIST")
    if not value:
        return False
    shutil.rmtree(out, ignore_errors=True)
    shutil.copytree(value, out)
    for path in out.rglob("*"):
        if path.suffix in {".html", ".js", ".css"}:
            text = path.read_text("utf-8")
            if BASE in text:
                path.write_text(text.replace(BASE, base), "utf-8")
    return True
