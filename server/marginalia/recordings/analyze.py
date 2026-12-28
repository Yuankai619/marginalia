"""Recording job and explicit post-meeting speaker edits."""

from __future__ import annotations

import logging
import subprocess
import tempfile
from contextlib import contextmanager
from uuid import uuid4

import numpy as np
from fastapi import HTTPException

from .. import cancel, media, programs
from ..jobs import JobError
from ..store import read_json
from . import attribution, diarize, library, speech, store
from .models import RATE, Missing, encode, unit
from .publish import publish

log = logging.getLogger(__name__)

# The library sample ids an old enrollment produced, by recording, speaker and
# voiceprint. Vectors never change under an id, so an answer stays valid.
_enrolled: dict[tuple[str, str, str], list[str]] = {}
SAME_AUDIO = 0.999


@contextmanager
def samples(course, vid):
    # TemporaryFile is unlinked on creation. Page in just the current window.
    source = course.source_path(course.video(vid)["source"])
    with tempfile.TemporaryFile(dir=store.private()) as f:
        subprocess.run(
            [
                media.ffmpeg_exe(),
                "-nostdin",
                "-v",
                "error",
                "-i",
                str(source),
                "-vn",
                "-ar",
                str(RATE),
                "-ac",
                "1",
                "-f",
                "s16le",
                "pipe:1",
            ],
            stdout=f,
            stderr=subprocess.DEVNULL,
            check=True,
            cwd=programs.CWD,
        )
        yield np.memmap(f, mode="r", dtype="<i2")


def simulated_channel(samples, seed):
    """Add a reproducible microphone response, short room tail and 20 dB SNR."""
    rng = np.random.default_rng(3934 + seed)
    n = len(samples)
    freq = np.fft.rfftfreq(n, 1 / RATE)
    response = np.interp(
        freq,
        [0, 125, 300, 1400, 3000, 5000, 8000],
        [0.01, 0.07, 0.32, 1, 1.3, 0.12, 0.02],
    )
    filtered = np.fft.irfft(np.fft.rfft(samples) * response, n)
    impulse = unit(rng.normal(size=4000) * np.exp(-np.arange(4000) / 1400)) * 0.4
    impulse[0] = 1
    length = n + len(impulse)
    room = np.fft.irfft(
        np.fft.rfft(filtered, length) * np.fft.rfft(impulse, length), length
    )[:n]
    return (room + rng.normal(size=n) * np.std(room) * 0.1).astype(np.float32)


def channel_evidence(pcm, intervals):
    vectors = [
        encode(simulated_channel(pcm[a:b].astype(np.float32) / 32768, seed))
        for seed, (a, b) in enumerate(intervals)
    ]
    return unit(np.mean(vectors, axis=0))


def evidence(pcm, intervals):
    vectors = [encode(pcm[a:b].astype(np.float32) / 32768) for a, b in intervals]
    mean = unit(np.mean(vectors, axis=0))
    if any(vector @ mean < 0.65 for vector in vectors):
        return None
    return mean


def summarize(pcm, transcript, turns):
    lines = attribution.assign(transcript["segments"], turns)
    speakers, vectors, ranges = [], {}, {}
    ids = dict.fromkeys(t.speaker for t in turns if t.speaker)
    for sid in ids:
        clean = [
            (round(t.start * RATE), round(t.end * RATE))
            for t in turns
            if t.speaker == sid and t.end - t.start >= 1.5
        ]
        chosen = sorted(clean, key=lambda p: p[0] - p[1])[:6]
        if sum(b - a for a, b in chosen) >= 3 * RATE:
            vector = evidence(pcm, chosen)
            if vector is not None:
                ranges[sid] = chosen
                vectors[sid] = vector
        role = attribution.role(lines, sid)
        speakers.append(
            {
                "id": sid,
                "name": f"說話者 {sid[1:]}",
                "role": role,
                "roleInferred": bool(role),
                "match": "unknown",
                "voiceprint": None,
                "canEnroll": sid in ranges,
            }
        )
    if library.read():
        channels = {sid: channel_evidence(pcm, spans) for sid, spans in ranges.items()}
        library.recognize(speakers, vectors, channels)
    return {
        "speakers": speakers,
        "segments": lines,
        "ranges": ranges,
        "fingerprint": transcript["sourceFingerprint"],
    }


