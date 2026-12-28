"""Path names that come from outside: a ZIP, an upload, a request, the tutor.

They are judged as text, before anything asks the file system about them. On Windows, merely resolving `//host/share/x`
connects to that host and may send it the user's login. The rules are those of Windows on every system: a course may
be opened on another one, and the tests hold everywhere.
"""

from __future__ import annotations

import re
from pathlib import PurePath, PurePosixPath

_DEVICE = re.compile(r"(con|prn|aux|nul|conin\$|conout\$|(com|lpt)[0-9¹²³]) *(\..*)?", re.IGNORECASE)


def reserved(part: str) -> bool:
    """Windows gives these to devices, whatever folder or suffix they have."""
    return _DEVICE.fullmatch(part) is not None


def relative(name: str) -> PurePosixPath:
    """`name` as a path below some folder; raises ValueError for anything that could lead elsewhere."""
    if "\\" in name or "\0" in name or name.startswith("/"):
        raise ValueError(f"不安全的路徑：{name!r}")
    for part in name.split("/"):
        # Windows drops dots and spaces at the end, so `.. ` is `..`; a drive in any part starts over from there.
        if (part not in {"", "."} and not part.strip(". ")) or re.match("[A-Za-z]:", part) or reserved(part):
            raise ValueError(f"不安全的路徑：{name!r}")
    return PurePosixPath(name)


def check_below(root: PurePath, path: PurePath) -> None:
    """Raises ValueError unless `path` is on the drive or network share of `root` and has no `..`: only then may it be
    resolved, to see where it really leads."""
    if path.anchor.casefold() != root.anchor.casefold() or ".." in path.parts:
        raise ValueError(f"路徑超出允許範圍：{path}")
