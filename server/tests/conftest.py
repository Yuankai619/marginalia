import pytest

from marginalia import config, transcribe
from marginalia.store import Course


@pytest.fixture(autouse=True)
def no_model_download(monkeypatch):
    monkeypatch.setattr(transcribe, "fetch_model", lambda *_: None)


@pytest.fixture
def course(monkeypatch, tmp_path):
    monkeypatch.setattr(config, "COURSES_DIR", tmp_path)
    course = Course("fixture")
    course.materials.mkdir(parents=True)
    return course
