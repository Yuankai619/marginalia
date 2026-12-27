"""Serving the built web app and the disk reserve, both off by default."""

from __future__ import annotations

import threading
from types import SimpleNamespace

import pytest
from fastapi import HTTPException, Request
from fastapi.testclient import TestClient

from marginalia import disk
from marginalia.api import create_app
from marginalia.jobs import JobRunner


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
