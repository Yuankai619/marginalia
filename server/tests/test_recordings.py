import io
import time
import wave

import numpy as np
import pytest
from fastapi.testclient import TestClient

from marginalia import config, ingest, site_export
from marginalia.api import create_app
from marginalia.export import export_courses
from marginalia.jobs import JobRunner
from marginalia.recordings import analyze, attribution, diarize, library, store
from marginalia.recordings.diarize import Turn
from marginalia.store import Course, read_json, write_json


@pytest.fixture
def root(monkeypatch, tmp_path):
    path = tmp_path / ".hidden" / "courses"
    monkeypatch.setattr(config, "COURSES_DIR", path)
    return path


def client():
    return TestClient(create_app(JobRunner()), headers={"X-Recording-Writer": "d" * 32})


def start(c, **options):
    res = c.post("/api/recordings", json={"kind": "audio", "format": "wav", **options})
    assert res.status_code == 200
    return f"/api/recordings/{res.json()['id']}"


def audio():
    buf = io.BytesIO()
    with wave.open(buf, "wb") as f:
        f.setparams((1, 2, 16000, 0, "NONE", ""))
        f.writeframes((2000 * np.sin(np.arange(64000) * 0.1)).astype("<i2").tobytes())
    return buf.getvalue()


def finish(c, path, chunks):
    result = c.post(f"{path}/finish", json={"chunks": chunks})
    assert result.status_code == 200
    for _ in range(300):
        r = c.get(path).json()
        if r["state"] != "processing":
            return r
        time.sleep(0.02)
    pytest.fail("Recording did not finish")


def test_durable_upload_and_recovery(root, monkeypatch):
    with client() as c:
        path = start(c, title="研究會")
        assert c.get("/api/courses").json()[0]["title"] == "研究會"
        assert c.put(f"{path}/chunks/1", content=b"bad").status_code == 409
        assert c.put(f"{path}/chunks/0", content=b"").status_code == 422
        assert c.put(f"{path}/chunks/0", content=b"abc").json() == {
            "nextChunk": 1,
            "bytes": 3,
        }

    with client() as c:
        assert c.get("/api/recordings").json() == [c.get(path).json()]
        assert c.put(f"{path}/chunks/0", content=b"abc").json()["bytes"] == 3
        assert c.put(f"{path}/chunks/0", content=b"def").status_code == 409
        assert c.post(f"{path}/finish", json={"chunks": 2}).status_code == 409
        monkeypatch.setattr(store, "MAX_CHUNK", 2)
        assert c.put(f"{path}/chunks/1", content=b"abc").status_code == 413
        assert c.delete(path).status_code == 204
        assert c.get(path).status_code == 404


def test_reject_unsafe_inputs(root):
    with client() as c:
        assert (
            c.post(
                "/api/recordings", json={"kind": "video", "format": "wav"}
            ).status_code
            == 422
        )
        assert (
            c.post(
                "/api/recordings",
                json={"kind": "audio", "format": "wav", "course": ".."},
            ).status_code
            == 404
        )
        assert (
            c.post(
                "/api/recordings", headers={"Origin": "https://bad.invalid"}, json={}
            ).status_code
            == 403
        )
        path = start(c)
        rid = path.split("/")[-1]
        (root / "alias").symlink_to(store.private(), target_is_directory=True)
        assert c.get(f"/files/alias/{rid}/session.json").status_code == 404
        (store.folder(rid) / "chunks").symlink_to(root, target_is_directory=True)
        assert c.put(f"{path}/chunks/0", content=b"abc").status_code == 409
        assert not (root / "0").exists()


def test_word_boundaries_overlap_short_and_ambiguous():
    turns = [
        Turn(0, 2, speaker="s1"),
        Turn(2, 4, speaker="s2"),
        Turn(4, 5, uncertain="overlap"),
        Turn(5, 5.3, uncertain="short"),
    ]
    words = [
        {"start": 0, "end": 1, "text": "第一"},
        {"start": 1, "end": 2, "text": "題"},
        {"start": 2, "end": 4, "text": " Maybe."},
        {"start": 4, "end": 5, "text": "嗯"},
        {"start": 5, "end": 5.2, "text": "好"},
        {"start": 6, "end": 7, "text": "Next"},
    ]
    parts = attribution.assign([{"words": words}], turns)
    assert [p["speaker"] for p in parts] == ["s1", "s2", None, None, None]
    assert [p["uncertain"] for p in parts[2:]] == ["overlap", "short", "ambiguous"]
    assert [p["text"] for p in parts] == ["第一題", "Maybe.", "嗯", "好", "Next"]
    middle = attribution.assign([{"start": 1, "end": 3, "text": "Hi"}], turns)
    assert middle[0]["uncertain"] == "ambiguous"


