"""The `export` job: one course as a complete read-only website in a ZIP, without needing the command line.

Same output as `pnpm build` for one course, but built in a private folder so it never touches apps/web/dist.
"""

from __future__ import annotations

import os
import re
import shutil
import subprocess
import tempfile
import zipfile
from collections.abc import Callable
from pathlib import Path

from . import config, export
from .errors import JobError
from .store import Course, atomic_output

Progress = Callable[[float, str], None]
BASE = re.compile(r"/(?:[A-Za-z0-9._~-]+/)*")


def zip_path(course: Course) -> Path:
    return course.path(config.GENERATED, "export", "site.zip")


def _build_reader(out: Path, base: str, progress: Progress) -> None:
    web = config.ROOT / "apps" / "web"
    vite = web / "node_modules" / "vite" / "bin" / "vite.js"
    node = shutil.which("node")
    if not node or not vite.is_file():
        raise JobError("這台電腦缺少產生網站要用的元件（Node.js 或前端套件），請重新安裝 Marginalia 後再試")
    env = {**os.environ, "VITE_MARGINALIA_MODE": "static", "VITE_BASE_PATH": base}
    with tempfile.TemporaryFile() as log:
        build = subprocess.Popen(
            [node, str(vite), "build", "--outDir", str(out), "--emptyOutDir", "--logLevel", "error"],
            cwd=web, env=env, stdout=log, stderr=log,
        )  # fmt: skip
        try:
            while build.poll() is None:
                progress(0.1, "製作網站")  # raises when the job was cancelled
                try:
                    build.wait(0.5)
                except subprocess.TimeoutExpired:
                    pass
        finally:
            if build.poll() is None:
                build.kill()
                build.wait()
        if build.returncode:
            log.seek(0)
            raise RuntimeError(f"vite build failed: {log.read()[-2000:].decode(errors='replace')}")


def build_site(course: Course, base: str = "/", progress: Progress = lambda f, m: None) -> Path:
    if not BASE.fullmatch(base):
        raise JobError("網址路徑要以 / 開頭和結尾，例如 /my-course/")
    # Outside the courses folder: export refuses to write into its own source.
    with tempfile.TemporaryDirectory(prefix="marginalia-export-") as tmp:
        site = Path(tmp) / "site"
        _build_reader(site, base, progress)
        shutil.copyfile(site / "index.html", site / "404.html")
        progress(0.6, "整理筆記和投影片")
        export.export_courses(site, [course.id])
        files = sorted(p for p in site.rglob("*") if p.is_file())
        target = zip_path(course)
        with atomic_output(target, root=course.gen) as output, zipfile.ZipFile(output, "w", zipfile.ZIP_DEFLATED) as archive:
            for n, path in enumerate(files, 1):
                if n % 20 == 0:
                    progress(0.7 + 0.3 * n / len(files), "壓縮檔案")
                archive.write(path, path.relative_to(site))
    return target
