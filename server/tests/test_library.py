"""Managing a course from the UI: import feedback, rename, delete with undo, corrections and the site export job."""

from __future__ import annotations

import asyncio
import errno
import io
import json
import shutil
import time
import zipfile
from datetime import datetime, timedelta

import pytest
from fastapi.testclient import TestClient

from marginalia import (
    activity,
    config,
    export,
    ingest,
    jobs,
    pipeline,
    site_export,
    slides,
    trash,
)
from marginalia.api import create_app
from marginalia.errors import JobError
from marginalia.exam.store import Exam
from marginalia.export import export_courses
from marginalia.store import Course, write_json, write_text


@pytest.fixture
def courses(tmp_path, monkeypatch):
    # A dot folder above the courses (~/.local/share/…) must not make every material look hidden.
    monkeypatch.setattr(config, "COURSES_DIR", tmp_path / ".data" / "courses")
    return config.COURSES_DIR


@pytest.fixture
def runner():
    return jobs.JobRunner()


@pytest.fixture
def client(courses, runner):
    return TestClient(create_app(runner))


def lecture(client) -> Course:
    """A course with one deck shown in one transcribed recording."""
    create(client, "demo")
    course = Course("demo")
    (course.materials / "a.pdf").write_bytes(b"%PDF")
    (course.materials / "v.wav").write_bytes(b"RIFF")
    ingest.scan(course)
    manifest = course.manifest()
    manifest["decks"][0].update(rendered=True, slideCount=1)
    course.save_manifest(manifest)
    write_json(course.deck_path("a", "slides.json"), [{"index": 1, "title": "第一頁"}])
    write_json(course.video_path("v", "transcript.json"), {
        "segments": [{"start": 1, "end": 9, "text": "老師說的話"}], "sourceFingerprint": course.fingerprint(course.video("v"))})  # fmt: skip
    write_json(course.gen / "alignment.json", {"videos": {"v": {"step": 1}}, "segments": [
        {"video": "v", "start": 0, "end": 10, "deck": "a", "slide": 1, "manual": True}]})  # fmt: skip
    return course


def convert(course: Course) -> None:
    """Pretend every deck has been rendered."""
    manifest = course.manifest()
    for deck in manifest["decks"]:
        deck.update(rendered=True, slideCount=1)
        write_json(course.deck_path(deck["id"], "slides.json"), [{"index": 1, "title": deck["title"]}])
    course.save_manifest(manifest)


def expire(courses, token):
    meta = courses / ".trash" / token / "meta.json"
    past = datetime.now().astimezone() - timedelta(days=trash.KEEP_DAYS + 1)
    meta.write_text(json.dumps({**json.loads(meta.read_text()), "deletedAt": past.isoformat()}))


def upload(client, course, *names, body=b"%PDF-1.4"):
    return client.post(f"/api/courses/{course}/upload", files=[("files", (name, body)) for name in names]).json()


def create(client, title):
    return client.post("/api/courses", json={"title": title})


def test_upload_registers_files_below_a_dot_folder_and_keeps_their_names(client):
    create(client, "demo")
    result = upload(client, "demo", "Week 1 Intro.pdf")
    assert [(d["id"], d["title"]) for d in result["manifest"]["decks"]] == [("week-1-intro", "Week 1 Intro")]


def test_upload_reports_unsupported_and_damaged_files(client):
    create(client, "demo")
    result = upload(client, "demo", "notes.docx", "broken.zip", "ok.pdf")
    assert [r["name"] for r in result["rejected"]] == ["notes.docx", "broken.zip"]
    assert result["saved"] == ["materials/ok.pdf"]


def test_scan_survives_a_damaged_zip_and_recording(client, courses):
    create(client, "demo")
    course = Course("demo")
    (course.materials / "bad.zip").write_bytes(b"PK\x03\x04 truncated")
    (course.materials / "bad.mp4").write_bytes(b"not a video")
    good = io.BytesIO()
    with zipfile.ZipFile(good, "w") as archive:
        archive.writestr("inside.pdf", b"%PDF")
    (course.materials / "good.zip").write_bytes(good.getvalue())
    manifest = ingest.scan(course)
    assert [d["id"] for d in manifest["decks"]] == ["inside"]
    assert manifest["videos"][0]["duration"] is None


def test_courses_with_the_same_slug_get_their_own_id(client):
    assert create(client, "C++").json()["id"] == "c"
    assert create(client, "C#").json()["id"] == "c-2"
    again = create(client, " C++ ")
    assert again.status_code == 409 and again.json()["detail"] == "已經有同名的課程"
    assert create(client, "  ").status_code == 422


def test_course_detail_reports_notes_and_transcripts(client):
    create(client, "demo")
    upload(client, "demo", "a.pdf")
    course = Course("demo")
    write_text(course.note_path("a", 1), "筆記")
    course.save_manifest({**course.manifest(), "videos": [{"id": "v", "title": "v", "source": "materials/v.mp4"}]})
    detail = client.get("/api/courses/demo").json()
    assert detail["decks"][0]["noteCount"] == 1
    assert detail["videos"][0]["transcriptStatus"] == "pending"
    write_json(course.video_path("v", "transcript.json"), {"segments": []})
    assert client.get("/api/courses/demo").json()["videos"][0]["transcriptStatus"] == "done"


def test_rename_survives_a_rescan(client):
    create(client, "demo")
    upload(client, "demo", "a.pdf")
    assert client.put("/api/courses/demo/decks/a", json={"title": "第一週"}).json()["title"] == "第一週"
    assert ingest.scan(Course("demo"))["decks"][0]["title"] == "第一週"
    assert client.put("/api/courses/demo/decks/a", json={"title": " "}).status_code == 422
    assert client.put("/api/courses/demo/decks/none", json={"title": "x"}).status_code == 404
    assert client.put("/api/courses/demo", json={"title": ""}).status_code == 422


