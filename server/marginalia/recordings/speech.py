"""Bound Whisper memory and let it detect language again at speaker changes."""

from __future__ import annotations

from itertools import pairwise

import numpy as np
from opencc import OpenCC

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
    traditional = OpenCC("s2tw")
    segments = []
    languages = set()
    for index, (start, end) in enumerate(clips(turns, total)):
        audio = pcm[round(start * RATE) : round(end * RATE)].astype(np.float32) / 32768
        # A short turn can echo a title instead of the opening words. Keep the
        # decoder independent of course metadata and convert script afterwards.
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
            text = traditional.convert(s.text)
            # Convert the whole phrase before re-slicing it at Whisper boundaries:
            # a single character can have several traditional forms.
            words = []
            cursor = 0
            for w in s.words or ():
                end_word = cursor + len(w.word)
                word = (
                    text[cursor:end_word]
                    if len(text) == len(s.text) and s.text[cursor:end_word] == w.word
                    else traditional.convert(w.word)
                )
                words.append(
                    {
                        "start": round(start + w.start, 3),
                        "end": round(start + w.end, 3),
                        "text": word,
                    }
                )
                cursor = end_word
            segments.append(
                {
                    "start": round(start + s.start, 3),
                    "end": round(start + s.end, 3),
                    "text": text.strip(),
                    "words": words,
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
