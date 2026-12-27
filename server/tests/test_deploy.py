"""Serving the built web app and the disk reserve, both off by default."""

from __future__ import annotations

from types import SimpleNamespace

import pytest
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


def test_uploads_keep_the_disk_reserve(course, monkeypatch):
    monkeypatch.setenv("MARGINALIA_MIN_FREE_GB", "20")
    monkeypatch.setattr(disk.shutil, "disk_usage", lambda _: SimpleNamespace(free=20 * disk.GB + 5_000_000))
    client = TestClient(create_app(JobRunner()))
    url = f"/api/courses/{course.id}/upload"
    assert client.post(url, files={"files": ("a.bin", b"x" * 3_000_000)}).status_code == 507
    assert client.post(url, files={"files": ("a.bin", b"x" * 2_000_000)}).status_code == 200
    assert client.post(url, content=iter([b"x"])).status_code == 411


@pytest.mark.parametrize("field", ["files", "files[]"])
def test_upload_accepts_both_field_names(course, field):
    client = TestClient(create_app(JobRunner()))
    response = client.post(f"/api/courses/{course.id}/upload", files=[(field, ("a.bin", b"1")), (field, ("b.bin", b"2"))])
    assert response.json()["saved"] == ["materials/a.bin", "materials/b.bin"]
    assert client.post(f"/api/courses/{course.id}/upload", data={"folder": "x"}).status_code == 422