def test_voiceprint_margin_merge_and_delete(root):
    store.private().mkdir(parents=True)
    v = np.array([0.8, 0.6])
    first = library.enroll("王老師", v)
    second = library.enroll("王主任", v)
    speakers = [{"id": "s1"}]
    library.recognize(speakers, {"s1": v})
    assert speakers[0]["match"] == "uncertain"
    with client() as c:
        path = f"/api/voiceprints/{first}"
        assert c.post(f"{path}/merge", json={"source": first}).status_code == 422
        assert c.post(f"{path}/merge", json={"source": second}).json()["samples"] == 2
        assert c.patch(path, json={"name": "主任"}).json()["name"] == "主任"
        assert "vectors" not in c.get("/api/voiceprints").text
        library.recognize(speakers, {"s1": v})
        assert speakers[0]["match"] == "automatic"
        assert c.delete(path).status_code == 204
        assert library.read() == {}
        assert "主任" not in store.private("voiceprints.json").read_text()
        assert c.delete(path).status_code == 404


def fake_asr(course, vid, pcm, turns, progress):
    word = {"start": 0.0, "end": 3.6, "text": "大家打開課本"}
    transcript = {
        "segments": [{**word, "words": [word]}],
        "sourceFingerprint": course.fingerprint(course.video(vid)),
    }
    write_json(course.video_output_path(vid, "transcript.json"), transcript)
    return transcript


def test_recording_job_move_enroll_recognize_and_export(root, tmp_path, monkeypatch):
    # Exercise real FFmpeg and the job runner without fetching any models in CI.
    monkeypatch.setattr(analyze.speech, "decode", fake_asr)
    monkeypatch.setattr(analyze, "encode", lambda _: np.array([1.0, 0.0]))
    monkeypatch.setattr(
        diarize, "windows", lambda *args: [Turn(0, 3.6, np.array([1.0, 0.0]))]
    )
    raw = audio()
    with client() as c:
        first = start(c)
        c.put(f"{first}/chunks/0", content=raw[:5000])
    with client() as c:
        c.put(f"{first}/chunks/1", content=raw[5000:])
        record = finish(c, first, 2)
        assert record["state"] == "ready"
        assert c.put(f"{first}/chunks/2", content=b"x").status_code == 409
        assert finish(c, first, 2)["job"] == record["job"]
        assert (
            c.get(record["mediaUrl"], headers={"Range": "bytes=1-10"}).status_code
            == 206
        )
        speaker = c.get(f"{first}/result").json()["speakers"][0]
        assert speaker["role"] == "老師" and speaker["roleInferred"]
        assert not store.private("voiceprints.json").exists()
        src = Course(record["course"])
        dest = Course("target")
        dest.materials.mkdir(parents=True)
        assert (
            c.patch(first, json={"title": "第一次", "course": "target"}).status_code
            == 200
        )
        vid = record["video"]
        assert src.video(vid) is None and dest.transcript_current(vid)
        assert ingest.scan(dest)["videos"][0]["title"] == "第一次"
        assert (
            c.patch(
                f"{first}/speakers/s1",
                json={"name": "講師甲", "role": "助教", "enroll": True},
            ).status_code
            == 200
        )
        assert not c.get(f"{first}/result").json()["speakers"][0]["roleInferred"]
        second = start(c, course="target")
        c.put(f"{second}/chunks/0", content=raw)
        assert finish(c, second, 1)["state"] == "ready"
        known = c.get(f"{second}/result").json()["speakers"][0]
        assert known["name"] == "講師甲" and known["match"] == "automatic"
        assert c.get("/files/.recordings/voiceprints.json").status_code == 404
        assert "vectors" not in c.get("/api/jobs").text
        out = tmp_path / "export"
        export_courses(out)
        public = "".join(p.read_text() for p in out.rglob("*.json"))
        assert "大家打開課本" in public
        assert all(
            field not in public
            for field in ("講師甲", "voiceprint", "vectors", "words")
        )
        write_json(dest.gen / "alignment.json", {"segments": [{"video": vid}]})
        assert c.patch(first, json={"course": src.id}).status_code == 409


def test_retry_keeps_media_and_never_needs_chunks_again(root, monkeypatch):
    def unavailable(*args):
        raise RuntimeError("Private exception must not reach the job log")

    monkeypatch.setattr(diarize, "windows", unavailable)
    with client() as c:
        path = start(c)
        c.put(f"{path}/chunks/0", content=audio())
        r = finish(c, path, 1)
        assert r["state"] == "failed"
        assert "Private exception" not in c.get("/api/jobs").text
        assert not store.private(r["id"], "chunks").exists()
        media = c.get(r["mediaUrl"]).content
    monkeypatch.setattr(diarize, "windows", lambda *args: [])
    monkeypatch.setattr(analyze.speech, "decode", fake_asr)
    with client() as c:
        assert c.get(path).json()["state"] == "failed"
        ready = finish(c, path, 1)
        assert ready["state"] == "ready"
        assert c.get(ready["mediaUrl"]).content == media
        assert c.get(f"{path}/result").json()["segments"][0]["speaker"] is None
    with client() as c:
        assert c.get(path).json()["state"] == "ready"


