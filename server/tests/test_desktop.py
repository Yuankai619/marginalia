from __future__ import annotations

import json
import os
import subprocess
import sys
import threading
import urllib.error
import urllib.request

import pytest
from fastapi.testclient import TestClient

from marginalia import desktop, store_portable
from marginalia.api import create_app
from marginalia.jobs import JobRunner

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
