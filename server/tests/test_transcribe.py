import huggingface_hub
import pytest
from faster_whisper import utils

from marginalia import cancel, transcribe
from marginalia.transcribe import fetch_model  # before conftest.py replaces it


@pytest.fixture
def hub(monkeypatch, tmp_path):
    """A model of which only the small files are here, as after a download that was cut short."""
    monkeypatch.setattr(transcribe.config, "WHISPER_REVISION", None)
    monkeypatch.setattr(utils, "download_model", lambda *_, **__: str(tmp_path))
    return tmp_path


def test_a_download_says_how_far_it_is(hub, monkeypatch):
    seen, shown = transcribe.threading.Event(), []

    def download(repo, *, tqdm_class, allow_patterns):
        assert repo == "Systran/faster-whisper-tiny" and "model.bin" in allow_patterns
        received, files = tqdm_class(total=0, unit="B"), tqdm_class(total=5)
        received.total = 78_000_000
        received.update(20_000_000)
        files.update(3)
        assert seen.wait(10)
        (hub / "model.bin").touch()

    def report(message):
        shown.append(message)
        if "20／78 MB" in message:
            seen.set()

    monkeypatch.setattr(huggingface_hub, "snapshot_download", download)
    fetch_model("tiny", report)
    assert "第一次使用，下載語音模型，20／78 MB" in shown
    shown.clear()
    fetch_model("tiny", report)
    assert not shown


def test_a_download_that_fails_or_is_cancelled_ends_the_job(hub, monkeypatch):
    def fail(*_, **__):
        raise OSError("no network")

    monkeypatch.setattr(huggingface_hub, "snapshot_download", fail)
    with pytest.raises(OSError, match="no network"):
        fetch_model("tiny", lambda _: None)

    class Cancelled(Exception):
        pass

    def stop():
        raise Cancelled

    never = transcribe.threading.Event()
    monkeypatch.setattr(huggingface_hub, "snapshot_download", lambda *_, **__: never.wait(10))
    monkeypatch.setattr(cancel, "checkpoint", stop)
    with pytest.raises(Cancelled):
        fetch_model("tiny", lambda _: None)
    never.set()
