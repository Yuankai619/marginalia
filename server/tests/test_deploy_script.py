"""deploy/marginalia.sh against a stand-in docker: what it changes, what it leaves alone, and what survives a crash."""

from __future__ import annotations

import io
import json
import os
import shutil
import subprocess
import tarfile
from pathlib import Path

import pytest

DEPLOY = Path(os.environ.get("MARGINALIA_DEPLOY_DIR") or Path(__file__).resolve().parents[2] / "deploy")
FAKE = Path(__file__).with_name("fake_docker.py")
PROJECT = "marginalia-11112222"


class Install:
    def __init__(self, base: Path, name: str = "install", project: str = PROJECT) -> None:
        self.dir = base / name
        self.docker = base / "docker"
        self.dir.mkdir()
        for file in ("marginalia.sh", "compose.yaml", "compose.gpu.yaml"):
            shutil.copy(DEPLOY / file, self.dir)
        for folder in ("courses", "home", "models", "auth", "tmp", "gpu", "backups"):
            (self.dir / folder).mkdir()
        (self.dir / "auth" / "password").write_text("old-password-for-tests")
        self.write_env(COMPOSE_PROJECT_NAME=project, MARGINALIA_IMAGE=f"{project}:a", MARGINALIA_PREVIOUS=f"{project}:z")
        if not self.docker.exists():
            (self.docker / "bin").mkdir(parents=True)
            (self.docker / "bin" / "docker").symlink_to(FAKE)
            (self.docker / "log").touch()
            self.save({"containers": [], "images": {}})
        state = self.state()
        state["images"].update({f"{project}:{tag}": f"sha-{tag}" for tag in "az"})
        state["images"].update({f"marginalia:{tag}": f"sha-{tag}" for tag in ("a", "b", "broken", "z")})
        self.save(state)
        (self.dir / "images").write_text(f"{project}:z sha-z\n{project}:a sha-a\n")

    def write_env(self, **values) -> None:
        base = {"MARGINALIA_UID": 1, "MARGINALIA_GID": 1, "MARGINALIA_PORT": 18999, "MARGINALIA_GPU": 0}
        (self.dir / ".env").write_text("".join(f"{k}={v}\n" for k, v in {**base, **values}.items()))

    def env(self, name: str) -> str | None:
        found = [line.split("=", 1)[1] for line in (self.dir / ".env").read_text().splitlines() if line.startswith(f"{name}=")]
        return found[-1] if found else None

    def state(self) -> dict:
        return json.loads((self.docker / "state.json").read_text())

    def save(self, state: dict) -> None:
        (self.docker / "state.json").write_text(json.dumps(state))

    def patch(self, **values) -> None:
        self.save({**self.state(), **values})

    def running(self) -> str:
        return next(c["image"].split(":")[1] for c in self.state()["containers"] if c["dir"] == str(self.dir))

    def run(self, *args: str, **options) -> subprocess.CompletedProcess:
        env = {**os.environ, "PATH": f"{self.docker / 'bin'}:{os.environ['PATH']}", "FAKE_DOCKER": str(self.docker)}
        return subprocess.run(
            ["bash", str(self.dir / "marginalia.sh"), *args],
            check=False, env=env, capture_output=True, text=True, timeout=60, **options,
        )  # fmt: skip

    def backups(self) -> list[Path]:
        return sorted(p for p in (self.dir / "backups").iterdir() if not p.name.startswith("."))


@pytest.fixture
def install(tmp_path):
    install = Install(tmp_path)
    assert install.run("start").returncode == 0
    return install


def test_new_password_reports_a_failed_restart(install):
    install.patch(restart_code=17)
    result = install.run("new-password")
    assert result.returncode != 0
    assert "./marginalia.sh restart" in result.stderr
    assert (install.dir / "auth" / "password").read_text() not in result.stdout + result.stderr


def test_new_password_reports_an_unhealthy_restart(install):
    install.patch(health_after_restart="unhealthy")
    assert install.run("new-password").returncode != 0


def test_new_password_succeeds_after_a_real_restart(install):
    assert install.run("new-password").returncode == 0
    assert install.state()["containers"][0]["started"] == 1
    assert (install.dir / "auth" / "password").stat().st_mode & 0o777 == 0o600


def test_update_removes_only_images_this_installation_recorded(install, tmp_path):
    state = install.state()
    state["images"]["marginalia:other-install"] = "sha-other"
    state["images"][f"{PROJECT}:by-hand"] = "sha-by-hand"
    install.save(state)
    result = install.run("update", "marginalia:b")
    assert result.returncode == 0, result.stderr
    images = install.state()["images"]
    assert f"{PROJECT}:z" not in images  # recorded, and older than the previous version
    assert {"marginalia:other-install", f"{PROJECT}:by-hand", "marginalia:a", "marginalia:z", f"{PROJECT}:a"} <= set(images)