def test_deleted_deck_comes_back_with_its_id_title_and_notes(client):
    create(client, "demo")
    upload(client, "demo", "a.pdf")
    client.put("/api/courses/demo/decks/a", json={"title": "第一週"})
    course = Course("demo")
    write_text(course.note_path("a", 1), "我的筆記")
    token = client.delete("/api/courses/demo/decks/a").json()["trash"]
    assert client.get("/api/courses/demo").json()["decks"] == []
    assert not (course.materials / "a.pdf").exists()
    assert client.get("/api/trash").json()[0]["title"] == "第一週"
    assert client.post(f"/api/trash/{token}/restore").status_code == 200
    deck = client.get("/api/courses/demo").json()["decks"][0]
    assert (deck["id"], deck["title"], deck["noteCount"]) == ("a", "第一週", 1)
    assert client.get("/api/trash").json() == []
    assert client.post(f"/api/trash/{token}/restore").status_code == 404


def test_a_new_file_with_a_deleted_name_starts_clean_and_both_can_exist(client, tmp_path):
    """Review 1: a same-named upload must not inherit notes, slides or transcripts, nor leak them into an export."""
    create(client, "demo")
    course = Course("demo")
    upload(client, "demo", "Plan.pdf", body=b"%PDF old")
    course.save_manifest({**course.manifest(), "videos": [
        {"id": "talk", "title": "Talk", "source": "materials/talk.wav", "date": "2026-01-01"}]})  # fmt: skip
    (course.materials / "talk.wav").write_bytes(b"old talk")
    write_json(course.deck_path("plan", "slides.json"), [{"index": 1, "title": "舊投影片"}])
    write_text(course.note_path("plan", 1), "舊筆記")
    write_text(course.path("notes", "plan", "assets", "a.png"), "x")
    write_json(course.review_path("plan", 1), {"findings": []})
    write_json(course.video_path("talk", "transcript.json"), {"segments": [{"start": 0, "end": 1, "text": "舊逐字稿"}]})
    deck = client.delete("/api/courses/demo/decks/plan").json()["trash"]
    client.delete("/api/courses/demo/videos/talk")
    upload(client, "demo", "Plan.pdf", "Plan.pptx", "Talk.wav", body=b"new content")
    detail = client.get("/api/courses/demo").json()
    ids = [d["id"] for d in detail["decks"]]
    assert "plan" not in ids and len(set(ids)) == 2 and all(d["noteCount"] == 0 for d in detail["decks"])
    assert detail["videos"][0]["id"] != "talk" and detail["videos"][0]["transcriptStatus"] == "pending"
    export_courses(tmp_path / "out")
    text = "".join(p.read_text() for p in (tmp_path / "out").rglob("*.json"))
    assert "舊" not in text
    # The old one still comes back, next to the new ones, with everything that was its own.
    assert client.post(f"/api/trash/{deck}/restore").status_code == 200
    detail = client.get("/api/courses/demo").json()
    ids = [d["id"] for d in detail["decks"]]
    assert "plan" in ids and len(set(ids)) == 3
    assert next(d for d in detail["decks"] if d["id"] == "plan")["noteCount"] == 1
    assert course.path("notes", "plan", "assets", "a.png").exists() and course.review_path("plan", 1).exists()


def test_restore_never_overwrites(client):
    create(client, "demo")
    upload(client, "demo", "a.pdf")
    token = client.delete("/api/courses/demo/decks/a").json()["trash"]
    (Course("demo").materials / "a.pdf").write_bytes(b"%PDF put here by hand")
    assert client.post(f"/api/trash/{token}/restore").status_code == 409
    assert (Course("demo").materials / "a.pdf").read_bytes() == b"%PDF put here by hand"
    assert client.get("/api/trash").json()[0]["token"] == token


def test_expired_trash_frees_the_notes_and_never_reuses_the_id(client, courses):
    create(client, "demo")
    upload(client, "demo", "a.pdf", "b.pdf")
    write_text(Course("demo").note_path("a", 1), "我的筆記")
    token = client.delete("/api/courses/demo/decks/a").json()["trash"]
    expire(courses, token)
    client.delete("/api/courses/demo/decks/b")
    assert not [p for p in courses.rglob("*") if p.is_file() and "我的筆記" in p.read_text(errors="replace")]
    assert upload(client, "demo", "a.pdf")["manifest"]["decks"][0]["id"] == "a-2"


def test_deleted_recording_is_gone_for_writers_and_comes_back(client):
    """Review 2: alignment and transcript of a deleted recording must not reach notes, exams or the assistant."""
    from marginalia.agents.prompts import build_system
    from marginalia.exam import context
    from marginalia.notes.material import Gatherer

    course = lecture(client)
    client.post("/api/courses/demo/exams", json={"title": "考", "id": "e"})

    def heard() -> list[bool]:
        exam = context.load(Exam(course, "e"))
        texts = [str(Gatherer(course, "a").get(1).lines), str([s.lines for d in exam.decks for s in d.slides]),
                 build_system(course, "qa", "a", 1)]  # fmt: skip
        return ["老師說的話" in t for t in texts]

    assert heard() == [True, True, True]
    token = client.delete("/api/courses/demo/videos/v").json()["trash"]
    assert heard() == [False, False, False]
    assert client.get("/api/courses/demo/alignment").json()["segments"] == []
    client.post(f"/api/trash/{token}/restore")
    assert heard() == [True, True, True]
    # Ranges left behind by an older version are ignored as well.
    manifest = course.manifest()
    course.save_manifest({**manifest, "videos": []})
    assert heard() == [False, False, False]


