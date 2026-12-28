"""Serving the built web app and the disk reserve, both off by default."""

from __future__ import annotations

import os
import runpy
import threading
from contextlib import contextmanager
from pathlib import Path
from types import SimpleNamespace

import numpy as np
import pytest
from fastapi import HTTPException, Request
from fastapi.testclient import TestClient

from marginalia import config, disk
from marginalia.api import create_app
from marginalia.jobs import JobError, JobRunner
from marginalia.recordings import analyze, models


@pytest.fixture
def dist(tmp_path, monkeypatch):
    root = tmp_path / "dist"
    (root / "assets").mkdir(parents=True)
    (root / "index.html").write_text("<title>app</title>")
    (root / "assets" / "app-1234.js").write_text("app()")
    (tmp_path / "outside.txt").write_text("outside")
    monkeypatch.setenv("MARGINALIA_WEB_DIST", str(root))
    return root


def test_web_app_is_served_with_a_page_fallback(course, dist):
    client = TestClient(create_app(JobRunner()))
    assert client.get("/").text == "<title>app</title>"
    assert client.get("/c/fixture/d/deck/1").text == "<title>app</title>"
    asset = client.get("/assets/app-1234.js")
    assert "immutable" in asset.headers["cache-control"]
    assert client.get("/assets/old-5678.js").status_code == 404
    assert client.get("/api/nothing").status_code == 404
    assert "outside" not in client.get("/%2e%2e/outside.txt").text


def test_missing_build_stops_startup(tmp_path, monkeypatch):
    monkeypatch.setenv("MARGINALIA_WEB_DIST", str(tmp_path))
    with pytest.raises(RuntimeError):
        create_app(JobRunner())


def test_no_page_routes_without_a_build(course):
    assert TestClient(create_app(JobRunner())).get("/").status_code == 404


@pytest.fixture
def low_disk(course, monkeypatch):
    """An app with a 20 GB reserve; `free` is the number of bytes above it."""
    room = SimpleNamespace(free=0)
    monkeypatch.setenv("MARGINALIA_MIN_FREE_GB", "20")
    monkeypatch.setattr(disk.shutil, "disk_usage", lambda _: SimpleNamespace(free=20 * disk.GB + room.free))
    room.client = TestClient(create_app(JobRunner()))

    @room.client.app.put("/api/parts/{index}")
    async def part(index: int, request: Request):
        if index == 99:
            raise HTTPException(409, "conflict")
        return len(await request.body())

    return room


def put_part(client, size, index=0):
    return client.put(f"/api/parts/{index}", content=b"x" * size, headers={"Content-Type": "application/octet-stream"}).status_code


def test_uploads_of_any_size_keep_the_disk_reserve(low_disk, course):
    url = f"/api/courses/{course.id}/upload"
    low_disk.free = 1_100_000
    assert low_disk.client.post(url, files={"files": ("a.bin", b"x" * 600_000)}).status_code == 507  # spooled, then copied
    assert not (course.materials / "a.bin").exists()
    assert low_disk.client.post(url, files={"files": ("a.bin", b"x" * 400_000)}).status_code == 200
    assert low_disk.client.post(url, content=iter([b"x"])).status_code == 411
    low_disk.free = 0
    assert low_disk.client.post(url, files={"files": ("b.bin", b"x")}).status_code == 507
    assert put_part(low_disk.client, 24_000) == 507


def test_small_json_writes_still_work_on_a_full_disk(low_disk):
    low_disk.free = -1
    assert low_disk.client.post("/api/courses", json={"title": "new"}).status_code == 200
    assert low_disk.client.post("/api/courses", json={"title": "x" * disk.SMALL_JSON}).status_code == 507


