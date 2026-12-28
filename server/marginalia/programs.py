"""The other programs the server runs: LibreOffice, Poppler, FFmpeg, Node.js and the model CLIs.

A course folder holds files from anywhere, so nothing in it may decide what runs. Two rules, for every call:

- start the full path from `find`, never a bare name: with `.` on the PATH, and always on Windows, a bare name also
  finds a program in the working directory;
- pass `cwd=CWD` (or an empty folder just made): programs read settings, plug-ins and libraries from there, and a
  launcher script looks its own interpreter up there.
"""

from __future__ import annotations

import os
import shutil
from pathlib import Path

CWD = Path(__file__).resolve().parent  # this package: as trusted as the code that is running


def find(*names: str) -> str | None:
    """The full path of the first of `names` on the PATH, ignoring entries relative to the working directory."""
    folders = [f for f in os.environ.get("PATH", os.defpath).split(os.pathsep) if os.path.isabs(f)]
    for name in names:
        for folder in folders:
            if found := shutil.which(os.path.join(folder, name)):
                return found
    return None
