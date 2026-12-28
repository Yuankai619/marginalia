"""Run model work on a shared GPU without letting it take the server down.

run() is only used when config.GPU is set (MARGINALIA_GPU=1); in_child() also downloads the speech model. Each run
gets its own child process: the model is loaded when the work starts, and the driver takes back every byte of its
memory when the process ends, however it ends. A lock file keeps it to one GPU run at a time, including runs started
from the CLI. When the card has no room the work waits and retries, and after that, or when CUDA is unusable, it runs
on the CPU. A cancelled job stops within about a second, whether it is waiting, loading or decoding.
"""

from __future__ import annotations

import logging
import multiprocessing
import os
import tempfile
import time
from collections.abc import Callable, Iterator
from contextlib import closing, contextmanager
from pathlib import Path
from typing import Any

from . import cancel

log = logging.getLogger("uvicorn.error")

RETRIES = 4  # attempts on the GPU before giving up on it
RETRY_SECONDS = 30.0
POLL_SECONDS = 0.5  # how often waiting work looks for a cancelled job
MEMORY_ERRORS = ("out of memory", "cublas_status_alloc_failed", "memory allocation", "failed to allocate memory")


class WorkFailed(RuntimeError):
    """The child process ended without finishing."""

    @property
    def out_of_memory(self) -> bool:
        return any(text in str(self).lower() for text in MEMORY_ERRORS)


@contextmanager
def _exclusive(on_wait: Callable[[], None]) -> Iterator[None]:
    import fcntl  # here because Windows, where the desktop app imports this module, does not have it

    path = Path(os.environ.get("MARGINALIA_GPU_LOCK") or Path(tempfile.gettempdir()) / f"marginalia-gpu-{os.getuid()}.lock")
    fd = os.open(path, os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW | os.O_CLOEXEC, 0o600)
    waiting = False
    try:
        while True:
            cancel.checkpoint()
            try:
                fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
                break
            except BlockingIOError:
                if not waiting:
                    on_wait()
                    waiting = True
                time.sleep(POLL_SECONDS)
        yield
    finally:
        os.close(fd)


def _child(pipe, work: Callable[..., Iterator[Any]], device: str, args: tuple) -> None:
    try:
        for item in work(device, *args):
            pipe.send(("item", item))
        pipe.send(("done", None))
    except BaseException as exc:  # noqa: BLE001 - reported to the parent, which decides what to do
        pipe.send(("error", f"{type(exc).__name__}: {exc}"))
    finally:
        pipe.close()


def in_child(work: Callable[..., Iterator[Any]], device: str, args: tuple) -> Iterator[Any]:
    """What `work(device, *args)` yields, from a process of its own that has ended once this generator is closed."""
    cancel.checkpoint()
    context = multiprocessing.get_context("spawn")
    receiver, sender = context.Pipe(duplex=False)
    process = context.Process(target=_child, args=(sender, work, device, args), daemon=True)
    process.start()
    sender.close()
    finished = False
    try:
        while True:
            cancel.checkpoint()
            if not receiver.poll(POLL_SECONDS):  # also true once the child is gone; recv() then raises EOFError
                continue
            try:
                kind, value = receiver.recv()
            except EOFError:
                process.join(timeout=10)
                raise WorkFailed(f"worker exited with code {process.exitcode}") from None
            finished = kind != "item"
            if kind == "done":
                return
            if kind == "error":
                raise WorkFailed(value)
            yield value
    finally:  # also reached when the consumer cancels
        receiver.close()
        if finished:
            process.join(timeout=10)
        if process.is_alive():
            process.kill()
        process.join()
        process.close()


def run(
    work: Callable[..., Iterator[Any]], *args: Any, on_item: Callable[[Any], None], on_start: Callable[[str], None],
    on_wait: Callable[[], None] = lambda: None,
) -> str:  # fmt: skip
    """Feed `on_item` everything `work(device, *args)` yields; returns the device that finished the work.

    `work` must be a module-level generator function. `on_start(device)` runs before each attempt and must drop
    whatever an earlier attempt produced. An exception raised by a callback stops the child and propagates.
    """
    for attempt in range(1, RETRIES + 1):
        try:
            with _exclusive(on_wait):
                on_start("cuda")
                with closing(in_child(work, "cuda", args)) as items:
                    for item in items:
                        on_item(item)
            return "cuda"
        except WorkFailed as exc:
            log.warning("GPU attempt %d of %d failed: %s", attempt, RETRIES, exc)
            if not exc.out_of_memory:
                break
        if attempt < RETRIES:
            on_wait()
            until = time.monotonic() + RETRY_SECONDS
            while time.monotonic() < until:
                cancel.checkpoint()
                time.sleep(min(POLL_SECONDS, RETRY_SECONDS))
    log.warning("Falling back to the CPU")
    on_start("cpu")
    with closing(in_child(work, "cpu", args)) as items:
        for item in items:
            on_item(item)
    return "cpu"
