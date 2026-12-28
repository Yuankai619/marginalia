"""Opt-in cross-channel speaker verification. No audio or embeddings are saved."""

import argparse
import json
import os
import subprocess
from collections import Counter
from pathlib import Path

import numpy as np
import onnxruntime as ort
from piper_tts.voice import PiperConfig, PiperVoice, SynthesisConfig

from marginalia.recordings import library
from marginalia.recordings.analyze import channel_evidence, evidence
from marginalia.recordings.models import RATE, unit

# Skip the six 24-person groups used to tune and evaluate the previous rule.
DEVELOPMENT = slice(144, 336)
STRESS = slice(336, 496)
HOLDOUT = slice(496, 688)
SPEAKERPHONE = slice(688, 848)
CHANNELS = ("clean", "headset", "meeting", "room", "laptop", "remote")
TEXT = (
    "Please check the schedule before our final project meeting on Friday.",
    "We will begin by looking at the results of the previous experiment.",
    "The first chapter explains how to build a simple computer network.",
    "Could you send me the latest version of the report tomorrow morning?",
)
STRESS_TEXT = (
    "Last winter we visited the library across the river from our school.",
    "An artist painted the flowers beside the entrance to the station.",
    "Breakfast will be served in the garden just after eight o'clock.",
    "Is there enough space on the train for my bicycle and suitcase?",
)
HOLDOUT_TEXT = (
    "Workers closed the bridge while they repaired a pipe under the street.",
    "Where did you find the recipe for the soup we had last night?",
    "She left a blue umbrella by the door when she came home.",
    "Several children were learning to swim at the new indoor pool.",
)
SPEAKERPHONE_TEXT = (
    "The old clock in the hall stopped a few minutes after midnight.",
    "Please put the extra blankets on the bottom shelf near the window.",
    "How many tickets can we buy for the show on Saturday evening?",
    "I packed a bottle of water and a map before we left the campsite.",
)


def synth(voice, speaker, text):
    cfg = SynthesisConfig(speaker_id=int(speaker))
    x = np.concatenate([c.audio_float_array for c in voice.synthesize(text, cfg)])
    y = np.interp(
        np.arange(0, len(x), voice.config.sample_rate / RATE), np.arange(len(x)), x
    )
    return y * (0.08 / np.std(y))


def opus(x, bitrate="20k", application="voip"):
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
            bitrate,
            "-application",
            application,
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


def stress_channel(signal, kind, seed):
    # Independently generated FIR responses, sparse echoes, colored noise and codec.
    x = signal.copy()
    rng = np.random.default_rng(seed + 491)
    if kind in ("room", "laptop", "remote"):
        echo = np.zeros_like(x)
        for ms, strength in [(7, 0.41), (33, 0.25), (58, -0.18), (108, 0.08)]:
            delay = int(ms * RATE / 1000) + rng.integers(-16, 17)
            echo[delay:] += x[:-delay] * strength
        x += echo
    if kind in ("headset", "laptop", "remote"):
        low, high = (180, 5400) if kind == "headset" else (360, 3900)
        t = np.arange(-64, 65) / RATE
        band = 2 * (high * np.sinc(2 * high * t) - low * np.sinc(2 * low * t))
        x = np.convolve(x, band * np.hamming(len(t)) / RATE, "same")
    if kind in ("laptop", "remote"):
        noise = np.convolve(rng.normal(size=len(x)), [1, 0.65, 0.4, 0.2], "same")
        x += noise * np.std(x) / np.std(noise) * 10 ** (-15 / 20)
    gain = {"headset": -4, "room": 3, "laptop": -8, "remote": -14}.get(kind, 0)
    pcm = (np.clip(x * 10 ** (gain / 20), -1, 1) * 32767).astype("<i2")
    return opus(pcm, "24k", "audio") if kind in ("meeting", "remote") else pcm


