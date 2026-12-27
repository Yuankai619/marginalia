"""deploy/marginalia.sh against a stand-in docker: what it changes, what it leaves alone, and what survives a crash."""

from __future__ import annotations

import io
import json
import os
import re
import shutil
import subprocess
import tarfile
from pathlib import Path

import pytest

DEPLOY = Path(os.environ.get("MARGINALIA_DEPLOY_DIR") or Path(__file__).resolve().parents[2] / "deploy")
FAKE = Path(__file__).with_name("fake_docker.py")
WORKING_DIR = "com.docker.compose.project.working_dir"
TEMPLATE = {}
TAGS = ("a", "b", "c", "d", "broken", "z")
CHANGING = ["start", "stop", "restart", "rollback", "backup", "new-password", "repair", "remove"]
CHANGING = [[name] for name in CHANGING] + [["setup", "marginalia:a"], ["update", "marginalia:b"], ["claim"]]


class Install:
    """A directory with the script in it, installed with version z and then updated to version a."""

    def __init__(self, base: Path, name: str = "install", ready: bool = True, **settings) -> None:
        self.dir = base / name
        self.docker = base / "docker"
        self.dir.mkdir()
        for file in ("marginalia.sh", "compose.yaml", "compose.gpu.yaml"):
            shutil.copy(DEPLOY / file, self.dir)
        self.write_env(MARGINALIA_GPU=0, MARGINALIA_PORT=18999, **settings)
        if not self.docker.exists():
            (self.docker / "bin").mkdir(parents=True)
            (self.docker / "bin" / "docker").symlink_to(FAKE)
            (self.docker / "log").touch()
            images = {f"marginalia:{tag}": f"sha256:{tag}" for tag in TAGS}
            self.save({"containers": [], "networks": [], "images": images, "labels": {n: {} for n in images.values()}})
        if ready and TEMPLATE and not self.state()["containers"]:
            self.restore()
        elif ready:
            for command in (["setup", "marginalia:z"], ["update", "marginalia:a"]):
                result = self.run(*command)
                assert result.returncode == 0, result.stderr
            for backup in self.backups():
                shutil.rmtree(backup)
            if len(self.state()["containers"]) == 1:
                files = {p: p.read_bytes() for p in self.dir.rglob("*") if p.is_file()}
                TEMPLATE.update(dir=self.dir, files=files, state=(self.docker / "state.json").read_text())

    def restore(self) -> None:
        """What the first installation came to, moved to this directory: a real setup and update take a second."""
        old, new = str(TEMPLATE["dir"]), str(self.dir)
        for folder in ("courses", "home", "models", "auth", "tmp", "backups", ".work"):
            (self.dir / folder).mkdir(mode=0o700)
        for path, content in TEMPLATE["files"].items():
            target = self.dir / path.relative_to(TEMPLATE["dir"])
            target.write_bytes(content.replace(old.encode(), new.encode()))
            target.chmod(0o600)
        (self.docker / "state.json").write_text(TEMPLATE["state"].replace(old, new))

    @property
    def project(self) -> str:
        return self.env("COMPOSE_PROJECT_NAME")

    @property
    def container(self) -> dict:
        return next(c for c in self.state()["containers"] if c["labels"].get(WORKING_DIR) == str(self.dir))

    def write_env(self, **values) -> None:
        (self.dir / ".env").write_text("".join(f"{k}={v}\n" for k, v in values.items()))

    def set_env(self, **values) -> None:
        lines = [line.split("=", 1) for line in (self.dir / ".env").read_text().splitlines()]
        self.write_env(**{**dict(lines), **values})

    def env(self, name: str) -> str | None:
        found = [line.split("=", 1)[1] for line in (self.dir / ".env").read_text().splitlines() if line.startswith(f"{name}=")]
        return found[-1] if found else None

    def state(self) -> dict:
        return json.loads((self.docker / "state.json").read_text())

    def save(self, state: dict) -> None:
        (self.docker / "state.json").write_text(json.dumps(state))

    def patch(self, **values) -> None:
        self.save({**self.state(), **values})

    def add_image(self, tag: str, number: str, **labels) -> None:
        state = self.state()
        state["images"][tag] = number
        state["labels"][number] = labels
        self.save(state)

    def running(self) -> str:
        return self.container["image"].split(":")[1]

    def run(self, *args: str, **options) -> subprocess.CompletedProcess:
        env = {**os.environ, "PATH": f"{self.docker / 'bin'}:{os.environ['PATH']}", "FAKE_DOCKER": str(self.docker)}
        return subprocess.run(
            ["bash", str(self.dir / "marginalia.sh"), *args],
            check=False, env=env, capture_output=True, text=True, timeout=60, **options,
        )  # fmt: skip

    def backups(self) -> list[Path]:
        return sorted(p for p in (self.dir / "backups").iterdir() if not p.name.startswith("."))

    def files(self) -> dict:
        """Every path with its content, without the empty lock file."""
        paths = [p for p in self.dir.rglob("*") if p.name != ".lock"]
        return {str(p.relative_to(self.dir)): p.read_bytes() if p.is_file() else None for p in paths}


