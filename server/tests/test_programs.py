"""The programs the server starts: which file runs, and where."""

from __future__ import annotations

import os
import subprocess
import sys

import pytest

from marginalia import programs, slides
from marginalia.errors import JobError


def plant(folder, name, text="exit 3"):
    folder.mkdir(exist_ok=True)
    program = folder / (f"{name}.bat" if os.name == "nt" else name)
    program.write_text(f"@echo off\n{text}\n" if os.name == "nt" else f"#!/bin/sh\n{text}\n")
    program.chmod(0o755)
    return program


def test_a_program_beside_the_materials_never_runs(tmp_path, monkeypatch):
    """With `.` on the PATH, and always on Windows, a bare name also finds what is in the working directory."""
    materials = tmp_path / "materials"
    for name in ("pdfinfo", "soffice", "libreoffice"):
        plant(materials, name)
    monkeypatch.chdir(materials)
    monkeypatch.setenv("PATH", os.pathsep.join([".", "", "materials"]))
    assert programs.find("pdfinfo") is None
    with pytest.raises(JobError, match="Poppler"):
        slides._pdf_pages(materials / "a.pdf")
    with pytest.raises(JobError, match="LibreOffice"):
        slides._to_pdf(materials / "a.pptx", tmp_path)


def test_programs_are_found_by_full_path_and_run_elsewhere(tmp_path, monkeypatch):
    real = plant(tmp_path / "bin", "pdfinfo", "echo Pages: 7" + ("" if os.name == "nt" else '; pwd > "$1"'))
    monkeypatch.setenv("PATH", os.pathsep.join([".", str(tmp_path / "bin"), *(["/bin"] if os.name != "nt" else [])]))
    monkeypatch.chdir(tmp_path)
    assert os.path.normcase(programs.find("missing", "pdfinfo")) == os.path.normcase(real)
    assert slides._pdf_pages(tmp_path / "where") == 7
    if os.name != "nt":
        assert (tmp_path / "where").read_text().strip() == str(programs.CWD)


def test_relative_course_folders_are_fixed_at_the_start(tmp_path):
    (tmp_path / "courses").mkdir()
    code = "import os; from marginalia import config; os.chdir('/'); print(config.COURSES_DIR.is_absolute())"
    env = {**os.environ, "MARGINALIA_COURSES": "courses"}
    result = subprocess.run([sys.executable, "-c", code], cwd=tmp_path, env=env, capture_output=True, text=True, check=False)
    assert result.stdout.strip() == "True", result.stderr