def held_out_channel(signal, kind, seed):
    # A different room and device per utterance. Use decaying comb echoes,
    # smooth high/low roll-off, a presence peak, fan noise and mains hum.
    rng = np.random.default_rng(seed + 2816)
    x = signal.copy()
    if kind in ("room", "laptop", "remote"):
        for seconds in (0.021, 0.049, 0.083):
            delay = int(seconds * rng.uniform(0.85, 1.15) * RATE)
            for order in range(1, 5):
                lag = order * delay
                x[lag:] += signal[:-lag] * 0.29**order
    if kind in ("headset", "laptop", "remote"):
        lo, hi = (95, 6300) if kind == "headset" else (285, 4400)
        lo *= rng.uniform(0.8, 1.2)
        hi *= rng.uniform(0.9, 1.1)
        f = np.fft.rfftfreq(len(x), 1 / RATE)
        response = 1 / np.sqrt((1 + (lo / np.maximum(f, 1)) ** 4) * (1 + (f / hi) ** 6))
        response *= 1 + 0.55 * np.exp(-(((f - 2300) / 660) ** 2))
        x = np.fft.irfft(np.fft.rfft(x) * response, len(x))
    if kind in ("laptop", "remote"):
        t = np.arange(len(x)) / RATE
        fan = np.convolve(rng.normal(size=len(x)), np.ones(7) / np.sqrt(7), "same")
        noise = fan + 0.36 * np.sin(2 * np.pi * 60 * t + rng.uniform(0, 2 * np.pi))
        x += noise * np.std(x) / np.std(noise) * 10 ** (-rng.uniform(14, 21) / 20)
    gain = {"headset": 2, "room": -8, "laptop": -5, "remote": -15}.get(kind, 0)
    pcm = (np.clip(x * 10 ** (gain / 20), -1, 1) * 32767).astype("<i2")
    return opus(pcm, "16k", "lowdelay") if kind in ("meeting", "remote") else pcm


def speakerphone_channel(signal, kind, seed):
    # Additional unseen voices for the stricter cutoff. A narrow desktop
    # speakerphone replaces the laptop in both enrollment and query trials.
    rng = np.random.default_rng(seed + 4390)
    x = signal
    filters = []
    if kind == "headset":
        filters.append("highpass=f=160,treble=g=3:f=3200")
    if kind in ("laptop", "remote"):
        filters.append("highpass=f=410,lowpass=f=3400")
    if kind in ("room", "laptop", "remote"):
        delay = rng.integers(14, 24)
        filters.append(f"aecho=0.85:0.9:{delay}|64:0.35|0.18")
    if filters:
        fmt = ["-f", "f32le", "-ar", str(RATE), "-ac", "1"]
        result = subprocess.check_output(
            [
                "ffmpeg",
                "-nostdin",
                "-loglevel",
                "error",
                "-filter_threads",
                "1",
                *fmt,
                "-i",
                "-",
                "-af",
                ",".join(filters),
                *fmt,
                "-",
            ],
            input=x.astype("<f4").tobytes(),
        )
        x = np.frombuffer(result, "<f4").astype(float)
    if kind in ("laptop", "remote"):
        noise = np.convolve(rng.normal(size=len(x)), [0.5, 1, 0.5], "same")
        x += noise * np.std(x) / np.std(noise) * 10 ** (-16.5 / 20)
    gain = {"headset": -3, "room": -4, "laptop": -11, "remote": -13}.get(kind, 0)
    pcm = (np.clip(x * 10 ** (gain / 20), -1, 1) * 32767).astype("<i2")
    return opus(pcm, "32k") if kind in ("meeting", "remote") else pcm


def sample(lines, kind, seed, simulate):
    parts = [simulate(x, kind, seed + i) for i, x in enumerate(lines)]
    a, b = map(len, parts)
    assert min(a, b) >= 1.5 * RATE
    pcm, spans = np.concatenate(parts), [(0, a), (a, a + b)]
    return evidence(pcm, spans), channel_evidence(pcm, spans)


def outcome(candidate, target, threshold):
    score, pid, required = candidate
    if pid is None:
        return "uncertain" if score >= 0.40 else "unknown"
    if score >= (threshold if threshold is not None else required):
        return "correct" if pid == target else "wrong"
    return "suggested" if pid == target else "wrong_suggestion"