def test_scan_keeps_hidden_material_hidden(client, tmp_path):
    """Review 4: both ways of hiding a deck survive an upload and keep it out of the export."""
    create(client, "demo")
    upload(client, "demo", "a.pdf", "b.pdf", "c.pdf")
    course = Course("demo")
    manifest = course.manifest()
    manifest["decks"][0]["hidden"] = True
    course.save_manifest(manifest)
    client.put("/api/courses/demo", json={"hiddenDecks": ["b"]})
    upload(client, "demo", "d.pdf", body=b"%PDF d")
    (course.materials / "week1").mkdir()
    (course.materials / "a.pdf").rename(course.materials / "week1" / "a.pdf")
    ingest.scan(course)
    assert [d["id"] for d in course.visible_decks()] == ["c", "d"]
    convert(course)
    export_courses(tmp_path / "out")
    data = json.loads((tmp_path / "out/data/demo/course.json").read_text())
    assert [d["id"] for d in data["decks"]] == ["c", "d"]


def test_children_are_restored_only_into_the_parent_they_came_from(client):
    """Review 6: no half an exam from a lone upload, no attempts in another course."""
    create(client, "demo")
    client.post("/api/courses/demo/exams", json={"title": "期中考", "id": "midterm"})
    base = "/api/courses/demo/exams/midterm"
    name = client.post(f"{base}/uploads/text", json={"text": "第一題"}).json()["name"]
    paper = client.delete(f"{base}/uploads/{name}").json()["trash"]
    write_json(Exam(Course("demo"), "midterm").attempt_path("a" * 32), {"id": "a" * 32})
    exam = client.delete(base).json()["trash"]
    early = client.post(f"/api/trash/{paper}/restore")
    assert early.status_code == 409 and early.json()["detail"] == "請先復原考試「期中考」"
    whole = client.delete("/api/courses/demo").json()["trash"]
    assert create(client, "demo").json()["id"] == "demo-2"
    assert client.post("/api/courses", json={"title": "另一門", "id": "demo"}).status_code == 409
    early = client.post(f"/api/trash/{exam}/restore")
    assert early.status_code == 409 and early.json()["detail"] == "請先復原課程「demo」"
    # Another course that got the folder some other way is still not the one the exam belongs to.
    Course("demo").save_info({"title": "冒充"})
    assert client.post(f"/api/trash/{exam}/restore").status_code == 409
    shutil.rmtree(Course("demo").dir)
    for token in (whole, exam, paper):
        assert client.post(f"/api/trash/{token}/restore").status_code == 200
    assert Exam(Course("demo"), "midterm").uploads()[0]["name"] == name
    assert sorted(c["title"] for c in client.get("/api/courses").json()) == ["demo", "demo（復原）"]


@pytest.mark.parametrize("step", range(18))
def test_a_full_disk_leaves_delete_and_restore_as_they_were(client, courses, monkeypatch, step):
    """Review 7: whichever write or rename fails, the course is untouched, nothing half-done is listed, a retry works."""
    course = lecture(client)
    write_text(course.note_path("a", 1), "我的筆記")

    def files():
        return {p.relative_to(courses): p.read_bytes() for p in courses.rglob("*") if p.is_file() and ".trash" not in p.parts}

    def failing(call):
        calls = {"left": step}

        def limited(real):
            def run(*args, **kwargs):
                calls["left"] -= 1
                if calls["left"] == -1:
                    raise OSError(errno.ENOSPC, "No space left on device")
                return real(*args, **kwargs)
            return run

        with monkeypatch.context() as patch:
            patch.setattr(trash, "write_json", limited(trash.write_json))
            patch.setattr(trash, "move_output", limited(trash.move_output))
            response = call()
        return response, calls["left"] < 0

    course.uid()
    before = files()
    response, hit = failing(lambda: client.delete("/api/courses/demo/decks/a"))
    if hit:
        assert response.status_code == 507 and "空間不足" in response.json()["detail"]
        assert files() == before and client.get("/api/trash").json() == []
        response = client.delete("/api/courses/demo/decks/a")
    token = response.json()["trash"]
    deleted = files()
    response, hit = failing(lambda: client.post(f"/api/trash/{token}/restore"))
    if hit:
        assert response.status_code == 507
        assert files() == deleted and len(client.get("/api/trash").json()) == 1
        response = client.post(f"/api/trash/{token}/restore")
    assert response.status_code == 200
    detail = client.get("/api/courses/demo").json()
    assert [(d["id"], d["noteCount"]) for d in detail["decks"]] == [("a", 1)]
    assert len(course.alignment()["segments"]) == 1


def test_a_crash_halfway_is_undone_at_the_next_start(client, monkeypatch):
    course = lecture(client)
    real, moved = trash.move_output, []

    def dies(source, target):
        if len(moved) == 2:
            raise KeyboardInterrupt
        moved.append(source)
        real(source, target)

    with monkeypatch.context() as patch:
        patch.setattr(trash, "move_output", dies)
        patch.setattr(trash, "_undo", lambda moves: None)  # the process is gone, nobody cleans up
        patch.setattr(trash, "unlink_output", lambda path: None)
        with pytest.raises(KeyboardInterrupt):
            trash.discard(course, "deck", "a", "a", entry=course.deck("a"))
    assert not (course.materials / "a.pdf").exists()
    trash.recover()
    assert (course.materials / "a.pdf").exists() and course.deck("a") and trash.entries() == []


