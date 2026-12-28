"""Packs the desktop app for the system it runs on (docs/desktop.md, Releases):

    uv run --no-project --python 3.12 apps/desktop/release/package.py --out dist

Needs `cargo build --release -p marginalia-desktop -p marginalia-update` and
`node apps/desktop/scripts/build-reader.mjs` first. Writes
`marginalia-desktop-<system>-<arch>.tar.gz`, one folder that runs on its own: the two programs, a Python with the
backend's locked dependencies, and the reader an export starts from. Updates use this same file.
"""

from __future__ import annotations

import argparse
import json
import os
import platform
import shutil
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
PYTHON = "3.12.15"
MACOS, WINDOWS = sys.platform == "darwin", sys.platform == "win32"
EXE = ".exe" if WINDOWS else ""
# Never used from the bundle, or not ours to pass on: people use the Claude Code and FFmpeg they installed.
LEFT_OUT = ["claude_agent_sdk/_bundled/*", "imageio_ffmpeg/binaries/ffmpeg*", "bin", "Scripts"]

SMOKE_TEST = """
import av, claude_agent_sdk, ctranslate2, faster_whisper, onnxruntime, marginalia.api, marginalia.desktop
from marginalia.media import ffmpeg_exe
try:
    raise SystemExit(f"there should be no ffmpeg, but found {ffmpeg_exe()}")
except RuntimeError:
    print("the backend loads")
"""


def run(*command: str | Path, **options) -> subprocess.CompletedProcess:
    print("+", *command, flush=True)
    return subprocess.run([str(part) for part in command], check=True, **options)


def target() -> str:
    """The updater's name for this system (crates/marginalia-update, `target`)."""
    system = "macos" if MACOS else "windows" if WINDOWS else "linux"
    arch = {"amd64": "x86_64", "arm64": "aarch64"}.get(platform.machine().lower(), platform.machine().lower())
    return f"{system}-{arch}"


def pack_backend(backend: Path) -> None:
    with tempfile.TemporaryDirectory() as temp:
        store = Path(temp) / "python"
        run("uv", "python", "install", PYTHON, "--install-dir", store, "--no-bin", "--no-registry")
        # uv adds links to the real folder (cpython-3.12-… beside cpython-3.12.15-…).
        python = next(path for path in store.iterdir() if path.name.startswith("cpython-") and not path.is_symlink()
                      and not path.is_junction())
        shutil.copytree(python, backend / "python", symlinks=True)
        requirements = Path(temp) / "requirements.txt"
        run("uv", "export", "--directory", ROOT / "server", "--frozen", "--no-dev", "--no-emit-project",
            "--output-file", requirements, stdout=subprocess.DEVNULL)
        interpreter = backend / "python" / ("python.exe" if WINDOWS else "bin/python3")
        packages = backend / "packages"
        run("uv", "pip", "install", "--python", interpreter, "--target", packages, "--require-hashes",
            "--only-binary", ":all:", "--link-mode", "copy", "--requirement", requirements)
    shutil.copytree(ROOT / "server/marginalia", packages / "marginalia", ignore=shutil.ignore_patterns("__pycache__"))
    for pattern in LEFT_OUT:
        for path in packages.glob(pattern):
            shutil.rmtree(path) if path.is_dir() else path.unlink()
    library = backend / "python" / ("Lib" if WINDOWS else "lib/python3.12")
    for name in ("test", "idlelib", "tkinter", "turtledemo", "ensurepip", "EXTERNALLY-MANAGED"):
        path = library / name
        shutil.rmtree(path, ignore_errors=True) if path.is_dir() else path.unlink(missing_ok=True)
    # The app forbids writing bytecode into the installed folder, so it has to be there already. Unchecked: unpacking
    # may change the files' times.
    if WINDOWS:
        # pywin32 is found through its .pth file, which Python only reads in a site folder: PYTHONPATH is not enough.
        (library / "site-packages/marginalia.pth").write_text(
            'import site, sys; site.addsitedir(sys.prefix + "/../packages")\n', "utf-8")
    run(interpreter, "-I", "-m", "compileall", "-q", "-j", "0", "--invalidation-mode", "unchecked-hash",
        library, packages, stdout=subprocess.DEVNULL)
    # On a computer with nothing installed the backend still has to start.
    environment = {**os.environ, "PYTHONPATH": str(packages), "PYTHONDONTWRITEBYTECODE": "1", "PATH": ""}
    run(interpreter, "-P", "-s", "-c", SMOKE_TEST, env=environment, cwd=backend)
    # The way the app starts it (crates/marginalia-backend); it ends as its stdin does.
    with tempfile.TemporaryDirectory() as courses:
        started = run(interpreter, "-P", "-s", "-u", "-m", "marginalia", "desktop", cwd=backend, timeout=120,
                      env={**environment, "MARGINALIA_COURSES": courses}, input=json.dumps({"token": "t" * 32}) + "\n",
                      stdout=subprocess.PIPE, text=True).stdout
    if '"port"' not in started:
        raise SystemExit(f"the backend did not start: {started}")
    print("the backend starts")


