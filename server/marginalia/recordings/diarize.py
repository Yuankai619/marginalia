"""Windowed speech segmentation and session-local speaker grouping."""

from __future__ import annotations

from dataclasses import dataclass
from itertools import pairwise

import numpy as np

from .. import config, gpu
from . import models
from .models import RATE, encode, session, unit


@dataclass
class Turn:
    start: float
    end: float
    vector: np.ndarray | None = None
    uncertain: str | None = None
    speaker: str | None = None


def windows(
    pcm: np.ndarray, progress, limit=4, on_wait=lambda: None
) -> list[Turn]:
    turns = []

    def receive(item):
        turns.extend(item[1])
        progress(item[0])

    if config.GPU:
        gpu.run(
            _scan_on,
            np.asarray(pcm),
            limit,
            on_start=lambda _: turns.clear(),
            on_item=receive,
            on_wait=on_wait,
        )
    else:
        for item in _scan(pcm, limit):
            receive(item)
    return turns


def _scan_on(device, pcm, limit):
    models.use(device)
    yield from _scan(pcm, limit)


def _scan(pcm: np.ndarray, limit):
    """Yield the finished fraction and the turns of each window."""
    # Each ten-second window has its own label permutation. Keep the central
    # eight seconds but allow context on both sides for a clean embedding.
    model = session("segment")
    for pos in range(0, len(pcm), 8 * RATE):
        base = pos - RATE
        start, end = max(0, base), min(len(pcm), base + 10 * RATE)
        turns = []
        x = np.zeros(10 * RATE, dtype=np.float32)
        x[start - base : end - base] = pcm[start:end] / 32768
        logits = model.run(None, {"input_values": x[None, None]})[0][0]
        # Powerset classes: silence, three single speakers, three overlapping pairs.
        labels = np.minimum(logits.argmax(axis=1), 4)
        # Close tiny dropouts within a turn, never across a different speaker.
        cuts = np.r_[0, np.flatnonzero(np.diff(labels)) + 1, len(labels)]
        for a, b in pairwise(cuts[1:-1]):
            if b - a <= 12 and labels[a] == 0 and labels[a - 1] == labels[b]:
                labels[a:b] = labels[b]
        cuts = np.r_[0, np.flatnonzero(np.diff(labels)) + 1, len(labels)]
        for a, b in pairwise(cuts):
            if not labels[a]:
                continue
            # 991-sample receptive field with a 270-sample stride.
            left = max(start - base, 360 + a * 270)
            right = min(end - base, 360 + b * 270)
            first, last = max(RATE, left), min(9 * RATE, right)
            if first >= last:
                continue
            # Bound the damage if a fast hand-off is missed by segmentation.
            count = int(np.ceil((right - left) / (limit * RATE)))
            edges = np.linspace(left, right, count + 1, dtype=int)
            for lo, hi in pairwise(edges):
                if hi <= first or lo >= last:
                    continue
                turn = Turn(
                    float(base + max(first, lo)) / RATE,
                    float(base + min(last, hi)) / RATE,
                )
                if labels[a] == 4:
                    turn.uncertain = "overlap"
                elif hi - lo < 1.1 * RATE:
                    turn.uncertain = "short"
                else:
                    turn.vector = encode(x[lo:hi])
                turns.append(turn)
        yield min(1.0, (pos + 8 * RATE) / len(pcm)), turns


def cluster(turns: list[Turn]) -> None:
    """Seed with long turns, then compare every turn to the final centroids."""
    clean = [t for t in turns if t.vector is not None]
    sums = []
    centers = []
    for turn in sorted(clean, key=lambda t: t.start - t.end):
        scores = np.asarray(centers) @ turn.vector if centers else []
        if not len(scores) or max(scores) < 0.40:
            if len(centers) < 64:
                sums.append(turn.vector.copy())
                centers.append(turn.vector)
        elif max(scores) >= 0.56:
            i = int(np.argmax(scores))
            sums[i] += turn.vector
            centers[i] = unit(sums[i])

    labels = {}
    for turn in clean:
        scores = np.asarray(centers) @ turn.vector
        order = np.argsort(-scores)
        best = order[0]
        if scores[best] < 0.52 or (
            len(order) > 1 and scores[best] - scores[order[1]] < 0.12
        ):
            turn.uncertain = "ambiguous"
        else:
            turn.speaker = labels.setdefault(best, f"s{len(labels) + 1}")
