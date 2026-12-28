from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
import zipfile
from pathlib import Path

import pytest
from fastapi.testclient import TestClient

from marginalia import activity, config, desktop, export, site_export, store_portable
from marginalia import reader as reader_module
from marginalia.api import create_app
from marginalia.errors import JobError
from marginalia.jobs import JobRunner
from marginalia.store import Course

TOKEN = "t" * 43


def test_every_route_needs_the_token():
    client = TestClient(create_app(JobRunner(), token=TOKEN))
    for method, path in [("GET", "/api/health"), ("GET", "/api/courses"), ("GET", "/files/a/b"),
                         ("POST", "/api/courses"), ("GET", "/docs"), ("GET", "/openapi.json"), ("GET", "/nope")]:
        assert client.request(method, path).status_code == 401, path
        wrong = client.request(method, path, headers={"Authorization": f"Bearer {TOKEN}x"})
        assert wrong.status_code == 401, path
    assert client.get("/api/health", headers={"Authorization": f"Bearer {TOKEN}"}).status_code == 200


def test_the_browser_mode_needs_no_token():
    assert TestClient(create_app(JobRunner())).get("/api/health").status_code == 200


@pytest.mark.parametrize("line", ["", "x", "[]", '{"token": "short"}', '{"token": 1}'])
def test_bad_handshake_is_refused(line):
    with pytest.raises(SystemExit):
        desktop.read_token(line)


