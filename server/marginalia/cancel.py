"""Let work deep inside a job notice that the job was cancelled, without passing the job through every call.

The job runner installs a check for its own context (asyncio.to_thread copies it into the worker thread); outside a
job, for example in the CLI, checkpoint() does nothing.
"""

from __future__ import annotations

from collections.abc import Callable
from contextvars import ContextVar

_check: ContextVar[Callable[[], None] | None] = ContextVar("marginalia_cancel_check", default=None)


def install(check: Callable[[], None]) -> None:
    """Use `check`, which raises when the work must stop, for the rest of this context."""
    _check.set(check)


def checkpoint() -> None:
    if check := _check.get():
        check()
