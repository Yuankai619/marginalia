"""Opt-in cross-channel speaker verification. No audio or embeddings are saved."""

import argparse
import json
import os
import subprocess
from collections import Counter
from pathlib import Path
from unittest.mock import patch

import numpy as np
import onnxruntime as ort
from piper_tts.voice import PiperConfig, PiperVoice, SynthesisConfig

from marginalia.recordings import library
from marginalia.recordings.analyze import channel_evidence, evidence
from marginalia.recordings.models import RATE, unit

SIZE = 24
CHANNELS = ("clean", "headset", "meeting", "room", "laptop", "remote")
TEXT = (
    "Please check the schedule before our final project meeting on Friday.",
    "We will begin by looking at the results of the previous experiment.",
    "The first chapter explains how to build a simple computer network.",
    "Could you send me the latest version of the report tomorrow morning?",
)


def synth(voice, speaker, text):
    cfg = SynthesisConfig(speaker_id=int(speaker))
    x = np.concatenate([c.audio_float_array for c in voice.synthesize(text, cfg)])
    y = np.interp(
        np.arange(0, len(x), voice.config.sample_rate / RATE), np.arange(len(x)), x
    )
    return y * (0.08 / np.std(y))


def opus(x):
    command = ["ffmpeg", "-nostdin", "-loglevel", "error", "-threads", "1"]
    pcm = ["-f", "s16le", "-ar", str(RATE), "-ac", "1"]
    encoded = subprocess.check_output(
        [
            *command,
            *pcm,
            "-i",
            "-",
            "-c:a",
            "libopus",
            "-b:a",
            "20k",
            "-application",
            "voip",
            "-f",
            "opus",
            "-",
        ],
        input=x.tobytes(),
    )
    return np.frombuffer(
        subprocess.check_output([*command, "-i", "-", *pcm, "-"], input=encoded), "<i2"
    )


def channel(signal, kind, seed):
    rng = np.random.default_rng(seed)
    x = signal.copy()
    if kind in ("room", "laptop", "remote"):
        # Decaying room tail, with early reflections at 12 and 27 ms.
        t = np.arange(int(0.45 * RATE)) / RATE
        impulse = unit(rng.normal(size=len(t)) * np.exp(-t / 0.065)) * 0.55
        impulse[[0, 192, 432]] = [1, 0.36, -0.23]
        n = len(x) + len(t)
        x = np.fft.irfft(np.fft.rfft(x, n) * np.fft.rfft(impulse, n), n)[: len(x)]
    if kind in ("headset", "laptop", "remote"):
        db = (
            [-40, -16, 1, 0, 5, 2, -25]
            if kind == "headset"
            else [-45, -25, -10, 0, 4, -12, -42]
        )
        response = np.interp(
            np.fft.rfftfreq(len(x), 1 / RATE), [0, 120, 300, 900, 2700, 4600, 8000], db
        )
        x = np.fft.irfft(np.fft.rfft(x) * 10 ** (response / 20), len(x))
    if kind in ("laptop", "remote"):
        x += rng.normal(0, np.std(x) * 10 ** (-18 / 20), len(x))
    gain_db = {"headset": 4, "room": -6, "laptop": -12, "remote": -9}.get(kind, 0)
    pcm = (np.clip(x * 10 ** (gain_db / 20), -1, 1) * 32767).astype("<i2")
    return opus(pcm) if kind in ("meeting", "remote") else pcm


def sample(lines, kind, seed):
    parts = [channel(x, kind, seed + i) for i, x in enumerate(lines)]
    a, b = map(len, parts)
    assert min(a, b) >= 1.5 * RATE
    pcm, spans = np.concatenate(parts), [(0, a), (a, a + b)]
    return evidence(pcm, spans), channel_evidence(pcm, spans)


def measure(entries, vector, variant, target):
    speaker = {"id": "s1"}
    with patch.object(library, "read", return_value=entries):
        library.recognize([speaker], {"s1": vector}, {"s1": variant})
    if speaker["match"] != "automatic":
        return speaker["match"]
    return "correct" if speaker["voiceprint"] == target else "wrong"


def report(bank, probes, threshold, baseline=False):
    if baseline:
        bank = {pid: {"name": pid, "vectors": e["vectors"]} for pid, e in bank.items()}
    total = Counter()
    unseen = Counter()
    by_channel = {}
    lone = Counter()
    impostors = Counter()
    with (
        patch.object(library, "MIN_MATCH", threshold),
        patch.object(library, "SUGGEST", min(threshold, library.SUGGEST)),
    ):
        for kind, voices in probes.items():
            scores = Counter()
            absent = Counter()
            for pid, (vector, variant) in voices.items():
                if baseline:
                    variant = None
                others = {k: v for k, v in bank.items() if k != pid}
                scores[measure(bank, vector, variant, pid)] += 1
                absent[measure(others, vector, variant, pid)] += 1
                if vector is not None:
                    lone[measure({pid: bank[pid]}, vector, variant, pid)] += 1
                    for other, entry in others.items():
                        impostors[measure({other: entry}, vector, variant, pid)] += 1
            by_channel[kind] = scores
            total.update(scores)
            unseen.update(absent)
            print(kind, dict(scores), "unregistered", dict(absent))
        print(
            threshold,
            "total",
            dict(total),
            "unregistered",
            dict(unseen),
            flush=True,
        )
    print("Single entry", dict(lone), "single impostor", dict(impostors))
    return total, unseen, impostors, by_channel


def evaluate(group):
    print("Synthetic speaker group", group)
    ort.set_seed(73)
    model = (
        Path(os.environ["RECORDING_FIXTURES"]) / "voices/en_US-libritts_r-medium.onnx"
    )
    options = ort.SessionOptions()
    options.intra_op_num_threads = 2
    voice = PiperVoice(
        ort.InferenceSession(str(model), options),
        PiperConfig.from_dict(json.loads(Path(str(model) + ".json").read_text())),
    )
    ids = np.random.default_rng(73).permutation(voice.config.num_speakers)
    offset = group * SIZE
    bank = {}
    probes = {k: {} for k in CHANNELS}
    for i in ids[offset : offset + SIZE]:
        lines = [synth(voice, i, text) for text in TEXT]
        enrollment, variant = sample(lines[:2], "clean", i * 10)
        assert enrollment is not None
        bank[str(i)] = {
            "name": str(i),
            "vectors": [enrollment.tolist()],
            "channels": [variant.tolist()],
        }
        for kind, voices in probes.items():
            voices[str(i)] = sample(lines[2:], kind, i * 10 + 2)
    print("Original encoder, no channel compensation")
    baseline, *_ = report(bank, probes, 0.80, baseline=True)
    if group < 4:
        report(bank, probes, 0.60, baseline=True)
        print("With channel compensation")
        with patch.object(library, "CHANNEL_PENALTY", 0):
            for threshold in (0.70, 0.78, 0.80, 0.82):
                report(bank, probes, threshold)
    print("Production")
    total, unseen, impostors, by_channel = report(bank, probes, library.MIN_MATCH)
    assert not total["wrong"] and not unseen["wrong"] and not impostors["wrong"]
    assert total["correct"] > baseline["correct"]
    assert all(by_channel[k]["correct"] for k in ("laptop", "remote"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("split", choices=["calibrate", "validate"])
    args = parser.parse_args()
    for group in range(4) if args.split == "calibrate" else [4, 5]:
        evaluate(group)