def test_a_damaged_record_blocks_nothing_and_is_never_followed(client, courses):
    """Suggestion 2: the record can't send files elsewhere, and a bad one doesn't stop later deletions."""
    create(client, "demo")
    upload(client, "demo", "a.pdf", "b.pdf", "c.pdf")
    tokens = [client.delete(f"/api/courses/demo/decks/{i}").json()["trash"] for i in "ab"]
    for token, change in zip(tokens, ({"deletedAt": "yesterday"}, {"entry": {"id": "b", "source": "../../x.pdf"}}), strict=True):
        meta = courses / ".trash" / token / "meta.json"
        meta.write_text(json.dumps({**json.loads(meta.read_text()), **change}))
    assert client.delete("/api/courses/demo/decks/c").status_code == 200
    listed = client.get("/api/trash").json()
    assert sorted(e["token"] for e in listed if e.get("damaged")) == sorted(tokens)
    assert all(client.post(f"/api/trash/{token}/restore").status_code == 404 for token in tokens)


def test_delete_waits_for_a_reply_and_other_writers(client, monkeypatch):
    """Review 8: a course can't go away while the assistant answers; a deck can."""
    from marginalia.agents import chat

    monkeypatch.setattr(activity, "PATIENCE", 0.05)
    create(client, "demo")
    upload(client, "demo", "a.pdf")

    async def reply(call):
        yield {"type": "text", "delta": "答"}
        found.append(client.delete("/api/courses/demo"))
        found.append(client.delete("/api/courses/demo/decks/a"))
        yield {"type": "done"}

    found = []
    monkeypatch.setattr(chat.claude, "stream", reply)

    async def ask():
        return [e async for e in chat.stream({"course": "demo", "message": "?"})]

    events = asyncio.run(ask())
    assert found[0].status_code == 409 and "回答問題" in found[0].json()["detail"]
    assert found[1].status_code == 200 and events[-1]["type"] == "done"
    token = client.delete("/api/courses/demo").json()["trash"]
    with activity.exclusive("demo"), pytest.raises(activity.Busy):
        asyncio.run(ask())
    assert client.post(f"/api/trash/{token}/restore").status_code == 200


def test_saves_never_replace_a_version_the_editor_has_not_seen(client):
    """Review 9: compare-and-swap for notes and handout sections; both texts are available after a conflict."""
    create(client, "demo")
    upload(client, "demo", "a.pdf")
    client.post("/api/courses/demo/exams", json={"title": "考", "id": "e"})
    for url in ("/api/courses/demo/decks/a/notes/1", "/api/courses/demo/exams/e/handout/1"):
        first = client.put(url, json={"markdown": "甲", "version": None})
        assert first.status_code == 200
        assert client.put(url, json={"markdown": "乙", "version": None}).status_code == 409
        opened = client.get(url).json()["version"]
        assert opened == first.json()["version"]
        assert client.put(url, json={"markdown": "甲改過", "version": opened}).status_code == 200
        late = client.put(url, json={"markdown": "乙改過", "version": opened})
        assert late.status_code == 409
        current = late.json()["current"]
        assert current["markdown"].strip() == "甲改過" and client.get(url).json()["markdown"].strip() == "甲改過"
        assert client.put(url, json={"markdown": "甲改過", "version": opened}).status_code == 200  # sent twice
        assert client.put(url, json={"markdown": "合併", "version": current["version"]}).status_code == 200


def test_jobs_from_the_ui_never_overwrite_edited_notes(courses, runner, monkeypatch):
    """Review 10: a confirmation left open while the note was edited elsewhere."""
    from marginalia.notes import generate

    async def draft(m):
        return "generated", "AI 寫的"

    monkeypatch.setattr(generate, "draft", draft)
    with TestClient(create_app(runner)) as client:  # one event loop for all requests, so the job can run
        regenerate_around_an_edit(client, runner)


def regenerate_around_an_edit(client, runner):
    lecture(client)
    url = "/api/courses/demo/decks/a/notes/1"

    def regenerate():
        body = {"kind": "generate", "decks": ["a"], "slides": [1], "options": {"force": True}}
        job = client.post("/api/courses/demo/jobs", json=body).json()["id"]
        while runner.get(job)["state"] in {"queued", "running"}:
            time.sleep(0.01)
        assert runner.get(job)["state"] == "done"

    regenerate()
    assert client.get(url).json()["markdown"].strip() == "AI 寫的"
    regenerate()  # a page nobody edited can still be redone
    client.put(url, json={"markdown": "我寫的"})
    regenerate()
    assert client.get(url).json()["markdown"].strip() == "我寫的"


def test_import_reports_each_zip_and_is_safe_to_repeat(client, monkeypatch):
    """Review 12."""
    create(client, "demo")

    def bundle(name, body=b"%PDF inside " * 50):
        data = io.BytesIO()
        with zipfile.ZipFile(data, "w") as archive:
            archive.writestr(name, body)
        return data.getvalue()

    broken = bytearray(bundle("x.pdf"))
    broken[60] ^= 0xFF  # inside the stored file: the directory is fine, the checksum isn't
    assert [r["reason"] for r in upload(client, "demo", "crc.zip", body=bytes(broken))["rejected"]] == [
        "ZIP 檔有損壞，請重新下載或壓縮一次"
    ]
    assert "沒有投影片或錄影" in upload(client, "demo", "empty.zip", body=bundle("readme.txt"))["rejected"][0]["reason"]
    assert len(upload(client, "demo", "ok.zip", body=bundle("in.pdf"))["manifest"]["decks"]) == 1
    # The same bytes again (a retry after a lost answer) add nothing; other content under the name does.
    upload(client, "demo", "other.pdf")
    again = upload(client, "demo", "other.pdf")
    assert again["saved"] == [] and again["unchanged"] == ["other.pdf"] and len(again["manifest"]["decks"]) == 2
    assert upload(client, "demo", "other.pdf", body=b"%PDF v2")["saved"] == ["materials/other-2.pdf"]
    # Reading the files can fail on its own: the upload still counts.
    monkeypatch.setattr(ingest, "scan", lambda *a: 1 / 0)
    failed = upload(client, "demo", "late.pdf")
    assert failed["saved"] == ["materials/late.pdf"] and failed["scanFailed"] is True


