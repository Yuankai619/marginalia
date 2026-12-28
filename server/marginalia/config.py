"""Paths and settings. Everything lives on disk under the repo; no database."""

from __future__ import annotations

import os
from pathlib import Path

# Absolute from the start: programs are run with another working directory.
ROOT = Path(os.path.abspath(os.environ.get("MARGINALIA_ROOT", Path(__file__).resolve().parents[2])))
COURSES_DIR = Path(os.path.abspath(os.environ.get("MARGINALIA_COURSES", ROOT / "courses")))

# Folder names inside a course
MATERIALS = "materials"  # raw drops: pptx / pdf / mp4 / zip
GENERATED = "generated"  # everything the pipeline can rebuild
NOTES = "notes"  # per-slide markdown, the user's editable output
CHATS = "chats"
EXAMS = "exams"  # exam prep: handout, quiz, attempts per exam

SLIDE_WIDTH = 1600  # rendered slide width in px
THUMB_WIDTH = 320

DECK_EXTS = {".pptx", ".ppt", ".pdf", ".key", ".odp"}
VIDEO_EXTS = {".mp4", ".mkv", ".mov", ".webm", ".m4v"}
AUDIO_EXTS = {".m4a", ".mp3", ".wav"}

WHISPER_MODEL = os.environ.get("MARGINALIA_WHISPER_MODEL", "large-v3-turbo")
# Exact Hugging Face commit of the model; when set, it must already be downloaded.
WHISPER_REVISION = os.environ.get("MARGINALIA_WHISPER_REVISION") or None
# 0 on a private server, where deploy/fetch_models.py is the only thing that downloads a model.
MODEL_DOWNLOADS = os.environ.get("MARGINALIA_MODEL_DOWNLOADS") != "0"
WHISPER_THREADS = int(os.environ.get("MARGINALIA_WHISPER_THREADS", max(1, (os.cpu_count() or 4) - 2)))
# Shared GPU server: run Whisper in a child process on CUDA, with a CPU fallback (see gpu.py).
GPU = os.environ.get("MARGINALIA_GPU") == "1"

# Model aliases resolved by Claude Code itself, so they never go stale.
WRITER_MODEL = os.environ.get("MARGINALIA_WRITER_MODEL", "opus")
REVIEW_MODEL = os.environ.get("MARGINALIA_REVIEW_MODEL", "sonnet")
CHAT_MODEL = os.environ.get("MARGINALIA_CHAT_MODEL", "sonnet")
GEN_CONCURRENCY = int(os.environ.get("MARGINALIA_GEN_CONCURRENCY", "4"))
