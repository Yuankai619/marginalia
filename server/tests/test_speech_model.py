"""Downloads run for real, from a small Hub in this process, so what ends them is tested as well."""

import asyncio
import contextlib
import errno
import json
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import huggingface_hub.constants
import pytest

from marginalia import cancel, config, media, speech_model, transcribe
from marginalia.errors import JobError
from marginalia.jobs import JobRunner
from marginalia.recordings import analyze
from marginalia.recordings import store as recordings
from marginalia.speech_model import fetch  # before conftest.py replaces it

REPO, COMMIT, SIZE = "someone/some-model", "c" * 40, 24_000_000
MB = bytes(1_000_000)


class Hub(ThreadingHTTPServer):
    """Has one model of 24 MB. Stops after 11 of them until `resume`, and drops the connection there if `drop`. The Hub
    library counts in steps of 10 MB."""

    daemon_threads = True

    def __init__(self):
        super().__init__(("127.0.0.1", 0), Handler)
        self.paused, self.resume, self.drop, self.sent, self.requests = threading.Event(), threading.Event(), False, 0, []

    def handle_error(self, request, client_address):
        pass  # clients are cut off on purpose


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def reply(self, size, **headers):
        self.send_response(200)
        for name, value in {"Content-Length": size, **headers}.items():
            self.send_header(name.replace("_", "-"), str(value))
        self.end_headers()

    def do_HEAD(self):
        self.do_GET()

    def do_GET(self):
        hub = self.server
        hub.requests.append(self.path)
        if self.path.startswith("/api/"):
            files = {"config.json": 2, "model.bin": SIZE}
            if "/tree/" in self.path:
                answer = [{"type": "file", "path": name, "size": size, "oid": name[:-1]} for name, size in files.items()]
            else:
                answer = {"id": REPO, "sha": COMMIT, "siblings": [{"rfilename": name} for name in files]}
            body = json.dumps(answer).encode()
            self.reply(len(body), Content_Type="application/json")
        else:
            name = self.path.split("?")[0].rpartition("/")[2]
            body = b"{}" if name == "config.json" else None
            self.reply(SIZE if body is None else 2, ETag=f'"{name[:-1]}"', X_Repo_Commit=COMMIT)
        if self.command == "HEAD":
            return
        if body is not None:
            self.wfile.write(body)
            return
        for part in range(24):
            if part == 11 and not hub.resume.is_set():
                hub.paused.set()
                hub.resume.wait(30)
                if hub.drop:
                    self.close_connection = True
                    return
            self.wfile.write(MB)
            self.wfile.flush()
            hub.sent += 1


@pytest.fixture
def hub(monkeypatch, tmp_path):
    server = Hub()
    threading.Thread(target=server.serve_forever, daemon=True).start()
    monkeypatch.setattr(config, "WHISPER_REVISION", None)
    monkeypatch.setattr(huggingface_hub.constants, "HF_HUB_CACHE", str(tmp_path))  # here, and below in the child
    monkeypatch.setenv("HF_HUB_CACHE", str(tmp_path))
    monkeypatch.setenv("HF_ENDPOINT", f"http://127.0.0.1:{server.server_address[1]}")
    monkeypatch.setenv("HF_TOKEN_PATH", str(tmp_path / "no-token"))
    monkeypatch.delenv("HF_TOKEN", raising=False)
    monkeypatch.delenv("HF_HUB_OFFLINE", raising=False)
    yield server
    server.resume.set()
    server.shutdown()
    server.server_close()


def big_files(folder):
    return [path for path in folder.rglob("*") if path.is_file() and not path.is_symlink() and path.stat().st_size > 1_000_000]


def test_a_download_says_how_far_it_is_and_gives_the_folder(hub, tmp_path):
    shown = []

    def report(message):
        shown.append(message)
        if "10／24 MB" in message:
            hub.resume.set()

    folder = fetch(REPO, report)
    assert "第一次使用，下載語音模型，10／24 MB" in shown
    assert (tmp_path / folder / "model.bin").stat().st_size == SIZE

    shown.clear()
    hub.requests.clear()
    assert fetch(REPO, shown.append) == folder
    assert not shown and not hub.requests


def test_a_cancelled_download_has_stopped(hub, monkeypatch, tmp_path):
    class Cancelled(BaseException):
        pass

    def checkpoint():
        if big_files(tmp_path):
            raise Cancelled

    monkeypatch.setattr(cancel, "checkpoint", checkpoint)
    with pytest.raises(Cancelled):
        fetch(REPO, lambda _: None)
    assert not speech_model.multiprocessing.active_children()
    assert not big_files(tmp_path)

    hub.resume.set()
    time.sleep(1)
    assert hub.sent < 24 and not big_files(tmp_path)


