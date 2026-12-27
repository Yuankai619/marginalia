"""Publish an allowlisted, read-only snapshot; never copy raw course directories."""

from __future__ import annotations

import ipaddress
import json
import os
import re
import socket
from dataclasses import dataclass
from pathlib import Path
from urllib.parse import unquote, urlsplit

import yaml

from . import config, note_assets, trash
from .exam.schema import clean_question
from .exam.store import Exam, section_name
from .notes import notefile
from .notes.video_links import has_video_links
from .store import (
    Course,
    _directory_fd,
    atomic_output,
    list_courses,
    slide_name,
    validate_id,
)


def _pick(data: dict, keys: str) -> dict:
    return {key: data[key] for key in keys.split() if key in data}


def _public_url(value: str) -> bool:
    try:
        url = urlsplit(value)
        host = (url.hostname or "").lower().rstrip(".")
        if url.scheme != "https" or not host or url.username or url.password:
            return False
        _ = url.port  # Reject malformed ports before publishing a URL.
        try:
            return ipaddress.ip_address(host).is_global
        except ValueError:
            pass
        try:
            # Browsers also accept shorthand, octal and hexadecimal IPv4 addresses.
            return ipaddress.ip_address(socket.inet_aton(host)).is_global
        except OSError:
            pass
        return bool(
            re.fullmatch(r"[a-z0-9-]+(?:\.[a-z0-9-]+)+", host)
            and not host.rsplit(".", 1)[-1].isdigit()
            and not host.endswith(
                (".localhost", ".local", ".internal", ".ts.net", ".lan", ".home.arpa")
            )
        )
    except (TypeError, ValueError):
        return False


@dataclass(frozen=True)
class Skip:
    """What the user chose to leave out, on top of what is never published."""

    transcripts: bool = False
    speaker_notes: bool = False
    edited: bool = False  # notes and handout sections the user wrote or changed
    exams: frozenset[str] = frozenset()

    @classmethod
    def of(cls, value: object) -> Skip:
        value = value if isinstance(value, dict) else {}
        return cls(
            transcripts=bool(value.get("transcripts")), speaker_notes=bool(value.get("speakerNotes")),
            edited=bool(value.get("edited")), exams=frozenset(map(str, value.get("exams") or [])),
        )  # fmt: skip


NOTHING = Skip()


def _write(out: Path | None, relative: str, data: dict | list | bytes) -> None:
    if out is None:  # only counting, see contents()
        return
    payload = (
        data
        if isinstance(data, bytes)
        else json.dumps(data, ensure_ascii=False, indent=2).encode()
    )
    with atomic_output(out / relative, root=out) as output:
        output.write(payload)
        os.fchmod(output.fileno(), 0o644)


def _read(course: Course, *parts: str) -> bytes | None:
    # Pin the input parents too: a symlink must never turn a published image into a private file.
    path = config.COURSES_DIR.absolute().joinpath(course.id, *parts)
    try:
        with _directory_fd(path.parent, create=False) as directory:
            fd = os.open(path.name, os.O_RDONLY | os.O_NOFOLLOW, dir_fd=directory)
            with os.fdopen(fd, "rb") as source:
                return source.read()
    except FileNotFoundError:
        return None


def _json(course: Course, *parts: str, default=None):
    data = _read(course, *parts)
    return json.loads(data) if data is not None else default


def _note(course: Course, deck: str, index: int) -> dict | None:
    raw = _read(course, config.NOTES, deck, f"{slide_name(index)}.md")
    if raw is None:
        return None
    text = raw.decode("utf-8")
    match = re.match(r"^---\s*\n(.*?)\n---\s*\n?(.*)$", text, re.DOTALL)
    meta, body = (yaml.safe_load(match[1]) or {}, match[2]) if match else ({}, text)
    if not isinstance(meta, dict):
        raise TypeError("筆記 frontmatter 必須是物件")
    status = meta.get("status", "edited")
    if meta.get("partial") or status not in {
        "generated",
        "reviewed",
        "edited",
        "skipped",
    }:
        return None
    if meta.get("untaught") and status != "edited" and has_video_links(body):
        return None
    return {"markdown": body, "meta": _public_meta(meta, status)}


