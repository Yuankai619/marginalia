"""Split Whisper text on word boundaries without duplicating uncertain speech."""

from __future__ import annotations

import re
from bisect import bisect_right
from collections import Counter

from .diarize import Turn


def _label(turns, ends, start, end, *, require_single=False):
    first = bisect_right(ends, start)
    if start == end and first < len(turns) and turns[first].start <= start:
        return turns[first].speaker, turns[first].uncertain
    support = Counter()
    for i in range(first, len(turns)):
        t = turns[i]
        if t.start >= end:
            break
        if t.uncertain == "overlap":
            return None, "overlap"
        support[(t.speaker, t.uncertain)] += min(end, t.end) - max(start, t.start)
    if require_single and len(support) != 1:
        return None, "ambiguous"
    if support and end > start:
        label, seconds = support.most_common(1)[0]
        if seconds >= 0.55 * (end - start) and seconds >= 0.80 * sum(support.values()):
            return label
    return None, "ambiguous"


def assign(segments: list[dict], turns: list[Turn]) -> list[dict]:
    ends = [t.end for t in turns]
    lines = []
    for segment in segments:
        parts = []
        words = segment.get("words") or [segment]
        # Whisper can start the first word in leading silence. Keep a whole
        # single-speaker utterance together, but never absorb a second turn.
        if (
            "start" in segment
            and _label(
                turns, ends, segment["start"], segment["end"], require_single=True
            )[0]
        ):
            words = [segment]
        for word in words:
            start, end = word["start"], word["end"]
            speaker, reason = _label(turns, ends, start, end)
            if (
                parts
                and (parts[-1]["speaker"], parts[-1]["uncertain"]) == (speaker, reason)
                and start - parts[-1]["end"] < 0.8
            ):
                parts[-1]["text"] += word["text"]
                parts[-1]["end"] = end
            else:
                parts.append(
                    {
                        "start": start,
                        "end": end,
                        "text": word["text"],
                        "speaker": speaker,
                        "uncertain": reason,
                    }
                )
        for part in parts:
            part["text"] = part["text"].strip()
            if not part["text"]:
                continue
            if part["speaker"] and part["end"] - part["start"] < 0.65:
                part.update(speaker=None, uncertain="short")
            lines.append(part)
    return lines


def role(lines: list[dict], sid: str) -> str:
    text = " ".join(s["text"] for s in lines if s["speaker"] == sid).lower()
    if re.search(r"會議|会议|議程|议程|agenda|meeting|next speaker", text):
        return "主持人"
    if re.search(r"老師|老师|請問|请问|i have a question|could you explain", text):
        return "學生"
    if re.search(
        r"同學|同学|下課|下课|課本|课本|textbook|lecture|today we will learn", text
    ):
        return "老師"
    return ""