def test_process_announces_its_port_and_ends_with_its_parent(tmp_path):
    process = subprocess.Popen(
        [sys.executable, "-m", "marginalia", "desktop"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
        env={**os.environ, "MARGINALIA_COURSES": str(tmp_path)},
    )
    try:
        process.stdin.write(json.dumps({"token": TOKEN}) + "\n")
        process.stdin.flush()
        port = json.loads(process.stdout.readline())["port"]
        url = f"http://127.0.0.1:{port}/api/courses"
        with pytest.raises(urllib.error.HTTPError) as refused:
            urllib.request.urlopen(url, timeout=5)
        assert refused.value.code == 401
        request = urllib.request.Request(url, headers={"Authorization": f"Bearer {TOKEN}"})
        assert json.load(urllib.request.urlopen(request, timeout=5)) == []
        process.stdin.close()
        assert process.wait(timeout=10) == 0
    finally:
        process.kill()


def test_portable_output_matches_the_posix_rules(tmp_path):
    root = tmp_path / "root"
    with store_portable.atomic_output(root / "a" / "b.txt", root=root) as output:
        output.write(b"one")
    assert store_portable.read_pinned(root / "a" / "b.txt") == b"one"
    with pytest.raises(ValueError), store_portable.atomic_output(tmp_path / "outside.txt", root=root):
        pass
    with pytest.raises(RuntimeError), store_portable.atomic_output(root / "a" / "b.txt", root=root) as output:
        output.write(b"half")
        raise RuntimeError
    assert (root / "a" / "b.txt").read_bytes() == b"one"
    with pytest.raises(FileExistsError), store_portable.exclusive_output(root / "a" / "b.txt", root=root):
        pass
    assert [p.name for p in (root / "a").iterdir()] == ["b.txt"]
    store_portable.unlink_output(root / "a" / "b.txt")
    store_portable.unlink_output(root / "a" / "b.txt")
    assert store_portable.read_pinned(root / "a" / "b.txt") is None


def test_portable_move_never_replaces(tmp_path):
    (tmp_path / "from").mkdir()
    (tmp_path / "from" / "f").write_bytes(b"x")
    store_portable.move_output(tmp_path / "from", tmp_path / "new" / "to")
    assert (tmp_path / "new" / "to" / "f").read_bytes() == b"x" and not (tmp_path / "from").exists()
    (tmp_path / "from").mkdir()
    with pytest.raises(FileExistsError):
        store_portable.move_output(tmp_path / "from", tmp_path / "new" / "to")


def list_reader(folder, *names):
    (folder / reader_module.FILES).write_text(json.dumps({"files": names}), "utf-8")


def demo_course(tmp_path, monkeypatch):
    monkeypatch.setattr(config, "COURSES_DIR", tmp_path / "courses")
    course = Course("demo")
    course.materials.mkdir(parents=True)
    course.save_info({"title": "合成課程"})
    return course


@pytest.fixture
def reader(tmp_path, monkeypatch):
    folder = tmp_path / "reader"
    folder.mkdir()
    (folder / "index.html").write_text("site", "utf-8")
    list_reader(folder, "index.html")
    monkeypatch.setenv("MARGINALIA_STATIC_DIST", str(folder))
    return folder


def spoil(reader, course, how):
    """Everything that once put private files in the ZIP, or could."""
    secret = course.materials / "secret.txt"
    secret.write_text("PRIVATE", "utf-8")
    if how == "link":
        (reader / "x.txt").symlink_to(secret)
        list_reader(reader, "index.html", "x.txt")
    elif how == "folder link":
        (reader / "x").symlink_to(course.materials)
        list_reader(reader, "index.html", "x/secret.txt")
    elif how == "outside":
        list_reader(reader, "index.html", "../courses/demo/materials/secret.txt")
    elif how in {"data", "files"}:
        (reader / how).mkdir()
        (reader / how / "x.txt").write_text("PRIVATE", "utf-8")
        list_reader(reader, "index.html")
    elif how == "no list":
        (reader / reader_module.FILES).unlink()
        (reader / "x.txt").write_text("PRIVATE", "utf-8")


@pytest.mark.parametrize("how", ["link", "folder link", "outside", "data", "files", "no list"])
def test_a_reader_with_anything_else_in_it_is_refused(tmp_path, monkeypatch, reader, how):
    if os.name != "posix" and "link" in how:
        pytest.skip("needs symlinks")
    course = demo_course(tmp_path, monkeypatch)
    spoil(reader, course, how)
    with pytest.raises(JobError):
        site_export.build_site(course, "a" * 32, {"version": export.look(course).version})
    assert not site_export.zip_path(course, "a" * 32).exists()


def test_a_reader_inside_the_courses_is_refused(tmp_path, monkeypatch, reader):
    course = demo_course(tmp_path, monkeypatch)
    for built in (course.materials / "site", tmp_path):
        built.mkdir(exist_ok=True)
        (built / "index.html").write_text("site", "utf-8")
        list_reader(built, "index.html")
        monkeypatch.setenv("MARGINALIA_STATIC_DIST", str(built))
        with pytest.raises(JobError):
            site_export.build_site(course, "a" * 32, {"version": export.look(course).version})


@pytest.mark.skipif(os.name != "posix", reason="needs symlinks")
def test_export_works_where_the_temporary_folder_is_behind_a_link(tmp_path, monkeypatch, reader):
    """macOS: $TMPDIR is below /var, a link to /private/var."""
    (tmp_path / "private").mkdir()
    (tmp_path / "var").symlink_to(tmp_path / "private")
    monkeypatch.setattr(tempfile, "tempdir", str(tmp_path / "var"))
    course = demo_course(tmp_path, monkeypatch)
    assert site_export.build_site(course, "a" * 32, {"version": export.look(course).version}).is_file()
    assert not any((tmp_path / "private").iterdir())


@pytest.mark.skipif(os.name != "posix", reason="process groups")
def test_a_long_job_ends_with_the_parent_and_so_do_its_programs(tmp_path):
    """A thread cannot be interrupted: the time limit has to end the process and what it started."""
    script = """
import subprocess, sys, time
from marginalia import desktop, ingest
desktop.GRACE = 1.0
def scan(course):
    child = subprocess.Popen(["sleep", "60"])
    print(child.pid, flush=True)
    time.sleep(11)
ingest.scan = scan
desktop.main()
"""
    (tmp_path / "demo").mkdir()
    (tmp_path / "demo" / "course.json").write_text('{"title": "合成課程"}', "utf-8")
    process = subprocess.Popen([sys.executable, "-c", script], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
                               env={**os.environ, "MARGINALIA_COURSES": str(tmp_path)})  # fmt: skip
    try:
        process.stdin.write(json.dumps({"token": TOKEN}) + "\n")
        process.stdin.flush()
        port = json.loads(process.stdout.readline())["port"]
        request = urllib.request.Request(
            f"http://127.0.0.1:{port}/api/courses/demo/jobs", method="POST", data=b'{"kind": "scan"}',
            headers={"Authorization": f"Bearer {TOKEN}", "Content-Type": "application/json"})  # fmt: skip
        urllib.request.urlopen(request, timeout=5)
        child = int(process.stdout.readline())
        begun = time.monotonic()
        process.stdin.close()
        process.wait(timeout=10)
        assert time.monotonic() - begun < 6
        for _ in range(100):  # init may take a moment to collect it
            try:
                os.kill(child, 0)
            except ProcessLookupError:
                break
            time.sleep(0.05)
        else:
            pytest.fail("the program it started is still running")
    finally:
        process.kill()


def test_nothing_starts_once_an_update_has_the_backend_to_itself(tmp_path, monkeypatch):
    demo_course(tmp_path, monkeypatch)
    runner = JobRunner()
    client = TestClient(create_app(runner, token=TOKEN), headers={"Authorization": f"Bearer {TOKEN}"})
    writer = {"X-Recording-Writer": "a" * 32}
    recording = {"kind": "audio", "format": "webm", "course": "demo"}

    runner.jobs["x"] = {"id": "x", "course": "demo", "state": "queued", "createdAt": ""}
    assert client.post("/api/desktop/pause").status_code == 409
    runner.jobs.clear()
    with activity.hold("demo", activity.CHAT):
        assert client.post("/api/desktop/pause").status_code == 409

    # Refused pauses leave everything working.
    begun = client.post("/api/recordings", json=recording, headers=writer)
    assert begun.status_code == 200
    assert client.post("/api/desktop/pause").status_code == 409
    client.delete(f"/api/recordings/{begun.json()['id']}", headers=writer)

    try:
        assert client.post("/api/desktop/pause").status_code == 204
        assert client.post("/api/courses/demo/jobs", json={"kind": "scan"}).status_code == 409
        for body in (recording, {**recording, "course": None}):
            assert client.post("/api/recordings", json=body, headers=writer).status_code == 409
        assert runner.jobs == {}
    finally:
        assert client.delete("/api/desktop/pause").status_code == 204
    assert client.post("/api/recordings", json=recording, headers=writer).status_code == 200


def test_an_unfinished_recording_keeps_updates_away(tmp_path, monkeypatch):
    """Also one that has been offline for long: its next part may arrive at any moment."""
    demo_course(tmp_path, monkeypatch)
    client = TestClient(create_app(JobRunner(), token=TOKEN), headers={"Authorization": f"Bearer {TOKEN}"})
    writer = {"X-Recording-Writer": "a" * 32}
    recording = {"kind": "audio", "format": "webm", "course": "demo"}
    rid = client.post("/api/recordings", json=recording, headers=writer).json()["id"]
    part = {"content": b"part", "headers": {**writer, "Content-Type": "application/octet-stream"}}
    chunks = f"/api/recordings/{rid}/chunks"
    assert client.put(f"{chunks}/0", **part).status_code == 200
    session = config.COURSES_DIR / ".recordings" / rid / "session.json"
    long_ago = time.time() - 3600
    os.utime(session, (long_ago, long_ago))
    assert not client.get(f"/api/recordings/{rid}").json()["active"]

    refused = client.post("/api/desktop/pause")
    assert refused.status_code == 409 and "錄製" in refused.json()["detail"]
    assert client.put(f"{chunks}/1", **part).status_code == 200, "a refused pause stops nothing"

    # Whatever sends one while the update has begun has to keep it and try again.
    activity.pause()
    try:
        assert client.put(f"{chunks}/2", **part).status_code == 409
        assert not (session.parent / "chunks" / "2").exists()
        assert client.get(f"/api/recordings/{rid}").json()["nextChunk"] == 2
    finally:
        activity.resume()
    assert client.put(f"{chunks}/2", **part).status_code == 200

    os.utime(session, (long_ago, long_ago))
    assert client.delete(f"/api/recordings/{rid}?force=true").status_code == 204
    assert client.post("/api/desktop/pause").status_code == 204
    client.delete("/api/desktop/pause")


def test_a_check_that_fails_does_not_leave_the_backend_paused(tmp_path, monkeypatch):
    demo_course(tmp_path, monkeypatch)
    runner = JobRunner()
    client = TestClient(create_app(runner, token=TOKEN), headers={"Authorization": f"Bearer {TOKEN}"})
    monkeypatch.setattr(runner, "busy", lambda: 1 / 0)
    with pytest.raises(ZeroDivisionError):
        client.post("/api/desktop/pause")
    with activity.hold("demo"):
        pass


def test_the_web_app_cannot_be_paused():
    assert TestClient(create_app(JobRunner())).post("/api/desktop/pause").status_code == 404


def test_a_brought_reader_is_exported_without_node(tmp_path, monkeypatch):
    reader = tmp_path / "reader"
    (reader / "assets").mkdir(parents=True)
    (reader / "index.html").write_text('<script src="/__MARGINALIA_BASE__/assets/a.js">', "utf-8")
    (reader / "assets" / "a.js").write_text('const base = "/__MARGINALIA_BASE__/"', "utf-8")
    (reader / "assets" / "leftover.js").write_text("of an earlier build", "utf-8")
    list_reader(reader, "index.html", "assets/a.js")
    monkeypatch.setenv("MARGINALIA_STATIC_DIST", str(reader))
    monkeypatch.setattr(config, "COURSES_DIR", tmp_path / "courses")
    course = Course("demo")
    course.materials.mkdir(parents=True)
    course.save_info({"title": "合成課程"})
    options = {"version": export.look(course).version, "base": "/os/"}
    with zipfile.ZipFile(site_export.build_site(course, "a" * 32, options)) as site:
        names = set(site.namelist())
        assert {"index.html", "404.html", "data/courses.json", "data/demo/course.json"} <= names
        assert "assets/leftover.js" not in names and "files.json" not in names
        assert site.read("404.html").decode() == '<script src="/os/assets/a.js">'
        assert site.read("assets/a.js").decode() == 'const base = "/os/"'


def test_portable_output_waits_for_a_reader(tmp_path):
    (tmp_path / "a.txt").write_bytes(b"one")
    (tmp_path / "other.txt").write_bytes(b"other")
    reader = (tmp_path / "a.txt").open("rb")
    if os.name == "nt":
        with pytest.raises(PermissionError):
            os.replace(tmp_path / "other.txt", tmp_path / "a.txt")
    threading.Timer(0.3, reader.close).start()
    with store_portable.atomic_output(tmp_path / "a.txt") as output:
        output.write(b"two")
    assert (tmp_path / "a.txt").read_bytes() == b"two"


def test_a_file_that_is_being_replaced_is_read_a_little_later(tmp_path, monkeypatch):
    (tmp_path / "a.txt").write_bytes(b"new")
    read, refusals = Path.read_bytes, [PermissionError(), PermissionError()]

    def refused(path):
        if refusals:
            raise refusals.pop()
        return read(path)

    monkeypatch.setattr(Path, "read_bytes", refused)
    assert store_portable.read_file(tmp_path / "a.txt") == b"new"


@pytest.mark.skipif(os.name != "posix", reason="needs symlinks")
def test_portable_output_refuses_links(tmp_path):
    real = tmp_path / "real"
    real.mkdir()
    (real / "f").write_bytes(b"x")
    (tmp_path / "link").symlink_to(real)
    with pytest.raises(OSError), store_portable.atomic_output(tmp_path / "link" / "f"):
        pass
    with pytest.raises(OSError):
        store_portable.read_pinned(tmp_path / "link" / "f")
    (tmp_path / "dangling").symlink_to(tmp_path / "untouched")
    with pytest.raises(FileExistsError), store_portable.exclusive_output(tmp_path / "dangling", root=tmp_path):
        pass
    assert not (tmp_path / "untouched").exists()


def test_children_do_not_get_the_pipe_from_the_app():
    script = """
import subprocess, sys
from marginalia import desktop
app = desktop._take_stdin()
print(app.readline().strip(), flush=True)
subprocess.run([sys.executable, "-c", "import sys; print(repr(sys.stdin.read()))"], timeout=20, check=True)
print(app.readline().strip(), flush=True)
"""
    process = subprocess.Popen([sys.executable, "-c", script], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    try:
        process.stdin.write("first\n")
        process.stdin.flush()
        assert process.stdout.readline() == "first\n"
        assert process.stdout.readline() == "''\n"
        process.stdin.write("second\n")
        process.stdin.flush()
        assert process.stdout.readline() == "second\n"
    finally:
        process.kill()