@pytest.fixture
def install(tmp_path):
    return Install(tmp_path)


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
    assert install.container["started"] == 1
    assert (install.dir / "auth" / "password").stat().st_mode & 0o777 == 0o600


# What belongs to somebody else. Each case below must leave Docker and every file as they were.


def foreign_container(install, base):
    """Another directory uses the same project name."""
    state = install.state()
    state["containers"][0]["labels"] = {
        "com.docker.compose.project": install.project, WORKING_DIR: str(base / "elsewhere"),
        "io.marginalia.install": "f" * 32,
    }  # fmt: skip
    install.save(state)


def unlabelled_container(install, base):
    state = install.state()
    state["containers"][0]["labels"].pop("io.marginalia.install", None)
    state["containers"][0]["labels"][WORKING_DIR] = str(base / "elsewhere")
    install.save(state)


def second_container(install, base):
    state = install.state()
    labels = {"com.docker.compose.project": install.project}
    state["containers"].append({**state["containers"][0], "id": "e" * 64, "name": "other", "labels": labels})
    install.save(state)


def foreign_network(install, base):
    state = install.state()
    state["networks"][0]["labels"].pop("io.marginalia.install", None)
    install.save(state)


def copied_directory(install, base):
    copy = base / "copy"
    shutil.copytree(install.dir, copy)
    install.dir = copy


def other_id(install, base):
    (install.dir / ".install").write_text(f"{'e' * 32}\n{install.dir}\n")


def damaged_id(install, base):
    (install.dir / ".install").write_text("")


def linked_backups(install, base):
    (install.dir / "backups").rmdir()
    (base / "elsewhere").mkdir()
    (install.dir / "backups").symlink_to(base / "elsewhere")


def linked_settings(install, base):
    shutil.move(install.dir / ".env", base / "settings")
    (install.dir / ".env").symlink_to(base / "settings")


@pytest.mark.parametrize(
    "case",
    [
        foreign_container, unlabelled_container, second_container, foreign_network, copied_directory, other_id, damaged_id,
        linked_backups, linked_settings,
    ],
)  # fmt: skip
def test_no_command_changes_what_is_not_ours(install, tmp_path, case):
    case(install, tmp_path)
    before = install.state(), install.files()
    for command in CHANGING:
        result = install.run(*command)
        assert result.returncode != 0 and result.stderr, command
        assert (install.state(), install.files()) == before, command


def test_only_the_ownership_section_stops_overwrites_or_deletes():
    script = (DEPLOY / "marginalia.sh").read_text()
    head, rest = script.split("# --- Ownership -")
    guarded, rest = rest.split("# --- End of ownership -")
    strip = lambda text: "\n".join(re.sub(r"(^|\s)#.*", "", line) for line in text.splitlines())
    guarded, code = strip(guarded), strip(head + rest)
    docker = set(re.findall(r"\bdocker ((?:image |network )?[a-z]+)", code))
    assert docker == {"inspect", "image ls", "logs", "stats", "exec", "run"}
    assert not re.search(r"(^|[\s;(&|])(rm|mv|rmdir|unlink|truncate|ln|rsync|shred|dd|tee) ", code)
    assert not re.search(r"\bfind\b.*-(delete|exec)", code)
    # What the section itself does to Docker. Something new here needs a case in the tests above.
    changes = set(re.findall(r"\bdocker ((?:image |network )?[a-z]+)", guarded)) - {"inspect", "image inspect", "image ls", "ps"}
    assert changes - {"network ls", "network inspect", "compose"} == {
        "stop", "rm", "network rm", "image rm", "tag", "load", "create", "commit",
    }  # fmt: skip
    for path in ("smoke.sh", "README.md"):
        assert not re.search(r"docker (container )?(rm|stop|kill)\b|docker network rm|\bprune\b", (DEPLOY / path).read_text())


