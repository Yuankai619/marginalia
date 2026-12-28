import errno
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
        public = "".join(p.read_text("utf-8") for p in out.rglob("*.json"))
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
    utterances = iter([("en", opening), ("zh", "余教授觉得这次干擾影响了头发的发色")])

    def transcribe(audio, **options):
        assert options["word_timestamps"] and options["multilingual"]
        assert not options.get("initial_prompt") and not options.get("hotwords")
        lang, text = next(utterances)
        words = [
            SimpleNamespace(start=0.1, end=1.6, word=w)
            for w in ([text] if lang == "en" else text)
        ]
        line = SimpleNamespace(start=0.1, end=1.6, text=text, words=words)
        return [line], SimpleNamespace(language=lang)

    monkeypatch.setattr(
        speech.transcribe,
        "load_model",
        lambda *_: SimpleNamespace(transcribe=transcribe),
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
        "".join(w["text"] for w in result["segments"][1]["words"])
        == result["segments"][1]["text"]
        == "余教授覺得這次干擾影響了頭髮的髮色"
    )
    assert course.transcript_current("lecture")


@pytest.mark.parametrize(
    "text",
    [
        "干擾、干預、若干、天干地支、乾杯、幹部",
        "余教授和于教授有多餘時間，范老師示範給岳飛看。",
        "皇后、后里、里長、鄰里、公里、家裡、屋裏、後面",
        "表面、麵包、面向、只好、只有一隻貓、台灣、臺北、講台",
        "咸豐、雲朵、人云亦云、周先生、游同學、谷醫師、朴教授",
        "發現剪頭髮不影響開發，請執行 git commit --amend。",
        "么妹雇人檢查發霉的桌面。",
        "余教授說後面有古迹，后里的里長在裡面。",
    ],
)
def test_traditional_text_is_unchanged(text):
    from marginalia.recordings import speech

    assert speech.traditional(text) == text


@pytest.mark.parametrize(
    ("source", "expected"),
    [
        ("余教授说这台机器受到干扰。", "余教授說這台機器受到干擾。"),
        ("范老师和于教授说岳飞在后里。", "范老師和于教授說岳飛在后里。"),
        ("邻里关系只影响表面。", "鄰里關係只影響表面。"),
        ("台风、两只、面条、干净。", "颱風、兩隻、麵條、乾淨。"),
        ("会后，后里区里长在这里说明计划。", "會後，后里區里長在這裡說明計劃。"),
        ("开发、发现、头发、理发、发型。", "開發、發現、頭髮、理髮、髮型。"),
        ("我觉得第二组的报告比较完整", "我覺得第二組的報告比較完整"),
        (
            "然后我们来看后面的内容里面有两个重点",
            "然後我們來看後面的內容裡面有兩個重點",
        ),
        ("这个后果很严重,所以之后要特别注意", "這個後果很嚴重,所以之後要特別注意"),
        ("制造过程里面加格和准确率都很重要", "製造過程裡面加格和準確率都很重要"),
        ("余老师说：訊號干擾很嚴重", "余老師說：訊號干擾很嚴重"),
        ("请于老师、余教授和范同学看后面", "請于老師、余教授和范同學看後面"),
        ("我姓余，他姓范，然后请于同学发言。", "我姓余，他姓范，然後請于同學發言。"),
        ("然后按 Enter，里面有两行 Python。", "然後按 Enter，裡面有兩行 Python。"),
        ("课本里面有很多不同的例子", "課本裡面有很多不同的例子"),
        ("然后里面有两个例子。", "然後裡面有兩個例子。"),
        ("CPU是怎么工作的", "CPU是怎麼工作的"),
        ("然后老师问，这里同学多吗？", "然後老師問，這裡同學多嗎？"),
        ("余先生和范医生在后面说话。", "余先生和范醫生在後面說話。"),
        ("之后同学们会请岳老师来。", "之後同學們會請岳老師來。"),
        # A common word before a title is not a surname.
        ("对于老师来说，由于医生不在", "對於老師來說，由於醫生不在"),
        ("示范同学的作业，其余同学继续讨论", "示範同學的作業，其餘同學繼續討論"),
        ("关于教授的研究，至于同学们的问题", "關於教授的研究，至於同學們的問題"),
        ("基于老师的建议，属于同学的时间", "基於老師的建議，屬於同學的時間"),
        ("终于老师来了，剩余同学请坐", "終於老師來了，剩餘同學請坐"),
        ("业余同学、规范老师和模范同学说话", "業餘同學、規範老師和模範同學說話"),
        ("訊號對了，对于老师很重要", "訊號對了，對於老師很重要"),
        # The same characters are still surnames next to those words.
        ("对范老师说，由余教授讲", "對范老師說，由余教授講"),
        ("对于于老师来说，关于范同学", "對於于老師來說，關於范同學"),
        ("于老师说，范同学和余医生来了", "于老師說，范同學和余醫生來了"),
        ("交作业余老师会看", "交作業余老師會看"),
        ("他表示范老师会来", "他表示范老師會來"),
        ("最终于老师同意了", "最終于老師同意了"),
    ],
)
def test_only_simplified_parts_are_converted(source, expected):
    from marginalia.recordings import speech

    assert speech.traditional(source) == expected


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


