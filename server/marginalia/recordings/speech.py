"""Bound Whisper memory and let it detect language again at speaker changes."""

from __future__ import annotations

from itertools import pairwise

import numpy as np
from opencc import OpenCC

from .. import cancel, config, gpu, transcribe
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


def _decode(device, pcm, spans, model_name, prompt):
    """Yield (end of the clip, language, lines with their words) for each clip."""
    model = transcribe.load_model(model_name, device)
    for start, end in spans:
        audio = pcm[round(start * RATE) : round(end * RATE)].astype(np.float32) / 32768
        lines, info = model.transcribe(
            audio,
            multilingual=True,
            initial_prompt=prompt,
            vad_filter=True,
            beam_size=1,
            condition_on_previous_text=False,
            word_timestamps=True,
        )
        yield (
            end,
            info.language,
            [
                (
                    start + s.start,
                    start + s.end,
                    s.text,
                    [(start + w.start, start + w.end, w.word) for w in s.words or ()],
                )
                for s in lines
            ],
        )


def decode(course, vid, pcm, turns, progress):
    fingerprint = course.fingerprint(course.video(vid))
    total = len(pcm) / RATE
    partial = course.video_output_path(vid, "transcript.partial.json")
    transcript = course.video_output_path(vid, "transcript.json")
    prompt = transcribe.initial_prompt(course)
    traditional = OpenCC("s2tw")
    segments = []
    languages = set()
    count = 0

    def start(device):
        nonlocal count
        segments.clear()
        languages.clear()
        count = 0
        progress(0, "載入 Whisper 模型")

    def receive(clip):
        nonlocal count
        end, language, lines = clip
        languages.add(language)
        for line_start, line_end, original, spoken in lines:
            if not original.strip():
                continue
            text = traditional.convert(original)
            # Convert the whole phrase before re-slicing it at Whisper boundaries:
            # a single character can have several traditional forms.
            words = []
            cursor = 0
            for word_start, word_end, raw in spoken:
                end_word = cursor + len(raw)
                word = (
                    text[cursor:end_word]
                    if len(text) == len(original) and original[cursor:end_word] == raw
                    else traditional.convert(raw)
                )
                words.append(
                    {
                        "start": round(word_start, 3),
                        "end": round(word_end, 3),
                        "text": word,
                    }
                )
                cursor = end_word
            segments.append(
                {
                    "start": round(line_start, 3),
                    "end": round(line_end, 3),
                    "text": text.strip(),
                    "words": words,
                }
            )
        progress(end / total, f"轉錄中 {end / 60:.1f}/{total / 60:.1f} 分鐘")
        count += 1
        if count % 20 == 0:
            write_json(
                partial, {"segments": segments, "sourceFingerprint": fingerprint}
            )

    spans = list(clips(turns, total))
    if config.GPU:
        gpu.run(
            _decode,
            np.asarray(pcm),
            spans,
            config.WHISPER_MODEL,
            prompt,
            on_start=start,
            on_item=receive,
            on_wait=lambda: progress(0, "顯示卡忙碌中，排隊等候"),
        )
    else:
        start("auto")
        for clip in _decode("auto", pcm, spans, config.WHISPER_MODEL, prompt):
            receive(clip)

    cancel.checkpoint()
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