def test_setup_refuses_a_project_name_that_is_in_use(install, tmp_path):
    other = Install(tmp_path, "other", ready=False, COMPOSE_PROJECT_NAME=install.project)
    before = install.state(), other.files()
    result = other.run("setup", "marginalia:b")
    assert result.returncode != 0
    assert install.project in result.stderr
    assert (install.state(), other.files()) == before


def test_two_installations_do_not_touch_each_other(install, tmp_path):
    other = Install(tmp_path, "other")
    assert other.project != install.project
    before = install.container
    assert other.run("update", "marginalia:b").returncode == 0
    assert other.run("stop").returncode == 0
    assert (install.running(), other.running()) == ("a", "b")
    assert other.run("remove").returncode == 0
    assert install.container == before
    assert {c["labels"][WORKING_DIR] for c in install.state()["containers"]} == {str(install.dir)}
    assert f"{install.project}:a" in install.state()["images"]
    assert "--remove-orphans" not in (install.docker / "log").read_text()


def test_container_network_and_images_carry_the_id(install):
    owner = (install.dir / ".install").read_text().split()[0]
    state = install.state()
    assert re.fullmatch("[0-9a-f]{32}", owner)
    assert [o["labels"]["io.marginalia.install"] for o in (*state["containers"], *state["networks"])] == [owner, owner]
    for line in (install.dir / "images").read_text().splitlines():
        tag, number = line.split()
        assert state["images"][tag] == number
        assert state["labels"][number]["io.marginalia.install"] == owner


def test_update_removes_only_images_this_installation_recorded(install):
    # Same project name and same source as a later update, but nobody recorded it.
    install.add_image(f"{install.project}:b", "sha256:b")
    install.add_image("marginalia:other-install", "sha256:other")
    before = install.state()["images"]
    refused = install.run("update", "marginalia:b")
    assert refused.returncode != 0 and install.running() == "a"
    for tag in "cd":
        assert install.run("update", f"marginalia:{tag}").returncode == 0
    images = install.state()["images"]
    assert before.keys() - images.keys() == {f"{install.project}:z", f"{install.project}:a"}
    assert images[f"{install.project}:b"] == "sha256:b"


def test_an_image_built_on_ours_is_not_ours(install):
    """It inherits the label, so the label alone proves nothing."""
    state = install.state()
    mine = state["labels"][state["images"][f"{install.project}:a"]]
    install.add_image(f"{install.project}:mine", "sha256:mine", **mine)
    assert install.run("update", f"{install.project}:mine").returncode != 0
    assert install.run("remove").returncode == 0
    assert install.state()["images"][f"{install.project}:mine"] == "sha256:mine"


def test_a_recorded_tag_that_now_names_another_image_is_left_alone(install):
    install.add_image(f"{install.project}:z", "sha256:somebody-else")
    assert install.run("rollback").returncode != 0
    assert install.run("update", "marginalia:b").returncode == 0
    assert install.run("remove").returncode == 0
    assert install.state()["images"][f"{install.project}:z"] == "sha256:somebody-else"


def test_remove_takes_only_docker_objects_with_the_id(install):
    before = install.files()
    sources = {tag: number for tag, number in install.state()["images"].items() if tag.startswith("marginalia:")}
    result = install.run("remove")
    assert result.returncode == 0, result.stderr
    state = install.state()
    assert (state["containers"], state["networks"], state["images"]) == ([], [], sources)
    after = install.files()
    changed = {name for name in before if before[name] != after.get(name)}
    assert changed == {".env", "images"}
    assert install.run("start").returncode != 0
    again = install.run("setup", "marginalia:b")
    assert again.returncode == 0, again.stderr
    assert install.running() == "b"