@pytest.fixture
def suggested(completed):
    c, path, record, _ = completed
    pid = library.enroll("王老師", np.array([0.75, np.sqrt(1 - 0.75**2)]))
    data = analyze.result(record["id"])
    library.recognize(data["speakers"], {"s1": np.array([1.0, 0.0])})
    store.persist(store.private(record["id"], "result.json"), data)
    assert c.get(f"{path}/result").json()["speakers"][0]["suggestion"] == "王老師"
    return c, f"{path}/speakers/s1", record["id"], pid


CONFIRM = {"confirmSuggestion": "王老師", "enroll": True}


def test_confirm_then_undo_after_reload_and_role_edit(suggested, tmp_path):
    c, edit, rid, pid = suggested
    before = library.read()
    res = c.patch(edit, json=CONFIRM)
    assert res.is_success, res.text
    speaker = res.json()["speakers"][0]
    assert speaker["match"] == "manual" and speaker["name"] == "王老師"
    assert speaker["voiceprint"] == pid and not speaker["canEnroll"]
    assert "suggestion" not in speaker and "confirmation" not in speaker
    undo = {"undoConfirmation": speaker["undoConfirmation"]}
    assert c.patch(edit, json=CONFIRM).status_code == 409
    assert c.patch(edit, json={"undoConfirmation": "stale"}).status_code == 409
    assert c.get("/api/voiceprints").json()[0]["samples"] == 2
    assert "vectors" not in store.private(rid, "result.json").read_text()
    assert "confirmations" not in c.get("/api/voiceprints").text
    exported = tmp_path / "public"
    export_courses(exported)
    text = "".join(p.read_text() for p in exported.rglob("*.json"))
    assert "大家打開課本" in text
    for private in (
        "王老師",
        "undoConfirmation",
        speaker["undoConfirmation"],
        "vectors",
    ):
        assert private not in text
    # The new sample participates in recognition immediately.
    probe = [{"id": "s2"}]
    library.recognize(probe, {"s2": np.array([1.0, 0.0])})
    assert probe[0]["match"] == "automatic"

    assert c.patch(edit, json={"role": "主持人"}).is_success
    reloaded = c.get(f"/api/recordings/{rid}/result").json()["speakers"][0]
    assert reloaded["undoConfirmation"] == undo["undoConfirmation"]
    restored = c.patch(edit, json=undo).json()["speakers"][0]
    assert restored["name"] == "說話者 1" and restored["match"] == "uncertain"
    assert restored["voiceprint"] is None and restored["canEnroll"]
    assert restored["role"] == "主持人" and restored["suggestion"] == "王老師"
    assert "undoConfirmation" not in restored and library.read() == before
    assert c.patch(edit, json=CONFIRM).is_success
    assert c.patch(edit, json=undo).status_code == 409


def test_undo_removes_exact_sample_after_merge_and_append(suggested):
    c, edit, _, pid = suggested
    token = c.patch(edit, json=CONFIRM).json()["speakers"][0]["undoConfirmation"]
    vector = np.array([0.0, 1.0])
    dest = library.enroll("乙", vector, channel=-vector)
    library.update(pid, name="甲")
    library.update(dest, source=pid)
    library.enroll("乙", -vector, add_to=dest, channel=vector)
    assert c.patch(edit, json={"undoConfirmation": token}).is_success
    entry = library.read()[dest]
    assert entry["vectors"] == [
        vector.tolist(),
        [0.75, np.sqrt(1 - 0.75**2)],
        (-vector).tolist(),
    ]
    assert entry["channels"] == [(-vector).tolist(), vector.tolist()]
    assert "confirmations" not in entry


