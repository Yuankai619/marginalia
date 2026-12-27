"""Download the pinned speech and speaker models and check every file against its known SHA-256.

Runs in a one-off container during setup, repair and before an update; the server itself never downloads a model. When
the files are already there this needs no network, only the time to read them. A wrong file is reported and left alone:
the entries of a model cache are links, and what they lead to may belong to another cache.
"""

import hashlib
from pathlib import Path

from faster_whisper import utils
from huggingface_hub import snapshot_download

from marginalia import config
from marginalia.recordings import models

# Of config.WHISPER_REVISION (set in the Dockerfile). Change both together.
FILES = {
    "config.json": "b0253ea6c0d3bea6b1e19e91a02acfd3b53f4467362efcb5a3e6b16c9b3a9b7e",
    "model.bin": "e76620f83d5f5b69efd3d87e3dc180c1bd21df9fbebacfd4335e5e1efcc018da",
    "preprocessor_config.json": "7ccc62c6f2765af1f3b46c00c9b5894426835a05021c8b9c01eecb6dfb542711",
    "tokenizer.json": "297b13372ac43916285644fb9687add3cc62ee2a1adb60da3dc25cc94c1871fd",
    "vocabulary.json": "c69260f2ab26d659b7c398f9a2b2b48ed0df16c3b47d7326782fd9cba71690c1",
}


def fetch(*, offline: bool) -> Path:
    repo = utils._MODELS[config.WHISPER_MODEL]  # the name faster-whisper looks up at run time
    return Path(snapshot_download(repo, revision=config.WHISPER_REVISION, allow_patterns=list(FILES), local_files_only=offline))


def missing(folder: Path) -> bool:
    return any(not (folder / name).is_file() for name in FILES)


try:
    folder = fetch(offline=True)
except FileNotFoundError:  # LocalEntryNotFoundError: nothing cached yet
    folder = None
if folder is None or missing(folder):
    folder = fetch(offline=False)
for name, expected in FILES.items():
    path = folder / name
    with path.open("rb") as file:
        actual = hashlib.file_digest(file, "sha256").hexdigest()
    if actual != expected:
        raise SystemExit(f"{path} is not the expected file. Move models/hub away and run ./marginalia.sh repair")
config.MODEL_DOWNLOADS = True
for name in models._MODELS:
    models.weights(name)  # downloads a missing or damaged file, and refuses a wrong one
print(f"Models verified: speaker recognition; {config.WHISPER_MODEL} at {config.WHISPER_REVISION[:12]}")