def test_a_download_that_starts_over_says_so(hub):
    shown = []

    def report(message):
        shown.append(message)
        if "10／24 MB" in message and not hub.drop:
            hub.drop = True
            hub.resume.set()
            hub.resume = threading.Event()
        elif "重新下載" in message:
            hub.drop = False
            hub.resume.set()

    fetch(REPO, report)
    assert any(message.startswith("連線中斷，重新下載語音模型") for message in shown)


def test_without_a_connection_it_says_so(hub, monkeypatch):
    monkeypatch.setenv("HF_ENDPOINT", "http://127.0.0.1:9")
    with pytest.raises(JobError, match="檢查網路"):
        fetch(REPO, lambda _: None)


def test_the_reason_of_a_failure_is_found():
    def problem(exc, cause=None):
        exc.__cause__ = cause
        return speech_model._problem(exc)

    assert problem(RuntimeError("failed"), OSError(errno.ENOSPC, "full")) == "space"
    assert problem(RuntimeError("I/O error: No space left on device (os error 28)")) == "space"
    assert problem(RuntimeError("There is not enough space on the disk. (os error 112)")) == "space"
    assert problem(ConnectionError("offline")) == "connection"
    assert problem(ValueError("something else")) is None


def test_what_another_process_downloads_is_kept(hub, tmp_path):
    from filelock import FileLock

    blobs, locks = tmp_path / "models--someone--some-model" / "blobs", tmp_path / ".locks" / "models--someone--some-model"
    blobs.mkdir(parents=True)
    locks.mkdir(parents=True)
    (blobs / "left.12345678.incomplete").touch()
    (blobs / "busy.12345678.incomplete").touch()
    with FileLock(locks / "busy.lock"):
        speech_model._remove_partial(REPO)
    assert [path.name for path in blobs.iterdir()] == ["busy.12345678.incomplete"]


@pytest.fixture
def lecture(course, hub, monkeypatch):
    monkeypatch.setattr(speech_model, "fetch", fetch)
    monkeypatch.setattr(config, "GPU", False)
    monkeypatch.setattr(config, "WHISPER_MODEL", REPO)
    monkeypatch.setattr(media, "extract_audio", lambda source, wav, root: wav.parent.mkdir(parents=True, exist_ok=True))
    (course.materials / "a.mp4").write_bytes(b"x")
    course.save_manifest({"decks": [], "videos": [{"id": "a", "source": "materials/a.mp4"}]})
    return course


def test_a_job_counts_as_cancelled_once_the_download_has_stopped(lecture, monkeypatch):
    kill, seen = speech_model.multiprocessing.process.BaseProcess.kill, []

    async def run():
        runner = JobRunner()
        job = (await runner.create(lecture, "transcribe"))["id"]
        task = runner.tasks[job]

        def slowly(process):
            time.sleep(0.5)
            seen.append((runner.get(job)["state"], runner.get(job)["message"], runner.cpu.locked()))
            kill(process)

        monkeypatch.setattr(speech_model.multiprocessing.process.BaseProcess, "kill", slowly)
        while "10／24 MB" not in runner.get(job)["message"]:
            await asyncio.sleep(0.05)
        await runner.cancel(job)
        await asyncio.wait_for(task, 20)
        return runner.get(job)["state"], runner.cpu.locked()

    assert asyncio.run(run()) == ("cancelled", False)
    assert seen == [("running", "取消中，等待目前步驟結束", True)]
    assert not speech_model.multiprocessing.active_children()


def test_the_downloaded_folder_is_loaded_and_the_name_is_kept(lecture, hub, monkeypatch):
    hub.resume.set()
    loaded = []

    def decode(device, wav, model, prompt):
        loaded.append(model)
        yield "info", "en", 8.0

    monkeypatch.setattr(transcribe, "_decode", decode)
    assert transcribe.transcribe_video(lecture, "a")["model"] == REPO
    assert loaded == [fetch(REPO, print)] and COMMIT in loaded[0]


def test_a_recording_job_keeps_the_reason(course, monkeypatch):
    monkeypatch.setattr(recordings, "load", lambda _: {"course": course.id})
    monkeypatch.setattr(analyze, "publish", lambda *_: "a")
    monkeypatch.setattr(analyze, "samples", lambda *_: contextlib.nullcontext([]))
    monkeypatch.setattr(analyze.diarize, "windows", lambda *_: [])
    monkeypatch.setattr(analyze.diarize, "cluster", lambda _: None)
    monkeypatch.setattr(type(course), "transcript", lambda *_: None)

    def decode(*_):
        raise JobError(speech_model.PROBLEMS["space"])

    monkeypatch.setattr(analyze.speech, "decode", decode)
    with pytest.raises(JobError, match="錄製已保留。磁碟空間不足"):
        analyze.process(course, "r", lambda *_: None)
