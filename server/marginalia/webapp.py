"""Serve the built web app from the backend, so a deployment needs neither Vite nor a second web server.

Off unless MARGINALIA_WEB_DIST points at a build made with VITE_MARGINALIA_MODE=local.
"""

from __future__ import annotations

import os
from pathlib import Path

from fastapi import FastAPI, HTTPException
from fastapi.responses import FileResponse


def install(app: FastAPI) -> None:
    """Add the catch-all page route. Call it after every API route is registered."""
    value = os.environ.get("MARGINALIA_WEB_DIST")
    if not value:
        return
    dist = Path(value).resolve()
    index = dist / "index.html"
    if not index.is_file():
        raise RuntimeError("MARGINALIA_WEB_DIST has no index.html")

    @app.get("/{path:path}", include_in_schema=False)
    async def page(path: str):
        if path.split("/", 1)[0] in {"api", "files"}:
            raise HTTPException(404, "找不到這個網址")
        file = (dist / path).resolve()
        if path and file.is_relative_to(dist) and file.is_file():
            # Vite puts a content hash in every name under assets/.
            cache = "private, max-age=31536000, immutable" if path.startswith("assets/") else "no-cache"
            return FileResponse(file, headers={"Cache-Control": cache, "X-Content-Type-Options": "nosniff"})
        if path.startswith("assets/"):
            raise HTTPException(404, "找不到檔案")
        return FileResponse(index, headers={"Cache-Control": "no-cache"})
