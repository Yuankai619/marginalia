"""Only explicit enrollment writes biometric data. Never return the stored vectors."""

from __future__ import annotations

from threading import RLock
from uuid import uuid4

import numpy as np
from fastapi import HTTPException

from ..store import read_json
from . import store
from .models import ENCODER, unit

lock = RLock()
MIN_MATCH = 0.80
MARGIN = 0.12


def read() -> dict:
    path = store.private("voiceprints.json")
    if not path.exists():
        return {}
    data = read_json(path)
    if not data or data.get("model") != ENCODER:
        raise HTTPException(409, "聲紋庫版本不相容")
    return data["entries"]


def write(entries: dict) -> None:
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


def enroll(name: str, vector: np.ndarray) -> str:
    with lock:
        entries = read()
        pid = uuid4().hex
        entries[pid] = {
            "id": pid,
            "name": name,
            "createdAt": store.now(),
            "vectors": [unit(vector).tolist()],
        }
        write(entries)
        return pid


def update(pid: str, *, name: str | None = None, source: str | None = None) -> dict:
    with lock:
        entries = read()
        entry = find(entries, pid)
        if name:
            entry["name"] = name
        if source:
            if source == pid:
                raise HTTPException(422, "不能合併同一筆聲紋")
            entry["vectors"].extend(find(entries, source)["vectors"])
            del entries[source]
        write(entries)
        return public(entry)


def delete(pid: str) -> None:
    with lock:
        entries = read()
        find(entries, pid)
        del entries[pid]
        write(entries)


def recognize(speakers: list[dict], vectors: dict[str, np.ndarray]) -> None:
    entries = read()
    if not entries:
        return
    candidates = {}
    for speaker in speakers:
        speaker["match"] = "uncertain"
        vector = vectors.get(speaker["id"])
        if vector is None:
            continue
        scores = sorted(
            (float(vector @ unit(np.mean(entry["vectors"], axis=0))), pid)
            for pid, entry in entries.items()
        )
        best, pid = scores[-1]
        if best < 0.40:
            speaker["match"] = "unknown"
        elif best >= MIN_MATCH and (len(scores) == 1 or best - scores[-2][0] >= MARGIN):
            candidates.setdefault(pid, []).append(speaker)
    for pid, matches in candidates.items():
        if len(matches) == 1:
            matches[0].update(
                match="automatic", name=entries[pid]["name"], voiceprint=pid
            )