def test_setup_gives_each_directory_its_own_project(tmp_path):
    installs = [Install(tmp_path, name) for name in ("one", "two")]
    projects = {install.project for install in installs}
    assert len(projects) == 2
    assert all(project.startswith("marginalia-") for project in projects)
    for install in installs:
        assert (install.dir / "auth" / "password").stat().st_mode & 0o777 == 0o600


def archive(install, tag="marginalia:from-tar", number="1" * 64, manifest="2" * 64, more=()):
    """An archive the way `docker save` writes it: the ID is the first digest, or the second with containerd."""
    files = {
        "manifest.json": [{"Config": f"blobs/sha256/{number}", "RepoTags": [tag], "Layers": ["blobs/sha256/" + "3" * 64]}, *more],
        "index.json": {"schemaVersion": 2, "manifests": [{"digest": f"sha256:{manifest}", "size": 1}]},
    }
    with tarfile.open(install.dir / "marginalia.tar", "w") as tar:
        for name, content in files.items():
            data = json.dumps(content, separators=(",", ":")).encode()
            entry = tarfile.TarInfo(name)
            entry.size = len(data)
            tar.addfile(entry, io.BytesIO(data))
    install.patch(archive=[tag, f"sha256:{number}"])


def test_loading_an_archive_leaves_only_the_installations_own_tag(install):
    archive(install)
    result = install.run("update", "marginalia.tar")
    assert result.returncode == 0, result.stderr
    assert install.running() == "from-tar"
    assert "marginalia:from-tar" not in install.state()["images"]
    assert f"{install.project}:from-tar" in install.state()["images"]


@pytest.mark.parametrize("number", ["1" * 64, "2" * 64])
def test_an_archive_that_is_loaded_already_is_used_as_it_is(install, number):
    archive(install)
    install.add_image("marginalia:from-tar", f"sha256:{number}")
    assert install.run("update", "marginalia.tar").returncode == 0
    assert install.state()["images"]["marginalia:from-tar"] == f"sha256:{number}"


@pytest.mark.parametrize("tag", ["marginalia:second", "somebody/else:1"])
def test_an_archive_with_a_second_image_is_refused(install, tag):
    archive(install, more=[{"Config": f"blobs/sha256/{'4' * 64}", "RepoTags": [tag], "Layers": []}])
    before = install.state()
    assert install.run("update", "marginalia.tar").returncode != 0
    assert install.state() == before
    assert "load" not in (install.docker / "log").read_text()


def test_an_archive_never_stands_for_another_image_of_the_same_name(install):
    archive(install)
    install.add_image("marginalia:from-tar", "sha256:" + "9" * 64)
    before = install.state()
    result = install.run("update", "marginalia.tar")
    assert result.returncode != 0
    assert "marginalia:from-tar" in result.stderr
    assert install.state() == before


def older_layout(install, project):
    """Turn an installation into one made before .install existed."""
    state = install.state()
    old, mine = install.project, state["containers"][0]
    mine["labels"] = {"com.docker.compose.project": project, WORKING_DIR: str(install.dir)}
    state["networks"][0].update(name=f"{project}_default", labels={"com.docker.compose.project": project})
    for tag in "az":
        state["images"].pop(f"{old}:{tag}")
        state["images"][f"{project}:{tag}"] = f"sha256:{tag}"
    mine.update(image=f"{project}:a", image_id="sha256:a")
    install.save(state)
    (install.dir / ".install").unlink(missing_ok=True)
    values = {"MARGINALIA_IMAGE": f"{project}:a", "MARGINALIA_PREVIOUS": f"{project}:z", "MARGINALIA_GPU": 0, "MARGINALIA_PORT": 18999}
    if project == "marginalia":  # nothing recorded the project or the images yet
        (install.dir / "images").unlink()
    else:
        values["COMPOSE_PROJECT_NAME"] = project
        (install.dir / "images").write_text(f"{project}:z sha256:z\n{project}:a sha256:a\n")
    install.write_env(**values)