def test_no_guess_for_conflicting_or_weak_matches(root):
    store.private().mkdir(parents=True)
    library.enroll("林老師", np.array([1.0, 0.0]))
    candidates = [{"id": "s1"}, {"id": "s2"}, {"id": "s3"}]
    library.recognize(
        candidates,
        {
            "s1": np.array([1.0, 0.0]),
            "s2": np.array([1.0, 0.0]),
            "s3": np.array([0.6, 0.8]),
        },
    )
    assert all(s["match"] == "uncertain" and "name" not in s for s in candidates)


def test_preserve_leading_words_and_do_not_guess_short_utterance():
    turns = [Turn(0.24, 3.0, speaker="s1")]
    segments = [
        {
            "start": 0,
            "end": 2,
            "text": "I have a question",
            "words": [
                {"start": 0, "end": 0.22, "text": "I"},
                {"start": 0.22, "end": 2, "text": " have a question"},
            ],
        },
        {"start": 2.1, "end": 2.45, "text": "OK"},
    ]
    parts = attribution.assign(segments, turns)
    assert parts[0]["speaker"] == "s1" and parts[0]["text"] == "I have a question"
    assert parts[1]["speaker"] is None and parts[1]["uncertain"] == "short"


def test_bilingual_clips_rebase_word_times_and_bound_long_audio(course, monkeypatch):
    from types import SimpleNamespace

    from marginalia.recordings import speech

    turns = [Turn(0, 2, speaker="s1"), Turn(2.4, 4, speaker="s2")]
    clips = list(speech.clips(turns, 10800))
    assert clips[0] == (0, 2.2) and clips[-1][1] == 10800
    assert all(round(b * 16000) - round(a * 16000) <= 120 * 16000 for a, b in clips)
    opening = "Mentioned that the lecture was recorded."
    utterances = iter([("en", opening), ("zh", "我觉得第二组的报告比较完整")])

    def transcribe(audio, **options):
        assert options["word_timestamps"] and options["multilingual"]
        assert not options.get("initial_prompt") and not options.get("hotwords")
        lang, text = next(utterances)
        word = SimpleNamespace(start=0.1, end=1.6, word=text)
        line = SimpleNamespace(start=0.1, end=1.6, text=text, words=[word])
        return [line], SimpleNamespace(language=lang)

    monkeypatch.setattr(
        speech.transcribe,
        "load_model",
        lambda _: SimpleNamespace(transcribe=transcribe),
    )
    course.save_info({"title": "測試"})
    monkeypatch.setattr(speech.transcribe, "_vocabulary", lambda c: "課本詞彙")
    (course.materials / "lecture.m4a").touch()
    course.save_manifest(
        {"decks": [], "videos": [{"id": "lecture", "source": "materials/lecture.m4a"}]}
    )
    result = speech.decode(
        course, "lecture", np.zeros(64000, np.int16), turns, lambda *_: None
    )
    first = result["segments"][0]
    assert first["words"][0]["text"] == first["text"] == opening
    assert attribution.assign(result["segments"], turns)[0]["text"] == opening
    assert result["segments"][1]["words"][0]["start"] == 2.3
    assert result["language"] == "en+zh"
    assert (
        result["segments"][1]["words"][0]["text"]
        == result["segments"][1]["text"]
        == "我覺得第二組的報告比較完整"
    )
    assert course.transcript_current("lecture")


def test_missing_gpu_libraries_use_cpu(monkeypatch):
    import ctranslate2

    from marginalia import transcribe

    monkeypatch.setattr(transcribe.sys, "platform", "linux")
    monkeypatch.setattr(ctranslate2, "get_cuda_device_count", lambda: 1)
    monkeypatch.setattr(transcribe.ctypes, "CDLL", lambda name: True)
    assert transcribe._device() == "auto"

    def missing(name):
        raise OSError("missing CUDA runtime")

    monkeypatch.setattr(transcribe.ctypes, "CDLL", missing)
    assert transcribe._device() == "cpu"


@pytest.fixture
def completed(root, monkeypatch):
    monkeypatch.setattr(analyze.speech, "decode", fake_asr)
    monkeypatch.setattr(analyze, "encode", lambda _: np.array([1.0, 0.0]))
    monkeypatch.setattr(
        diarize, "windows", lambda *args: [Turn(0, 3.6, np.array([1.0, 0.0]))]
    )
    with client() as c:
        course = Course("original")
        course.materials.mkdir(parents=True)
        path = start(c, course=course.id)
        c.put(f"{path}/chunks/0", content=audio())
        record = finish(c, path, 1)
        assert record["state"] == "ready"
        yield c, path, record, course


def test_first_export_of_a_course_made_by_recording_is_not_refused(root):
    """Saving the addresses, which the dialog does first, writes the course's defaults; that changes nothing published."""
    with client() as c:
        course = c.get(start(c, title="研究會")).json()["course"]
        url = f"/api/courses/{course}"
        shown = c.get(f"{url}/export").json()["version"]
        c.put(url, json={"videoUrls": {}})
        assert c.get(f"{url}/export").json()["version"] == shown


