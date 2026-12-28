"""Makes the short conversation that `try_recording.py` records, with two synthetic Piper voices:

    uv run --no-project --python 3.12 --with piper-tts==1.9.2 apps/desktop/release/speech.py speech.wav
"""

from __future__ import annotations

import hashlib
import sys
import tempfile
import time
import urllib.request
import wave
from pathlib import Path

from piper_tts import PiperVoice

VOICES = "https://huggingface.co/rhasspy/piper-voices/resolve/6992629d6fdfcf57cbf19cae34e747a532a390f6/en/en_US"
# Both were trained from scratch on LibriVox recordings, which are in the public domain, according to their model cards:
# {VOICES}/kristin/medium/MODEL_CARD and {VOICES}/norman/medium/MODEL_CARD
FILES = {
    "kristin/medium/en_US-kristin-medium.onnx": "5849957f929cbf720c258f8458692d6103fff2f0e3d3b19c8259474bb06a18d4",
    "kristin/medium/en_US-kristin-medium.onnx.json": "5681426d4aead22195de70531eeeeddb46493cfaffc5764b2ea3db73428b651c",
    "norman/medium/en_US-norman-medium.onnx": "b9739443232a80a59c7d18810dd856899bf16a7964725f5ab81ea49b1351cb71",
    "norman/medium/en_US-norman-medium.onnx.json": "6c2db7f558a4a8deb9fe822583c1c5105f6c4e834dd0f9de8ad17a888ee9fe1d",
}
LINES = [
    ("kristin", "Welcome to the morning meeting. We will discuss the computer networks project."),
    ("norman", "I have a question about the network. How do we know the packet arrived?"),
    ("kristin", "What happens when the server loses an important packet during transmission?"),
    ("norman", "We could try sending the same message several times to check the result."),
]


def download(address: str) -> bytes:
    for wait in (5, 20, 60, None):  # the server has short outages
        try:
            with urllib.request.urlopen(address, timeout=60) as source:
                return source.read()
        except OSError:
            if wait is None:
                raise
            time.sleep(wait)


def main() -> None:
    with tempfile.TemporaryDirectory() as folder:
        for name, expected in FILES.items():
            data = download(f"{VOICES}/{name}")
            if hashlib.sha256(data).hexdigest() != expected:
                raise SystemExit(f"{name} is not the expected file")
            Path(folder, Path(name).name).write_bytes(data)
        voices = {name: PiperVoice.load(Path(folder, f"en_US-{name}-medium.onnx")) for name in ("kristin", "norman")}
        rate = voices["kristin"].config.sample_rate
        assert rate == voices["norman"].config.sample_rate
        with wave.open(sys.argv[1], "wb") as output:
            output.setparams((1, 2, rate, 0, "NONE", ""))
            for name, line in LINES:
                for part in voices[name].synthesize(line):
                    output.writeframes(part.audio_int16_bytes)
                output.writeframes(bytes(rate))  # half a second


if __name__ == "__main__":
    main()
