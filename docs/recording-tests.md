# Recording verification

Run `pnpm check` and `(cd server && uv run ruff check . && uv run pytest -q)` as usual.
The fast tests generate small signals, exercise FFmpeg, simulate inference and check recovery,
moves, retries, the ambiguity rules, voiceprint deletion and public export. The following
checks are opt-in. Use a fresh fixture root. Never point them at a personal course library.

## Native desktop

`cargo test --workspace --locked` exercises the native encoder with and without video,
decodes a prefix with the last part removed, checks writer replay and protected recovery,
and edits a synthetic speaker in a GPUI test window after cancelling enrollment.
The capture tests also simulate a slow sync, audio overruns, a suspend gap, device
errors and loss of the last source. Linux kills a deliberately frozen test encoder.
Where Xvfb is installed, a disposable server exercises unmap, map and destroy.

To exercise the update and folder guards during live capture, first start an **isolated**
PulseAudio server with a synthetic default source, set `PULSE_SERVER` to its absolute
`unix:/...` socket and `MARGINALIA_WHISPER_MODEL` to an empty local directory.
Leave `MARGINALIA_COURSES` and `MARGINALIA_OPEN` unset so the temporary course is used.

```sh
MARGINALIA_TEST_PULSE="$PULSE_SERVER" cargo test --locked -p marginalia-desktop an_active_recording_blocks -- --ignored
```

The opt-in endurance check feeds three hours of synthetic 720p frames and PCM through
the production muxer, encoder, fragment reader and disk queue at encoder speed. It
checks both tracks with ffprobe. It does not open a capture device or run a model.

```sh
cargo test --locked -p marginalia-capture three_hours_of_capture -- --ignored --nocapture
```

To test output changes, repeat on isolated PulseAudio and PipeWire with WirePlumber
(policy only) and pipewire-pulse. Use a synthetic microphone and two null outputs.
Play a steady tone into the microphone and a different tone pulsing once per second
on the default output. During one screen recording switch outputs, remove the new
default, then add it back and select it. After each change check the monitor and the
recorded audio. The microphone should continue at the same level and the pulses
should return on the original beat. Also test moving the recorder to the microphone
without changing the default output where the server permits this.

For interactive tests use a separate Xvfb display, window manager, session bus, two
PulseAudio null sinks and an isolated desktop data directory and course root. Monitor
one sink as the microphone, leave the other as the default output. Check both meters
with the generated speech below. Use a window displaying a clock. Check the last
visible frame while minimized and after changing desktops, then check that the clock
advances in the recording after each restore. Suspend only the test app and its
capture children for 12 seconds, then compare the gap notice with the recording length.
Close only the selected synthetic window and verify
that its pixels disappear while speech continues. Pause the test backend, force-close
the test app and restart with the same data. Recover the recording, name a speaker,
cancel enrollment and open the editor again before opting in. Check the second session
for a match, inspect and remove the sample, then check that the label was preserved.
Repeat the interruption to export the unsent tail and compare it with the numbered
files in the queue before discarding it. Keep screenshots and all media outside git.

## Synthetic, local speech

