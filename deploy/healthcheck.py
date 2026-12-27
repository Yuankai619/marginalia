"""Container health check. A server that stays unresponsive is killed, so the restart policy brings it back."""

import os
import signal
import time
import urllib.request
from pathlib import Path

STATE = Path("/tmp/marginalia-unhealthy-since")
GIVE_UP_SECONDS = 300


def server_pid() -> int | None:
    """The process tini started; signalling PID 1 with SIGKILL from inside the container has no effect."""
    for entry in Path("/proc").iterdir():
        if entry.name.isdigit():
            try:
                if (entry / "stat").read_text().rsplit(")", 1)[1].split()[1] == "1" and b"uvicorn" in (entry / "cmdline").read_bytes():
                    return int(entry.name)
            except OSError:
                continue
    return None


try:
    with urllib.request.urlopen("http://127.0.0.1:8765/login", timeout=8) as response:
        response.read()
    STATE.unlink(missing_ok=True)
except Exception as exc:  # noqa: BLE001
    if not STATE.exists():
        STATE.touch()
    elif time.time() - STATE.stat().st_mtime > GIVE_UP_SECONDS and (pid := server_pid()):
        STATE.unlink(missing_ok=True)
        os.kill(pid, signal.SIGKILL)
    raise SystemExit(f"unhealthy: {exc}") from None