def test_undo_after_deletion_does_not_resurrect_or_edit_a_namesake(suggested):
    c, edit, _, pid = suggested
    token = c.patch(edit, json=CONFIRM).json()["speakers"][0]["undoConfirmation"]
    library.delete(pid)
    library.enroll("王老師", np.array([1.0, 0.0]))
    before = library.read()
    restored = c.patch(edit, json={"undoConfirmation": token}).json()["speakers"][0]
    assert restored["name"] == "說話者 1" and "suggestion" not in restored
    assert library.read() == before


def test_confirmation_requires_consent_and_current_suggestion(suggested):
    c, edit, _, pid = suggested
    for body in [
        {"confirmSuggestion": "王老師"},
        {**CONFIRM, "enroll": False},
        {**CONFIRM, "addTo": pid},
        {**CONFIRM, "undoConfirmation": "wrong"},
    ]:
        assert c.patch(edit, json=body).status_code == 422
    library.update(pid, name="王主任")
    assert c.patch(edit, json=CONFIRM).status_code == 409
    result = c.patch(edit, json={"dismissSuggestion": "王主任"}).json()
    assert "suggestion" not in result["speakers"][0]
    assert result["speakers"][0]["match"] == "uncertain"
    assert (
        c.patch(edit, json={**CONFIRM, "confirmSuggestion": "王主任"}).status_code
        == 409
    )
    assert c.get("/api/voiceprints").json()[0]["samples"] == 1


def test_undo_after_personal_name_edit_keeps_new_label(suggested):
    c, edit, _, _ = suggested
    before = library.read()
    token = c.patch(edit, json=CONFIRM).json()["speakers"][0]["undoConfirmation"]
    assert c.patch(edit, json={"name": "李老師"}).is_success
    restored = c.patch(edit, json={"undoConfirmation": token}).json()["speakers"][0]
    assert restored["name"] == "李老師" and restored["match"] == "manual"
    assert restored["voiceprint"] is None and library.read() == before


@pytest.mark.parametrize("interrupt", ["confirm", "commit", "undo"])
def test_interrupted_confirmation_leaves_no_untracked_sample(
    suggested, monkeypatch, interrupt
):
    c, edit, rid, _ = suggested
    before = library.read()
    change = CONFIRM
    if interrupt == "undo":
        token = c.patch(edit, json=CONFIRM).json()["speakers"][0]["undoConfirmation"]
        change = {"undoConfirmation": token}
    real = store.persist

    def interrupt_write(path, data):
        if interrupt == "confirm" and path.name == "voiceprints.json":
            raise OSError(errno.ENOSPC, "out of space")
        if (
            interrupt == "commit"
            and path.name == "result.json"
            and not data["speakers"][0]["confirmation"].get("pending")
        ):
            raise OSError(errno.ENOSPC, "out of space")
        if (
            interrupt == "undo"
            and path.name == "result.json"
            and "confirmation" not in data["speakers"][0]
        ):
            raise OSError(errno.ENOSPC, "out of space")
        real(path, data)

    with monkeypatch.context() as patch:
        patch.setattr(store, "persist", interrupt_write)
        assert c.patch(edit, json=change).status_code == 507
    speaker = c.get(f"/api/recordings/{rid}/result").json()["speakers"][0]
    assert "undoConfirmation" not in speaker and speaker["suggestion"] == "王老師"
    assert speaker["name"] == "說話者 1" and library.read() == before
    assert c.patch(edit, json=CONFIRM).is_success


def test_undo_out_of_order_preserves_other_confirmations(root):
    store.private().mkdir(parents=True)
    axis = np.array([1.0, 0.0])
    pid = library.enroll("王老師", axis)
    before = library.read()
    for token, vector in [("first", axis), ("second", -axis)]:
        library.enroll("王老師", vector, add_to=pid, channel=-vector, sample_id=token)
    library.remove_confirmation("first")
    entry = library.read()[pid]
    assert entry["vectors"] == [axis.tolist(), (-axis).tolist()]
    assert entry["channels"] == [axis.tolist()]
    library.remove_confirmation("second")
    assert library.read() == before


