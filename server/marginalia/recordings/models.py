"""Pinned public ONNX weights. Input audio never leaves this process."""

from __future__ import annotations

import hashlib
import os
import urllib.request
from functools import lru_cache
from pathlib import Path

import kaldi_native_fbank as knf
import numpy as np
import onnxruntime as ort

from .. import config
from ..store import atomic_output

RATE = 16_000
ENCODER = "campplus-zh-en-advanced-v1"
_MODELS = {
    "segment": (
        (
            "https://huggingface.co/onnx-community/pyannote-segmentation-3.0/resolve/"
            "733a93b6473d019a773298e08cefa686894b1854/onnx/model.onnx"
        ),
        "057ee564753071c0b09b5b611648b50ac188d50846bff5f01e9f7bbf1591ea25",
    ),
    "campplus": (
        (
            "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/"
            "3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx"
        ),
        "53cab20ba8f2eb2f6e2d89ecc18e88ef3222169b61b4419cbc13666744a4574b",
    ),
}


def weights(name: str) -> Path:
    url, expected = _MODELS[name]
    root = Path(
        os.environ.get(
            "MARGINALIA_SPEAKER_MODELS", Path.home() / ".cache/marginalia/speakers"
        )
    )
    path = root / f"{name}.onnx"
    if path.exists():
        with path.open("rb") as f:
            if hashlib.file_digest(f, "sha256").hexdigest() == expected:
                return path
    digest = hashlib.sha256()
    with (
        urllib.request.urlopen(url, timeout=60) as source,
        atomic_output(path) as output,
    ):
        while chunk := source.read(256 * 1024):
            digest.update(chunk)
            output.write(chunk)
            if output.tell() > 32 * 1024**2:
                raise ValueError("Unexpected speaker model size")
        if digest.hexdigest() != expected:
            raise ValueError("Invalid speaker model checksum")
    return path


_device = "auto"


def use(device: str) -> None:
    """Load models on "cuda" or "cpu" from now on. Only for a child process of gpu.run."""
    global _device
    _device = device
    session.cache_clear()
    # On CUDA it warns about every layer for every clip, which buries the server log.
    ort.set_default_logger_severity(3)


@lru_cache(maxsize=2)
def session(name: str) -> ort.InferenceSession:
    opts = ort.SessionOptions()
    opts.intra_op_num_threads = 2
    if _device != "auto":
        opts.log_severity_level = 3
    # On a shared GPU the server process itself must never hold graphics memory.
    device = "cpu" if _device == "auto" and config.GPU else _device
    providers = ["CPUExecutionProvider"]
    if device == "cuda" or (
        device == "auto" and "CUDAExecutionProvider" in ort.get_available_providers()
    ):
        # Every voice clip has its own length, and by default cuDNN benchmarks its
        # algorithms again for each new one: three times slower, twice the memory.
        options = {"cudnn_conv_algo_search": "DEFAULT"}
        providers.insert(0, ("CUDAExecutionProvider", options))
    model = ort.InferenceSession(str(weights(name)), opts, providers=providers)
    # ONNX Runtime falls back to the CPU without an error; gpu.run has to know.
    if device == "cuda" and model.get_providers()[0] != "CUDAExecutionProvider":
        raise RuntimeError("ONNX Runtime cannot use CUDA")
    return model


def unit(x: np.ndarray) -> np.ndarray:
    norm = np.linalg.norm(x)
    if not np.isfinite(norm) or norm < 1e-7:
        raise ValueError("Invalid speaker representation")
    return x / norm


def encode(samples: np.ndarray) -> np.ndarray:
    """CAM++ expects mean-normalized 80-band Kaldi features from [-1,1] PCM."""
    opts = knf.FbankOptions()
    opts.frame_opts.dither = 0
    opts.frame_opts.snip_edges = False
    opts.mel_opts.num_bins = 80
    bank = knf.OnlineFbank(opts)
    bank.accept_waveform(RATE, samples.tolist())
    bank.input_finished()
    features = np.stack([bank.get_frame(i) for i in range(bank.num_frames_ready)])
    features -= features.mean(axis=0)
    return unit(session("campplus").run(None, {"x": features[None]})[0][0])
