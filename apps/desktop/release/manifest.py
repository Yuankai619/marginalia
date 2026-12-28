"""Writes the update manifest for the archives in a folder:

    python apps/desktop/release/manifest.py <version> <folder> [notes file]

`marginalia-update.json` must then be signed: `minisign -S -s <key> -m marginalia-update.json`. The app trusts nothing
in it, and no archive, without that signature (crates/marginalia-update).
"""

import hashlib
import json
import sys
from pathlib import Path

PREFIX, SUFFIX = "marginalia-desktop-", ".tar.gz"


def main(version: str, folder: Path, notes: Path | None = None) -> None:
    assets = {}
    for archive in sorted(folder.glob(f"{PREFIX}*{SUFFIX}")):
        with archive.open("rb") as file:
            digest = hashlib.file_digest(file, "sha256").hexdigest()
        target = archive.name.removeprefix(PREFIX).removesuffix(SUFFIX)
        assets[target] = {"name": archive.name, "size": archive.stat().st_size, "sha256": digest}
    if not assets:
        raise SystemExit(f"no {PREFIX}*{SUFFIX} in {folder}")
    text = notes.read_text("utf-8").strip() if notes else ""
    manifest = {"schema": 1, "version": version, "notes": text, "assets": assets}
    (folder / "marginalia-update.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", "utf-8")


if __name__ == "__main__":
    main(sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3]) if len(sys.argv) > 3 else None)
