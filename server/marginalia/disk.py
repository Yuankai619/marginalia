"""Keep free space on a shared disk: refuse request bodies that would eat into the reserve.

Counted from the first byte, because a recording arrives as many small parts. Small JSON bodies always pass, so notes
can still be saved and files deleted on a full disk. Jobs are not covered: what they write is bounded by their input.
"""

from __future__ import annotations

import os
import shutil

from fastapi import FastAPI
from starlette.requests import Request
from starlette.responses import JSONResponse

from . import config

GB = 1000**3
SMALL_JSON = 1024 * 1024


def reserve() -> int:
    """Bytes that must stay free; 0 (the default) turns the check off."""
    return int(float(os.environ.get("MARGINALIA_MIN_FREE_GB") or 0) * GB)


def _needed(request: Request) -> int | None:
    """Bytes the body will take on disk, or None when its size is not declared."""
    if "chunked" in request.headers.get("transfer-encoding", "").lower():
        return None
    try:
        size = int(request.headers.get("content-length") or 0)
    except ValueError:
        return None
    kind = request.headers.get("content-type", "").split(";")[0].strip().lower()
    if kind == "application/json" and size <= SMALL_JSON:
        return 0
    return 2 * size if kind == "multipart/form-data" else size  # a multipart file is spooled, then copied


def install(app: FastAPI) -> None:
    keep = reserve()
    if not keep:
        return
    claimed = 0  # by requests still being handled; one event loop, so checking and claiming cannot interleave

    @app.middleware("http")
    async def keep_disk_space(request: Request, call_next):
        nonlocal claimed
        if request.method not in {"POST", "PUT", "PATCH"}:
            return await call_next(request)
        need = _needed(request)
        if need is None:
            return JSONResponse({"detail": "需要 Content-Length"}, 411)
        if need and shutil.disk_usage(config.COURSES_DIR).free - claimed - need < keep:
            return JSONResponse({"detail": "伺服器的磁碟空間不足，請先刪除不需要的檔案"}, 507)
        claimed += need
        try:
            return await call_next(request)
        finally:
            claimed -= need