@pytest.mark.parametrize("project", ["marginalia", "marginalia-11112222"])
def test_an_older_installation_gets_an_id_only_through_claim(install, project):
    older_layout(install, project)
    password = (install.dir / "auth" / "password").read_text()
    before = install.state(), install.files()
    for command in (["setup", "marginalia:b"], ["update", "marginalia:b"], ["stop"], ["remove"]):
        result = install.run(*command)
        assert result.returncode != 0
        assert "claim" in result.stderr
    assert (install.state(), install.files()) == before
    result = install.run("claim")
    assert result.returncode == 0, result.stderr
    assert (install.running(), install.env("MARGINALIA_PORT")) == ("a", "18999")
    assert (install.dir / "auth" / "password").read_text() == password
    state = install.state()
    assert len(state["containers"]) == len(state["networks"]) == 1
    assert before[0]["images"].items() <= state["images"].items()  # tags without an ID are not removed
    for command in (["rollback"], ["update", "marginalia:b"], ["claim"], ["remove"]):
        assert install.run(*command).returncode == 0, command


def test_an_interrupted_claim_can_be_repeated(install):
    older_layout(install, "marginalia-11112222")
    install.patch(kill_on_up=True)
    assert install.run("claim").returncode != 0
    assert install.run("claim").returncode == 0
    assert install.running() == "a"


@pytest.mark.parametrize("change", ["directory", "image", "neighbour", "courses"])
def test_claim_refuses_what_it_cannot_verify(install, change):
    older_layout(install, "marginalia-11112222")
    state = install.state()
    [mine] = state["containers"]
    if change == "directory":
        mine["labels"][WORKING_DIR] = "/somewhere/else"
    elif change == "image":
        mine["image_id"] = "sha256:d"
    elif change == "neighbour":
        state["networks"][0]["containers"].append("d" * 64)
    else:
        mine["mounts"]["/data/courses"] = "/somewhere/else/courses"
    install.save(state)
    before = install.state(), install.files()
    assert install.run("claim").returncode != 0
    assert (install.state(), install.files()) == before


def test_unhealthy_update_returns_to_the_current_version(install):
    result = install.run("update", "marginalia:broken")
    assert result.returncode != 0
    assert install.running() == "a"
    assert (install.env("MARGINALIA_IMAGE"), install.env("MARGINALIA_PREVIOUS")) == (f"{install.project}:a", f"{install.project}:z")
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
    state["containers"][0]["image"] = f"{install.project}:b"
    install.save(state)
    (install.dir / ".pending").write_text(f"{install.project}:b\n")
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
    (install.docker / "log").write_text("")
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
    assert install.container["status"] == "running"
    log = (install.docker / "log").read_text().splitlines()
    assert [line.split()[0] for line in log if "pause" in line] == ["pause", "unpause"]


def test_backup_restores_in_place_over_files_that_still_exist(install):
    _, recording = fill_courses(install)
    assert install.run("backup").returncode == 0
    [backup] = install.backups()
    courses = install.dir / "courses"
    kept, lost = courses / ".recordings" / recording / "chunks" / "0", courses / "demo" / "materials" / f"rec-{recording}.webm"
    before = kept.stat()
    modified = lost.stat().st_mtime_ns
    lost.unlink()
    (courses / "demo" / "notes" / "deck" / "001.md").write_text("changed since")
    subprocess.run(["tar", "-xpzf", backup / "data.tar.gz", "courses"], check=True, cwd=install.dir)
    media = f"{backup}/media/"
    subprocess.run(["rsync", "-a", "--ignore-existing", "--exclude=.marginalia", media, "./"], check=True, cwd=install.dir)
    assert (kept.stat().st_ino, kept.stat().st_mtime_ns) == (before.st_ino, before.st_mtime_ns)
    assert lost.stat().st_mtime_ns == modified
    assert (courses / "demo" / "notes" / "deck" / "001.md").read_text() == "demo/notes/deck/001.md"