def test_renaming_while_processing_is_kept(root, monkeypatch):
    monkeypatch.setattr(analyze, "encode", lambda _: np.array([1.0, 0.0]))
    monkeypatch.setattr(diarize, "windows", lambda *args: [Turn(0, 3.6, np.array([1.0, 0.0]))])
    with client() as c:

        def renamed_meanwhile(course, vid, *args):
            assert c.put(f"/api/courses/{course.id}/videos/{vid}", json={"title": "After"}).status_code == 200
            return fake_asr(course, vid, *args)

        monkeypatch.setattr(analyze.speech, "decode", renamed_meanwhile)
        path = start(c, title="Before")
        c.put(f"{path}/chunks/0", content=audio())
        record = finish(c, path, 1)
        assert (record["state"], record["title"]) == ("ready", "After")
        assert Course(record["course"]).video(record["video"])["title"] == "After"


def test_moving_a_recording_with_a_public_address_leaves_the_old_course_exportable(completed):
    c, path, record, course = completed
    c.put(f"/api/courses/{course.id}", json={"videoUrls": {record["video"]: "https://example.com/r.mp4"}})
    other = c.post("/api/courses", json={"title": "另一門"}).json()["id"]
    assert c.patch(path, json={"course": other}).status_code == 200
    shown = c.get(f"/api/courses/{course.id}/export").json()
    assert shown["contents"]["videos"] == []
    site_export.confirm(course, {"version": shown["version"], "videoUrls": {}})


@pytest.mark.parametrize("operation", ["finish", "discard", "append"])
def test_another_device_cannot_take_recording(root, operation):
    writer = {"X-Recording-Writer": "a" * 32}
    with client() as c:
        record = c.post(
            "/api/recordings", json={"kind": "audio", "format": "wav"}, headers=writer
        ).json()
        path = f"/api/recordings/{record['id']}"
        assert c.put(f"{path}/chunks/0", content=b"first", headers=writer).is_success
        if operation == "finish":
            response = c.post(f"{path}/finish", json={"chunks": 1})
        elif operation == "discard":
            response = c.delete(path, params={"force": True})
        else:
            response = c.put(
                f"{path}/chunks/1",
                content=b"other",
                headers={"X-Recording-Writer": "b" * 32},
            )
        assert response.status_code == 409
        assert c.get(path).json()["active"]
        assert writer["X-Recording-Writer"] not in c.get("/api/recordings").text
    with client() as c:
        assert c.put(f"{path}/chunks/1", content=b"second", headers=writer).is_success
        assert c.delete(path, headers=writer).is_success


def test_stale_writer_needs_explicit_takeover(root):
    import os

    with client() as c:
        record = c.post(
            "/api/recordings",
            json={"kind": "audio", "format": "wav"},
            headers={"X-Recording-Writer": "c" * 32},
        ).json()
        path = f"/api/recordings/{record['id']}"
        os.utime(store.private(record["id"], "session.json"), (1, 1))
        assert c.delete(path).status_code == 409
        assert not c.get(path).json()["active"]
        assert c.delete(path, params={"force": True}).status_code == 204


def test_duplicate_enrollment_needs_confirmation(completed):
    c, path, _, _ = completed
    pid = library.enroll("Prof", np.array([1.0, 0.0]))
    edit = f"{path}/speakers/s1"
    body = {"name": "Prof", "enroll": True}
    assert c.patch(edit, json=body).status_code == 409
    assert len(library.read()) == 1
    assert c.patch(edit, json={**body, "addTo": pid}).is_success
    assert c.get("/api/voiceprints").json()[0]["samples"] == 2
    speakers = [{"id": "s1"}]
    library.recognize(speakers, {"s1": np.array([1.0, 0.0])})
    assert speakers[0]["match"] == "automatic"
    other = library.enroll("Second", np.array([0.0, 1.0]))
    assert (
        c.patch(f"/api/voiceprints/{other}", json={"name": "Prof"}).status_code == 409
    )


def test_append_rollback_preserves_existing_samples(completed, monkeypatch):
    _, _, record, _ = completed
    pid = library.enroll("Prof", np.array([1.0, 0.0]))
    before = library.read()
    real = store.persist

    def fail_result(path, data):
        if path.name == "result.json":
            raise OSError("out of space")
        real(path, data)

    monkeypatch.setattr(store, "persist", fail_result)
    with pytest.raises(OSError):
        analyze.correct(record, "s1", "Prof", None, True, pid)
    assert library.read() == before


def test_round_trip_and_retry_after_move_failure(completed, monkeypatch):
    c, path, record, source = completed
    target = Course("target")
    target.materials.mkdir(parents=True)
    with monkeypatch.context() as m:

        def fail_save(_):
            raise OSError("out of space")

        m.setattr(store, "save", fail_save)
        assert c.patch(path, json={"course": target.id}).status_code == 500
    assert c.patch(path, json={"course": target.id}).status_code == 200
    assert c.patch(path, json={"course": source.id}).status_code == 200
    assert source.transcript_current(record["video"])