def test_no_space_is_reported_as_such(client, monkeypatch):
    create(client, "demo")

    def full(*args, **kwargs):
        raise OSError(errno.ENOSPC, "No space left on device")

    monkeypatch.setattr("marginalia.api.exclusive_output", full)
    response = client.post("/api/courses/demo/upload", files=[("files", ("a.pdf", b"%PDF"))])
    assert response.status_code == 507 and "空間不足" in response.json()["detail"]


def test_two_courses_never_share_a_name(client):
    """Suggestion 8."""
    create(client, "作業系統")
    create(client, "資料結構")
    assert client.post("/api/courses", json={"title": "作業系統", "id": "os"}).status_code == 409
    assert client.put("/api/courses/資料結構", json={"title": " 作業系統 "}).status_code == 409
    assert client.put("/api/courses/資料結構", json={"title": "資料結構"}).status_code == 200


def test_course_and_exam_delete_and_restore(client):
    create(client, "demo")
    client.post("/api/courses/demo/exams", json={"title": "期中考", "id": "midterm"})
    token = client.delete("/api/courses/demo/exams/midterm").json()["trash"]
    assert client.get("/api/courses/demo/exams").json() == []
    client.post(f"/api/trash/{token}/restore")
    assert client.get("/api/courses/demo/exams").json()[0]["title"] == "期中考"
    token = client.delete("/api/courses/demo").json()["trash"]
    assert client.get("/api/courses").json() == []
    assert client.get("/files/.trash/meta.json").status_code == 404
    client.post(f"/api/trash/{token}/restore")
    assert Exam(Course("demo"), "midterm").exists()


def test_deleted_past_paper_can_be_restored(client):
    create(client, "demo")
    client.post("/api/courses/demo/exams", json={"title": "期中考", "id": "midterm"})
    base = "/api/courses/demo/exams/midterm/uploads"
    name = client.post(f"{base}/text", json={"text": "第一題"}).json()["name"]
    result = client.delete(f"{base}/{name}").json()
    assert result["uploads"] == []
    client.post(f"/api/trash/{result['trash']}/restore")
    assert Exam(Course("demo"), "midterm").uploads()[0]["name"] == name


def test_delete_waits_for_running_jobs(client, runner):
    create(client, "demo")
    upload(client, "demo", "a.pdf")
    runner.jobs["x"] = {"id": "x", "course": "demo", "state": "running", "createdAt": ""}
    for path in ("/api/courses/demo", "/api/courses/demo/decks/a"):
        assert client.delete(path).status_code == 409
    assert (Course("demo").materials / "a.pdf").exists()


def test_old_trash_is_purged_on_the_next_delete(client, courses):
    create(client, "old")
    create(client, "new")
    token = client.delete("/api/courses/old").json()["trash"]
    expire(courses, token)
    client.delete("/api/courses/new")
    assert [e["title"] for e in client.get("/api/trash").json()] == ["new"]


def test_a_conflict_shows_a_note_with_a_plain_date(client):
    """YAML reads an unquoted `updatedAt: 2026-01-02` as a date, which plain JSON cannot hold."""
    create(client, "demo")
    course = Course("demo")
    course.save_manifest({"decks": [{"id": "a", "title": "a", "source": "materials/a.pdf"}], "videos": []})
    path = course.note_path("a", 1)
    path.parent.mkdir(parents=True)
    path.write_text("---\nstatus: draft\nupdatedAt: 2026-01-02\n---\n甲\n", "utf-8")
    late = client.put("/api/courses/demo/decks/a/notes/1", json={"markdown": "乙", "version": "old"})
    assert late.status_code == 409
    assert late.json()["current"]["meta"]["updatedAt"] == "2026-01-02"


def test_correcting_a_segment_replaces_the_automatic_match(client):
    create(client, "demo")
    course = Course("demo")
    course.save_manifest({"decks": [{"id": "a", "title": "a", "source": "materials/a.pdf"}],
                          "videos": [{"id": "v", "title": "v", "source": "materials/v.mp4"}]})  # fmt: skip
    write_json(course.gen / "alignment.json", {"segments": [
        {"video": "v", "start": 0, "end": 20, "deck": "a", "slide": 1},
        {"video": "v", "start": 20, "end": 40, "deck": "a", "slide": 2}]})  # fmt: skip
    body = {"video": "v", "start": 0, "end": 20, "deck": "a", "slide": 3}
    segments = client.put("/api/courses/demo/alignment/segments", json=body).json()["segments"]
    assert [(s["start"], s["slide"], s.get("manual", False)) for s in segments] == [(0, 3, True), (20, 2, False)]


def test_unreadable_deck_fails_with_a_message_for_the_user(client, runner):
    create(client, "demo")
    upload(client, "demo", "壞掉的.pdf", body=b"not a pdf")
    course = Course("demo")
    deck = course.manifest()["decks"][0]["id"]
    with pytest.raises(JobError, match="「壞掉的」打不開"):
        slides.render_deck(course, deck)


