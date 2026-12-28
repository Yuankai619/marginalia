"""Bound Whisper memory and let it detect language again at speaker changes."""

from __future__ import annotations

from functools import cache
from importlib.resources import files
from itertools import pairwise

import numpy as np
from opencc import OpenCC

from .. import cancel, config, gpu, transcribe
from ..store import unlink_output, write_json
from .models import RATE


@cache
def _converter():
    # STCharacters lists candidate traditional forms, including the
    # original character for shared forms such as 余, 于, 干, 后 and 里.
    dictionary = files("opencc").joinpath("dictionary")
    simplified = set()
    forms_in_use = set("么昵雇霉肴虱")  # Taiwan usages absent from the reverse table.
    for line in dictionary.joinpath("STCharacters.txt").read_text("utf-8").splitlines():
        source, *forms = line.split()
        simplified.add(source)
        forms_in_use.update(forms)
    for line in dictionary.joinpath("TSCharacters.txt").read_text("utf-8").splitlines():
        forms_in_use.add(line.split()[0])
    simplified -= forms_in_use

    # Allow shared characters only in attested phrases with a simplified
    # marker. 台 -> 臺 is an optional spelling change even within such phrases.
    phrases = {}
    for line in dictionary.joinpath("STPhrases.txt").read_text("utf-8").splitlines():
        phrase, target, *_ = line.split()
        if simplified.isdisjoint(phrase):
            continue
        offsets = [
            i
            for i, (a, b) in enumerate(zip(phrase, target))
            if a != b and a not in simplified and (a, b) != ("台", "臺")
        ]
        if offsets:
            phrases[phrase] = offsets
    return OpenCC("s2tw"), simplified, phrases, max(map(len, phrases))


def traditional(text: str) -> str:
    converter, simplified, phrases, longest = _converter()
    if simplified.isdisjoint(text):
        return text
    converted = converter.convert(text)
    if len(converted) != len(text):
        return text  # Cannot safely align the substitutions to Whisper words.
    # OpenCC chooses the output in context (頭髮 vs 發展). Copy changes
    # only at supported positions so mixed-script names survive too.
    change = {i for i, char in enumerate(text) if char in simplified}
    for start in range(len(text)):
        for end in range(start + 2, min(start + longest, len(text)) + 1):
            if offsets := phrases.get(text[start:end]):
                change.update(start + i for i in offsets)
    return "".join(converted[i] if i in change else c for i, c in enumerate(text))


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


def _decode(device, pcm, spans, model_name):
    """Yield (end of the clip, language, lines with their words) for each clip."""
    model = transcribe.load_model(model_name, device)
    for start, end in spans:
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
            text = traditional(original)
            # Convert the whole phrase before re-slicing it at Whisper boundaries:
            # a single character can have several traditional forms.
            words = []
            cursor = 0
            for word_start, word_end, raw in spoken:
                end_word = cursor + len(raw)
                word = (
                    text[cursor:end_word]
                    if len(text) == len(original) and original[cursor:end_word] == raw
                    else traditional(raw)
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
            on_start=start,
            on_item=receive,
            on_wait=lambda: progress(0, "顯示卡忙碌中，排隊等候"),
        )
    else:
        start("auto")
        for clip in _decode("auto", pcm, spans, config.WHISPER_MODEL):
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
