"""Serves a packed app as if it were a GitHub release, to try updates locally (docs/desktop.md, Updates):

    python apps/desktop/scripts/release-server.py <archive.tar.gz> <version> --key test.key [--fault …]

Build the installed app with the matching public key in MARGINALIA_UPDATE_KEY, and start it with
MARGINALIA_UPDATE_URL=http://127.0.0.1:8899. Make a throwaway key with `minisign -G -W -p test.pub -s test.key`.

Faults: `damaged` changes one byte of the archive after signing, `signature` changes the manifest after signing,
`interrupted` closes the connection halfway, `slow` takes about 20 seconds.
"""

import argparse
import shutil
import subprocess
import sys
import tempfile
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

RELEASE = Path(__file__).resolve().parents[1] / "release"
FAULTS = ["damaged", "signature", "interrupted", "slow"]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("archive", type=Path)
    parser.add_argument("version")
    parser.add_argument("--key", type=Path, required=True, help="minisign secret key without a password")
    parser.add_argument("--fault", choices=FAULTS)
    parser.add_argument("--port", type=int, default=8899)
    args = parser.parse_args()

    with tempfile.TemporaryDirectory(dir=args.archive.resolve().parent) as temp:
        folder = Path(temp)
        shutil.copy2(args.archive, folder)
        subprocess.run([sys.executable, RELEASE / "manifest.py", args.version, folder], check=True)
        manifest = folder / "marginalia-update.json"
        subprocess.run(["minisign", "-S", "-s", args.key, "-m", manifest], check=True, stdout=subprocess.DEVNULL)
        if args.fault == "signature":
            manifest.write_bytes(manifest.read_bytes().replace(b'"notes": ""', b'"notes": "x"'))
        if args.fault == "damaged":
            with (folder / args.archive.name).open("r+b") as file:
                file.seek(args.archive.stat().st_size // 2)
                byte = file.read(1)[0]
                file.seek(-1, 1)
                file.write(bytes([byte ^ 1]))

        class Release(BaseHTTPRequestHandler):
            def do_GET(self) -> None:
                where, _, name = self.path.rpartition("/")
                file = folder / name
                if where not in ("/latest/download", f"/download/v{args.version}") or not file.is_file():
                    self.send_error(404)
                    return
                size = file.stat().st_size
                self.send_response(200)
                self.send_header("Content-Length", str(size))
                self.end_headers()
                big = name.endswith(".tar.gz")
                sent, block = 0, max(size // 100, 65536)
                with file.open("rb") as data:
                    while chunk := data.read(block):
                        self.wfile.write(chunk)
                        sent += len(chunk)
                        if big and args.fault == "interrupted" and sent > size // 2:
                            return
                        if big and args.fault == "slow":
                            time.sleep(0.2)

        print(f"http://127.0.0.1:{args.port}", flush=True)
        ThreadingHTTPServer(("127.0.0.1", args.port), Release).serve_forever()


if __name__ == "__main__":
    main()
