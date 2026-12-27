from __future__ import annotations

import os
import signal
import threading
import time

import pytest

from marginalia import config, gpu, media, transcribe
from marginalia.store import read_json


# Child processes import these by name, so they stay at module level.
def ok(device):
    yield device
    yield os.getpid()


def no_memory(device):
    yield "partial"
    if device == "cuda":
        raise RuntimeError("CUDA failed with error out of memory")
    yield device


def no_library(device):
    if device == "cuda":
        raise RuntimeError("Library libcublas.so.12 is not found or cannot be loaded")
    yield device


def crash(device):
    if device == "cuda":
        os.kill(os.getpid(), signal.SIGABRT)
    yield device


def broken(device):
    yield device
    raise ValueError("bad audio")


def slow(device):
    yield os.getpid()
    time.sleep(60)


def speech(device, wav, model, threads, prompt):
    yield "info", "en", 8.0
    yield "segment", 0.0, 2.0, " first "
    if device == "cuda":
        raise RuntimeError("CUDA failed with error out of memory")
    yield "segment", 2.0, 4.0, "second"


@pytest.fixture(autouse=True)
def fast(monkeypatch, tmp_path):
    monkeypatch.setattr(gpu, "RETRY_SECONDS", 0)
    monkeypatch.setenv("MARGINALIA_GPU_LOCK", str(tmp_path / "gpu.lock"))


def collect(work):
    items, starts = [], []

    def start(device):
        starts.append(device)
        items.clear()

    return gpu.run(work, on_item=items.append, on_start=start), items, starts


def alive(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    return True


def test_work_runs_in_a_child_that_is_gone_afterwards():
    device, items, _ = collect(ok)
    assert device == items[0] == "cuda"
    assert items[1] != os.getpid() and not alive(items[1])


def test_full_card_is_retried_then_falls_back_without_partial_results():
    device, items, starts = collect(no_memory)
    assert device == "cpu"
    assert starts == ["cuda"] * gpu.RETRIES + ["cpu"]
    assert items == ["partial", "cpu"]


@pytest.mark.parametrize("work", [no_library, crash])
def test_unusable_gpu_falls_back_at_once(work):
    device, items, starts = collect(work)
    assert (device, items, starts) == ("cpu", ["cpu"], ["cuda", "cpu"])


def test_a_failure_on_both_devices_is_reported():
    with pytest.raises(gpu.WorkFailed, match="bad audio"):
        collect(broken)


def test_cancelling_stops_the_child():
    pids = []

    def cancel(pid):
        pids.append(pid)
        raise KeyboardInterrupt

    started = time.monotonic()
    with pytest.raises(KeyboardInterrupt):
        gpu.run(slow, on_item=cancel, on_start=lambda _: None)
    assert time.monotonic() - started < 20
    assert not alive(pids[0])


def test_one_run_at_a_time():
    waits = []
    holding, release = threading.Event(), threading.Event()

    def hold():
        with gpu._exclusive(lambda: None):
            holding.set()
            release.wait(10)

    thread = threading.Thread(target=hold)
    thread.start()
    assert holding.wait(5)

    def wait():
        waits.append(1)
        release.set()

    gpu.run(ok, on_item=lambda _: None, on_start=lambda _: None, on_wait=wait)
    thread.join()
    assert waits


def test_transcript_from_a_fallback_has_no_duplicates(course, monkeypatch):
    monkeypatch.setattr(config, "GPU", True)
    monkeypatch.setattr(transcribe, "_decode", speech)
    monkeypatch.setattr(media, "extract_audio", lambda source, wav, root: wav.parent.mkdir(parents=True, exist_ok=True))
    (course.materials / "a.mp4").write_bytes(b"x")
    course.save_manifest({"decks": [], "videos": [{"id": "a", "source": "materials/a.mp4"}]})
    messages = []
    transcribe.transcribe_video(course, "a", lambda _, message: messages.append(message))
    saved = read_json(course.video_path("a", "transcript.json"))
    assert [s["text"] for s in saved["segments"]] == ["first", "second"]
    assert saved["duration"] == 8.0
    assert any("處理器" in message for message in messages)
