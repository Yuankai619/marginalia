import io
import time
import wave

import numpy as np
import pytest
from fastapi.testclient import TestClient

from marginalia import config, ingest
from marginalia.api import create_app
from marginalia.export import export_courses
from marginalia.jobs import JobRunner
from marginalia.recordings import analyze, attribution, diarize, library, store
from marginalia.recordings.diarize import Turn
from marginalia.store import Course, write_json


@pytest.fixture
def root(monkeypatch, tmp_path):
    path = tmp_path / ".hidden" / "courses"
    monkeypatch.setattr(config, "COURSES_DIR", path)
    return path


def client():
    return TestClient(create_app(JobRunner()))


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
    utterances = iter([("en", "Welcome"), ("zh", "早安")])

    def transcribe(audio, **options):
        assert options["word_timestamps"] and options["multilingual"]
        lang, text = next(utterances)
        word = SimpleNamespace(start=0.1, end=1.6, word=text)
        line = SimpleNamespace(start=0.1, end=1.6, text=text, words=[word])
        return [line], SimpleNamespace(language=lang)

    monkeypatch.setattr(
        speech.transcribe,
        "load_model",
        lambda _: SimpleNamespace(transcribe=transcribe),
    )
    (course.materials / "lecture.m4a").touch()
    course.save_manifest(
        {"decks": [], "videos": [{"id": "lecture", "source": "materials/lecture.m4a"}]}
    )
    result = speech.decode(
        course, "lecture", np.zeros(64000, np.int16), turns, lambda *_: None
    )
    assert result["segments"][1]["words"][0]["start"] == 2.3
    assert result["language"] == "en+zh"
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