def process(course, rid: str, progress) -> None:
    record = store.load(rid)
    if record["course"] != course.id:
        raise JobError("錄製課程不符")
    progress(0, "整理錄製檔")
    try:
        vid = publish(course, record)
    except (OSError, ValueError, subprocess.SubprocessError) as exc:
        raise JobError(
            "無法讀取錄製檔，請確認分段完整、格式正確且磁碟空間足夠"
        ) from exc
    progress(0.05, "載入說話者模型")
    with samples(course, vid) as pcm:
        try:
            turns = diarize.windows(
                pcm, lambda f: progress(0.05 + f * 0.23, "辨識說話者")
            )
            diarize.cluster(turns)
        except Missing as exc:
            raise JobError(str(exc)) from exc
        except Exception as exc:
            raise JobError(
                "無法分析說話者，請確認模型已下載或可連線下載，再重試"
            ) from exc
        transcript = course.transcript(vid)
        if (
            not transcript
            or not course.transcript_current(vid)
            or any("words" not in s for s in transcript["segments"])
        ):
            try:
                transcript = speech.decode(
                    course,
                    vid,
                    pcm,
                    turns,
                    lambda f, msg: progress(0.28 + f * 0.70, msg),
                )
            except Exception as exc:
                raise JobError(
                    "轉錄失敗。錄製已保留，請檢查 Whisper 模型與可用記憶體後重試"
                ) from exc
        result = summarize(pcm, transcript, turns)
    cancel.checkpoint()
    store.persist(store.private(rid, "result.json"), result)
    store.update(record, state="ready")


def _restore(speaker: dict) -> None:
    previous = speaker.pop("confirmation")
    if not previous.get("edited"):
        speaker.update(
            name=previous["name"],
            match="uncertain",
            suggestion=previous["suggestion"],
            voiceprint=None,
            canEnroll=True,
        )


def _still_enrolled(rid: str, data: dict, speaker: dict, entry: dict) -> bool:
    """Look for the voice of a manual label that has no sample id.

    Older versions did not record which sample they saved. Encoding the same
    media again gives the same vector, which another recording does not.
    """
    old = library.unsourced(entry)
    if not old:
        return False
    key = rid, speaker["id"], entry["id"]
    if key not in _enrolled:
        try:
            with _enrollment_audio(store.load(rid), data) as pcm:
                vector = evidence(pcm, data["ranges"][speaker["id"]])
        except Exception:
            # Never claim that a voice is gone without having checked.
            log.warning(
                "could not check the voiceprint of recording %s", rid, exc_info=True
            )
            return True
        _enrolled[key] = [
            token
            for token, saved in old
            if vector is not None and vector @ np.array(saved) >= SAME_AUDIO
        ]
    return any(library.has_sample(entry, token) for token in _enrolled[key])


def result(rid: str) -> dict:
    store.folder(rid)
    data = read_json(store.private(rid, "result.json"))
    if not data:
        raise HTTPException(409, "說話者分析尚未完成")
    entries = library.read()
    for s in data["speakers"]:
        # Only an interrupted confirm/undo rolls back the name. Removing a
        # sample separately in the library leaves the historical label intact.
        mark = s.get("confirmation")
        if mark and mark["suggestion"] in entries:
            entry = entries[mark["suggestion"]]
            if not library.has_sample(entry, mark["id"]):
                if mark.get("pending"):
                    _restore(s)
                else:
                    s.pop("confirmation")
                    if not mark.get("edited"):
                        s["voiceprint"] = None
        entry = entries.get(s["voiceprint"])
        if entry and s.get("sampleId"):
            saved = library.has_sample(entry, s["sampleId"])
        elif entry and s["match"] == "manual" and "confirmation" not in s:
            saved = _still_enrolled(rid, data, s, entry)
        else:
            saved = bool(entry)
        if not saved:
            s["voiceprint"] = None
            s.pop("sampleId", None)
        s["canEnroll"] = s["id"] in data["ranges"] and not s["voiceprint"]
    return data