def notices() -> str:
    """The licences of the Rust crates; the Python packages keep theirs in `*.dist-info`."""
    metadata = json.loads(run("cargo", "metadata", "--format-version", "1", "--locked", cwd=ROOT,
                              capture_output=True).stdout)
    parts = [(HERE / "notices.txt").read_text("utf-8")]
    texts: dict[str, list[str]] = {}
    for package in sorted(metadata["packages"], key=lambda package: package["name"]):
        # Ours have no source, and neither do the repaired copies in vendor/.
        if not package["source"] and ROOT / "vendor" not in Path(package["manifest_path"]).parents:
            continue
        name = f"{package['name']} {package['version']} ({package['license'] or 'see its licence file'})"
        folder = Path(package["manifest_path"]).parent
        files = [path for path in sorted(folder.iterdir())
                 if path.is_file() and path.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE"))]
        text = "\n\n".join(path.read_text("utf-8", "replace").strip() for path in files)
        texts.setdefault(text or "Licence text not included in the crate; see its repository.", []).append(name)
    for text, names in texts.items():
        parts.append("\n".join(names) + "\n\n" + text)
    return ("\n\n" + "=" * 80 + "\n\n").join(parts) + "\n"


def sign_macos(app: Path) -> None:
    identity = os.environ.get("MACOS_SIGN_IDENTITY")
    options = ["--force", "--sign", identity or "-"]
    if identity:
        options += ["--options", "runtime", "--timestamp", "--entitlements", HERE / "entitlements.plist"]
    # Inside out: every program and library first, then the bundle around them.
    magic = {b"\xcf\xfa\xed\xfe", b"\xca\xfe\xba\xbe"}
    code = []
    for path in sorted(app.rglob("*")):
        if path.is_file() and not path.is_symlink():
            with path.open("rb") as file:
                if file.read(4) in magic:
                    code.append(path)
    for start in range(0, len(code), 100):
        run("codesign", *options, *code[start : start + 100], stdout=subprocess.DEVNULL)
    run("codesign", *options, app)
    run("codesign", "--verify", "--strict", "--deep", app)


def add_windows_runtime(folder: Path) -> None:
    """The Microsoft C++ runtime, which a new Windows does not have; the system's own is what was tested here."""
    system = Path(os.environ["SystemRoot"]) / "System32"
    for name in ("vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll", "msvcp140_1.dll"):
        for place in (folder, folder / "backend/python"):
            shutil.copyfile(system / name, place / name)


def sign_windows(folder: Path) -> None:
    certificate = os.environ.get("WINDOWS_CERTIFICATE_FILE")
    if not certificate:
        return
    kits = Path(os.environ["ProgramFiles(x86)"]) / "Windows Kits/10/bin"
    signtool = max(kits.glob("10.*/x64/signtool.exe"))
    # Not through run(): it prints its arguments.
    subprocess.run([str(signtool), "sign", "/q", "/fd", "sha256", "/tr", "http://timestamp.digicert.com", "/td",
                    "sha256", "/f", certificate, "/p", os.environ["WINDOWS_CERTIFICATE_PASSWORD"],
                    *map(str, folder.glob("*.exe"))], check=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", type=Path, required=True, help="folder for the archive")
    parser.add_argument("--programs", type=Path, default=ROOT / "target/release", help="folder of the built programs")
    parser.add_argument("--reader", type=Path, default=ROOT / "apps/web/dist-reader", help="the built reader")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    programs = [args.programs.resolve() / f"{name}{EXE}" for name in ("marginalia", "marginalia-updater")]
    version = run(programs[0], "--version", capture_output=True, text=True).stdout.strip()

    with tempfile.TemporaryDirectory(dir=args.out) as temp:
        app = Path(temp) / ("Marginalia.app" if MACOS else "Marginalia" if WINDOWS else "marginalia")
        binaries, resources = (app / "Contents/MacOS", app / "Contents/Resources") if MACOS else (app, app)
        binaries.mkdir(parents=True)
        resources.mkdir(exist_ok=True)
        for program in programs:
            shutil.copy2(program, binaries)
        shutil.copytree(args.reader, resources / "reader")
        pack_backend(resources / "backend")
        (resources / "THIRD-PARTY.txt").write_text(notices(), "utf-8")
        shutil.copy2(ROOT / "LICENSE", resources / "LICENSE.txt")
        if MACOS:
            plist = (HERE / "Info.plist").read_text("utf-8").replace("@VERSION@", version)
            (app / "Contents/Info.plist").write_text(plist, "utf-8")
            shutil.copy2(ROOT / "apps/desktop/assets/marginalia.icns", resources)
            sign_macos(app)
        elif WINDOWS:
            add_windows_runtime(app)
            sign_windows(app)
        else:
            shutil.copy2(ROOT / "apps/desktop/assets/marginalia.png", app)
            for name in ("marginalia.desktop", "install.sh"):
                shutil.copy2(HERE / name, app)
            # Last: the list of files that installing copies and removing deletes, and nothing else.
            run(app / "marginalia-updater", "--record", app)
        archive = args.out / f"marginalia-desktop-{target()}.tar.gz"
        with tarfile.open(archive, "w:gz", compresslevel=6) as tar:
            tar.add(app, app.name)
        if MACOS or WINDOWS:
            # What people download by hand; the updater keeps to the .tar.gz.
            download = archive.with_name(archive.name.replace(".tar.gz", ".zip"))
            download.unlink(missing_ok=True)
            if MACOS:
                run("ditto", "-c", "-k", "--keepParent", app, download)
            else:
                shutil.make_archive(str(download.with_suffix("")), "zip", temp, app.name)
    print(f"{archive} ({archive.stat().st_size / 1e6:.0f} MB), version {version}")


if __name__ == "__main__":
    main()