def test_pipeline_runs_the_checks_only_when_asked(client, monkeypatch):
    from marginalia.notes import generate, review

    create(client, "demo")
    upload(client, "demo", "Week 1.pdf")
    monkeypatch.setattr(slides, "render_deck", lambda *a: None)
    monkeypatch.setattr(pipeline.align, "align_course", lambda *a: {"segments": []})
    monkeypatch.setattr(generate, "generate_deck", lambda course, deck, progress: progress(1.0, "寫好了"))
    checked = []
    monkeypatch.setattr(review, "review_deck", lambda course, deck, progress: checked.append(deck))
    seen = []
    pipeline.process(Course("demo"), progress=lambda f, m: seen.append((f, m)))
    assert checked == [] and seen[-1][0] == 1.0
    assert any("Week 1" in message for _, message in seen)  # the name the user knows, not the id
    pipeline.process(Course("demo"), progress=lambda f, m: seen.append((f, m)), review=True)
    assert checked == ["week-1"] and seen[-1][0] == 1.0


@pytest.fixture
def export_site(client, runner, monkeypatch):
    def reader(out, base, progress):
        out.mkdir()
        (out / "index.html").write_text(base)

    monkeypatch.setattr(site_export, "_build_reader", reader)

    async def run(course, options):
        job = await runner.create(Course(course), "export", options=options)
        await runner.tasks[job["id"]]
        return runner.get(job["id"])

    def confirmed(course, **options):
        return asyncio.run(run(course, {**agree(client, course), **options}))

    return confirmed


def agree(client, course) -> dict:
    """What the export dialog sends back after showing the contents."""
    return {
        "version": client.get(f"/api/courses/{course}/export").json()["version"],
        "videoUrls": client.get(f"/api/courses/{course}").json()["info"]["videoUrls"],
    }


def archive_text(client, course, job) -> str:
    response = client.get(f"/api/courses/{course}/export/{job}")
    assert response.status_code == 200, response.text
    with zipfile.ZipFile(io.BytesIO(response.content)) as archive:
        return "".join(archive.read(n).decode() for n in archive.namelist() if n.endswith(".json"))


def test_export_job_builds_a_downloadable_site(client, export_site):
    create(client, "作業系統")
    assert client.get("/api/courses/作業系統/export").json()["latest"] is None
    job = export_site("作業系統", base="/os/")
    assert job["state"] == "done"
    latest = client.get("/api/courses/作業系統/export").json()["latest"]
    assert (latest["job"], latest["base"]) == (job["id"], "/os/")
    with zipfile.ZipFile(io.BytesIO(client.get(f"/api/courses/作業系統/export/{job['id']}").content)) as archive:
        assert {"index.html", "404.html", "data/courses.json"} <= set(archive.namelist())
        assert archive.read("404.html") == b"/os/"
    # The checked route is the only way to it.
    assert client.get(f"/files/作業系統/generated/export/{job['id']}.zip").status_code == 404
    assert client.get(f"/files/作業系統/materials/../generated/export/{job['id']}.json").status_code == 404
    agreed = agree(client, "作業系統")
    for wrong in ({"base": "os"}, {"exclude": {"transcript": True}}, {"exclude": {"exams": "e"}}, {"version": None}):
        body = {"kind": "export", "options": {**agreed, **wrong}}
        assert client.post("/api/courses/作業系統/jobs", json=body).status_code == 422
    assert export_site("作業系統", version=None)["state"] == "failed"


def private_things(client, course: Course) -> dict:
    """Ways something the user wrote for themselves turns up in a course."""
    return {
        "note": lambda: client.put("/api/courses/demo/decks/a/notes/1", json={"markdown": "PRIVATE 筆記"}),
        "exam": lambda: (
            client.post("/api/courses/demo/exams", json={"title": "PRIVATE 考", "id": "p"}),
            Exam(course, "p").save_quiz([{"id": "q1", "type": "short", "prompt": "PRIVATE", "points": 1}], ["a"]),
        ),
        "recording": lambda: ((course.materials / "PRIVATE.wav").write_bytes(b"RIFF"), ingest.scan(course)),
        "deck name": lambda: client.put("/api/courses/demo/decks/a", json={"title": "PRIVATE 簡報"}),
        "video address": lambda: client.put("/api/courses/demo", json={"videoUrls": {"v": "https://private.example/PRIVATE"}}),
    }  # fmt: skip


THINGS = ["note", "exam", "recording", "deck name", "video address"]


@pytest.mark.parametrize("thing", THINGS)
def test_nothing_added_after_confirming_is_published(client, runner, export_site, monkeypatch, thing):
    """Second review 1: neither before the job starts, nor while it runs, nor by asking for an old job again."""
    course = lecture(client)
    add = private_things(client, course)[thing]
    old = export_site("demo")["params"]["options"]
    agreed = agree(client, "demo")

    build = site_export._build_reader
    monkeypatch.setattr(site_export, "_build_reader", lambda *args: (add(), build(*args)))
    during = export_site("demo", **agreed)
    assert during["state"] == "failed" and "重新匯出" in during["error"]
    assert not list(course.gen.glob("export/*"))
    monkeypatch.setattr(site_export, "_build_reader", build)

    for options in (agreed, old):
        refused = client.post("/api/courses/demo/jobs", json={"kind": "export", "options": options})
        assert refused.status_code == 409 and "重新確認" in refused.json()["detail"]
        assert "重新確認" in export_site("demo", **options)["error"]  # the job checks for itself
    assert export_site("demo")["state"] == "done"  # shown and agreed to


