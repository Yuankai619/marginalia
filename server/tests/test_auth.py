from __future__ import annotations

import asyncio
import json
import os
import re
import time

import pytest
from fastapi import Request
from fastapi.testclient import TestClient

from marginalia import auth, config
from marginalia.api import create_app
from marginalia.jobs import JobRunner
from marginalia.store import Course

PASSWORD = "synthetic-password-for-tests"
ORIGIN = {"Origin": "http://localhost:18000"}


@pytest.fixture
def site(tmp_path, monkeypatch):
    monkeypatch.setattr(config, "COURSES_DIR", tmp_path / "courses")
    course = Course("demo")
    course.materials.mkdir(parents=True)
    course.save_info({"title": "測試課"})
    course.save_manifest({"decks": [], "videos": []})
    (course.materials / "clip.mp4").write_bytes(b"0123456789")
    dist = tmp_path / "dist"
    (dist / "assets").mkdir(parents=True)
    (dist / "index.html").write_text("<!doctype html><title>app</title>")
    (dist / "assets" / "app-1234.js").write_text("app()")
    (tmp_path / "secret").mkdir()
    (tmp_path / "secret" / "password").write_text(PASSWORD + "\n")
    monkeypatch.setenv("MARGINALIA_AUTH_PASSWORD_FILE", str(tmp_path / "secret" / "password"))
    monkeypatch.setenv("MARGINALIA_WEB_DIST", str(dist))
    monkeypatch.setenv("MARGINALIA_ALLOWED_ORIGINS", "")
    return tmp_path


def browser(**kwargs):
    return TestClient(create_app(JobRunner()), base_url="http://localhost:18000", follow_redirects=False, **kwargs)


def sign_in(client, password=PASSWORD, target="/"):
    return client.post("/login", data={"password": password, "next": target}, headers=ORIGIN)


def test_every_registered_route_needs_a_login(site):
    client = browser()
    checked = 0
    for template, methods in client.app.openapi()["paths"].items():
        path = re.sub(r"\{[^}]+\}", "demo", template)
        for method in methods:
            response = client.request(method.upper(), path, headers=ORIGIN)
            assert response.status_code == 401, (method, path)
            checked += 1
    assert checked >= 40


@pytest.mark.parametrize("path", [
    "/api/courses", "/api/health", "/api/events", "/api/jobs", "/files/demo/materials/clip.mp4", "/assets/app-1234.js",
    "/openapi.json", "/docs", "/login/", "//login", "/login/../api/courses", "/%6cogin/x", "/no/such/path",
])  # fmt: skip
def test_reads_are_refused_without_a_login(site, path):
    response = browser().get(path)
    assert response.status_code == 401
    assert "測試課" not in response.text


def test_range_upload_and_chat_are_refused_without_a_login(site):
    client = browser()
    assert client.get("/files/demo/materials/clip.mp4", headers={"Range": "bytes=0-3"}).status_code == 401
    upload = client.post("/api/courses/demo/upload", files={"files": ("a.pdf", b"x")}, headers=ORIGIN)
    assert upload.status_code == 401
    assert not (Course("demo").materials / "a.pdf").exists()
    assert client.post("/api/agents/chat", json={"course": "demo", "message": "hi"}, headers=ORIGIN).status_code == 401


def test_a_forged_or_stored_session_value_is_refused(site):
    owner = browser()
    sign_in(owner)
    stored = next(iter(json.loads((site / "secret" / "sessions.json").read_text())))
    for value in ("", "x", stored):
        assert browser(cookies={auth.COOKIE: value}).get("/api/courses").status_code == 401


def test_page_visit_goes_to_login_and_back(site):
    client = browser()
    response = client.get("/c/demo?tab=1", headers={"Accept": "text/html"})
    assert response.status_code == 303
    assert response.headers["location"] == "/login?next=%2Fc%2Fdemo%3Ftab%3D1"
    page = client.get(response.headers["location"])
    assert page.status_code == 200
    assert 'value="/c/demo?tab=1"' in page.text
    assert page.headers["x-frame-options"] == "DENY"
    response = sign_in(client, target="/c/demo?tab=1")
    assert (response.status_code, response.headers["location"]) == (303, "/c/demo?tab=1")
    cookie = response.headers["set-cookie"].lower()
    assert "httponly" in cookie and "samesite=strict" in cookie
    assert client.get("/c/demo").text.startswith("<!doctype html><title>app")
    assert client.get("/api/courses").json()[0]["title"] == "測試課"
    assert client.get("/api/health").json()["login"] is True
    video = client.get("/files/demo/materials/clip.mp4", headers={"Range": "bytes=2-4"})
    assert (video.status_code, video.content) == (206, b"234")


