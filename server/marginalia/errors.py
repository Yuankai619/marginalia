"""Errors whose message is written for the user (zh-TW) and safe to show; everything else shows a generic one."""


class JobError(RuntimeError):
    """A job failure whose message is safe to show the user."""