def test_rename_does_not_wait_for_unrelated_job(completed):
    c, path, _, _ = completed
    cpu = c.app.state.jobs.cpu
    c.portal.call(cpu.acquire)
    import asyncio

    async def release_later():
        asyncio.get_running_loop().call_later(1.5, cpu.release)

    c.portal.call(release_later)
    before = time.monotonic()
    assert c.patch(path, json={"title": "A"}).is_success
    assert time.monotonic() - before < 1


def test_move_during_alignment_refused_immediately(completed):
    c, path, _, source = completed
    target = Course("target")
    target.materials.mkdir(parents=True)
    c.app.state.jobs.jobs["busy"] = {
        "state": "running",
        "kind": "align",
        "course": source.id,
        "params": {},
        "createdAt": "",
    }
    assert c.patch(path, json={"course": target.id}).status_code == 409
    assert c.delete(path).status_code == 409
    assert c.patch(path, json={"title": "new title"}).is_success


def test_scan_and_publication_keep_both_entries(root, monkeypatch):
    from concurrent.futures import ThreadPoolExecutor
    from threading import Event

    from marginalia.recordings import publish

    course = Course("shared")
    course.materials.mkdir(parents=True)
    (course.materials / "existing.mp4").touch()
    reading, resume = Event(), Event()

    def duration(_):
        reading.set()
        assert resume.wait(5)
        return 2

    monkeypatch.setattr(ingest.media, "duration", duration)
    with ThreadPoolExecutor(2) as pool:
        scan = pool.submit(ingest.scan, course)
        assert reading.wait(5)
        saved = pool.submit(
            publish.register,
            course,
            {"id": "recording", "source": "materials/recording.mp4"},
        )
        try:
            saved.result(timeout=0.2)
        except TimeoutError:
            pass
        finally:
            resume.set()
        scan.result()
        saved.result()
    assert {v["id"] for v in course.manifest()["videos"]} == {"existing", "recording"}


@pytest.mark.parametrize("startup", [True, False])
def test_killed_voiceprint_write_is_cleaned(root, startup):
    store.private().mkdir(parents=True)
    pid = library.enroll("Marker", np.array([1.0, 0.0]))
    orphan = store.private(".tmp-" + "a" * 32)
    unrelated = store.private(".tmp-user")
    unrelated.touch()
    orphan.write_bytes(store.private("voiceprints.json").read_bytes())
    if startup:
        with client():
            pass
    else:
        library.delete(pid)
    assert not orphan.exists() and unrelated.exists()


def test_republish_reclaims_spool_after_checkpoint(completed):
    from marginalia.recordings import publish

    _, _, record, course = completed
    rid = record["id"]
    store.durable(store.chunk(rid, 0), audio())
    staged = store.private(rid, "output.m4a")
    staged.hardlink_to(course.source_path(course.video(record["video"])["source"]))
    assert publish.publish(course, record) == record["video"]
    assert not staged.exists() and not store.private(rid, "chunks").exists()


def test_delete_published_media_results_and_alignment(completed):
    c, path, record, course = completed
    vid = record["video"]
    write_json(
        course.gen / "alignment.json",
        {
            "videos": {vid: {}, "other": {}},
            "segments": [{"video": vid}, {"video": "other"}],
        },
    )
    pid = library.enroll("Prof", np.array([1.0, 0.0]))
    (course.video_dir(vid) / "frames.npz").touch()
    assert c.delete(path).status_code == 204
    assert c.get(record["mediaUrl"]).status_code == 404
    assert c.get(path + "/result").status_code == 404
    assert not store.folder(record["id"]).exists()
    assert not course.video(vid) and not course.video_dir(vid).exists()
    assert read_json(course.gen / "alignment.json") == {
        "videos": {"other": {}},
        "segments": [{"video": "other"}],
    }
    assert pid in library.read() and course.exists()


def test_delete_replaced_media_refused(completed):
    c, path, record, course = completed
    source = course.source_path(course.video(record["video"])["source"])
    source.write_bytes(b"replacement")
    assert c.delete(path).status_code == 409
    assert source.read_bytes() == b"replacement"


@pytest.mark.parametrize("failure", [True, False])
def test_delete_discard_and_auto_course_cleanup(root, failure):
    with client() as c:
        path = start(c)
        if failure:
            c.put(f"{path}/chunks/0", content=b"bad")
            assert finish(c, path, 1)["state"] == "failed"
        assert c.delete(path).status_code == 204
        assert c.get("/api/courses").json() == []


def test_zero_length_word_keeps_speaker_but_not_overlap():
    words = [
        {"text": t, "start": a, "end": b}
        for t, a, b in [("a", 0, 1), (" b", 1, 1), (" c", 1, 2), (" x", 2, 2)]
    ]
    parts = attribution.assign(
        [{"words": words}], [Turn(0, 2, speaker="s1"), Turn(2, 3, uncertain="overlap")]
    )
    assert [(p["text"], p["speaker"]) for p in parts] == [("a b c", "s1"), ("x", None)]
    assert parts[-1]["uncertain"] == "overlap"