def test_the_address_of_a_deleted_video_does_not_block_exporting(client, export_site):
    """Third review 2: the address stays for a restore, but only videos the course has are shown and agreed to."""
    course = lecture(client)
    (course.materials / "v.wav").write_bytes(b"RIFF")
    ingest.scan(course)
    [video] = course.manifest()["videos"]
    urls = {video["id"]: "https://example.com/v.mp4"}
    client.put("/api/courses/demo", json={"videoUrls": urls})
    assert export_site("demo")["state"] == "done"
    token = client.delete(f"/api/courses/demo/videos/{video['id']}").json()["trash"]
    shown = client.get("/api/courses/demo/export").json()
    assert shown["contents"]["videos"] == []
    assert export_site("demo", version=shown["version"], videoUrls={})["state"] == "done"
    assert client.get("/api/courses/demo").json()["info"]["videoUrls"] == urls
    assert client.post(f"/api/trash/{token}/restore").status_code == 200
    shown = client.get("/api/courses/demo/export").json()
    assert [v["id"] for v in shown["contents"]["videos"]] == [video["id"]]
    assert export_site("demo", version=shown["version"], videoUrls=urls)["state"] == "done"


def test_the_zip_is_what_was_frozen_not_what_the_course_became(client, export_site, monkeypatch):
    course = lecture(client)
    seen = {}

    def reader(out, base, progress):
        client.put("/api/courses/demo/decks/a/notes/1", json={"markdown": "PRIVATE"})
        out.mkdir()
        (out / "index.html").write_text(base)

    def expired(course):
        for path in course.gen.glob("export/*.zip"):
            archive = zipfile.ZipFile(path)
            seen["text"] = "".join(archive.read(n).decode() for n in archive.namelist() if n.endswith(".json"))

    options = agree(client, "demo")
    monkeypatch.setattr(site_export, "_build_reader", reader)
    monkeypatch.setattr(site_export, "latest", expired)
    export_site("demo", **options)
    assert "老師說的話" in seen["text"] and "PRIVATE" not in seen["text"]
    assert course.note_path("a", 1).exists()


def test_a_frozen_course_is_from_one_moment(client, tmp_path, monkeypatch):
    course = lecture(client)
    read, turns = export._read, iter(range(1000))
    note = course.path("notes", "a", "001.md")

    def busy(*args):
        write_text(note, f"第 {next(turns)} 版")
        return read(*args)

    monkeypatch.setattr(export, "_read", busy)
    with pytest.raises(export.Changed):
        export.freeze(course, tmp_path / "out")
    assert not [p for p in (tmp_path / "out").rglob("*") if p.is_file()]
    monkeypatch.setattr(export, "_read", read)
    export.freeze(course, tmp_path / "out")


def test_a_deck_that_is_not_converted_leaves_no_trace(client, export_site):
    """Second review 3: not in the list, the alignment, the exams or a file of its own."""
    course = lecture(client)
    (course.materials / "third.pdf").write_bytes(b"%PDF")
    ingest.scan(course)
    client.put("/api/courses/demo/decks/third", json={"title": "還沒公開的標題"})
    data = json.loads((course.gen / "alignment.json").read_text())
    data["segments"].append({"video": "v", "deck": "third", "slide": 1, "start": 900, "end": 901})
    write_json(course.gen / "alignment.json", data)
    client.post("/api/courses/demo/exams", json={"title": "期中考", "id": "e", "scope": {"decks": ["a", "third"]}})
    Exam(course, "e").save_quiz([{"id": "q1", "type": "short", "prompt": "考題", "points": 1}], ["a", "third"])
    contents = client.get("/api/courses/demo/export").json()["contents"]
    assert contents["unconverted"] == ["還沒公開的標題"] and contents["decks"] == 1
    job = export_site("demo")
    text = archive_text(client, "demo", job["id"])
    assert "老師說的話" in text and "third" not in text and "還沒公開的標題" not in text and "期中考" not in text
    with zipfile.ZipFile(io.BytesIO(client.get(f"/api/courses/demo/export/{job['id']}").content)) as archive:
        assert not [n for n in archive.namelist() if "third" in n]


def test_a_deleted_recording_does_not_hide_older_questions(client, export_site):
    """Second review, suggestion 3: only a deleted deck makes their source uncertain."""
    course = lecture(client)
    client.post("/api/courses/demo/exams", json={"title": "期中考", "id": "e"})
    question = {"id": "q1", "type": "short", "prompt": "舊考題", "points": 1}
    write_json(Exam(course, "e").path("quiz.json"), {"hash": "h", "questions": [question]})  # no `decks` recorded
    token = client.delete("/api/courses/demo/videos/v").json()["trash"]
    assert "舊考題" in archive_text(client, "demo", export_site("demo")["id"])
    client.post(f"/api/trash/{token}/restore")
    client.delete("/api/courses/demo/decks/a")
    assert client.get("/api/courses/demo/export").json()["contents"]["exams"][0]["questions"] == 0


