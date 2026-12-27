"""Managing a course from the UI: import feedback, rename, delete with undo, corrections and the site export job."""

from __future__ import annotations

import asyncio
import io
import json
import zipfile
from datetime import datetime, timedelta

import pytest
from fastapi.testclient import TestClient

from marginalia import config, ingest, jobs, pipeline, site_export, slides, trash
from marginalia.api import create_app
from marginalia.errors import JobError
from marginalia.exam.store import Exam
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


def test_restore_never_overwrites(client):
    create(client, "demo")
    upload(client, "demo", "a.pdf")
    token = client.delete("/api/courses/demo/decks/a").json()["trash"]
    upload(client, "demo", "a.pdf", body=b"%PDF new")
    assert client.post(f"/api/trash/{token}/restore").status_code == 409
    assert (Course("demo").materials / "a.pdf").read_bytes() == b"%PDF new"
    assert client.get("/api/trash").json()[0]["token"] == token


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
    meta = courses / ".trash" / token / "meta.json"
    past = datetime.now().astimezone() - timedelta(days=trash.KEEP_DAYS + 1)
    meta.write_text(json.dumps({**json.loads(meta.read_text()), "deletedAt": past.isoformat()}))
    client.delete("/api/courses/new")
    assert [e["title"] for e in client.get("/api/trash").json()] == ["new"]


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


def test_export_job_builds_a_downloadable_site(client, runner, monkeypatch):
    create(client, "作業系統")
    assert client.get("/api/courses/作業系統/export").status_code == 404

    def reader(out, base, progress):
        out.mkdir()
        (out / "index.html").write_text(base)

    monkeypatch.setattr(site_export, "_build_reader", reader)

    async def run(options):
        job = await runner.create(Course("作業系統"), "export", options=options)
        await runner.tasks[job["id"]]
        return runner.get(job["id"])

    assert asyncio.run(run({"base": "/os/"}))["state"] == "done"
    with zipfile.ZipFile(io.BytesIO(client.get("/api/courses/作業系統/export").content)) as archive:
        assert {"index.html", "404.html", "data/courses.json"} <= set(archive.namelist())
        assert archive.read("404.html") == b"/os/"
    failed = asyncio.run(run({"base": "os"}))
    assert failed["state"] == "failed" and "網址路徑" in failed["error"]
