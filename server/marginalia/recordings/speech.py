"""Bound Whisper memory and let it detect language again at speaker changes."""

from __future__ import annotations

from itertools import pairwise

import numpy as np

from .. import config, transcribe
from ..store import unlink_output, write_json
from .models import RATE


def clips(turns, total):
    points = [0.0]
    previous = None
    for turn in turns:
        if not turn.speaker:
            continue
        if previous and previous.speaker != turn.speaker:
            cut = (previous.end + turn.start) / 2
            if cut - points[-1] > 1.0 and total - cut > 1.0:
                points.append(cut)
        previous = turn
    for start, end in pairwise([*points, total]):
        while end - start > 120:
            yield start, start + 120
            start += 120
        yield start, end


def decode(course, vid, pcm, turns, progress):
    fingerprint = course.fingerprint(course.video(vid))
    total = len(pcm) / RATE
    partial = course.video_output_path(vid, "transcript.partial.json")
    transcript = course.video_output_path(vid, "transcript.json")
    progress(0, "載入 Whisper 模型")
    model = transcribe.load_model(config.WHISPER_MODEL)
    segments = []
    languages = set()
    for index, (start, end) in enumerate(clips(turns, total)):
        audio = pcm[round(start * RATE) : round(end * RATE)].astype(np.float32) / 32768
        lines, info = model.transcribe(
            audio,
            multilingual=True,
            vad_filter=True,
            beam_size=1,
            condition_on_previous_text=False,
            word_timestamps=True,
        )
        languages.add(info.language)
        for s in lines:
            if not s.text.strip():
                continue
            segments.append(
                {
                    "start": round(start + s.start, 3),
                    "end": round(start + s.end, 3),
                    "text": s.text.strip(),
                    "words": [
                        {
                            "start": round(start + w.start, 3),
                            "end": round(start + w.end, 3),
                            "text": w.word,
                        }
                        for w in s.words or ()
                    ],
                }
            )
        progress(end / total, f"轉錄中 {end / 60:.1f}/{total / 60:.1f} 分鐘")
        if index % 20 == 19:
            write_json(
                partial, {"segments": segments, "sourceFingerprint": fingerprint}
            )

    result = {
        "segments": segments,
        "sourceFingerprint": fingerprint,
        "model": config.WHISPER_MODEL,
        "language": "+".join(sorted(languages)),
        "duration": total,
    }
    write_json(transcript, result)
    unlink_output(partial)
    return result
