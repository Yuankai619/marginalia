import pytest

from marginalia import config, speech_model
from marginalia.store import Course


@pytest.fixture(autouse=True)
def no_model_download(monkeypatch):
    monkeypatch.setattr(speech_model, "fetch", lambda name, _: name)


@pytest.fixture
def course(monkeypatch, tmp_path):
    monkeypatch.setattr(config, "COURSES_DIR", tmp_path)
    course = Course("fixture")
    course.materials.mkdir(parents=True)
    return course