def test_remove_confirmed_sample_after_permanent_recording_deletion(suggested):
    c, edit, rid, pid = suggested
    recording = f"/api/recordings/{rid}"
    assert c.patch(recording, json={"title": "期末討論"}).is_success
    original = library.read()
    assert c.patch(edit, json=CONFIRM).is_success
    assert c.delete(recording).status_code == 204
    assert not store.folder(rid).exists()

    path = f"/api/voiceprints/{pid}/samples"
    res = c.get(path)
    assert res.is_success, res.text
    first, added = res.json()
    assert set(added) == {"id", "addedAt", "source"}
    assert added["id"] != first["id"] and added["addedAt"]
    assert added["source"]["title"] == "期末討論"
    assert added["source"]["recording"] == rid
    assert added["source"]["speaker"] == "s1"
    assert added["source"]["recordedAt"]
    assert set(added["source"]) == {"title", "recording", "speaker", "recordedAt"}
    assert "期末討論" not in c.get("/api/voiceprints").text
    remove = f"{path}/{added['id']}"
    assert c.delete(remove).status_code == 204
    assert c.delete(remove).status_code == 404
    assert c.get(path).json() == [first]
    assert library.read() == original
    assert "期末討論" not in store.private("voiceprints.json").read_text()


@pytest.mark.parametrize("confirmed", [True, False])
def test_removing_a_library_sample_keeps_the_recording_label(suggested, confirmed):
    c, edit, rid, pid = suggested
    body = CONFIRM if confirmed else {"name": "王老師", "enroll": True, "addTo": pid}
    assert c.patch(edit, json=body).is_success
    path = f"/api/voiceprints/{pid}/samples"
    sample = c.get(path).json()[-1]
    assert c.delete(f"{path}/{sample['id']}").status_code == 204
    speaker = c.get(f"/api/recordings/{rid}/result").json()["speakers"][0]
    assert speaker["name"] == "王老師" and speaker["match"] == "manual"
    assert speaker["voiceprint"] is None and speaker["canEnroll"]
    assert "undoConfirmation" not in speaker and "sampleId" not in speaker


def as_legacy(rid, pid):
    """Rewrite one enrollment the way the versions before sample ids stored it."""
    path = store.private(rid, "result.json")
    data = read_json(path)
    data["speakers"][0].pop("sampleId")
    write_json(path, data)
    entries = library.read()
    entries[pid].pop("sampleInfo")
    library.write(entries)
    analyze._enrolled.clear()
    return path


@pytest.fixture
def legacy(completed):
    c, path, record, _ = completed
    edit = f"{path}/speakers/s1"
    speaker = c.patch(edit, json={"name": "王老師", "enroll": True}).json()["speakers"]
    pid = speaker[0]["voiceprint"]
    # Another recording of the same person: similar, but not the same audio.
    library.enroll("王老師", np.array([0.95, np.sqrt(1 - 0.95**2)]), add_to=pid)
    file = as_legacy(record["id"], pid)
    return c, path, f"/api/voiceprints/{pid}/samples", file


@pytest.mark.parametrize("removed", [0, 1])
def test_legacy_label_follows_its_own_sample(legacy, removed):
    c, path, samples, file = legacy
    before = file.read_bytes()

    def speaker():
        return c.get(f"{path}/result").json()["speakers"][0]

    assert speaker()["voiceprint"] and not speaker()["canEnroll"]
    sample = c.get(samples).json()[removed]
    assert c.delete(f"{samples}/{sample['id']}").status_code == 204
    for _ in range(2):  # The second round has no cached answer to rely on.
        assert speaker()["name"] == "王老師" and speaker()["match"] == "manual"
        assert bool(speaker()["voiceprint"]) == (removed == 1)
        assert speaker()["canEnroll"] == (removed == 0)
        analyze._enrolled.clear()
    assert file.read_bytes() == before