def test_a_recorded_tag_that_now_names_another_image_is_left_alone(install):
    state = install.state()
    state["images"][f"{PROJECT}:z"] = "sha-somebody-else"
    install.save(state)
    assert install.run("update", "marginalia:b").returncode == 0
    assert install.state()["images"][f"{PROJECT}:z"] == "sha-somebody-else"


def test_two_installations_do_not_touch_each_other(install, tmp_path):
    other = Install(tmp_path, "other", "marginalia-33334444")
    assert other.run("start").returncode == 0
    assert other.run("update", "marginalia:b").returncode == 0
    assert other.run("stop").returncode == 0
    assert (install.running(), other.running()) == ("a", "b")
    states = {c["project"]: c["status"] for c in install.state()["containers"]}
    assert states == {PROJECT: "running", "marginalia-33334444": "exited"}
    assert "--remove-orphans" not in (install.docker / "log").read_text()


def test_a_copied_directory_cannot_control_the_original(install, tmp_path):
    copy = tmp_path / "copy"
    shutil.copytree(install.dir, copy)
    before = install.state()
    install.dir = copy
    for command in (["stop"], ["restart"], ["start"], ["update", "marginalia:b"], ["new-password"]):
        result = install.run(*command)
        assert result.returncode != 0, command
    assert install.state() == before


def test_setup_gives_each_directory_its_own_project(tmp_path):
    names = []
    for name in ("one", "two"):
        install = Install(tmp_path, name)
        (install.dir / ".env").write_text("MARGINALIA_GPU=0\n")
        (install.dir / "images").unlink()
        result = install.run("setup", "marginalia:a")
        assert result.returncode == 0, result.stderr
        names.append(install.env("COMPOSE_PROJECT_NAME"))
        assert (install.dir / "auth" / "password").read_text() not in result.stdout + result.stderr
    assert len(set(names)) == 2
    assert all(name.startswith("marginalia-") for name in names)


def test_loading_an_archive_leaves_only_the_installations_own_tag(install):
    manifest = json.dumps([{"RepoTags": ["marginalia:from-tar"]}]).encode()
    with tarfile.open(install.dir / "marginalia.tar", "w") as archive:
        entry = tarfile.TarInfo("manifest.json")
        entry.size = len(manifest)
        archive.addfile(entry, io.BytesIO(manifest))
    result = install.run("update", "marginalia.tar")
    assert result.returncode == 0, result.stderr
    assert install.running() == "from-tar"
    assert "marginalia:from-tar" not in install.state()["images"]
    assert f"{PROJECT}:from-tar" in install.state()["images"]


def test_unhealthy_update_returns_to_the_current_version(install):
    result = install.run("update", "marginalia:broken")
    assert result.returncode != 0
    assert install.running() == "a"
    assert (install.env("MARGINALIA_IMAGE"), install.env("MARGINALIA_PREVIOUS")) == (f"{PROJECT}:a", f"{PROJECT}:z")
    assert install.run("rollback").returncode == 0
    assert install.running() == "z"


@pytest.mark.parametrize("then", ["update", "rollback", "start"])
def test_interrupted_update_keeps_the_record_true(install, then):
    install.patch(kill_on_up=True)
    assert install.run("update", "marginalia:b").returncode != 0
    assert install.running() == "a"
    assert install.env("MARGINALIA_IMAGE").endswith(":a")
    result = install.run(then, *(["marginalia:b"] if then == "update" else []))
    assert result.returncode == 0, result.stderr
    expected = {"update": ("b", "a"), "rollback": ("z", "a"), "start": ("a", "z")}[then]
    assert install.running() == expected[0]
    assert install.env("MARGINALIA_IMAGE").endswith(f":{expected[0]}")
    assert install.env("MARGINALIA_PREVIOUS").endswith(f":{expected[1]}")


def test_update_interrupted_after_the_new_container_started_returns_first(install):
    state = install.state()
    state["containers"][0]["image"] = f"{PROJECT}:b"
    state["images"][f"{PROJECT}:b"] = "sha-b"
    install.save(state)
    (install.dir / ".pending").write_text(f"{PROJECT}:b\n")
    assert install.run("restart").returncode == 0
    assert install.running() == "a"
    assert not (install.dir / ".pending").exists()


def test_only_one_command_changes_the_installation_at_a_time(install):
    with subprocess.Popen(["flock", str(install.dir / ".lock"), "cat"], stdin=subprocess.PIPE) as holder:
        probe = ["flock", "--nonblock", str(install.dir / ".lock"), "true"]
        while subprocess.run(probe, check=False).returncode == 0:
            pass  # until the holder has the lock
        result = install.run("update", "marginalia:b")
        holder.stdin.close()
    assert result.returncode != 0
    assert "Another" in result.stderr
    assert install.running() == "a"