def test_only_backups_made_here_are_rotated(install, tmp_path):
    _, recording = fill_courses(install)
    folder = install.dir / "backups"
    # Nobody but the owner can say what these are: an old date, a leftover, a copy and a link.
    for name in ("2025-01", ".partial-manual"):
        (folder / name).mkdir()
        (folder / name / "foreign.txt").write_text("keep")
    outside = tmp_path / "outside"
    outside.mkdir()
    (outside / "foreign.txt").write_text("keep")
    (folder / "2025-02").symlink_to(outside)
    assert install.run("backup").returncode == 0
    [first] = [p for p in install.backups() if p.name.startswith("20") and len(p.name) == 15]
    shutil.copytree(first, folder / "2025-03")
    made = [first]
    for n in range(7):  # older ones this script made; the next backup makes nine in all
        older = folder / f"2026010{n}-000000"
        shutil.copytree(first, older)
        owner = (first / ".marginalia").read_text().split()[0]
        (older / ".marginalia").write_text(f"{owner} {older.stat().st_ino} backups/{older.name}\n")
        made.append(older)
    assert install.run("start").returncode == 0
    assert install.run("backup").returncode == 0
    kept = install.backups()
    assert [p.name for p in made if p not in kept] == ["20260100-000000", "20260101-000000"]
    assert {"2025-01", "2025-02", "2025-03"} <= {p.name for p in kept}
    assert all((folder / name / "foreign.txt").exists() for name in ("2025-01", "2025-02", ".partial-manual"))
    media = kept[-1] / "media" / "courses" / "demo" / "materials" / f"rec-{recording}.webm"
    assert media.samefile(install.dir / "courses" / "demo" / "materials" / f"rec-{recording}.webm")  # no extra space


def test_an_interrupted_command_leaves_only_its_own_leftovers_to_the_next(install):
    work = install.dir / ".work"
    owner = (install.dir / ".install").read_text().split()[0]
    for name in ("backup.mine", "backup.manual"):
        (work / name).mkdir()
        (work / name / "file").touch()
    (work / "backup.mine" / ".marginalia").write_text(f"{owner} {(work / 'backup.mine').stat().st_ino} backups/x\n")
    assert install.run("start").returncode == 0
    assert [p.name for p in work.iterdir()] == ["backup.manual"]


def test_failed_backup_stops_the_update_and_leaves_nothing_behind(install):
    fill_courses(install)
    (install.dir / "courses" / "demo" / "notes" / "deck" / "002.md").write_bytes(os.urandom(300_000))
    unrelated = install.dir / "backups" / "my-own-copy"
    unrelated.mkdir()
    limit = lambda: __import__("resource").setrlimit(1, (100_000, 100_000))
    result = install.run("update", "marginalia:b", preexec_fn=limit)
    assert result.returncode != 0
    assert install.running() == "a"
    assert list((install.dir / "backups").iterdir()) == [unrelated]
    assert not any((install.dir / ".work").iterdir())
    assert install.container["status"] == "running"


@pytest.fixture
def gpu(install):
    install.set_env(MARGINALIA_GPU=1, MARGINALIA_MIN_FREE_GB=0)
    (install.dir / "gpu-requirements.txt").write_text("cublas==1\n")
    return install


def test_gpu_libraries_are_fetched_again_only_when_the_list_changes(gpu):
    downloads = lambda: (gpu.docker / "log").read_text().count("-m pip install")
    assert gpu.run("update", "marginalia:b").returncode == 0
    (gpu.dir / "gpu" / "old-library").touch()
    assert gpu.run("repair").returncode == 0
    assert downloads() == 1
    (gpu.dir / "gpu-requirements.txt").write_text("cublas==2\n")
    assert gpu.run("update", "marginalia:c").returncode == 0
    assert (gpu.dir / "gpu" / "installed.txt").read_text() == "cublas==2\n"
    assert not (gpu.dir / "gpu" / "old-library").exists()
    assert not any((gpu.dir / ".work").iterdir())
    assert downloads() == 2


def test_a_gpu_directory_of_unknown_origin_is_kept(gpu):
    (gpu.dir / "gpu").mkdir(exist_ok=True)
    (gpu.dir / "gpu" / "foreign.txt").write_text("keep")
    result = gpu.run("update", "marginalia:b")
    assert result.returncode != 0
    assert "gpu" in result.stderr
    assert (gpu.dir / "gpu" / "foreign.txt").read_text() == "keep"
    assert "-m pip install" not in (gpu.docker / "log").read_text()