@pytest.mark.parametrize("target", ["https://evil.example", "//evil.example", "/\\evil.example", "/\tx", "", "/login"])
def test_login_never_redirects_off_the_site(site, target):
    assert sign_in(browser(), target=target).headers["location"] == "/"


def test_login_page_escapes_the_return_path(site):
    page = browser().get("/login", params={"next": '/"><script>alert(1)</script>'})
    assert "<script>" not in page.text


@pytest.mark.parametrize("headers", [{}, {"Origin": "null"}, {"Origin": "http://localhost:5173"}, {"Origin": "https://evil.example"}])
def test_writes_need_the_same_origin_even_with_a_session(site, headers):
    client = browser()
    assert client.post("/login", data={"password": PASSWORD}, headers=headers).status_code == 403
    sign_in(client)
    assert client.post("/api/courses", json={"title": "x"}, headers=headers).status_code == 403
    assert client.post("/logout", headers=headers).status_code == 403
    assert client.post("/api/courses", json={"title": "x"}, headers=ORIGIN).status_code == 200


def test_unknown_host_is_refused_before_the_login(site):
    assert browser().get("/login", headers={"Host": "attacker.example"}).status_code == 400


def test_failed_logins_are_limited_and_recover(site, monkeypatch):
    async def no_delay(_):
        return None

    monkeypatch.setattr(auth.asyncio, "sleep", no_delay)
    signed_in = browser()
    sign_in(signed_in)
    client = TestClient(signed_in.app, base_url="http://localhost:18000", follow_redirects=False)
    for _ in range(auth.MAX_FAILURES):
        response = sign_in(client, "wrong")
        assert response.status_code == 401
    assert "密碼不正確" in response.text
    blocked = sign_in(client)
    assert blocked.status_code == 429
    assert int(blocked.headers["retry-after"]) > 0
    assert signed_in.get("/api/courses").status_code == 200  # existing sessions keep working
    now = time.monotonic()
    monkeypatch.setattr(auth.time, "monotonic", lambda: now + auth.FAILURE_WINDOW + 1)
    assert sign_in(client).status_code == 303


def test_oversized_login_body_is_refused(site):
    assert sign_in(browser(), "x" * 10_000).status_code == 413


def test_sessions_expire_when_idle_and_after_the_maximum_age(site, monkeypatch):
    client = browser()
    sign_in(client)
    start = time.time()
    clock = [start]
    monkeypatch.setattr(auth.time, "time", lambda: clock[0])
    while clock[0] - start < auth.MAX_SECONDS - auth.IDLE_SECONDS:  # active use keeps it alive
        clock[0] += auth.IDLE_SECONDS - 60
        assert client.get("/api/courses").status_code == 200
    clock[0] = start + auth.MAX_SECONDS + 1
    assert client.get("/api/courses").status_code == 401
    sign_in(client)
    clock[0] += auth.IDLE_SECONDS + 1
    assert client.get("/api/courses").status_code == 401


def test_sessions_survive_a_restart_but_not_a_password_change_or_logout(site):
    client = browser()
    sign_in(client)
    cookies = dict(client.cookies)
    store = site / "secret" / "sessions.json"
    assert store.stat().st_mode & 0o777 == 0o600
    assert cookies[auth.COOKIE] not in store.read_text()
    assert browser(cookies=cookies).get("/api/courses").status_code == 200
    (site / "secret" / "password").write_text("another-synthetic-password")
    assert browser(cookies=cookies).get("/api/courses").status_code == 401
    (site / "secret" / "password").write_text(PASSWORD)
    restarted = browser(cookies=cookies)
    assert restarted.post("/logout", headers=ORIGIN).status_code == 204
    assert browser(cookies=cookies).get("/api/courses").status_code == 401


def test_login_still_works_when_sessions_cannot_be_saved(site, monkeypatch):
    def full(*_, **__):
        raise OSError("No space left on device")

    monkeypatch.setattr(auth.tempfile, "mkstemp", full)
    client = browser()
    assert sign_in(client).status_code == 303
    assert client.get("/api/courses").status_code == 200


def full_disk(*_, **__):
    raise OSError(28, "No space left on device")


def test_logout_survives_a_restart_when_the_disk_is_full(site, monkeypatch):
    client = browser()
    sign_in(client)
    cookies = dict(client.cookies)
    with monkeypatch.context() as patch:
        patch.setattr(auth.tempfile, "mkstemp", full_disk)
        assert client.post("/logout", headers=ORIGIN).status_code == 204
    assert browser(cookies=cookies).get("/api/courses").status_code == 401


