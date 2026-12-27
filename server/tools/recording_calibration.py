"""Measure genuine and impostor scores on disjoint synthetic utterances."""

import json
import os
import subprocess
import wave
from pathlib import Path

import numpy as np

from marginalia.recordings.models import RATE, encode, unit

root = Path(os.environ["RECORDING_FIXTURES"])
vc = [[], []]
for j, name in enumerate(("clean", "mixed")):
    ref = json.loads((root / (name + ".json")).read_text())
    with wave.open(str(root / (name + ".wav"))) as source:
        x = (
            np.frombuffer(source.readframes(source.getnframes()), "<i2").astype(
                np.float32
            )
            / 32768
        )
    for i in range(3):
        vectors = []
        for n, (a, b, s) in enumerate(ref):
            if s == i:
                left = max(a, ref[n - 1][1] if n else a)
                right = min(b, ref[n + 1][0] if n + 1 < len(ref) else b)
                vectors.append(encode(x[round(left * RATE) : round(right * RATE)]))
        vc[j].append(unit(np.mean(vectors, axis=0)))
    for voice in ("awb", "kal", "rms", "slt"):
        words = [
            "We have time to review the report and discuss this important experiment.",
            "I would like to know if that project will be finished by the end of the month.",
        ][j]
        data = subprocess.check_output(
            [
                "ffmpeg",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                f"flite=text={words}:voice={voice}",
                "-ar",
                "16000",
                "-f",
                "s16le",
                "-",
            ]
        )
        vc[j].append(encode(np.frombuffer(data, "<i2").astype(np.float32) / 32768))
scores = np.array(vc[0]) @ np.array(vc[1]).T
print("same", np.diag(scores), "different max", np.max(scores - np.eye(len(scores))))
print(
    "genuine under 0.80",
    sum(np.diag(scores) < 0.8),
    "false over 0.80",
    sum((scores - np.eye(len(scores)) >= 0.8).ravel()),
)