def trials(banks, probes, legacy=False):
    suggest = 0.70 if legacy else library.SUGGEST
    penalty = 0.02 if legacy else 0.0
    for origin, bank in banks.items():
        for kind, voices in probes.items():
            if origin == "laptop" and kind not in ("clean", "laptop"):
                continue
            for target, (vector, variant) in voices.items():
                scores = sorted(
                    (
                        library.similarity(
                            entry, vector, variant, channel_penalty=penalty
                        ),
                        pid,
                    )
                    for pid, entry in bank.items()
                )
                floors = {
                    pid: library.required_score(entry, vector, variant)
                    for pid, entry in bank.items()
                }
                others = [(s, i) for s, i in scores if i != target]
                yield (
                    f"{origin}-{kind}",
                    target,
                    (*library.candidate(scores, suggest), floors[scores[-1][1]]),
                    (*library.candidate(others, suggest), floors[others[-1][1]]),
                    np.array([s for s, _ in others]),
                    np.array([floors[i] for _, i in others]),
                )


def report(data, threshold=None):
    by_channel = {}
    known, absent = Counter(), Counter()
    pairs = wrong_pairs = 0
    for channel_name, target, full, removed, scores, floors in data:
        result = outcome(full, target, threshold)
        by_channel.setdefault(channel_name, Counter())[result] += 1
        known[result] += 1
        absent[outcome(removed, target, threshold)] += 1
        # A one-entry gallery has no runner-up and no competing session voice.
        cutoff = floors if threshold is None else threshold
        pairs += len(scores)
        wrong_pairs += int(np.count_nonzero(scores >= cutoff))
    print(
        "Cutoff",
        threshold if threshold is not None else "production",
        "registered",
        dict(known),
        "absent",
        dict(absent),
        "single impostor accepts",
        wrong_pairs,
        "/",
        pairs,
    )
    for name, counts in by_channel.items():
        print(name, dict(counts))
    if threshold is None:
        assert known["correct"] > 0
        # This guard is for one-to-one comparisons only. Report multi-person
        # false identifications separately, including target-absent searches.
        assert wrong_pairs * 1000 < pairs


def evaluate(split):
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
    assert DEVELOPMENT.stop <= STRESS.start and STRESS.stop <= HOLDOUT.start
    assert HOLDOUT.stop <= SPEAKERPHONE.start and len(ids) >= SPEAKERPHONE.stop
    subset, sentences, simulate = {
        "calibrate": (DEVELOPMENT, TEXT, channel),
        "stress": (STRESS, STRESS_TEXT, stress_channel),
        "validate": (HOLDOUT, HOLDOUT_TEXT, held_out_channel),
        "speakerphone": (SPEAKERPHONE, SPEAKERPHONE_TEXT, speakerphone_channel),
    }[split]
    selected = ids[subset]
    banks = {"clean": {}, "laptop": {}}
    probes = {k: {} for k in CHANNELS}
    for index, i in enumerate(selected, 1):
        lines = [synth(voice, i, text) for text in sentences]
        for origin, bank in banks.items():
            enrollment, variant = sample(lines[:2], origin, i * 10, simulate)
            assert enrollment is not None
            bank[str(i)] = {"vectors": [enrollment], "channels": [variant]}
        for kind, voices in probes.items():
            pair = sample(lines[2:], kind, i * 10 + 2, simulate)
            assert pair[0] is not None
            voices[str(i)] = pair
        if index % 8 == 0:
            print("Synthetic voices", index, "/", len(selected), flush=True)
    print("PR 14 baseline: 0.80 direct, 0.82 with channel simulation")
    report(trials(banks, probes, legacy=True), 0.80)
    print("Unpenalized cosine scores")
    data = list(trials(banks, probes))
    print(
        "Queries",
        len(data),
        "single impostor comparisons",
        sum(len(t[-2]) for t in data),
        "max impostor score",
        round(max(t[-2].max() for t in data), 5),
    )
    for floor in (library.MIN_MATCH, library.CAUTIOUS_MATCH):
        comparisons = [scores[floors == floor] for *_, scores, floors in data]
        count = sum(map(len, comparisons))
        peak = max(
            (scores.max() for scores in comparisons if len(scores)), default=None
        )
        print(
            "Cutoff",
            floor,
            "pairs",
            count,
            "max impostor",
            round(peak, 5) if count else "n/a",
        )
        if split == "speakerphone":
            assert count > 0
    if split in ("calibrate", "stress"):
        for cutoff in (0.83, 0.84, 0.85, 0.86, 0.90):
            report(data, cutoff)
    report(data)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "split", choices=["calibrate", "stress", "validate", "speakerphone"]
    )
    evaluate(parser.parse_args().split)