From the repository root, with the normal dependencies installed, prepare four optional
[Piper voices](https://huggingface.co/rhasspy/piper-voices) for test speech. No TTS package
is needed by the app. The verification benchmark uses system FFmpeg with `libopus`.
The generated WAVs, ground truth, credentials-free model weights and screenshots stay outside git.

```sh
export RECORDING_FIXTURES="$(mktemp -d "$HOME/.cache/marginalia-recording-XXXXXXXX")"
export TMPDIR="$RECORDING_FIXTURES"
export MARGINALIA_WHISPER_THREADS=2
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
  PYTHONPATH="$RECORDING_FIXTURES/tts" uv run python tools/recording_asr.py large-v3-turbo
  PYTHONPATH="$RECORDING_FIXTURES/tts" uv run python tools/recording_asr.py small
  PYTHONPATH="$RECORDING_FIXTURES/tts" uv run python tools/recording_asr.py large-v3-turbo --conversion
  uv run python tools/recording_benchmark.py "$RECORDING_FIXTURES/clean.wav" "$RECORDING_FIXTURES/mixed.wav"
  PYTHONPATH="$RECORDING_FIXTURES/tts" uv run python tools/recording_calibration.py calibrate
  PYTHONPATH="$RECORDING_FIXTURES/tts" uv run python tools/recording_calibration.py stress
  PYTHONPATH="$RECORDING_FIXTURES/tts" uv run python tools/recording_calibration.py validate
  PYTHONPATH="$RECORDING_FIXTURES/tts" uv run python tools/recording_calibration.py speakerphone
  uv run python tools/recording_duration.py
)
```

The ASR commands run one Whisper model at a time. Two short replies without slides
include "Mentioned that the answer was yes." A further 13 clips include Mandarin,
English and switches to English technical terms, with both a course title and slide
vocabulary available. Each clip has its own decoder call. Check normalized opening
phrases in segment text, word labels and text assigned to the expected speaker.
Flag any appearance of the prompt markers. These checks use known boundaries and
do not measure word error rate or guarantee verbatim transcription.

The 15 opening phrases passed with both `large-v3-turbo` and `small` on CPU and
on a GeForce RTX 3060 Ti, with no prompt markers. In a separate replay with the
old prompt, the default model once replaced the short reply with prompt text.
This was intermittent. In faster synthetic speech, inflections and initial words
could still be misheard. Both models also confused some technical abbreviations.
A code switch can be translated or truncated within a single decoder window.

The separate `--conversion` check uses 16 Mandarin and 8 Mandarin/English clips.
On CPU with two threads, the default `large-v3-turbo` produced all 30 expected Traditional
Chinese phrases across 24 clips in segment text, word labels and text attributed to each
speaker, with zero prompt leaks. These include the three reported examples containing
然後, 後面, 裡面, 後果, 之後, 製造 and 準確. This check targets script conversion.
Whisper still misheard some words (先檢查 became 現檢查) and dropped the English
endings “network” and “Visual Studio Code”.

The DER benchmark measures both online and full-session methods at both span caps.
The verification benchmark skips the original 144 voices in a fixed permutation.
Calibrate on the next 192 voices, stress-test on 160 others and freeze the rule
before validation on another 192. A further 160 unseen voices in the speakerphone
test exercise both decision thresholds. Each split changes all four sentences and the
simulator. For each channel, identify against the full gallery, remove the true speaker
and repeat, then count single-entry impostor accepts. The script prints aggregate
counts and peak impostor scores. Each split must have correct automatic matches
and fewer than 0.1% false accepts on one-to-one impostor comparisons. Report wrong
automatic names and wrong suggestions in the multi-person searches separately.
This guard cannot establish a population error bound. The benchmark never saves
audio, embeddings or a library.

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
node scripts/recording-recovery.cjs
node scripts/recording-regression.cjs
```

Use an existing Playwright installation with Chromium, or specify its binary via
`RECORDING_BROWSER`. Fake device flags supply a synthetic display and file-backed microphone.
The interruptions test ends microphone, shared audio and display tracks separately.
It decodes the remaining audio after the interruption and exercises 404, 409 and
transient PUT failures in real IndexedDB, including export without a server record.
The recovery test migrates the v1 IndexedDB queue and localStorage writer, checks
a strict commit before encoder start, crashes **its own disposable Chromium** after
three seconds and reopens the profile. It also loses a writer with one acknowledged
chunk and a local tail. After the shorter timeout, recovery must finalize the prefix
without another PUT, allow export of the tail and distinguish deleted links from
damaged recordings. It also requests a future IndexedDB upgrade while a writer
is active and checks that the final part survives. It removes both recordings
before the next test.
The full test tries to finish and discard from another browser profile, drops
connectivity, closes the tab, exports the remaining bytes, restores from IndexedDB
and finishes the first capture. It verifies timestamp playback, enrollment,
recognition during a different script, a course move, video recording with captions,
deletion of the published video and the missing-shared-audio fallback.
The script does not use real meetings or a note writer subscription.

## One-hour browser recording

On Linux, use the same loopback Vite server and fixtures, with a fresh isolated
backend. Run these commands from the repository root after stopping the short-test
backend. The backend PID is used only for process-tree memory measurements.

```sh
export MARGINALIA_COURSES="$RECORDING_FIXTURES/soak-courses"
export MARGINALIA_WHISPER_THREADS=2 MARGINALIA_WHISPER_MODEL=small
export MARGINALIA_ALLOWED_ORIGINS=http://127.0.0.1:15178
(cd server && exec .venv/bin/python -m uvicorn marginalia.api:app --host 127.0.0.1 --port 18778 --no-access-log) &
export RECORDING_SERVER_PID=$!
# Wait for Uvicorn to report startup complete.
node scripts/recording-longrun.cjs
```

The test records the fake display and the looping synthetic `clean.wav` microphone
for at least 3,660 seconds of wall time. It waits for full speaker analysis and
transcription, checks the published video and last transcript timestamp reach one
hour, and reports elapsed time and peak sampled MiB. It samples RSS and proportional
set size (PSS) every five seconds during capture and every two seconds after stop.
It also reports averages of the first and last 12 capture samples. Failure to
read PSS due to insufficient permissions fails the run.
The totals cover the Chromium and backend process trees, including child FFmpeg
processes. Shared memory can appear multiple times in summed RSS. Samples exclude
Vite, the test runner and GPU memory. Short-lived peaks between samples can be missed.

### Measured run

On Linux with an Intel Core i7-13700, a GeForce RTX 3060 Ti (driver 595.112.07)
and Chromium 156.0.8078.4, the fake display and microphone recorded continuously
for 3,665 s. FFprobe reported 3,664.783 s of VP8 and Opus in WebM, from 1,795
uploaded chunks totaling 274,037,567 bytes. The microphone looped three synthetic
Mandarin and English voices. No shared audio track was requested.

The result was available 162 s after stop. The backend job took 161 s, with about
43 s in CPU speaker analysis and 116 s in the transcription and final attribution
stages, using `small` on CUDA. The result had three speakers and 1,007 segments,
including 110 marked uncertain. Every full minute contained text. The last segment
ended at 3,664.491 s, and the longest gap between lines was 1.34 s. This checks
end-to-end processing and time coverage. It does not measure text or speaker accuracy.

| Peak sampled MiB | Chromium RSS | Chromium PSS | Backend RSS | Backend PSS |
| --- | ---: | ---: | ---: | ---: |
| Capture | 1,461 | 722 | 137 | 131 |
| Processing | 929 | 567 | 1,218 | 1,147 |

These historical peaks apply to `small`, a fake display and no shared audio.
They do not estimate memory for the default `large-v3-turbo` model. This run
predates the first/last minute averages and the stricter PSS permission check,
so no trend can be inferred from the peaks.

A separate one-second sample of the backend PID with `nvidia-smi` peaked at
566 MiB of GPU memory. Memory use, file size and speed depend on the screen,
speaking rate, hardware and model. No three-hour live run was attempted.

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

A private server ([deploy/](../deploy/README.md)) uses the GPU for Whisper only and gets just cuBLAS. Measured on an
RTX 3090 with driver 535, synthetic speech and other software on the machine, model loading included:

| Speaker segmentation and voiceprints | Two CPU threads | GPU, 281 MiB |
| --- | ---: | ---: |
| 197 s of audio | 3.6 s | 5.8 s |
| 1 hour of audio, 1,370 voice clips, two runs each | 61.8 s and 62.3 s | 107.9 s and 107.6 s |

The models are small and every voice clip has its own length, so the GPU does not beat the CPU for them.