def test_removed_legacy_sample_can_be_enrolled_again(legacy):
    c, path, samples, _ = legacy
    sample = c.get(samples).json()[0]
    assert c.delete(f"{samples}/{sample['id']}").status_code == 204
    pid = samples.split("/")[3]
    body = {"name": "王老師", "enroll": True, "addTo": pid}
    speaker = c.patch(f"{path}/speakers/s1", json=body).json()["speakers"][0]
    assert speaker["voiceprint"] == pid and not speaker["canEnroll"]
    assert len(c.get(samples).json()) == 2


def test_legacy_label_is_encoded_once_and_kept_when_it_cannot_be(legacy, monkeypatch):
    c, path, *_ = legacy
    calls = []
    real = analyze.evidence

    def broken(*args):
        raise analyze.Missing("no model")

    monkeypatch.setattr(analyze, "evidence", broken)
    assert c.get(f"{path}/result").json()["speakers"][0]["voiceprint"]
    monkeypatch.setattr(analyze, "evidence", lambda *a: calls.append(1) or real(*a))
    for _ in range(2):
        assert c.get(f"{path}/result").json()["speakers"][0]["voiceprint"]
    assert len(calls) == 1


def test_manual_sample_source_survives_merge_and_deleting_last_removes_profile(
    completed,
):
    c, path, record, _ = completed
    speaker = c.patch(
        f"{path}/speakers/s1", json={"name": "講師", "enroll": True}
    ).json()["speakers"][0]
    src = f"/api/voiceprints/{speaker['voiceprint']}"
    (sample,) = c.get(f"{src}/samples").json()
    assert sample["source"]["recording"] == record["id"]
    assert sample["source"]["recordedAt"] == record["createdAt"]
    assert sample["source"]["title"] == record["title"]
    assert sample["addedAt"]
    dest = library.enroll("新姓名", np.array([0.0, 1.0]))
    dest_path = f"/api/voiceprints/{dest}"
    assert c.delete(f"{dest_path}/samples/{sample['id']}").status_code == 404
    assert c.post(
        f"{dest_path}/merge", json={"source": speaker["voiceprint"]}
    ).is_success
    assert c.delete(f"{src}/samples/{sample['id']}").status_code == 404
    old, merged = c.get(f"{dest_path}/samples").json()
    assert merged == sample
    assert c.delete(f"{dest_path}/samples/{old['id']}").status_code == 204
    assert c.delete(f"{dest_path}/samples/{old['id']}").status_code == 404
    assert c.get(f"{dest_path}/samples").json() == [sample]
    assert c.delete(f"{dest_path}/samples/{sample['id']}").status_code == 204
    assert c.get("/api/voiceprints").json() == []
    assert library.read() == {}
    assert c.get(f"{path}/result").json()["speakers"][0]["name"] == "講師"


def test_legacy_samples_get_stable_ids_and_keep_exact_confirmation_pairs(root):
    store.private().mkdir(parents=True)
    axis = np.array([1.0, 0.0])
    pid = library.enroll("王老師", axis)
    data = library.read()
    entry = data[pid]
    entry.pop("sampleInfo", None)
    entry.update(
        vectors=[[1, 0], [0, 1], [-1, 0]],
        channels=[[0, -1], [1, 0]],
        confirmations={"c" * 32: [2, 1]},
    )
    library.write(data)
    path = f"/api/voiceprints/{pid}/samples"
    with client() as c:
        rows = c.get(path).json()
        assert rows == c.get(path).json()
        assert all(row["source"] is None for row in rows)
        assert rows[1]["addedAt"] is None
        assert c.delete(f"{path}/{rows[0]['id']}").status_code == 204
        assert c.get(path).json() == rows[1:]
        # A partial legacy array cannot prove which unmarked variant belonged
        # to the deleted voice. Keep only variants with a known pairing.
        assert library.read()[pid]["channels"] == [[1, 0]]
        library.remove_confirmation("c" * 32)
        assert c.get(path).json() == [rows[1]]
        assert library.read()[pid]["vectors"] == [[0, 1]]
        assert not library.read()[pid].get("channels")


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


