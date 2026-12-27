"""Opt-in comparison on synthetic 16 kHz mono WAVs with [start,end,speaker] JSON references."""

import json
import sys
import time
import wave
from itertools import permutations
from pathlib import Path

import numpy as np
from faster_whisper.vad import get_speech_timestamps

from marginalia.recordings.diarize import Turn, cluster, windows
from marginalia.recordings.models import RATE, encode, unit


def pauses(pcm):
    x = pcm.astype(np.float32) / 32768
    turns = []
    for region in get_speech_timestamps(
        x, min_silence_duration_ms=250, speech_pad_ms=0
    ):
        a, b = region["start"], region["end"]
        if b - a >= RATE:
            turns.append(Turn(a / RATE, b / RATE, encode(x[a:b])))
    return turns


def online(turns):
    sums = []
    for t in turns:
        if t.vector is None:
            continue
        scores = [unit(v) @ t.vector for v in sums]
        if not scores or max(scores) < 0.5:
            t.speaker = str(len(sums))
            sums.append(t.vector.copy())
        else:
            i = int(np.argmax(scores))
            sums[i] += t.vector
            t.speaker = str(i)


def evaluate(turns, reference, duration):
    # 10 ms grid, no collar. Count abstentions on speech as misses.
    times = np.arange(0, duration, 0.01)
    speakers = sorted({r[2] for r in reference})
    labels = sorted({t.speaker for t in turns if t.speaker})
    truth = np.zeros((len(speakers), len(times)), bool)
    found = np.zeros((len(labels), len(times)), bool)
    overlap = np.zeros(len(times), bool)
    for a, b, i in reference:
        truth[speakers.index(i)] |= (times >= a) & (times < b)
    for t in turns:
        at = (times >= t.start) & (times < t.end)
        if t.speaker:
            found[labels.index(t.speaker)] |= at
        elif t.uncertain == "overlap":
            overlap |= at
    counts = truth.astype(int) @ found.T
    pairs = permutations(range(max(len(labels), len(speakers))), len(speakers))
    correct = max(
        sum(counts[i, j] for i, j in enumerate(p) if j < len(labels)) for p in pairs
    )
    ref, hyp = truth.sum(0), found.sum(0)
    miss = np.maximum(ref - hyp, 0).sum() / truth.sum()
    false_alarm = np.maximum(hyp - ref, 0).sum() / truth.sum()
    confusion = (np.minimum(ref, hyp).sum() - correct) / truth.sum()
    der = miss + false_alarm + confusion
    both = truth.sum(0) > 1
    recall = (both & overlap).sum() / max(1, both.sum())
    return (
        f"DER={der:.2%}, miss={miss:.2%}, false alarm={false_alarm:.2%}, "
        f"confusion={confusion:.2%}, overlap recall={recall:.2%}, speakers={len(labels)}"
    )


def main(path):
    reference = json.loads(path.with_suffix(".json").read_text())
    with wave.open(str(path)) as f:
        assert (f.getframerate(), f.getsampwidth(), f.getnchannels()) == (RATE, 2, 1)
        pcm = np.frombuffer(f.readframes(f.getnframes()), "<i2")
    duration = len(pcm) / RATE
    print(path.stem, f"{duration:.2f}s")
    for method, limit in (
        ("pauses", None),
        ("online", 10),
        ("offline", 10),
        ("online", 4),
        ("offline", 4),
    ):
        times = []
        for _ in range(4):
            begin = time.monotonic()
            turns = (
                pauses(pcm)
                if method == "pauses"
                else windows(pcm, lambda _: None, limit)
            )
            (cluster if method == "offline" else online)(turns)
            times.append(time.monotonic() - begin)
        print(
            method,
            limit,
            f"{np.median(times[1:]):.3f}s",
            evaluate(turns, reference, duration),
        )


if __name__ == "__main__":
    for arg in sys.argv[1:]:
        main(Path(arg))
