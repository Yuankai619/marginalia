from __future__ import annotations

import asyncio
import multiprocessing
import os
import signal
import threading
import time

import numpy as np
import pytest

from marginalia import cancel, config, gpu, media, transcribe
from marginalia.jobs import JobRunner
from marginalia.recordings import diarize, models
from marginalia.recordings import speech as recording_speech
from marginalia.recordings.diarize import Turn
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


def speech(device, wav, model, prompt):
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


def one_line(device, *_):
    yield "info", "en", 8.0
    yield "segment", 0.0, 2.0, "written after cancel"


def silent(device, *_):
    time.sleep(60)
    yield "info", "en", 8.0


@pytest.fixture
def recording(course, monkeypatch):
    monkeypatch.setattr(config, "GPU", True)
    monkeypatch.setattr(media, "extract_audio", lambda source, wav, root: wav.parent.mkdir(parents=True, exist_ok=True))
    (course.materials / "a.mp4").write_bytes(b"x")
    course.save_manifest({"decks": [], "videos": [{"id": "a", "source": "materials/a.mp4"}]})
    return course


async def cancel_when(runner, course, message):
    job = await runner.create(course, "transcribe")
    task = runner.tasks[job["id"]]
    for _ in range(200):
        if message in runner.get(job["id"])["message"]:
            break
        await asyncio.sleep(0.05)
    else:
        raise AssertionError(runner.get(job["id"]))
    await runner.cancel(job["id"])
    return job["id"], task


def test_cancelled_while_queued_for_the_gpu_never_starts(recording, monkeypatch):
    monkeypatch.setattr(transcribe, "_decode", one_line)
    started = []
    monkeypatch.setattr(gpu, "_items", lambda *args: started.append(args) or iter(()))

    async def run():
        runner = JobRunner()
        with gpu._exclusive(lambda: None):
            job, task = await cancel_when(runner, recording, "排隊")
            await asyncio.wait_for(asyncio.shield(task), 10)  # stops without waiting for the card
        return runner.get(job)

    assert asyncio.run(run())["state"] == "cancelled"
    assert not started
    assert recording.transcript("a") is None


def test_cancelling_a_silent_model_stops_it_soon(recording, monkeypatch):
    monkeypatch.setattr(transcribe, "_decode", silent)

    async def run():
        runner = JobRunner()
        job, task = await cancel_when(runner, recording, "載入")
        started = time.monotonic()
        await asyncio.wait_for(asyncio.shield(task), 30)
        return runner.get(job), time.monotonic() - started

    job, seconds = asyncio.run(run())
    assert job["state"] == "cancelled"
    assert seconds < 15
    assert recording.transcript("a") is None
    assert not multiprocessing.active_children()


def test_result_is_not_committed_after_a_cancel(recording, monkeypatch):
    monkeypatch.setattr(gpu, "run", lambda *_, on_item, **__: on_item(("segment", 0, 1, "x")) or "cuda")
    monkeypatch.setattr(cancel, "checkpoint", lambda: (_ for _ in ()).throw(asyncio.CancelledError))
    with pytest.raises(asyncio.CancelledError):
        transcribe.transcribe_video(recording, "a")
    assert recording.transcript("a") is None


def scan_twice(device, pcm, limit):
    yield 0.5, [Turn(0, 1, speaker=device)]
    if device == "cuda":
        raise RuntimeError("Failed to allocate memory for requested buffer of size 1024")
    yield 1.0, [Turn(1, len(pcm) / 16000, speaker=device)]


def clip_twice(device, pcm, spans, model, prompt):
    yield 2.0, "zh", [(0.0, 2.0, "网络", [(0.0, 2.0, "网络")])]
    if device == "cuda":
        raise RuntimeError("CUDA failed with error out of memory")
    yield 4.0, "en", [(2.0, 4.0, "packet", [(2.0, 4.0, "packet")])]


def test_recordings_use_the_shared_gpu_and_drop_a_failed_attempt(recording, monkeypatch):
    monkeypatch.setattr(diarize, "_scan_on", scan_twice)
    monkeypatch.setattr(recording_speech, "_decode", clip_twice)
    pcm = np.zeros(4 * 16000, np.int16)
    waits = []
    with gpu._exclusive(lambda: None):
        work = lambda: waits.append(diarize.windows(pcm, lambda _: None, 4, lambda: waits.append("wait")))
        analysis = threading.Thread(target=work)
        analysis.start()
        time.sleep(1.2)
        assert waits == ["wait"]
    analysis.join(30)
    turns = waits[-1]
    assert [(t.start, t.end, t.speaker) for t in turns] == [(0, 1, "cpu"), (1, 4, "cpu")]
    recording_speech.decode(recording, "a", pcm, turns, lambda *_: None)
    saved = recording.transcript("a")
    assert [s["text"] for s in saved["segments"]] == ["網絡", "packet"]
    assert saved["segments"][1]["words"] == [{"start": 2.0, "end": 4.0, "text": "packet"}]
    assert saved["language"] == "en+zh"


def test_a_cancelled_recording_keeps_no_transcript(recording, monkeypatch):
    monkeypatch.setattr(gpu, "run", lambda *_, on_item, **__: on_item((1.0, "en", [(0, 1, "x", [])])))
    monkeypatch.setattr(cancel, "checkpoint", lambda: (_ for _ in ()).throw(asyncio.CancelledError))
    with pytest.raises(asyncio.CancelledError):
        recording_speech.decode(recording, "a", np.zeros(16000, np.int16), [], lambda *_: None)
    assert recording.transcript("a") is None


def test_only_the_child_process_puts_speaker_models_on_the_gpu(monkeypatch):
    asked = []

    class Session:
        def __init__(self, path, options, providers):
            asked.append(providers[0] if isinstance(providers[0], str) else providers[0][0])

        def get_providers(self):
            return ["CPUExecutionProvider"]  # what ONNX Runtime does when CUDA does not work

    monkeypatch.setattr(models, "weights", lambda name: name)
    monkeypatch.setattr(models.ort, "InferenceSession", Session)
    monkeypatch.setattr(models.ort, "get_available_providers", lambda: ["CUDAExecutionProvider", "CPUExecutionProvider"])
    monkeypatch.setattr(config, "GPU", True)
    monkeypatch.setattr(models, "_device", "auto")
    models.session.cache_clear()
    models.session("campplus")
    models.use("cuda")
    with pytest.raises(RuntimeError, match="cannot use CUDA"):
        models.session("campplus")
    models.session.cache_clear()
    assert asked == ["CPUExecutionProvider", "CUDAExecutionProvider"]