def test_logout_reports_a_revocation_it_could_not_store(site, monkeypatch):
    client = browser()
    sign_in(client)
    cookies = dict(client.cookies)
    again = TestClient(client.app, base_url="http://localhost:18000", cookies=cookies)
    with monkeypatch.context() as patch:
        patch.setattr(auth.tempfile, "mkstemp", full_disk)
        patch.setattr(auth.Path, "unlink", full_disk)
        response = again.post("/logout", headers=ORIGIN)
        assert response.status_code == 500
        assert "重新啟動" in response.json()["detail"]
        assert again.get("/api/courses").status_code == 401  # revoked in this process all the same
    assert again.post("/logout", headers=ORIGIN).status_code == 204  # a retry stores it
    assert browser(cookies=cookies).get("/api/courses").status_code == 401


def test_owner_can_sign_in_during_a_block_after_unlocking_locally(site, monkeypatch):
    async def no_delay(_):
        return None

    monkeypatch.setattr(auth.asyncio, "sleep", no_delay)
    client = browser()
    for _ in range(auth.MAX_FAILURES):
        sign_in(client, "wrong")
    assert sign_in(client).status_code == 429
    unlock = site / "secret" / "unlock"
    unlock.touch()
    assert sign_in(client, "wrong").status_code == 429  # a guess learns nothing new
    assert sign_in(client).status_code == 303
    assert not unlock.exists()
    assert sign_in(browser()).status_code == 303
    for _ in range(auth.MAX_FAILURES):
        sign_in(client, "wrong")
    unlock.touch()
    os.utime(unlock, (time.time() - auth.UNLOCK_SECONDS - 1,) * 2)
    assert sign_in(client).status_code == 429


def test_binary_upload_resumes_after_signing_in_again(site):
    """What a recording client relies on: a refused part is not stored, and the same request works after login."""
    stored = []
    client = browser()

    @client.app.put("/api/parts/{index}")
    async def put(index: int, request: Request):
        stored.append((index, await request.body()))
        return {"nextChunk": index + 1}

    def send(index):
        headers = {**ORIGIN, "Content-Type": "application/octet-stream"}
        return client.put(f"/api/parts/{index}", content=b"part%d" % index, headers=headers).status_code

    sign_in(client)
    assert send(0) == 200
    client.app.middleware_stack = None  # restart with every session gone
    (site / "secret" / "sessions.json").unlink()
    assert send(1) == 401
    sign_in(client)
    assert send(1) == 200
    assert stored == [(0, b"part0"), (1, b"part1")]


def test_open_event_stream_ends_after_logout(tmp_path):
    async def app(scope, receive, send):
        await send({"type": "http.response.start", "status": 200, "headers": [(b"content-type", b"text/event-stream")]})
        await send({"type": "http.response.body", "body": b"one", "more_body": True})
        guard.sessions.revoke(token)
        await send({"type": "http.response.body", "body": b"two", "more_body": True})
        assert (await receive())["type"] == "http.disconnect"

    guard = auth.AuthMiddleware(app, PASSWORD, tmp_path / "sessions.json")
    token = guard.sessions.create()
    sent = []

    async def send(message):
        sent.append(message)

    async def receive():
        raise AssertionError("the stream should already be cut")

    scope = {
        "type": "http", "method": "GET", "path": "/api/events", "query_string": b"", "scheme": "http",
        "server": ("localhost", 80), "headers": [(b"cookie", f"{auth.COOKIE}={token}".encode())],
    }  # fmt: skip
    asyncio.run(guard(scope, receive, send))
    assert [message.get("body") for message in sent[1:]] == [b"one", b""]
    assert sent[-1]["more_body"] is False


def test_websockets_are_closed(tmp_path):
    guard = auth.AuthMiddleware(None, PASSWORD, tmp_path / "sessions.json")
    sent = []

    async def send(message):
        sent.append(message)

    asyncio.run(guard({"type": "websocket", "path": "/"}, None, send))
    assert sent == [{"type": "websocket.close", "code": 1008}]


@pytest.mark.parametrize("content", [None, "", "short"])
def test_server_refuses_to_start_without_a_usable_password(site, content):
    path = site / "secret" / "password"
    path.unlink()
    if content is not None:
        path.write_text(content)
    with pytest.raises(RuntimeError):
        create_app(JobRunner())


def test_local_mode_has_no_login(site, monkeypatch):
    monkeypatch.delenv("MARGINALIA_AUTH_PASSWORD_FILE")
    client = browser()
    assert client.get("/api/courses").status_code == 200
    assert client.get("/api/health").json()["login"] is False
    assert client.post("/api/courses", json={"title": "x"}).status_code == 200  # CLI calls carry no Origin
