"""Download the speech model the first time it is needed.

The default one has 1.6 GB, which takes minutes. Left to faster-whisper, nothing would tell the download from a program
that hangs. It runs in a child process because the Hub library cannot be told to stop: a cancelled job ends the child,
and only then counts as cancelled.
"""

from __future__ import annotations

import contextlib
import errno
import multiprocessing
import os
import threading
from collections.abc import Callable, Iterator
from contextlib import closing
from pathlib import Path

from . import config, gpu
from .errors import JobError

PROBLEMS = {
    "space": "磁碟空間不足，無法下載語音模型。請清出空間後重試",
    "connection": "無法連線下載語音模型。請檢查網路後重試",
}
NO_SPACE = ("no space left", "not enough space", "disk quota")
NO_CONNECTION = ("connection", "dns error", "timed out", "error sending request")


def fetch(name: str, report: Callable[[str], None]) -> str:
    """The folder of the model, downloaded when it is not here yet. A pinned revision keeps its name: it is only ever
    loaded from the cache."""
    from faster_whisper import utils
    from huggingface_hub.errors import LocalEntryNotFoundError

    if config.WHISPER_REVISION or os.path.isdir(name):
        return name
    with contextlib.suppress(LocalEntryNotFoundError):
        folder = utils.download_model(name, local_files_only=True)
        if _complete(folder):
            return folder

    repo = utils._MODELS.get(name, name)
    _remove_partial(repo)
    try:
        with closing(gpu.in_child(_download, "cpu", (repo,))) as items:
            for kind, *values in items:
                if kind == "folder":
                    return values[0]
                if kind == "problem":
                    raise JobError(PROBLEMS[values[0]])
                done, total, again = values
                action = "連線中斷，重新下載語音模型" if again else "第一次使用，下載語音模型"
                report(f"{action}，{min(done, total)}／{total} MB" if total else action)
        raise RuntimeError("The download ended without a model")
    except BaseException:
        _remove_partial(repo)
        raise


def _complete(folder: str) -> bool:
    # A download that was cut short leaves only the small files.
    return os.path.exists(os.path.join(folder, "model.bin"))


def _remove_partial(repo: str) -> None:
    """The Hub library never reuses the part of a file it has when its process is ended, nor removes it. It holds a
    lock while it downloads, so what another process is still downloading stays."""
    from filelock import FileLock
    from huggingface_hub import constants
    from huggingface_hub.file_download import repo_folder_name

    cache, folder = Path(constants.HF_HUB_CACHE), repo_folder_name(repo_id=repo, repo_type="model")
    for part in (cache / folder / "blobs").glob("*.incomplete"):
        lock = cache / ".locks" / folder / f"{part.name.split('.')[0]}.lock"
        with contextlib.suppress(OSError, NotImplementedError), FileLock(lock, timeout=0):
            part.unlink()


def _download(_device: str, repo: str) -> Iterator[tuple]:
    """Runs in the child. Yields ("size", MB so far, MB in all, started over) each second, then the folder or what went wrong."""
    from faster_whisper.utils import disabled_tqdm
    from huggingface_hub import snapshot_download

    bars, ended, again = [], [], False

    class Bar(disabled_tqdm):
        """Counts silently. One bar is for bytes received, one for bytes on disk, which come in much later."""

        def __init__(self, *args, **options):
            super().__init__(*args, **options)
            if options.get("unit") == "B":
                bars.append(self)

        def update(self, n=1):
            nonlocal again
            again = again or (n or 0) < 0  # the server does not continue where the connection broke
            self.n += n or 0

    def download() -> None:
        try:
            # The same files as faster_whisper.utils.download_model, which has no way to follow it.
            folder = snapshot_download(repo, tqdm_class=Bar, allow_patterns=[
                "config.json", "preprocessor_config.json", "model.bin", "tokenizer.json", "vocabulary.*"])  # fmt: skip
            # Without a connection it settles for whatever an earlier download left.
            ended.append(("folder", folder) if _complete(folder) else ("problem", "connection"))
        except BaseException as exc:  # noqa: BLE001 - raised below
            ended.append(("problem", kind) if (kind := _problem(exc)) else exc)

    worker = threading.Thread(target=download, daemon=True)
    worker.start()
    while worker.is_alive():
        if not multiprocessing.parent_process().is_alive():
            os._exit(1)  # a normal exit would wait for the download
        done, total = (max((getattr(bar, name) or 0 for bar in bars), default=0) for name in ("n", "total"))
        yield "size", round(done / 1e6), round(total / 1e6), again
        worker.join(1)
    if isinstance(ended[0], BaseException):
        raise ended[0]
    yield ended[0]


def _problem(exc: BaseException | None) -> str | None:
    """The reason someone can do something about, if it is one of those."""
    from huggingface_hub.errors import HfHubHTTPError, LocalEntryNotFoundError

    kind = None
    while exc:
        text = str(exc).lower()
        if getattr(exc, "errno", None) in (errno.ENOSPC, errno.EDQUOT) or any(part in text for part in NO_SPACE):
            return "space"
        if isinstance(exc, HfHubHTTPError):
            unreachable = exc.response is not None and (exc.response.status_code == 429 or exc.response.status_code >= 500)
        else:
            unreachable = (
                isinstance(exc, (ConnectionError, TimeoutError, LocalEntryNotFoundError))
                or type(exc).__module__.startswith("httpx")
                or any(part in text for part in NO_CONNECTION)
            )
        kind = "connection" if unreachable else kind
        exc = exc.__cause__ or exc.__context__
    return kind