@pytest.mark.parametrize("remove", ["hide", "delete", "delete-exam", "hide-exam", "edit", "rename"])
def test_an_export_expires_when_something_in_it_changes(client, export_site, remove):
    """Review 5, second review 2."""
    course = lecture(client)
    client.post("/api/courses/demo/exams", json={"title": "考", "id": "e"})
    Exam(course, "e").save_quiz([{"id": "q1", "type": "short", "prompt": "考題", "points": 1}], ["a"])
    client.put("/api/courses/demo/decks/a/notes/1", json={"markdown": "改一下，私人段落"})
    first, job = export_site("demo")["id"], export_site("demo")["id"]
    assert client.get(f"/api/courses/demo/export/{first}").status_code == 410  # replaced by the newer one
    # What the site doesn't have can change freely.
    course.set_status("deck:a", {"state": "done"})
    (course.materials / "later.pdf").write_bytes(b"%PDF")
    ingest.scan(course)
    assert client.get("/api/courses/demo/export").json()["latest"]["job"] == job
    {
        "hide": lambda: client.put("/api/courses/demo", json={"hiddenDecks": ["a"]}),
        "edit": lambda: client.put("/api/courses/demo/decks/a/notes/1", json={"markdown": "改一下"}),
        "rename": lambda: client.put("/api/courses/demo", json={"title": "新的名稱"}),
        "delete": lambda: client.delete("/api/courses/demo/decks/a"),
        "delete-exam": lambda: client.delete("/api/courses/demo/exams/e"),
        "hide-exam": lambda: client.put("/api/courses/demo/exams/e", json={"hidden": True}),
    }[remove]()
    assert client.get(f"/api/courses/demo/export/{job}").status_code == 410
    assert client.get("/api/courses/demo/export").json()["latest"] is None
    assert not list(Course("demo").gen.glob("export/*.zip"))


def test_the_export_just_made_replaces_the_others_whatever_the_clock_says(client, export_site, monkeypatch):
    """Two in the same second, or a clock set back: the new one must be the one that stays."""

    class Clock:
        times = iter(["2026-01-02T00:00:00", *["2026-01-01T00:00:00"] * 5])

        @classmethod
        def now(cls):
            return datetime.fromisoformat(next(cls.times))

    lecture(client)
    monkeypatch.setattr(site_export, "datetime", Clock)
    for _ in range(6):
        job = export_site("demo")["id"]
        assert client.get("/api/courses/demo/export").json()["latest"]["job"] == job


def test_exam_material_is_published_by_where_it_came_from(client, export_site):
    """Review 3: narrowing the scope later must not publish questions written from a hidden deck."""
    create(client, "demo")
    upload(client, "demo", "a.pdf", "b.pdf", "c.pdf")
    convert(Course("demo"))
    client.post("/api/courses/demo/exams", json={"title": "期中考", "id": "e", "scope": {"decks": ["a", "b"]}})
    exam = Exam(Course("demo"), "e")
    question = {"id": "q1", "type": "short", "prompt": "隱藏的考題", "points": 1, "origin": "past"}
    exam.save_quiz([question], ["a", "b"])
    client.put("/api/courses/demo", json={"hiddenDecks": ["b"]})
    # What is hidden stays in the saved scope until the user takes it out.
    saved = client.put("/api/courses/demo/exams/e", json={"scope": {"decks": ["a", "b"]}})
    assert saved.status_code == 200 and saved.json()["scope"]["decks"] == ["a", "b"]
    assert "隱藏的考題" not in archive_text(client, "demo", export_site("demo")["id"])
    client.put("/api/courses/demo/exams/e", json={"scope": {"decks": ["a"]}})
    assert client.put("/api/courses/demo/exams/e", json={"scope": {"decks": ["a", "b"]}}).status_code == 422
    assert "隱藏的考題" not in archive_text(client, "demo", export_site("demo")["id"])
    assert client.get("/api/courses/demo/export").json()["contents"]["exams"][0]["withheld"] == 1
    # Without a record of its decks it can't be shown to be public either, until it is generated again.
    write_json(exam.path("quiz.json"), {"hash": "h", "questions": [question]})
    assert "隱藏的考題" not in archive_text(client, "demo", export_site("demo")["id"])
    exam.save_quiz([question], ["a"])
    assert "隱藏的考題" in archive_text(client, "demo", export_site("demo")["id"])


def test_export_lists_what_it_publishes_and_leaves_out_what_is_excluded(client, export_site):
    """Suggestion 1."""
    course = lecture(client)
    write_json(course.deck_path("a", "slides.json"), [{"index": 1, "title": "第一頁", "speakerNotes": "備註內容"}])
    client.put("/api/courses/demo/decks/a/notes/1", json={"markdown": "手寫內容"})
    client.post("/api/courses/demo/exams", json={"title": "期中考", "id": "e"})
    Exam(course, "e").save_quiz([{"id": "q1", "type": "short", "prompt": "考題內容", "points": 1}], ["a"])
    client.put("/api/courses/demo/exams/e/handout/1", json={"markdown": "手寫講義"})
    contents = client.get("/api/courses/demo/export").json()["contents"]
    assert {k: contents[k] for k in ("decks", "slides", "notes", "editedNotes", "speakerNotes", "transcripts")} == {
        "decks": 1, "slides": 1, "notes": 0, "editedNotes": 1, "speakerNotes": 1, "transcripts": 1}  # fmt: skip
    assert contents["exams"] == [
        {"id": "e", "title": "期中考", "sections": 1, "editedSections": 1, "questions": 1, "withheld": 0}]  # fmt: skip
    private = ("老師說的話", "手寫內容", "備註內容", "考題內容", "手寫講義")
    everything = archive_text(client, "demo", export_site("demo")["id"])
    assert all(text in everything for text in private)
    # Notes and handout sections of one's own are separate choices.
    text = archive_text(client, "demo", export_site("demo", exclude={"edited": True})["id"])
    assert "手寫內容" not in text and "手寫講義" in text
    text = archive_text(client, "demo", export_site("demo", exclude={"editedSections": True})["id"])
    assert "手寫內容" in text and "手寫講義" not in text and "考題內容" in text
    exclude = {"transcripts": True, "edited": True, "speakerNotes": True, "exams": ["e"]}
    text = archive_text(client, "demo", export_site("demo", exclude=exclude)["id"])
    assert not any(t in text for t in private) and "期中考" not in text
    # The site links to a transcript only when it has one.
    assert '"transcriptStatus": "done"' in everything and '"transcriptStatus": "done"' not in text
