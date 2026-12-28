"""Only explicit enrollment writes biometric data. Never return the stored vectors."""

from __future__ import annotations

import re
from threading import RLock
from uuid import uuid4

import numpy as np
from fastapi import HTTPException

from ..store import read_json, unlink_output
from . import store
from .models import ENCODER, unit

lock = RLock()
MIN_MATCH = 0.80
CAUTIOUS_MATCH = 0.82
CHANNEL_STABILITY = 0.90
SUGGEST = 0.72
MARGIN = 0.12


def read() -> dict:
    path = store.private("voiceprints.json")
    if not path.exists():
        return {}
    data = read_json(path)
    if not data or data.get("model") != ENCODER:
        raise HTTPException(409, "聲紋庫版本不相容")
    return data["entries"]


def cleanup() -> None:
    # atomic_output normally unlinks these in finally, except on process death.
    # Only the library uses atomic_output directly under the private root.
    with lock:
        for path in store.private().glob(".tmp-*"):
            if re.fullmatch(r"\.tmp-[a-f0-9]{32}", path.name):
                unlink_output(path)
                store.sync_dir(path.parent)


def write(entries: dict) -> None:
    cleanup()
    store.persist(
        store.private("voiceprints.json"), {"model": ENCODER, "entries": entries}
    )


def public(entry: dict) -> dict:
    return {
        "id": entry["id"],
        "name": entry["name"],
        "createdAt": entry["createdAt"],
        "samples": len(entry["vectors"]),
    }


def find(entries: dict, pid: str) -> dict:
    if pid not in entries:
        raise HTTPException(404, "找不到聲紋")
    return entries[pid]


def check_name(entries: dict, name: str, pid: str | None) -> None:
    if any(k != pid and e["name"] == name for k, e in entries.items()):
        raise HTTPException(
            409, "已有同名聲紋。請確認是同一人後加入樣本，或使用不同姓名。"
        )


def enroll(
    name: str,
    vector: np.ndarray,
    *,
    add_to: str | None = None,
    channel: np.ndarray | None = None,
    confirmation: str | None = None,
) -> str:
    with lock:
        entries = read()
        check_name(entries, name, add_to)
        if add_to is not None:
            entry = find(entries, add_to)
            if entry["name"] != name:
                raise HTTPException(409, "聲紋名稱已變更，請再確認")
            pid = add_to
        else:
            pid = uuid4().hex
            entry = entries[pid] = {
                "id": pid,
                "name": name,
                "createdAt": store.now(),
                "vectors": [],
            }
        if confirmation:
            if add_to is None or channel is None:
                raise ValueError("A confirmation requires an entry and both vectors")
            # Legacy samples may lack a channel, so the two offsets can differ.
            entry.setdefault("confirmations", {})[confirmation] = [
                len(entry["vectors"]),
                len(entry.get("channels", [])),
            ]
        entry["vectors"].append(unit(vector).tolist())
        if channel is not None:
            entry.setdefault("channels", []).append(unit(channel).tolist())
        write(entries)
        return pid


def update(pid: str, *, name: str | None = None, source: str | None = None) -> dict:
    with lock:
        entries = read()
        entry = find(entries, pid)
        if name:
            check_name(entries, name, pid)
            entry["name"] = name
        if source:
            if source == pid:
                raise HTTPException(422, "不能合併同一筆聲紋")
            other = find(entries, source)
            for token, (v, c) in other.get("confirmations", {}).items():
                entry.setdefault("confirmations", {})[token] = [
                    v + len(entry["vectors"]),
                    c + len(entry.get("channels", [])),
                ]
            entry["vectors"].extend(other["vectors"])
            entry.setdefault("channels", []).extend(other.get("channels", []))
            del entries[source]
        write(entries)
        return public(entry)


def remove_confirmation(token: str) -> None:
    with lock:
        entries = read()
        for entry in entries.values():
            marks = entry.get("confirmations", {})
            if token not in marks:
                continue
            indices = marks.pop(token)
            for i, key in enumerate(("vectors", "channels")):
                del entry[key][indices[i]]
                if not entry[key]:
                    del entry[key]
                for pair in marks.values():
                    if pair[i] > indices[i]:
                        pair[i] -= 1
            if not marks:
                del entry["confirmations"]
            write(entries)
            return
        # The user may have already deleted the entire voiceprint.


def delete(pid: str) -> None:
    with lock:
        entries = read()
        find(entries, pid)
        del entries[pid]
        write(entries)


def similarity(
    entry: dict,
    vector: np.ndarray,
    channel: np.ndarray | None,
    *,
    channel_penalty: float = 0.0,
) -> float:
    # Permit one simulated channel, never compare two artificially noisy voices.
    center = unit(np.mean(entry["vectors"], axis=0))
    scores = [vector @ center]
    if entry.get("channels"):
        scores.append(
            vector @ unit(np.mean(entry["channels"], axis=0)) - channel_penalty
        )
    if channel is not None:
        scores.append(channel @ center - channel_penalty)
    return float(max(scores))


def required_score(
    entry: dict, vector: np.ndarray, channel: np.ndarray | None
) -> float:
    # On two similarly noisy microphones, even unrelated speakers can score
    # highly. Use a stricter cutoff if neither simulated view changes much.
    if channel is None or len(entry.get("channels", [])) != len(entry["vectors"]):
        return CAUTIOUS_MATCH
    if vector @ channel < CHANNEL_STABILITY:
        return MIN_MATCH
    center = unit(np.mean(entry["vectors"], axis=0))
    variant = unit(np.mean(entry["channels"], axis=0))
    return CAUTIOUS_MATCH if center @ variant >= CHANNEL_STABILITY else MIN_MATCH


def candidate(
    scores: list[tuple[float, str]], suggest: float = SUGGEST
) -> tuple[float, str | None]:
    """Best score and eligible identity from ascending nonempty scores."""
    best, pid = scores[-1]
    if best < suggest or (len(scores) > 1 and best - scores[-2][0] < MARGIN):
        return best, None
    return best, pid


def recognize(
    speakers: list[dict],
    vectors: dict[str, np.ndarray],
    channels: dict[str, np.ndarray] | None = None,
) -> None:
    entries = read()
    if not entries:
        return
    candidates = {}
    for speaker in speakers:
        speaker["match"] = "uncertain"
        vector = vectors.get(speaker["id"])
        if vector is None:
            continue
        channel = (channels or {}).get(speaker["id"])
        scores = sorted(
            (similarity(entry, vector, channel), pid) for pid, entry in entries.items()
        )
        best, pid = candidate(scores)
        if best < 0.40:
            speaker["match"] = "unknown"
        elif pid is not None:
            candidates.setdefault(pid, []).append((speaker, best))
    for pid, matches in candidates.items():
        if len(matches) != 1:
            continue
        speaker, score = matches[0]
        sid = speaker["id"]
        if score >= required_score(
            entries[pid], vectors[sid], (channels or {}).get(sid)
        ):
            speaker.update(match="automatic", name=entries[pid]["name"], voiceprint=pid)
        else:
            speaker["suggestion"] = pid
