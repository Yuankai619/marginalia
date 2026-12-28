"""The local, resumable course-processing pipeline."""

from __future__ import annotations

from collections.abc import Callable

from . import align, ingest, slides, transcribe
from .errors import JobError
from .store import Course

Progress = Callable[[float, str], None]


def _step(progress: Progress, start: float, size: float, label: str) -> Progress:
    return lambda fraction, message: progress(start + size * fraction, f"{label}：{message}")


def process(course: Course, decks: list[str] | None = None, progress: Progress = lambda f, m: None,
            review: bool = False) -> dict:
    """Scan, render, align, transcribe and generate notes for a course.

    Rendering and transcription are deliberately resumable: their existing
    outputs are left alone.  Alignment is cheap enough to refresh for every
    run, so all course videos are considered even when notes are requested for
    a single deck.  With `review`, the note checks run on the selected decks at the end.
    """
    overall = progress
    if review:
        progress = lambda f, m: overall(0.8 * f, m)
    progress(0.0, "掃描教材")
    manifest = ingest.scan(course)
    selected = decks or [deck["id"] for deck in manifest["decks"]]
    known = {deck["id"] for deck in manifest["decks"]}
    missing = set(selected) - known
    if missing:
        raise KeyError(f"找不到簡報：{', '.join(sorted(missing))}")
    titles = {entry["id"]: entry.get("title") or entry["id"] for entry in manifest["decks"] + manifest["videos"]}

    render_progress = _step(progress, 0.05, 0.3, "轉出投影片")
    to_render = [
        deck
        for deck in selected
        if not slides.rendered(course, deck)
    ]
    for index, deck in enumerate(to_render):
        render_progress(index / max(len(to_render), 1), f"準備 {titles[deck]}")
        slides.render_deck(
            course,
            deck,
            _step(render_progress, index / max(len(to_render), 1), 1 / max(len(to_render), 1), titles[deck]),
        )
    render_progress(1.0, "完成")

    alignment = align.align_course(course, _step(progress, 0.35, 0.25, "對齊影片"))
    target_videos = {
        segment["video"]
        for segment in alignment["segments"]
        if segment.get("deck") in selected
    }
    aligned_videos = {segment["video"] for segment in alignment["segments"] if segment.get("deck")}
    # Unknown deck membership must not discard audio or unaligned recordings.
    to_transcribe = [
        video["id"]
        for video in manifest["videos"]
        if (
            not decks or video.get("kind") == "audio"
            or video["id"] in target_videos or video["id"] not in aligned_videos
        )
        and not course.transcript_current(video["id"])
    ]
    transcription_progress = _step(progress, 0.6, 0.25, "轉錄影片")
    for index, video in enumerate(to_transcribe):
        step = _step(transcription_progress, index / len(to_transcribe), 1 / len(to_transcribe), titles[video])
        try:
            transcribe.transcribe_video(course, video, step)
        except JobError as exc:
            # Already says what to do, such as making room on the disk.
            raise JobError(f"「{titles[video]}」沒有轉成文字。{exc}") from exc
        except Exception as exc:
            if getattr(exc, "errno", None) in ingest.DISK_FULL:
                raise JobError(f"「{titles[video]}」沒有轉成文字。磁碟空間不足，請清出空間後重試") from exc
            raise JobError(
                f"「{titles[video]}」沒辦法轉成文字，檔案可能壞了，或第一次使用時沒有網路可以下載語音模型"
            ) from exc
    transcription_progress(1.0, "完成")

    generated: list[str] = []
    try:
        from .notes.generate import generate_deck
    except ImportError:
        progress(0.9, "筆記產生模組尚未安裝，已跳過")
    else:
        notes_progress = _step(progress, 0.85, 0.15, "產生筆記")
        for index, deck in enumerate(selected):
            generate_deck(
                course,
                deck,
                _step(notes_progress, index / max(len(selected), 1), 1 / max(len(selected), 1), titles[deck]),
            )
            generated.append(deck)
    if review:
        from .notes.review import review_deck

        review_progress = _step(overall, 0.8, 0.2, "檢查筆記")
        for index, deck in enumerate(selected):
            review_deck(course, deck, _step(review_progress, index / len(selected), 1 / len(selected), titles[deck]))
    overall(1.0, "處理完成")
    return {
        "decks": selected,
        "rendered": to_render,
        "transcribed": to_transcribe,
        "generated": generated,
    }