def _public_meta(meta: dict, status: str) -> dict:
    public = {"status": status}
    if meta.get("updatedAt"):
        public["updatedAt"] = str(meta["updatedAt"])
    return public


def _assets(course: Course, folder: tuple[str, ...], markdown: str, out: Path | None) -> None:
    """Copy the flat `assets/<name>` images `markdown` references from `<course>/<folder>`, rechecked on the way."""
    if out is None:
        return
    names = set(re.findall(r"assets/([\w][\w.-]*\.(?:png|jpe?g|webp|svg))", unquote(markdown), re.IGNORECASE))
    for name in sorted(names):
        if ".." in name:
            raise ValueError("圖片路徑不正確")
        data = _read(course, *folder, name)
        if data is None:
            continue
        note_assets.check_image(name, data)
        _write(out, "/".join(("files", course.id, *folder, name)), data)


def _section(course: Course, exam_id: str, n: int, allowed: Allowed, skip: Skip) -> dict | None:
    raw = _read(course, config.EXAMS, exam_id, "handout", section_name(n))
    if raw is None:
        return None
    meta, body = notefile.parse(raw.decode("utf-8"))
    status = meta.get("status", "edited")
    if status not in {"generated", "reviewed", "edited"}:
        return None
    if skip.edited and status == "edited":
        return None
    if not allowed.all(meta.get("decks")) or any(str(s).split("#")[0] not in allowed.decks for s in meta.get("sources") or []):
        return None
    return {"section": n, "title": str(meta.get("title") or f"第 {n} 節"), "markdown": body,
            **_public_meta(meta, status)}  # fmt: skip


@dataclass(frozen=True)
class Allowed:
    """Which decks exam material may have come from. What counts is what it was written from (`decks`, recorded when
    it was generated), not the scope ticked today. Older material has no such record: it is published only while the
    course never had a deck that isn't public."""

    decks: set[str]
    everything: bool

    def all(self, decks: object) -> bool:
        return set(decks) <= self.decks if isinstance(decks, list) else self.everything


def _export_exams(course: Course, out: Path | None, allowed: Allowed, visible: set[str], slides: dict[str, int],
                  skip: Skip) -> list[dict]:  # fmt: skip
    """Handouts and quizzes only: no uploads, attempts, generator scratch or options (architecture.md, Exam prep).
    Returns what became of every exam, for contents()."""
    deck_ids = allowed.decks
    report = []
    folder = config.COURSES_DIR.absolute() / course.id / config.EXAMS
    summaries = []
    for path in sorted(folder.iterdir()) if folder.is_dir() and not folder.is_symlink() else []:
        try:
            exam_id = validate_id(path.name)
        except ValueError:
            continue
        if path.is_symlink():
            continue
        info = _json(course, config.EXAMS, exam_id, "exam.json")
        if not isinstance(info, dict) or info.get("hidden"):
            continue
        # The handout and quiz are written from every deck in scope: publish only when all of them are published.
        scope = info.get("scope") or {}
        exam_store = Exam(course, exam_id)
        numbers = exam_store.section_numbers()
        quiz = _json(course, config.EXAMS, exam_id, "quiz.json")
        asked = quiz["questions"] if isinstance(quiz, dict) and isinstance(quiz.get("questions"), list) else []
        line = {"id": exam_id, "title": str(info.get("title") or exam_id), "sections": 0, "questions": 0,
                "withheld": len(numbers) + len(asked)}  # fmt: skip
        report.append(line)
        if exam_id in skip.exams or not set(scope.get("decks") or visible) <= deck_ids:
            continue
        sections = [s for s in (_section(course, exam_id, n, allowed, skip) for n in numbers) if s]
        assets = (config.EXAMS, exam_id, "handout", "assets")
        _assets(course, assets, "\n".join(s["markdown"] for s in sections), out)
        public_quiz = None
        if asked and allowed.all(quiz.get("decks")):
            # A question citing an unpublished deck is left out rather than published without its sources.
            published = [q for q in quiz["questions"] if isinstance(q, dict) and all(
                isinstance(src, dict) and src.get("deck") in deck_ids for src in q.get("sources") or [])]  # fmt: skip
            questions = [q for q in (clean_question(q, slides) for q in published) if q and q["id"]]
            for q in questions:
                q.pop("pastRef", None)
            text = [q.get(k, "") for q in questions for k in ("prompt", "solution")]
            text += [o["text"] for q in questions for o in q.get("options", [])]
            _assets(course, assets, "\n".join(text), out)
            public_quiz = {"hash": quiz.get("hash"), "questions": questions}
        if line["withheld"] and not sections and not (public_quiz and public_quiz["questions"]):
            continue  # nothing of it may be published, so its name isn't either
        line.update(sections=len(sections), questions=len(public_quiz["questions"]) if public_quiz else 0)
        line["withheld"] -= line["sections"] + line["questions"]
        exam = {"id": exam_id, "title": str(info.get("title") or exam_id),
                "scope": {"decks": [d for d in scope.get("decks") or [] if d in deck_ids]}}  # fmt: skip
        _write(out, f"data/{course.id}/exams/{exam_id}.json", {"exam": exam, "handout": sections, "quiz": public_quiz})
        summaries.append({"id": exam_id, "title": exam["title"], "updatedAt": info.get("updatedAt"),
                          "sectionCount": len(sections),
                          "questionCount": len(public_quiz["questions"]) if public_quiz else 0})  # fmt: skip
    _write(out, f"data/{course.id}/exams.json", summaries)
    return report


