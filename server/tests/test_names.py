"""Path names from outside, by the rules of Windows on every system."""

from __future__ import annotations

import io
import json
import zipfile
from pathlib import Path, PureWindowsPath

import pytest
from fastapi.testclient import TestClient

from marginalia import config, ingest, names
from marginalia.api import create_app
from marginalia.jobs import JobRunner
from marginalia.llm.claude import _read_target
from marginalia.store import Course, slugify

BAD = [
    "//host.invalid/share/x.pdf", r"\\host.invalid\share\x.pdf", "/etc/x.pdf", "//?/C:/x.pdf", "//./pipe/x.pdf",
    r"\\?\UNC\host.invalid\share\x.pdf", "C:/x.pdf", "C:x.pdf", "a/C:x.pdf", r"C:\x.pdf", r"a\x.pdf", "../x.pdf",
    "a/../../x.pdf", ".. /x.pdf", ".../x.pdf", "a/..", "NUL", "nul.pdf", "a/COM1.pdf", "Lpt9 .pdf", "con/x.pdf",
    "x\0.pdf",
]  # fmt: skip
GOOD = ["x.pdf", "第一週/ch 1.pdf", "./a//b.pdf", "a..b.pdf", "Ch1: Intro.pdf", "console.pdf", "com.pdf", "a/", "第一章...pdf"]


@pytest.fixture
def course(tmp_path, monkeypatch):
    monkeypatch.setattr(config, "COURSES_DIR", tmp_path / "courses")
    course = Course("demo")
    course.materials.mkdir(parents=True)
    course.save_info({"title": "合成課程"})
    return course


@pytest.fixture
def resolved(monkeypatch):
    """Every path the file system is asked about."""
    seen, resolve = [], Path.resolve
    monkeypatch.setattr(Path, "resolve", lambda self, strict=False: (seen.append(str(self)), resolve(self, strict))[1])
    return seen


@pytest.mark.parametrize("name", BAD)
def test_names_that_lead_elsewhere_are_refused_as_text(name):
    with pytest.raises(ValueError):
        names.relative(name)


@pytest.mark.parametrize("name", GOOD)
def test_ordinary_names_stay_below_the_folder_on_windows(name):
    root = PureWindowsPath("D:/courses/demo")
    path = root / names.relative(name)
    assert path.is_relative_to(root)
    names.check_below(root, path)


def test_another_drive_or_host_is_told_from_the_text():
    root = PureWindowsPath("D:/courses")
    for name in ["//host.invalid/share/x", "C:/x", "C:x", "//?/D:/x", "a/../../x"]:
        with pytest.raises(ValueError):
            names.check_below(root, root / name)
    names.check_below(root, PureWindowsPath("d:/courses/x"))
    share = PureWindowsPath("//nas/courses")
    names.check_below(share, share / "demo")


@pytest.mark.parametrize("name", [name for name in BAD if "\0" not in name])
def test_a_zip_from_someone_else_is_refused_before_any_lookup(course, resolved, name):
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as archive:
        archive.writestr("ch1.pdf", b"%PDF")
        entry = zipfile.ZipInfo("x")
        entry.filename = entry.orig_filename = name
        archive.writestr(entry, b"%PDF")
    assert "不安全" in ingest.zip_problem(data)
    # One that is in the folder already, however it got there.
    (course.materials / "week.zip").write_bytes(data.getvalue())
    resolved.clear()
    assert ingest.unpack_zips(course) == []
    assert not [path for path in resolved if "host.invalid" in path or name in path]
    assert {path.name for path in course.materials.rglob("*") if path.is_file()} == {"week.zip"}


@pytest.mark.parametrize("name", BAD)
def test_the_tutor_cannot_look_elsewhere(course, resolved, name):
    root = course.dir
    resolved.clear()
    for tool, data in [
        ("Read", {"file_path": name}), ("Grep", {"path": name, "pattern": "x"}), ("Glob", {"pattern": name}),
        ("Grep", {"pattern": "x", "glob": name}),
    ]:  # fmt: skip
        with pytest.raises(ValueError):
            _read_target(root, tool, data)
    assert not [path for path in resolved if "host.invalid" in path or name in path]


def test_the_tutor_reads_the_course_by_either_path(course):
    file = course.materials / "ch1.txt"
    file.write_text("text", "utf-8")
    for value in [str(file), "materials/ch1.txt"]:
        assert _read_target(course.dir, "Read", {"file_path": value})["file_path"] == str(file)


@pytest.mark.parametrize("folder", BAD)
def test_an_upload_folder_is_refused_before_any_lookup(course, resolved, folder):
    client = TestClient(create_app(JobRunner()))
    files = [("files", ("ch1.pdf", b"%PDF"))]
    assert client.post("/api/courses/demo/upload", files=files, data={"folder": folder}).status_code == 422
    assert not [path for path in resolved if "host.invalid" in path]
    assert not any(course.materials.iterdir())


def test_a_source_or_file_on_another_host_is_never_looked_up(course, resolved):
    if not Path("//host.invalid/share/x").drive:
        pytest.skip("only Windows takes this for another host")
    with pytest.raises(ValueError):
        course.source_path("//host.invalid/share/x.pdf")
    client = TestClient(create_app(JobRunner()))
    assert client.get("/files/demo///host.invalid/share/x.pdf").status_code == 404
    course.gen.mkdir(parents=True)
    (course.gen / "manifest.json").write_text(
        json.dumps({"decks": [{"id": "x", "source": r"\\host.invalid\share\x.pdf"}], "videos": []}), "utf-8"
    )
    with pytest.raises(ValueError):
        course.manifest()
    assert not [path for path in resolved if "host.invalid" in path]


def test_no_new_file_gets_a_name_windows_reserves():
    assert slugify("CON.pdf") == "con-1" and slugify("Nul") == "nul-1" and slugify("console") == "console"