def test_scan_ignores_date_like_recording_id(course, monkeypatch):
    vid = "rec-a840118e" + "b" * 24
    (course.materials / f"{vid}.m4a").touch()
    monkeypatch.setattr(ingest.media, "duration", lambda p: 1)
    course.save_manifest(
        {
            "decks": [],
            "videos": [
                {"source": f"materials/{vid}.m4a", "id": vid, "date": "2026-04-01"}
            ],
        }
    )
    assert ingest.scan(course)["videos"][0]["date"] == "2026-04-01"


@pytest.mark.parametrize("invalid", [b"{", b"[]", b'{"state":"recording"}', b"\xff"])
def test_one_corrupt_session_does_not_hide_others(root, invalid):
    with client() as c:
        path = start(c)
        bad = start(c).split("/")[-1]
        store.private(bad, "session.json").write_bytes(invalid)
        result = c.get("/api/recordings")
        assert result.status_code == 200
        assert result.json() == [c.get(path).json()]
        assert result.headers["X-Damaged-Recordings"] == "1"
        assert c.get(f"/api/recordings/{bad}").json()["detail"] == "錄製紀錄損壞"


def test_move_back_to_original_course(completed):
    c, path, record, source = completed
    target = Course("target")
    target.materials.mkdir(parents=True)
    assert c.patch(path, json={"course": target.id}).is_success
    assert c.patch(path, json={"course": source.id}).is_success
    assert source.transcript_current(record["video"])


def test_cross_channel_match_and_uncertain_suggestion(root):
    store.private().mkdir(parents=True)
    vector = np.array([1.0, 0.0])
    channel = np.array([0.5, np.sqrt(0.75)])
    pid = library.enroll("A", vector, channel=channel)
    speaker = {"id": "s1"}
    library.recognize([speaker], {"s1": channel})
    assert speaker["match"] == "automatic"
    assert speaker["voiceprint"] == pid
    second = {"id": "s2"}
    library.recognize([second], {"s2": np.array([0.73, -np.sqrt(1 - 0.73**2)])})
    assert second["match"] == "uncertain" and "name" not in second
    assert second["suggestion"] == pid
    library.delete(pid)
    assert library.read() == {}


def test_auto_course_cleanup_keeps_user_changes(root):
    with client() as c:
        path = start(c)
        source = Course(c.get(path).json()["course"])
        source.save_info({"title": "Custom"})
        assert c.delete(path).is_success
        assert source.info()["title"] == "Custom"


def test_cleanup_after_moving_only_recording(completed):
    c, _, _, dest = completed
    path = start(c)
    c.put(f"{path}/chunks/0", content=audio())
    record = finish(c, path, 1)
    assert c.patch(path, json={"course": dest.id}).is_success
    assert not Course(record["course"]).exists()
    assert c.patch(path, json={"course": record["course"]}).is_success
    assert Course(record["course"]).transcript_current(record["video"])


def test_single_match_with_no_runner_up_needs_stronger_evidence(root):
    store.private().mkdir(parents=True)
    library.enroll("A", np.array([0.0, 1.0]), channel=np.array([1.0, 0.0]))
    speaker = {"id": "s1"}
    library.recognize([speaker], {"s1": np.array([0.80, 0.60])})
    assert speaker["match"] == "uncertain" and "name" not in speaker


def test_new_api_sessions_require_a_writer(root):
    with TestClient(create_app(JobRunner())) as c:
        body = {"kind": "audio", "format": "wav"}
        assert c.post("/api/recordings", json=body).status_code == 422
        assert (
            c.post(
                "/api/recordings", json=body, headers={"X-Recording-Writer": "x"}
            ).status_code
            == 422
        )
        assert not store.private().exists()


def test_legacy_session_must_expire_before_takeover(root):
    import os

    record = store.create(None, None, "audio", "wav")
    rid = record["id"]
    path = f"/api/recordings/{rid}"
    with client() as c:
        assert c.delete(path, params={"force": True}).status_code == 409
        os.utime(store.private(rid, "session.json"), (1, 1))
        assert c.delete(path).status_code == 409
        assert c.delete(path, params={"force": True}).status_code == 204


def test_channel_compensation_preserves_a_strong_direct_match(root):
    store.private().mkdir(parents=True)
    library.enroll("A", np.array([1.0, 0.0]), channel=np.array([0.0, 1.0]))
    speaker = {"id": "s1"}
    library.recognize(
        [speaker],
        {"s1": np.array([0.86, np.sqrt(1 - 0.86**2)])},
        {"s1": np.array([0.0, 1.0])},
    )
    assert speaker["match"] == "automatic"