def test_ready_recording_can_move_as_soon_as_the_result_is_visible(root, monkeypatch):
    from threading import Event

    saved, release = Event(), Event()
    process = analyze.process

    def delayed_exit(*args):
        process(*args)
        saved.set()
        assert release.wait(timeout=5)

    monkeypatch.setattr(analyze, "process", delayed_exit)
    monkeypatch.setattr(analyze.speech, "decode", fake_asr)
    monkeypatch.setattr(diarize, "windows", lambda *args: [])
    with client() as c:
        target = Course("target")
        target.materials.mkdir(parents=True)
        path = start(c)
        c.put(f"{path}/chunks/0", content=audio())
        try:
            assert c.post(f"{path}/finish", json={"chunks": 1}).is_success
            assert saved.wait(timeout=5)
            assert c.get(path).json()["state"] == "processing"
            assert c.get("/api/recordings").json()[0]["state"] == "processing"
            assert c.get(f"{path}/result").status_code == 409
        finally:
            release.set()
        assert finish(c, path, 1)["state"] == "ready"
        assert c.patch(path, json={"course": target.id}).is_success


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
@pytest.mark.parametrize("score", [0.793, 0.799, 0.80, 0.81, 0.82])
def test_near_threshold_voice_needs_confirmation(root, simulated, score):
    store.private().mkdir(parents=True)
    axis = np.array([1.0, 0.0])
    pid = library.enroll(
        "A", -axis if simulated else axis, channel=axis if simulated else -axis
    )
    speaker = {"id": "s1"}
    probe = np.array([score, np.sqrt(1 - score**2)])
    library.recognize([speaker], {"s1": probe}, {"s1": np.array([0.0, -1.0])})
    if score < 0.80:
        assert speaker == {"id": "s1", "match": "uncertain", "suggestion": pid}
    else:
        assert speaker["match"] == "automatic" and speaker["voiceprint"] == pid


@pytest.mark.parametrize("legacy", [True, False])
@pytest.mark.parametrize("score", [0.80, 0.819, 0.82])
def test_similar_or_missing_channel_variants_need_more_evidence(root, score, legacy):
    store.private().mkdir(parents=True)
    axis = np.array([1.0, 0.0])
    probe = np.array([score, np.sqrt(1 - score**2)])
    pid = library.enroll("A", axis, channel=None if legacy else axis)
    speaker = {"id": "s1"}
    library.recognize([speaker], {"s1": probe}, {"s1": probe})
    if score < 0.82:
        assert speaker == {"id": "s1", "match": "uncertain", "suggestion": pid}
    else:
        assert speaker["match"] == "automatic" and speaker["voiceprint"] == pid


def test_close_runner_up_prevents_both_automatic_match_and_suggestion(root):
    store.private().mkdir(parents=True)
    for name, score in [("甲", 0.91), ("乙", 0.80)]:
        library.enroll(name, np.array([score, np.sqrt(1 - score**2)]))
    speaker = {"id": "s1"}
    library.recognize([speaker], {"s1": np.array([1.0, 0.0])})
    assert speaker == {"id": "s1", "match": "uncertain"}


def test_partially_upgraded_library_keeps_stricter_cutoff(root):
    store.private().mkdir(parents=True)
    axis = np.array([1.0, 0.0])
    pid = library.enroll("A", axis)
    library.enroll("A", axis, channel=-axis, add_to=pid)
    speaker = {"id": "s1"}
    probe = np.array([0.81, np.sqrt(1 - 0.81**2)])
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


@pytest.mark.parametrize("chunks", [1, 2])
def test_a_course_being_recorded_into_cannot_be_deleted(root, chunks):
    import os

    with client() as c:
        course = Course("class")
        course.materials.mkdir(parents=True)
        path = start(c, course=course.id)
        for index in range(chunks):
            assert c.put(f"{path}/chunks/{index}", content=b"abc").is_success
        res = c.delete("/api/courses/class")
        assert res.status_code == 409 and "正在錄製" in res.json()["detail"]
        # An interrupted capture goes along and can be finished once the course is back.
        session = store.private(path.split("/")[-1], "session.json")
        then = time.time() - 20
        os.utime(session, (then, then))
        if chunks == 2:
            assert c.delete("/api/courses/class").status_code == 409
            os.utime(session, (1, 1))
        token = c.delete("/api/courses/class").json()["trash"]
        assert c.get(path).status_code == 404
        assert c.post(f"/api/trash/{token}/restore").is_success
        assert c.get(path).json()["nextChunk"] == chunks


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
