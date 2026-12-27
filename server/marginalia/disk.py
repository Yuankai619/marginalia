"""Keep free space on a shared disk: refuse uploads that would eat into the reserve."""

from __future__ import annotations

import os
import shutil

from starlette.requests import Request
from starlette.responses import JSONResponse

from . import config

GB = 1000**3


def reserve() -> int:
    """Bytes that must stay free; 0 (the default) turns the check off."""
    return int(float(os.environ.get("MARGINALIA_MIN_FREE_GB") or 0) * GB)


def refusal(request: Request, keep: int) -> JSONResponse | None:
    """The response for a body that does not fit, or None. A multipart file is spooled first, so it counts twice."""
    if not keep or request.method not in {"POST", "PUT", "PATCH"}:
        return None
    if "chunked" in request.headers.get("transfer-encoding", "").lower():
        return JSONResponse({"detail": "需要 Content-Length"}, 411)
    try:
        size = int(request.headers.get("content-length") or 0)
    except ValueError:
        return JSONResponse({"detail": "需要 Content-Length"}, 411)
    if size > 1024 * 1024 and shutil.disk_usage(config.COURSES_DIR).free - 2 * size < keep:
        return JSONResponse({"detail": "伺服器的磁碟空間不足，請先刪除不需要的檔案"}, 507)
    return None