def _export_course(course: Course, out: Path | None, only_decks: list[str] | None, skip: Skip) -> tuple[dict, dict]:
    """Publish one course; returns its line in courses.json and a count of what went in."""
    if not course.exists():
        raise ValueError("找不到課程")
    info = _json(course, "course.json", default={})
    info = {"title": course.id.replace("-", " ").title(), **info, "id": course.id}
    manifest = _json(
        course, config.GENERATED, "manifest.json", default={"decks": [], "videos": []}
    )
    for entry in manifest["decks"] + manifest["videos"]:
        validate_id(entry["id"])
    hidden = set(info.get("hiddenDecks", []))
    decks = [
        d
        for d in manifest["decks"]
        if d["id"] not in hidden
        and not d.get("hidden")
        and (only_decks is None or d["id"] in only_decks)
    ]
    videos = manifest["videos"]
    deck_ids, video_ids = {d["id"] for d in decks}, {v["id"] for v in videos}
    public_info = _pick(info, "id title subtitle language updatedAt")
    public_info["videoUrls"] = {
        v: url
        for v, url in info.get("videoUrls", {}).items()
        if v in video_ids and _public_url(url)
    }
    public_decks = []
    segments = []
    for segment in _json(course, config.GENERATED, "alignment.json", default={}).get(
        "segments", []
    ):
        if segment.get("video") not in video_ids or segment.get("deck") not in deck_ids:
            continue
        slide_name(segment.get("slide"))
        segments.append(_pick(segment, "video start end deck slide score manual"))
    count = {"decks": len(decks), "slides": 0, "notes": 0, "editedNotes": 0, "speakerNotes": 0, "transcripts": 0}
    unread = []  # not converted, or the file changed since: the old pages belong to another file
    for deck in decks:
        deck_id = validate_id(deck["id"])
        public_deck = _pick(deck, "id title date width height")
        notes, slides = {}, []
        pages = _json(course, config.GENERATED, "decks", deck_id, "slides.json", default=[])
        if not pages or not course.slides_current(deck):
            unread.append(str(deck.get("title") or deck_id))
            pages = []
        for slide in pages:
            index = slide["index"]
            name = slide_name(index)
            note = _note(course, deck_id, index)
            if note and skip.edited and note["meta"]["status"] == "edited":
                note = None
            if note:
                notes[str(index)] = note
                count["editedNotes" if note["meta"]["status"] == "edited" else "notes"] += 1
            spoken = "" if skip.speaker_notes else " speakerNotes"
            count["speakerNotes"] += bool(spoken and (slide.get("speakerNotes") or "").strip())
            value = {
                **_pick(slide, "index title text" + spoken),
                "note": note["meta"] if note else None,
                "ranges": [
                    _pick(s, "video start end")
                    for s in segments
                    if s["deck"] == deck_id and s["slide"] == index
                ],
            }
            for folder, key in (("slides", "image"), ("thumbs", "thumb")) if out else ():
                image = _read(
                    course, config.GENERATED, "decks", deck_id, folder, f"{name}.webp"
                )
                if image is not None:
                    relative = f"files/{course.id}/generated/decks/{deck_id}/{folder}/{name}.webp"
                    _write(out, relative, image)
                    value[key] = f"/{relative}"
            slides.append(value)
        public_deck.update(
            slideCount=len(slides), rendered=bool(slides and slides[0].get("image"))
        )
        count["slides"] += len(slides)
        public_decks.append(public_deck)
        _assets(course, (config.NOTES, deck_id, "assets"), "\n".join(n["markdown"] for n in notes.values()), out)
        _write(
            out,
            f"data/{course.id}/decks/{deck_id}.json",
            {"deck": public_deck, "slides": slides, "notes": notes},
        )
    public_videos = []
    for video in videos:
        video_id = validate_id(video["id"])
        transcript = _json(
            course, config.GENERATED, "videos", video_id, "transcript.json", default={}
        )
        complete = bool(transcript) and not transcript.get("partial") and course.transcript(video_id) is not None
        complete = complete and not skip.transcripts
        count["transcripts"] += complete
        public_videos.append(
            {
                **_pick(video, "id title duration date"),
                "transcriptStatus": "done" if complete else "pending",
            }
        )
        _write(
            out,
            f"data/{course.id}/transcripts/{video_id}.json",
            {
                "segments": [
                    _pick(s, "start end text") for s in transcript.get("segments", [])
                ]
                if complete
                else [],
                "partial": False,
            },
        )
    _write(
        out, f"data/{course.id}/alignment.json", {"videos": {}, "segments": segments}
    )
    visible = {d["id"] for d in course.visible_decks()}
    everything = deck_ids == {d["id"] for d in manifest["decks"]} and not manifest.get("retired")
    exams = _export_exams(course, out, Allowed(deck_ids, everything and not trash.reserved(course, "deck")), visible,
                          {d["id"]: d["slideCount"] for d in public_decks}, skip)  # fmt: skip
    _write(
        out,
        f"data/{course.id}/course.json",
        {"info": public_info, "decks": public_decks, "videos": public_videos},
    )
    return {
        **_pick(public_info, "id title subtitle updatedAt"),
        "deckCount": len(decks),
        "videoCount": len(videos),
    }, {**count, "unconverted": unread, "exams": exams, "videos": [_pick(v, "id title") for v in videos]}


def contents(course: Course) -> dict:
    """What an export would publish right now, without writing anything."""
    return _export_course(course, None, None, NOTHING)[1]


def export_courses(
    out: Path, courses: list[str] | None = None, decks: list[str] | None = None, skip: Skip = NOTHING
) -> int:
    """Export to a fresh data/files namespace so old or hidden content cannot survive a rebuild."""
    out = out.absolute()
    source = config.COURSES_DIR.resolve()
    destination = out.resolve()
    if destination.is_relative_to(source) or source.is_relative_to(destination):
        raise ValueError("匯出目錄不能與課程來源重疊")
    if (
        (out / "data").exists()
        or (out / "files").exists()
        or (out / "data").is_symlink()
        or (out / "files").is_symlink()
    ):
        raise ValueError(
            "輸出目錄已有 data 或 files，請指定新的輸出目錄或重新執行 pnpm build"
        )
    for deck in decks or []:
        validate_id(deck)
    selected = (
        [Course(c) for c in dict.fromkeys(courses)] if courses else list_courses()
    )
    summaries = [_export_course(course, out, decks, skip)[0] for course in selected]
    _write(out, "data/courses.json", summaries)
    return len(summaries)
