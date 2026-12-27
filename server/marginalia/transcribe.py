"""Local speech-to-text with faster-whisper, so lectures never touch a paid API.

Lectures here are mostly English with Mandarin mixed in, so language detection
runs per segment (multilingual=True) instead of once for the whole file. Slide
titles go into the initial prompt to bias the decoder toward the right terms.
"""

from __future__ import annotations

import ctypes
import sys
import time
from collections.abc import Callable

from . import config, media
from .store import Course, read_json, unlink_output, write_json

Progress = Callable[[float, str], None]


def _vocabulary(course: Course, limit: int = 600) -> str:
    words: list[str] = []
    for d in course.manifest()["decks"]:
        for s in course.slides(d["id"]):
            if s.get("title"):
                words.append(s["title"])
    text = "; ".join(dict.fromkeys(words))
    return text[:limit]


def initial_prompt(course: Course) -> str:
    return f"{course.info()['title']} lecture. 課程以英文為主，穿插中文。{_vocabulary(course)}"


def _device() -> str:
    # A visible driver alone makes CTranslate2 select CUDA. Some containers
    # lack its runtime libraries and fail only on the first encoder call.
    if sys.platform == "linux":
        import ctranslate2

        if ctranslate2.get_cuda_device_count():
            try:
                ctypes.CDLL("libcublas.so.12")
                ctypes.CDLL("libcudnn.so.9")
            except OSError:
                return "cpu"
    return "auto"


def load_model(name: str):
    from faster_whisper import WhisperModel

    return WhisperModel(name, device=_device(), compute_type="int8", cpu_threads=config.WHISPER_THREADS)


def transcribe_video(course: Course, video_id: str, progress: Progress | None = None, model_name: str | None = None) -> dict:
    progress = progress or (lambda f, m: None)
    v = course.video(video_id)
    if not v:
        raise KeyError(video_id)
    fingerprint = course.fingerprint(v)
    wav = course.video_output_path(video_id, "audio.wav")
    wav_meta = course.video_output_path(video_id, "audio.source.json")
    transcript = course.video_output_path(video_id, "transcript.json")
    partial = course.video_output_path(video_id, "transcript.partial.json")
    if not wav.exists() or read_json(wav_meta) != fingerprint:
        progress(0.0, "抽出音訊")
        media.extract_audio(course.source_path(v["source"]), wav, root=course.gen)
        write_json(wav_meta, fingerprint)

    model_name = model_name or config.WHISPER_MODEL
    progress(0.01, f"載入 Whisper 模型 {model_name}")
    model = load_model(model_name)
    segments_iter, info = model.transcribe(
        str(wav),
        multilingual=True,
        vad_filter=True,
        beam_size=1,
        condition_on_previous_text=False,
        initial_prompt=initial_prompt(course),
        word_timestamps=False,
    )
    total = info.duration or v.get("duration") or 1
    segs = []
    started = time.time()
    for s in segments_iter:
        text = s.text.strip()
        if not text:
            continue
        segs.append({"start": round(s.start, 2), "end": round(s.end, 2), "text": text})
        if len(segs) % 20 == 0:
            frac = min(s.end / total, 1.0)
            eta = (time.time() - started) / max(frac, 1e-3) * (1 - frac)
            progress(0.02 + 0.97 * frac, f"轉錄中 {s.end / 60:.0f}/{total / 60:.0f} 分鐘，約剩 {eta / 60:.0f} 分鐘")
            # partial saves let the UI show text while the job runs
            write_json(partial, {"segments": segs, "sourceFingerprint": fingerprint})
    out = {"model": model_name, "language": info.language, "duration": total, "segments": segs, "sourceFingerprint": fingerprint}
    write_json(transcript, out)
    unlink_output(partial)
    unlink_output(wav)
    unlink_output(wav_meta)
    progress(1.0, f"完成：{len(segs)} 段")
    return out