def public(data: dict) -> dict:
    entries = library.read()
    speakers = []
    for speaker in data["speakers"]:
        row = speaker.copy()
        row.pop("sampleId", None)
        if mark := row.pop("confirmation", None):
            row["undoConfirmation"] = mark["id"]
        suggestion = entries.get(row.pop("suggestion", None))
        if suggestion:
            row["suggestion"] = suggestion["name"]
        speakers.append(row)
    return {"speakers": speakers, "segments": data["segments"]}


@contextmanager
def _enrollment_audio(record: dict, data: dict):
    course = store.course(record["course"])
    vid = record["video"]
    video = course.video(vid)
    if (
        not video
        or not course.source_path(video["source"]).exists()
        or course.fingerprint(video) != data["fingerprint"]
    ):
        raise HTTPException(409, "原始錄製檔已變更")
    with samples(course, vid) as pcm:
        yield pcm


def _enrollment_sample(record: dict, data: dict, sid: str):
    try:
        with _enrollment_audio(record, data) as pcm:
            vector = evidence(pcm, data["ranges"][sid])
            if vector is None:
                raise HTTPException(422, "聲音不夠一致，無法儲存聲紋")
            return vector, channel_evidence(pcm, data["ranges"][sid])
    except Missing as exc:
        raise HTTPException(503, str(exc)) from exc


def correct(
    record: dict,
    sid: str,
    name: str | None = None,
    role: str | None = None,
    enroll: bool = False,
    add_to: str | None = None,
    *,
    confirm: str | None = None,
    dismiss: str | None = None,
    undo: str | None = None,
) -> dict:
    rid = record["id"]
    with library.lock:
        data = result(rid)
        speaker = next((s for s in data["speakers"] if s["id"] == sid), None)
        if not speaker:
            raise HTTPException(404, "找不到說話者")
        path = store.private(rid, "result.json")
        if undo:
            if speaker.get("confirmation", {}).get("id") != undo:
                raise HTTPException(409, "確認紀錄已變更，請重新整理")
            speaker["confirmation"]["pending"] = True
            store.persist(path, data)
            library.remove_confirmation(undo)
            _restore(speaker)
            store.persist(path, data)
            return public(data)
        if confirm or dismiss:
            pid = speaker.get("suggestion")
            entry = library.read().get(pid)
            if not entry or entry["name"] != (confirm or dismiss):
                raise HTTPException(409, "建議姓名已變更，請重新整理")
            if dismiss:
                speaker.pop("suggestion")
            else:
                name, add_to = confirm, pid
        if role is not None:
            speaker.update(role=role, roleInferred=False)
        if add_to is not None and not enroll:
            raise HTTPException(422, "加入樣本必須先同意儲存聲紋")
        if enroll:
            if not name or not speaker["canEnroll"]:
                raise HTTPException(422, "請輸入姓名並確認有足夠的單人語音")
            before = library.read()
            library.check_name(before, name, add_to)
            vector, channel = _enrollment_sample(record, data, sid)
            source = {
                "recording": rid,
                "title": record["title"],
                "recordedAt": record["createdAt"],
                "speaker": sid,
            }
            token = uuid4().hex
            if confirm:
                speaker["confirmation"] = {
                    "id": token,
                    "pending": True,
                    "name": speaker["name"],
                    "suggestion": speaker.pop("suggestion"),
                }
                speaker.update(
                    name=name, match="manual", voiceprint=add_to, canEnroll=False
                )
                # Persist the undo handle before the library mutation.
                # If interrupted, the sample id determines which write landed.
                store.persist(path, data)
            pid = library.enroll(
                name,
                vector,
                add_to=add_to,
                channel=channel,
                sample_id=token,
                source=source,
            )
            if confirm:
                del speaker["confirmation"]["pending"]
            else:
                speaker.update(voiceprint=pid, sampleId=token, canEnroll=False)
        elif name and name != speaker["name"]:
            speaker.update(voiceprint=None, canEnroll=sid in data["ranges"])
        if name and not confirm:
            if "confirmation" in speaker and (enroll or name != speaker["name"]):
                speaker["confirmation"]["edited"] = True
            speaker.pop("suggestion", None)
            speaker.update(name=name, match="manual")
        try:
            store.persist(path, data)
        except Exception:
            if enroll:
                library.write(before)
            raise
        return public(data)
