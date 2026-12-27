"""Exercise a three-hour spool, simulated restart and seekable remux, without ASR."""

import subprocess
import tempfile
from pathlib import Path

import av

from marginalia import config, media
from marginalia.recordings import publish, store


def check(root: Path):
    config.COURSES_DIR = root / "courses"
    source = root / "synthetic.webm"
    subprocess.run(
        [
            media.ffmpeg_exe(),
            "-nostdin",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=0x117766:size=160x90:rate=1",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=channel_layout=mono:sample_rate=16000",
            "-t",
            "10800",
            "-threads",
            "1",
            "-c:v",
            "libvpx",
            "-deadline",
            "realtime",
            "-cpu-used",
            "8",
            "-g",
            "8",
            "-b:v",
            "64k",
            "-c:a",
            "libopus",
            "-b:a",
            "8k",
            "-application",
            "voip",
            "-frame_duration",
            "60",
            "-f",
            "webm",
            str(source),
        ],
        check=True,
    )
    rid = store.create(None, None, "video", "webm")["id"]
    size = source.stat().st_size
    with source.open("rb") as f:
        for i in range(5400):
            data = f.read((i + 1) * size // 5400 - f.tell())
            receipt = store.append(rid, i, data)
            if i == 2700:
                assert store.load(rid)["nextChunk"] == i + 1
                assert store.append(rid, i, data) == receipt
    record = store.load(rid)
    assert record["bytes"] == size and record["nextChunk"] == 5400
    course = store.course(record["course"])
    vid = publish.publish(course, record)
    entry = course.video(vid)
    assert abs(entry["duration"] - 10800) < 1
    with av.open(str(course.source_path(entry["source"]))) as container:
        assert container.streams.audio and container.streams.video
        container.seek(10798 * av.time_base)
        assert max(frame.time for frame in container.decode(video=0)) >= 10798
    print(
        f"Verified {record['nextChunk']} chunks and {entry['duration']} seconds including final seek"
    )


if __name__ == "__main__":
    cache = Path.home() / ".cache/marginalia-recording"
    cache.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=cache) as folder:
        check(Path(folder))
