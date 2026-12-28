"""Puts a short recording through the backend of a packed app, as the app itself does, with real models:

    uv run --no-project --python 3.12 --with imageio-ffmpeg==0.8.0 apps/desktop/release/try_recording.py dist/….tar.gz speech.wav

Importing the packages says little about whether FFmpeg, Whisper and the speaker models run on a system. Uses nothing
of this repository's own Python environment. Downloads the smallest Whisper model.
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

import imageio_ffmpeg

WINDOWS = sys.platform == "win32"
TOKEN, WRITER = "t" * 32, "a" * 32
# As in crates/marginalia-capture/src/encode.rs.
ENCODE = ["-c:a", "aac", "-b:a", "96k", "-movflags", "empty_moov+default_base_moof+frag_keyframe+skip_trailer",
          "-frag_duration", "1000000", "-f", "mp4"]
TIME_LIMIT = 900


class Backend:
    """Started like in crates/marginalia-backend/src/process.rs."""

    def __init__(self, folder: Path, tools: Path, courses: Path) -> None:
        python = folder / ("python/python.exe" if WINDOWS else "python/bin/python3")
        environment = {name: value for name, value in os.environ.items() if not name.startswith(("PYTHON", "VIRTUAL_ENV"))}
        environment |= {
            "PYTHONPATH": str(folder / "packages"), "PYTHONUTF8": "1", "PYTHONDONTWRITEBYTECODE": "1",
            "MARGINALIA_COURSES": str(courses), "MARGINALIA_WHISPER_MODEL": "tiny", "PATH": str(tools),
        }
        self.process = subprocess.Popen([python, "-P", "-s", "-u", "-m", "marginalia", "desktop"], env=environment,
                                        cwd=python.parent, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.process.stdin.write(json.dumps({"token": TOKEN}) + "\n")
        self.process.stdin.flush()
        ready = self.process.stdout.readline()
        if not ready:
            raise SystemExit("the backend did not start")
        self.address = f"http://127.0.0.1:{json.loads(ready)['port']}"

    def ask(self, method: str, path: str, body: bytes | dict | None = None):
        data = json.dumps(body).encode() if isinstance(body, dict) else body
        kind = "application/json" if isinstance(body, dict) else "application/octet-stream"
        request = urllib.request.Request(self.address + path, data, method=method, headers={
            "Authorization": f"Bearer {TOKEN}", "X-Recording-Writer": WRITER, "Content-Type": kind})
        try:
            with urllib.request.urlopen(request, timeout=60) as response:
                return json.load(response)
        except urllib.error.HTTPError as error:
            raise SystemExit(f"{method} {path}: {error.code} {error.read().decode()}") from error


def record(backend: Backend, recording: bytes) -> dict:
    session = backend.ask("POST", "/api/recordings", {"kind": "audio", "format": "mp4"})
    path = f"/api/recordings/{session['id']}"
    half = len(recording) // 2
    for index, part in enumerate((recording[:half], recording[half:])):
        backend.ask("PUT", f"{path}/chunks/{index}", part)
    backend.ask("POST", f"{path}/finish", {"chunks": 2})
    started, shown = time.monotonic(), None
    while (session := backend.ask("GET", path))["state"] == "processing":
        if session["job"] and (message := backend.ask("GET", f"/api/jobs/{session['job']}")["message"]) != shown:
            shown = message
            print(f"{time.monotonic() - started:5.1f} s  {message}", flush=True)
        if time.monotonic() - started > TIME_LIMIT:
            raise SystemExit("the recording was not finished in time")
        time.sleep(0.5)
    if session["state"] != "ready":
        raise SystemExit(f"the recording failed: {backend.ask('GET', f"/api/jobs/{session['job']}")}")
    print(f"{time.monotonic() - started:5.1f} s  ready", flush=True)
    return backend.ask("GET", f"{path}/result")


def main() -> None:
    archive, speech = map(Path, sys.argv[1:])
    sys.stdout.reconfigure(encoding="utf-8")
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as temp:
        with tarfile.open(archive) as tar:
            tar.extractall(Path(temp, "app"), filter="tar")
        app = next(Path(temp, "app").iterdir())
        folder = app / ("Contents/Resources/backend" if app.suffix == ".app" else "backend")
        tools = Path(temp, "tools")
        tools.mkdir()
        ffmpeg = tools / ("ffmpeg.exe" if WINDOWS else "ffmpeg")
        shutil.copy2(imageio_ffmpeg.get_ffmpeg_exe(), ffmpeg)
        recording = subprocess.run([ffmpeg, "-v", "error", "-i", speech, *ENCODE, "pipe:1"], check=True,
                                   stdout=subprocess.PIPE).stdout
        backend = Backend(folder, tools, Path(temp, "courses"))
        try:
            result = record(backend, recording)
        finally:
            backend.process.stdin.close()
            backend.process.wait(30)
    for segment in result["segments"]:
        print(segment.get("speaker"), segment["text"])
    text = " ".join(segment["text"] for segment in result["segments"]).lower()
    missing = [word for word in ("meeting", "question", "server", "message") if word not in text]
    speakers = {speaker["id"] for speaker in result["speakers"]}
    # A few words may stay without a speaker, but both must have said something.
    heard = {segment.get("speaker") for segment in result["segments"] if segment["text"].strip()} & speakers
    if len(speakers) != 2 or heard != speakers or missing:
        raise SystemExit(f"speakers {sorted(speakers)}, with words {sorted(heard)}, words not heard: {missing}")
    print("the packed backend transcribes a recording and tells its speakers apart")


if __name__ == "__main__":
    main()