@pytest.mark.parametrize("size", [0, 0xFFFFFFFF])
def test_streaming_wav_length_placeholders(root, size):
    from marginalia.recordings import publish

    record = store.create(None, "streaming", "audio", "wav")
    raw = bytearray(audio())
    raw[4:8] = raw[40:44] = size.to_bytes(4, "little")
    store.append(record["id"], 0, raw)
    course = Course(record["course"])
    vid = publish.publish(course, store.load(record["id"]))
    assert abs(course.video(vid)["duration"] - 4) < 0.2


def test_crash_during_voiceprint_replace(root):
    import subprocess
    import sys

    store.private().mkdir(parents=True)
    pid = library.enroll("Keep", np.array([1.0, 0.0]))
    # Exit after the temp file was synced but before the atomic replace.
    program = """
import os
from pathlib import Path
import sys
import numpy as np
from marginalia import config
from marginalia.recordings import library
config.COURSES_DIR = Path(sys.argv[1])
os.replace = lambda *a, **kw: os._exit(31)
library.enroll("Interrupted", np.array([0., 1.]))
"""
    result = subprocess.run([sys.executable, "-c", program, str(root)], check=False)
    assert result.returncode == 31
    assert len(list(store.private().glob(".tmp-*"))) == 1
    with client() as c:
        assert not list(store.private().glob(".tmp-*"))
        assert list(library.read()) == [pid]
        assert c.delete(f"/api/voiceprints/{pid}").is_success
        assert library.read() == {}


@pytest.mark.parametrize("chunks", [0, 1, 2])
def test_startup_lease_only_before_second_chunk(root, chunks):
    import os

    with client() as c:
        path = start(c)
        for i in range(chunks):
            assert c.put(f"{path}/chunks/{i}", content=b"hello").is_success
        session = store.private(path.split("/")[-1], "session.json")
        writer = {"X-Recording-Writer": "f" * 32}
        assert c.delete(path, headers=writer, params={"force": True}).status_code == 409
        then = time.time() - 16
        os.utime(session, (then, then))
        assert c.get(path).json()["active"] == (chunks >= 2)
        assert c.delete(path, headers=writer).status_code == 409
        assert c.delete(path, headers=writer, params={"force": True}).status_code == (
            409 if chunks >= 2 else 204
        )


def test_deleted_recording_is_missing_not_damaged(root):
    with client() as c:
        path = start(c)
        assert c.delete(path).is_success
        for route in [path, path + "/result"]:
            res = c.get(route)
            assert res.status_code == 404
            assert res.json()["detail"] == "找不到錄製紀錄"


def test_deleted_before_activity_check_is_still_missing(root, monkeypatch):
    with client() as c:
        path = start(c)
        original = store.load

        def disappear(rid):
            record = original(rid)
            store.private(rid, "session.json").unlink()
            return record

        monkeypatch.setattr(store, "load", disappear)
        res = c.get(path)
        assert res.status_code == 404
        assert res.json()["detail"] == "找不到錄製紀錄"


def test_disappearing_recording_is_not_counted_as_damaged(root, monkeypatch):
    with client() as c:
        path = start(c)
        session = store.private(path.split("/")[-1], "session.json")
        original = store.load

        def disappear(rid):
            session.unlink()
            return original(rid)

        monkeypatch.setattr(store, "load", disappear)
        res = c.get("/api/recordings")
        assert res.json() == []
        assert res.headers["X-Damaged-Recordings"] == "0"


@pytest.mark.parametrize("simulated", [False, True])
@pytest.mark.parametrize("score", [0.793, 0.80, 0.83721, 0.849, 0.85])
def test_near_threshold_voice_needs_confirmation(root, simulated, score):
    store.private().mkdir(parents=True)
    axis = np.array([1.0, 0.0])
    pid = library.enroll(
        "A", -axis if simulated else axis, channel=axis if simulated else -axis
    )
    speaker = {"id": "s1"}
    probe = np.array([score, np.sqrt(1 - score**2)])
    library.recognize([speaker], {"s1": probe}, {"s1": np.array([0.0, -1.0])})
    if score < 0.85:
        assert speaker == {"id": "s1", "match": "uncertain", "suggestion": pid}
    else:
        assert speaker["match"] == "automatic" and speaker["voiceprint"] == pid


@pytest.mark.parametrize("legacy", [True, False])
@pytest.mark.parametrize("score", [0.88076, 0.899, 0.90])
def test_similar_or_missing_channel_variants_need_more_evidence(root, score, legacy):
    store.private().mkdir(parents=True)
    axis = np.array([1.0, 0.0])
    probe = np.array([score, np.sqrt(1 - score**2)])
    pid = library.enroll("A", axis, channel=None if legacy else axis)
    speaker = {"id": "s1"}
    library.recognize([speaker], {"s1": probe}, {"s1": probe})
    if score < 0.90:
        assert speaker == {"id": "s1", "match": "uncertain", "suggestion": pid}
    else:
        assert speaker["match"] == "automatic" and speaker["voiceprint"] == pid


