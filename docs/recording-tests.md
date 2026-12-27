# Recording verification

Run `pnpm check` and `(cd server && uv run ruff check . && uv run pytest -q)` as usual.
The fast tests generate small signals, exercise FFmpeg, simulate inference and check recovery,
moves, retries, the ambiguity rules, voiceprint deletion and public export. The following
checks are opt-in. Use a fresh fixture root. Never point them at a personal course library.

## Synthetic, local speech

From the repository root, with the normal dependencies installed, prepare four optional
[Piper voices](https://huggingface.co/rhasspy/piper-voices) for test speech. No TTS package
is needed by the app. The verification benchmark uses system FFmpeg with `libopus`.
The generated WAVs, ground truth, credentials-free model weights and screenshots stay outside git.

```sh
export RECORDING_FIXTURES="$(mktemp -d "$HOME/.cache/marginalia-recording-XXXXXXXX")"
export TMPDIR="$RECORDING_FIXTURES"
mkdir -p "$RECORDING_FIXTURES/voices"
for voice in en/en_US/libritts_r/medium/en_US-libritts_r-medium en/en_US/lessac/medium/en_US-lessac-medium en/en_US/ryan/medium/en_US-ryan-medium zh/zh_CN/huayan/medium/zh_CN-huayan-medium
do
  for ext in .onnx .onnx.json
  do
    curl -fLsS "https://huggingface.co/rhasspy/piper-voices/resolve/main/$voice$ext" -o "$RECORDING_FIXTURES/voices/${voice##*/}$ext"
  done
done
(
  cd server
  uv pip install --target "$RECORDING_FIXTURES/tts" --no-deps piper-tts==1.9.2
  PYTHONPATH="$RECORDING_FIXTURES/tts" uv run python tools/recording_fixture.py
  uv run python tools/recording_benchmark.py "$RECORDING_FIXTURES/clean.wav" "$RECORDING_FIXTURES/mixed.wav"
  PYTHONPATH="$RECORDING_FIXTURES/tts" uv run python tools/recording_calibration.py calibrate
  PYTHONPATH="$RECORDING_FIXTURES/tts" uv run python tools/recording_calibration.py validate
  uv run python tools/recording_duration.py
)
```

The DER benchmark measures both online and full-session methods at both span caps.
The calibration command compares the original rule, a lower cutoff, shared cutoffs
with channel simulation and the production rule on four disjoint groups of 24 voices.
The validation command uses the next two groups in the same fixed permutation. For
each channel, test identification against the group, remove the true speaker and
repeat, then run single-entry comparisons. Output contains counts only. The guard
checks for improved aggregate recall, successful laptop and remote recognition, and
no automatic false names on these fixtures. Calibration never writes a library.

The duration test generates three hours of low-bitrate blank video with a silent track,
submits the bytes in 5,400 parts through the actual storage code, reloads the cursor, retries
a part, remuxes and seeks near the end. This is an accelerated duration and chunk-count test.
Network bandwidth, browser background throttling and three hours of live inference are outside
its scope. Synthesis and system load can vary. See the [measured comparison](architecture.md#synthetic-evaluation).

## Browser regression

Use the same fixture environment as above. Start the services in separate shells. Run one
Whisper job at a time. The test performs real local inference and opt-in enrollment on its
own synthetic voices. It refuses a nonempty course list. A fresh run needs a fresh courses
directory below the fixture root.

```sh
(cd server && MARGINALIA_COURSES="$RECORDING_FIXTURES/courses" MARGINALIA_WHISPER_THREADS=2 MARGINALIA_WHISPER_MODEL=small MARGINALIA_ALLOWED_ORIGINS=http://127.0.0.1:15178 uv run uvicorn marginalia.api:app --host 127.0.0.1 --port 18778)
MARGINALIA_API=http://127.0.0.1:18778 pnpm --filter @marginalia/web dev --host 127.0.0.1 --port 15178 --strictPort
export NODE_PATH="$PWD/apps/site/node_modules" RECORDING_URL=http://127.0.0.1:15178
node scripts/recording-interruptions.cjs
node scripts/recording-regression.cjs
```

Use an existing Playwright installation with Chromium, or specify its binary via
`RECORDING_BROWSER`. Fake device flags supply a synthetic display and file-backed microphone.
The interruptions test ends microphone, shared audio and display tracks separately.
It decodes the remaining audio after the interruption and exercises 404, 409 and
transient PUT failures in real IndexedDB, including export without a server record.
The full test tries to finish and discard from another browser profile, drops
connectivity, closes the tab, exports the remaining bytes, restores from IndexedDB
and finishes the first capture. It verifies timestamp playback, enrollment,
recognition during a different script, a course move, video recording with captions,
deletion of the published video and the missing-shared-audio fallback.
The script does not use real meetings or a note writer subscription.

## GPU verification

The default Python environment has CPU ONNX Runtime. Whisper independently uses CTranslate2
with automatic device selection. On Linux a visible driver without the CUDA 12 cuBLAS or
cuDNN 9 shared library falls back to CPU. For GPU speaker analysis in a CUDA 12 environment
with cuDNN 9 and the other [ONNX Runtime CUDA libraries](https://onnxruntime.ai/docs/execution-providers/CUDA-ExecutionProvider.html)
on the dynamic linker path, put the GPU wheel in an isolated directory to avoid overwriting
the CPU wheel required by faster-whisper. From `server/` run

```sh
uv pip install --no-deps --target "$HOME/.cache/marginalia-ort-cuda12" onnxruntime-gpu==1.23.2
export PYTHONPATH="$HOME/.cache/marginalia-ort-cuda12${PYTHONPATH:+:$PYTHONPATH}"
uv run python -c 'from marginalia.recordings.models import session; print([session(n).get_providers() for n in ("segment", "campplus")])'
```

Check that both sessions list `CUDAExecutionProvider` first and launch the backend with
the same environment. This setup was exercised on a local RTX 3060 Ti with driver 595,
CUDA 12 libraries, cuDNN 9 and the multilingual small Whisper model. NVIDIA documents
[minor-version compatibility and limits](https://docs.nvidia.com/deploy/cuda-compatibility/minor-version-compatibility.html).

A private server gets the same libraries through [deploy/](../deploy/README.md) and runs all
models through `gpu.run`. Measured on an RTX 3090 with driver 535, `large-v3-turbo`, synthetic
speech and other software on the machine, model loading included:

| Work | Time | GPU memory |
| --- | ---: | ---: |
| Speaker segmentation and voiceprints, 197 s of audio, GPU | 5.8 s | 281 MiB |
| The same on two CPU threads | 3.6 s | none |
| The same on the GPU with cuDNN's default algorithm search | 18.0 s | 503 MiB |
| Whole recording job, 26 s with three speakers | 11.8 s | 1.3 GiB at most |
| Whole recording job, 436 s with three speakers | 61 s | 1.3 GiB at most |

The speaker models are small and every voice clip has its own length, so the GPU does not beat
the CPU for them. Speaker changes make Whisper decode many short clips, which takes most of the job.