def test_a_recording_part_cannot_pass_as_small_json(low_disk):
    low_disk.free = 1000
    client = low_disk.client
    headers = {"X-Recording-Writer": "d" * 32}
    path = f"/api/recordings/{client.post('/api/recordings', json={'kind': 'audio', 'format': 'webm'}, headers=headers).json()['id']}"
    low_disk.free = -1
    for kind, status in {"application/json": 415, "Application/JSON; charset=utf-8": 415, "audio/webm": 507}.items():
        response = client.put(f"{path}/chunks/0", content=b"{}", headers={**headers, "Content-Type": kind})
        assert response.status_code == status, kind
    assert client.get(path).json()["nextChunk"] == 0


def test_the_server_never_downloads_a_model_when_deployed(course, tmp_path, monkeypatch):
    monkeypatch.setenv("MARGINALIA_SPEAKER_MODELS", str(tmp_path))
    monkeypatch.setattr(config, "MODEL_DOWNLOADS", False)
    monkeypatch.setattr(models.urllib.request, "urlopen", lambda *_, **__: pytest.fail("tried to download"))
    (tmp_path / "campplus.onnx").write_text("damaged")
    for name in models._MODELS:
        with pytest.raises(models.Missing, match="marginalia.sh update"):
            models.weights(name)
    assert (tmp_path / "campplus.onnx").read_text() == "damaged"

    @contextmanager
    def silence(*_):
        yield np.zeros(16000, np.int16)

    monkeypatch.setattr(analyze.store, "load", lambda _: {"course": course.id})
    monkeypatch.setattr(analyze, "publish", lambda *_: "a")
    monkeypatch.setattr(analyze, "samples", silence)
    models.session.cache_clear()
    with pytest.raises(JobError, match="marginalia.sh update"):
        analyze.process(course, "0" * 32, lambda *_: None)


def test_a_wrong_model_file_is_reported_and_nothing_is_deleted(tmp_path, monkeypatch):
    """The cache entry is a link into another cache, as a shared Hugging Face cache could have it."""
    ours, other = tmp_path / "ours", tmp_path / "other"
    for folder in (ours, other):
        folder.mkdir()
    script = Path(os.environ.get("MARGINALIA_DEPLOY_DIR") or Path(__file__).resolve().parents[2] / "deploy") / "fetch_models.py"
    for name in ("config.json", "model.bin", "preprocessor_config.json", "tokenizer.json", "vocabulary.json"):
        (other / name).write_text("another version")
        (ours / name).symlink_to(other / name)
    monkeypatch.setattr("huggingface_hub.snapshot_download", lambda *_, **__: str(ours))
    monkeypatch.setattr(config, "MODEL_DOWNLOADS", False)
    with pytest.raises(SystemExit, match="not the expected file"):
        runpy.run_path(str(script))
    assert all((folder / "config.json").read_text() == "another version" for folder in (ours, other))
    assert len(list(ours.iterdir())) == len(list(other.iterdir())) == 5


def test_parallel_uploads_cannot_claim_the_same_space(low_disk):
    low_disk.free = 100
    with TestClient(low_disk.client.app) as client:
        entered, release = threading.Event(), threading.Event()

        @client.app.put("/api/slow")
        def slow():
            entered.set()
            release.wait(5)

        def send():
            client.put("/api/slow", content=b"x" * 60, headers={"Content-Type": "application/octet-stream"})

        thread = threading.Thread(target=send)
        thread.start()
        try:
            assert entered.wait(5)
            assert put_part(client, 60) == 507
            assert put_part(client, 40) == 200
        finally:
            release.set()
            thread.join()
        assert put_part(client, 60, index=99) == 409  # returned after a failure too
        assert put_part(client, 100) == 200


@pytest.mark.parametrize("field", ["files", "files[]"])
def test_upload_accepts_both_field_names(course, field):
    client = TestClient(create_app(JobRunner()))
    response = client.post(f"/api/courses/{course.id}/upload", files=[(field, ("a.bin", b"1")), (field, ("b.bin", b"2"))])
    assert response.json()["saved"] == ["materials/a.bin", "materials/b.bin"]
    assert client.post(f"/api/courses/{course.id}/upload", data={"folder": "x"}).status_code == 422