def test_partially_upgraded_library_keeps_stricter_cutoff(root):
    store.private().mkdir(parents=True)
    axis = np.array([1.0, 0.0])
    pid = library.enroll("A", axis)
    library.enroll("A", axis, channel=-axis, add_to=pid)
    speaker = {"id": "s1"}
    probe = np.array([0.88, np.sqrt(1 - 0.88**2)])
    library.recognize([speaker], {"s1": probe}, {"s1": np.array([0.0, -1.0])})
    assert speaker == {"id": "s1", "match": "uncertain", "suggestion": pid}


def test_managing_the_video_in_its_course_keeps_the_recording_in_step(completed):
    c, path, record, course = completed
    video = f"/api/courses/{course.id}/videos/{record['video']}"
    assert c.patch(f"{path}/speakers/s1", json={"name": "講師甲"}).is_success

    assert c.put(video, json={"title": "第三週"}).is_success
    assert c.get(path).json()["title"] == "第三週"

    token = c.delete(video).json()["trash"]
    assert c.get(path).status_code == 404 and c.get("/api/recordings").json() == []
    assert c.get("/api/recordings").headers["X-Damaged-Recordings"] == "0"
    assert not store.folder(record["id"]).exists()

    assert c.post(f"/api/trash/{token}/restore").is_success
    assert c.get(path).json()["title"] == "第三週"
    assert c.get(f"{path}/result").json()["speakers"][0]["name"] == "講師甲"
    assert c.get(record["mediaUrl"]).status_code == 200


def test_deleting_the_course_takes_its_recordings_along(completed):
    c, path, record, course = completed
    pid = library.enroll("Prof", np.array([1.0, 0.0]))
    token = c.delete(f"/api/courses/{course.id}").json()["trash"]
    assert c.get("/api/recordings").json() == []
    assert pid in library.read()
    assert c.post(f"/api/trash/{token}/restore").is_success
    assert c.get(f"{path}/result").is_success
    assert course.transcript_current(record["video"])


def test_a_course_being_recorded_into_cannot_be_deleted(root, monkeypatch):
    with client() as c:
        course = Course("class")
        course.materials.mkdir(parents=True)
        path = start(c, course=course.id)
        c.put(f"{path}/chunks/0", content=b"abc")
        res = c.delete("/api/courses/class")
        assert res.status_code == 409 and "正在錄製" in res.json()["detail"]
        # An interrupted capture goes along and can be finished once the course is back.
        monkeypatch.setattr(store, "ACTIVE_SECONDS", 0)
        token = c.delete("/api/courses/class").json()["trash"]
        assert c.get(path).status_code == 404
        assert c.post(f"/api/trash/{token}/restore").is_success
        assert c.get(path).json()["nextChunk"] == 1


@pytest.mark.parametrize("step", ["create", "finish", "move", "delete"])
def test_recordings_never_write_into_a_course_being_deleted(completed, step):
    from marginalia import activity

    c, path, _, course = completed
    target = Course("target")
    target.materials.mkdir(parents=True)
    pending = start(c, course=course.id)
    c.put(f"{pending}/chunks/0", content=audio())
    with activity.exclusive(target.id if step == "move" else course.id):
        res = {
            "create": lambda: c.post(
                "/api/recordings",
                json={"kind": "audio", "format": "wav", "course": course.id},
            ),
            "finish": lambda: c.post(f"{pending}/finish", json={"chunks": 1}),
            "move": lambda: c.patch(path, json={"course": target.id}),
            "delete": lambda: c.delete(path),
        }[step]()
    assert res.status_code == 409
    assert c.get(pending).json()["state"] == "recording"
    assert c.get(path).json()["course"] == course.id


def test_a_deleted_original_course_is_restored_not_recreated(completed):
    c, _, _, dest = completed
    path = start(c)
    c.put(f"{path}/chunks/0", content=audio())
    record = finish(c, path, 1)
    source = Course(record["course"])
    (source.dir / "own.txt").touch()  # so moving the recording out leaves the course
    assert c.patch(path, json={"course": dest.id}).is_success
    token = c.delete(f"/api/courses/{source.id}").json()["trash"]
    assert "originalCourse" not in c.get(path).json()
    assert c.patch(path, json={"course": source.id}).status_code == 404
    assert c.post(f"/api/trash/{token}/restore").is_success
    assert c.patch(path, json={"course": source.id}).is_success


def test_export_has_no_voice_data(completed, tmp_path):
    c, path, _, course = completed
    body = {"name": "講師甲", "role": "助教", "enroll": True}
    assert c.patch(f"{path}/speakers/s1", json=body).is_success
    export_courses(tmp_path / "out", [course.id])
    files = [p for p in (tmp_path / "out").rglob("*") if p.is_file()]
    assert {p.suffix for p in files} == {".json"}
    text = "".join(p.read_text() for p in files)
    assert "大家打開課本" in text
    for private in ("講師甲", "助教", "speaker", "voiceprint", "vectors", "ranges", "words", ".recordings", ".m4a"):
        assert private not in text