def fill_courses(install):
    """Files the way the app writes them: private recordings, a published recording, an ordinary upload, a deck."""
    recording = "0123456789abcdef" * 2
    files = {
        "demo/course.json": 0o600,
        "demo/notes/deck/001.md": 0o600,
        "demo/materials/slides.pptx": 0o600,
        f"demo/materials/rec-{recording}.webm": 0o600,
        "demo/generated/decks/deck/slides.json": 0o600,
        "demo/generated/decks/deck/slides/001.webp": 0o600,
        f"demo/generated/videos/rec-{recording}/transcript.json": 0o600,
        f".recordings/{recording}/session.json": 0o600,
        f".recordings/{recording}/chunks/0": 0o600,
        f".recordings/{recording}/chunks/1": 0o600,
        ".recordings/voiceprints.json": 0o600,
    }
    for name, mode in files.items():
        path = install.dir / "courses" / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(name)
        path.chmod(mode)
    (install.dir / "courses" / ".recordings").chmod(0o700)
    return set(files), recording


def test_backup_restores_recordings_and_voiceprints_with_private_modes(install):
    names, _ = fill_courses(install)
    (install.dir / "backups").chmod(0o755)
    result = install.run("backup")
    assert result.returncode == 0, result.stderr
    [backup] = install.backups()
    for path in [install.dir / "backups", *(install.dir / "backups").rglob("*")]:
        if path.is_file() or path in (install.dir / "backups", backup):
            assert path.stat().st_mode & 0o077 == 0, path
    target = install.dir / "restored"
    target.mkdir(mode=0o700)
    subprocess.run(["tar", "-xzf", backup / "data.tar.gz", "-C", target], check=True)
    subprocess.run(["cp", "-a", f"{backup}/media/.", target], check=True)
    restored = {str(p.relative_to(target / "courses")) for p in (target / "courses").rglob("*") if p.is_file()}
    assert restored == names - {"demo/materials/slides.pptx", "demo/generated/decks/deck/slides/001.webp"}
    voice = target / "courses" / ".recordings" / "voiceprints.json"
    assert voice.stat().st_mode & 0o777 == 0o600
    listing = subprocess.run(["tar", "-tzf", backup / "data.tar.gz"], check=True, capture_output=True, text=True).stdout
    assert "auth" not in listing
    assert install.state()["containers"][0]["status"] == "running"
    log = (install.docker / "log").read_text().splitlines()
    assert [line.split()[0] for line in log if "pause" in line] == ["pause", "unpause"]


def test_seven_backups_are_kept_and_media_takes_no_extra_space(install):
    _, recording = fill_courses(install)
    for n in range(8):
        (install.dir / "backups" / f"2026010{n}-000000").mkdir()
    (install.dir / "backups" / "my-own-copy").mkdir()
    assert install.run("backup").returncode == 0
    kept = install.backups()
    assert len(kept) == 8 and kept[-1].name == "my-own-copy"
    media = kept[-2] / "media" / "courses" / "demo" / "materials" / f"rec-{recording}.webm"
    assert media.samefile(install.dir / "courses" / "demo" / "materials" / f"rec-{recording}.webm")


def test_failed_backup_stops_the_update_and_leaves_nothing_behind(install):
    fill_courses(install)
    (install.dir / "courses" / "demo" / "notes" / "deck" / "002.md").write_bytes(os.urandom(300_000))
    unrelated = install.dir / "backups" / "my-own-copy"
    unrelated.mkdir()
    result = install.run("update", "marginalia:b", preexec_fn=lambda: __import__("resource").setrlimit(1, (100_000, 100_000)))
    assert result.returncode != 0
    assert install.running() == "a"
    assert list((install.dir / "backups").iterdir()) == [unrelated]
    assert install.state()["containers"][0]["status"] == "running"


def test_gpu_libraries_are_fetched_again_only_when_the_list_changes(install):
    install.write_env(
        COMPOSE_PROJECT_NAME=PROJECT, MARGINALIA_IMAGE=f"{PROJECT}:a", MARGINALIA_GPU=1, MARGINALIA_MIN_FREE_GB=0
    )
    (install.dir / "gpu-requirements.txt").write_text("cublas==1\n")
    (install.dir / "gpu" / "old-library").touch()
    assert install.run("update", "marginalia:b").returncode == 0
    assert (install.dir / "gpu" / "installed.txt").read_text() == "cublas==1\n"
    assert not (install.dir / "gpu" / "old-library").exists()
    downloads = (install.docker / "log").read_text().count("-m pip install")
    assert install.run("update", "marginalia:z").returncode == 0
    assert downloads == (install.docker / "log").read_text().count("-m pip install") == 1
