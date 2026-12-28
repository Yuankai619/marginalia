"""Backend process of the desktop app (`marginalia desktop`, docs/desktop.md).

The app starts this as a child and talks to it over pipes before any HTTP:

- stdin, first line: `{"token": "<secret>"}`. A pipe keeps the token out of the command line, the environment
  (which model CLIs would inherit) and the disk.
- stdout, one line once the server accepts requests: `{"port": 49152, "ffmpeg": "/usr/bin/ffmpeg"}`. The port
  is chosen by the system and bound here, so no other program can take it in between. `ffmpeg` is the one this
  backend uses (the bundled one when none is installed); the app plays recordings with it.
- stdin closing means the app is gone, however it ended: stop serving, then end this process and its children.
"""

from __future__ import annotations

import contextlib
import json
import os
import signal
import socket
import threading
import time

import uvicorn

from .api import create_app
from .media import ffmpeg_exe

GRACE = 5.0  # seconds for requests and job bookkeeping; a thread at work cannot be interrupted, so it is not waited for


def read_token(line: str) -> str:
    try:
        token = json.loads(line)["token"]
    except (ValueError, KeyError, TypeError) as exc:
        raise SystemExit("desktop: expected {\"token\": ...} on stdin") from exc
    if not isinstance(token, str) or len(token) < 32 or not token.isascii():
        raise SystemExit("desktop: the token must be at least 32 ASCII characters")
    return token


def _take_stdin():
    """The app's pipe, no longer as standard input. Children get that one, and on Windows a Python that starts with it
    hangs for as long as watch() below is reading from the pipe."""
    pipe = os.fdopen(os.dup(0), encoding="utf-8")
    nothing = os.open(os.devnull, os.O_RDONLY)
    os.dup2(nothing, 0)
    os.close(nothing)
    return pipe


class Server(uvicorn.Server):
    """Announces the port once requests are accepted."""

    async def startup(self, sockets: list[socket.socket] | None = None) -> None:
        await super().startup(sockets)
        if self.started and sockets:
            try:
                ffmpeg = ffmpeg_exe()
            except RuntimeError:  # neither installed nor bundled for this platform
                ffmpeg = None
            print(json.dumps({"port": sockets[0].getsockname()[1], "ffmpeg": ffmpeg}), flush=True)


def _end_group() -> None:
    """End this process and what it started (soffice, ffmpeg, model CLIs). For the main thread."""
    if os.name == "posix" and os.getpgrp() == os.getpid():
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        with contextlib.suppress(OSError):
            os.killpg(0, signal.SIGTERM)
    os._exit(0)


def _end_group_now() -> None:
    """The same from another thread while the main one is stuck. Only the main thread may change what a signal does, so
    this process goes down with the group: asked first, which lets the others tidy up, then without a choice."""
    if os.name == "posix" and os.getpgrp() == os.getpid():
        with contextlib.suppress(OSError):
            os.killpg(0, signal.SIGTERM)
            time.sleep(1)
            os.killpg(0, signal.SIGKILL)
    os._exit(0)


def main() -> None:
    if os.name == "posix" and os.getpgrp() != os.getpid():
        os.setpgid(0, 0)
    app = _take_stdin()
    token = read_token(app.readline())
    # No browser page may call this backend, so no origin besides its own is allowed.
    os.environ["MARGINALIA_ALLOWED_ORIGINS"] = ""
    listener = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    listener.bind(("127.0.0.1", 0))
    server = Server(uvicorn.Config(create_app(token=token), log_level="warning", access_log=False,
                                   timeout_graceful_shutdown=2))

    def watch() -> None:
        while app.read(4096):
            pass
        server.should_exit = True
        timer = threading.Timer(GRACE, _end_group_now)
        timer.daemon = True
        timer.start()

    threading.Thread(target=watch, daemon=True).start()
    server.run(sockets=[listener])
    _end_group()
