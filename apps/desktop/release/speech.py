"""Makes the short conversation that `try_recording.py` records, with two synthetic Piper voices:

    uv run --no-project --python 3.12 --with piper-tts==1.9.2 apps/desktop/release/speech.py speech.wav
"""

from __future__ import annotations

import hashlib
import sys
import tempfile
import urllib.request
import wave
from pathlib import Path

from piper_tts import PiperVoice

VOICES = "https://huggingface.co/rhasspy/piper-voices/resolve/6992629d6fdfcf57cbf19cae34e747a532a390f6/en/en_US"
FILES = {
    "lessac/medium/en_US-lessac-medium.onnx": "5efe09e69902187827af646e1a6e9d269dee769f9877d17b16b1b46eeaaf019f",
    "lessac/medium/en_US-lessac-medium.onnx.json": "efe19c417bed055f2d69908248c6ba650fa135bc868b0e6abb3da181dab690a0",
    "ryan/medium/en_US-ryan-medium.onnx": "33b53106e049f68a51f014e4fa10bf5a04e0f7d6668692dc05228cc4554c1d71",
    "ryan/medium/en_US-ryan-medium.onnx.json": "d29061675e660113d51f81650e922134d94cab750271f9ce2bcb05121f925a60",
}
LINES = [
    ("lessac", "Welcome to the morning meeting. We will discuss the computer networks project."),
    ("ryan", "I have a question about the network. How do we know the packet arrived?"),
    ("lessac", "What happens when the server loses an important packet during transmission?"),
    ("ryan", "We could try sending the same message several times to check the result."),
]


def main() -> None:
    with tempfile.TemporaryDirectory() as folder:
        for name, expected in FILES.items():
            with urllib.request.urlopen(f"{VOICES}/{name}", timeout=60) as source:
                data = source.read()
            if hashlib.sha256(data).hexdigest() != expected:
                raise SystemExit(f"{name} is not the expected file")
            Path(folder, Path(name).name).write_bytes(data)
        voices = {name: PiperVoice.load(Path(folder, f"en_US-{name}-medium.onnx")) for name in ("lessac", "ryan")}
        rate = voices["lessac"].config.sample_rate
        assert rate == voices["ryan"].config.sample_rate
        with wave.open(sys.argv[1], "wb") as output:
            output.setparams((1, 2, rate, 0, "NONE", ""))
            for name, line in LINES:
                for part in voices[name].synthesize(line):
                    output.writeframes(part.audio_int16_bytes)
                output.writeframes(bytes(rate))  # half a second


if __name__ == "__main__":
    main()
