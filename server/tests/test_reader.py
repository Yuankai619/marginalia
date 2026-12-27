from __future__ import annotations

import pytest

from marginalia import reader


def test_prebuilt_reader_is_moved_to_the_requested_address(tmp_path, monkeypatch):
    dist, out = tmp_path / "dist", tmp_path / "out"
    (dist / "assets").mkdir(parents=True)
    (dist / "index.html").write_text(f'<script src="{reader.BASE}assets/a.js"></script>')
    (dist / "assets" / "a.js").write_text(f'const base="{reader.BASE}"')
    (dist / "assets" / "font.woff2").write_bytes(b"\xff\x00" + reader.BASE.encode())
    (out / "old").mkdir(parents=True)
    monkeypatch.setenv("MARGINALIA_STATIC_DIST", str(dist))
    assert reader.install(out, "/my-course/")
    assert (out / "index.html").read_text() == '<script src="/my-course/assets/a.js"></script>'
    assert (out / "assets" / "a.js").read_text() == 'const base="/my-course/"'
    assert (out / "assets" / "font.woff2").read_bytes() == (dist / "assets" / "font.woff2").read_bytes()
    assert not (out / "old").exists()


@pytest.mark.parametrize("value", [None, ""])
def test_without_a_prebuilt_reader_the_caller_builds_one(tmp_path, monkeypatch, value):
    monkeypatch.delenv("MARGINALIA_STATIC_DIST", raising=False)
    if value is not None:
        monkeypatch.setenv("MARGINALIA_STATIC_DIST", value)
    assert not reader.install(tmp_path / "out", "/")
    assert not (tmp_path / "out").exists()
