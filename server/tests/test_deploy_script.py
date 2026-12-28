"""deploy/marginalia.sh against a stand-in docker: what it changes, what it leaves alone, and what survives a crash."""

from __future__ import annotations

import hashlib
import io
import json
import os
import re
import resource
import shutil
import subprocess
import tarfile
from pathlib import Path

import pytest

DEPLOY = Path(os.environ.get("MARGINALIA_DEPLOY_DIR") or Path(__file__).resolve().parents[2] / "deploy")
FAKE = Path(__file__).with_name("fake_docker.py")
A, B, C, BROKEN = (f"sha256:{digit * 64}" for digit in "abcf")
CHANGING = [["start"], ["stop"], ["rollback"], ["backup"], ["new-password"], ["update"], ["update", B], ["setup", B]]


class Install:
    """A directory with the script in it and version A installed."""

    def __init__(self, base: Path, name: str = "install", ready: bool = True) -> None:
        self.dir = base / name
        self.docker = base / "docker"
        self.dir.mkdir()
        shutil.copy(DEPLOY / "marginalia.sh", self.dir)
        (self.dir / "gpu-requirements.txt").write_text("cublas==1\n")
        self.set(".env", MARGINALIA_GPU=0, MARGINALIA_PORT=18999, MARGINALIA_UPDATE_FREE_GB=0)
        if not self.docker.exists():
            (self.docker / "bin").mkdir(parents=True)
            (self.docker / "bin" / "docker").symlink_to(FAKE)
            state = {"containers": [], "networks": [], "images": {}, "known": [A, B, C, BROKEN], "bad": [BROKEN], "count": 0}
            self.save({**state, "fail": None, "fail_after": 0, "fail_late": None, "kill": None, "unhealthy": False, "restart_code": 0})
        if ready:
            self.ok("setup", A)
            self.clear_log()

    def set(self, file: str, **values) -> None:
        self.write(file, {**self.read(file), **values})

    def write(self, file: str, values: dict) -> None:
        (self.dir / file).write_text("".join(f"{k}={v}\n" for k, v in values.items()))

    def read(self, file: str) -> dict:
        path = self.dir / file
        return dict(line.split("=", 1) for line in path.read_text().splitlines()) if path.exists() else {}

    def state(self) -> dict:
        return json.loads((self.docker / "state.json").read_text())

    def save(self, state: dict) -> None:
        (self.docker / "state.json").write_text(json.dumps(state))

    def patch(self, **values) -> None:
        self.save({**self.state(), **values})

    def log(self) -> list[str]:
        return (self.docker / "log").read_text().splitlines()

    def clear_log(self) -> None:
        (self.docker / "log").write_text("")

    @property
    def current(self) -> dict:
        return next(c for c in self.state()["containers"] if c["id"] == self.read(".state")["CURRENT"])

    def running(self) -> list[str]:
        return [c["image"] for c in self.state()["containers"] if c["dir"] == str(self.dir) and c["status"] == "running"]

    def run(self, *args: str, **options) -> subprocess.CompletedProcess:
        env = {**os.environ, "PATH": f"{self.docker / 'bin'}:{os.environ['PATH']}", "FAKE_DOCKER": str(self.docker)}
        return subprocess.run(
            ["bash", str(self.dir / "marginalia.sh"), *args],
            check=False, env=env, capture_output=True, text=True, timeout=60, **options,
        )  # fmt: skip

    def ok(self, *args: str) -> str:
        result = self.run(*args)
        assert result.returncode == 0, result.stderr
        return result.stdout

    def refused(self, *args: str) -> str:
        """The command fails, says why, and changes neither Docker nor a file."""
        before = self.objects(), self.files()
        result = self.run(*args)
        assert result.returncode != 0 and result.stderr, args
        assert (self.objects(), self.files()) == before, args
        return result.stderr

    def objects(self) -> tuple:
        state = self.state()
        return state["containers"], state["networks"], state["images"]

    def files(self) -> dict:
        paths = [p for p in self.dir.rglob("*") if p.name != ".lock"]
        return {str(p.relative_to(self.dir)): p.read_bytes() if p.is_file() else None for p in paths}

    def backups(self) -> list[Path]:
        return sorted((self.dir / "backups").iterdir())


@pytest.fixture
def install(tmp_path):
    return Install(tmp_path)


# Names, copies and failed queries must never lead to somebody else's container.


def copied_directory(install, base):
    copy = base / "copy"
    shutil.copytree(install.dir, copy)
    install.dir = copy


def container_of_another_directory(install, base):
    state = install.state()
    state["containers"][0]["mounts"]["/data/courses"] = str(base / "elsewhere" / "courses")
    install.save(state)


def container_without_the_mount(install, base):
    state = install.state()
    state["containers"][0]["mounts"] = {}
    install.save(state)


def unanswered_list(install, base):
    install.patch(fail="ps")


def unanswered_inspect(install, base):
    install.patch(fail="container inspect")


def linked_courses(install, base):
    shutil.move(install.dir / "courses", base / "courses")
    (install.dir / "courses").symlink_to(base / "courses")


def linked_settings(install, base):
    shutil.move(install.dir / ".env", base / "settings")
    (install.dir / ".env").symlink_to(base / "settings")


@pytest.mark.parametrize(
    "case",
    [
        copied_directory, container_of_another_directory, container_without_the_mount, unanswered_list, unanswered_inspect,
        linked_courses, linked_settings,
    ],
)  # fmt: skip
def test_no_command_changes_what_is_not_ours(install, tmp_path, case):
    case(install, tmp_path)
    for command in CHANGING:
        install.refused(*command)


def test_a_short_id_or_a_name_is_not_enough(install):
    state = install.read(".state")
    for key in (state["CURRENT"][:12], install.current["name"]):
        install.write(".state", {**state, "CURRENT": key})
        install.run("stop")
        assert install.running() == [A]


def test_the_script_has_no_command_that_deletes():
    text = (DEPLOY / "marginalia.sh").read_text()
    code = "\n".join(re.sub(r"(^|\s)#.*", "", line) for line in text.splitlines())
    assert not re.search(r"(^|[\s;(&|])(rm|rmdir|unlink|truncate|shred|dd|rsync) |-delete\b|-exec\b", code)
    verbs = set(re.findall(r"\bdocker ((?:image |network |container )?[a-z]+|\"\$1\")", code))
    assert verbs == {
        '"$1"', "container inspect", "create", "exec", "image inspect", "image ls", "info", "load", "logs", "network create",
        "network inspect", "ps", "run",
    }  # fmt: skip
    assert set(re.findall(r"\bact ([a-z]+)", code)) == {"start", "stop", "restart", "pause", "unpause"}
    assert "rsync" not in code and "compose" not in code


def test_updates_leave_every_older_version_and_backup_in_place(install):
    foreign = install.dir / "backups" / "2025-01"
    foreign.mkdir()
    for image in (B, C, A, B):
        install.ok("update", image)
    assert install.running() == [B]
    assert [c["image"] for c in install.state()["containers"]] == [A, B, C, A, B]
    assert len(install.backups()) == 5 and foreign in install.backups()
    listing = install.ok("status")
    for text in (A, B, C, *(b.name for b in install.backups()), *(c["id"][:12] for c in install.state()["containers"])):
        assert text in listing


def test_two_installations_do_not_touch_each_other(install, tmp_path):
    other = Install(tmp_path, "other")
    before = install.current
    other.ok("update", B)
    other.ok("stop")
    assert (install.running(), other.running()) == ([A], [])
    assert install.current == before
    assert other.current["network"] != before["network"]


def test_the_container_is_private_and_limited(install):
    args = " ".join(install.current["args"])
    assert "--publish 127.0.0.1:18999:8765" in args
    for text in ("--read-only", "--cap-drop ALL", "no-new-privileges:true", "--memory 16g", "--cpus 8", f"--user {os.getuid()}:"):
        assert text in args
    assert not re.search(r"--privileged|--pid[ =]|--network host|docker\.sock|0\.0\.0\.0", args)
    sources = {str(Path(path).relative_to(install.dir)) for path in install.current["mounts"].values()}
    assert sources == {"courses", "home", "models", "auth", "tmp"}


def test_update_without_an_image_applies_changed_settings(install):
    install.set(".env", MARGINALIA_CPUS=3)
    install.ok("update")
    assert install.running() == [A]
    assert "--cpus 3" in " ".join(install.current["args"])


def test_a_container_that_was_removed_by_hand_can_be_made_again(install):
    install.ok("update", B)
    install.patch(containers=[])
    password = (install.dir / "auth" / "password").read_text()
    assert install.run("start").returncode != 0
    install.ok("setup", B)
    assert install.running() == [B]
    assert (install.dir / "auth" / "password").read_text() == password


def test_unhealthy_update_returns_to_the_current_version(install):
    install.ok("update", B)
    before = install.read(".state")
    assert install.run("update", BROKEN).returncode != 0
    assert install.running() == [B]
    assert install.read(".state") == before
    install.ok("rollback")
    assert install.running() == [A]
    install.ok("rollback")
    assert install.running() == [B]


@pytest.mark.parametrize(
    ("when", "then"), [("before", "start"), ("before", "update"), ("after", "update"), ("after", "rollback"), ("after", "stop")]
)
def test_an_update_interrupted_at_any_step_is_undone(install, when, then):
    install.ok("update", B)
    clean = install.docker.parent / "clean"
    shutil.copytree(install.dir, clean)
    docker = (install.docker / "state.json").read_text()
    for step in ("run", "pause", "unpause", "create", "stop", "start"):
        shutil.rmtree(install.dir)
        shutil.copytree(clean, install.dir)
        (install.docker / "state.json").write_text(docker)
        install.set(".env", MARGINALIA_FETCH_MODEL=1)
        install.patch(kill=[when, step])
        assert install.run("update", C).returncode != 0
        assert install.state()["kill"] is None, step
        assert install.current["image"] == B
        install.ok(*([then, C] if then == "update" else [then]))
        assert install.running() == {"update": [C], "rollback": [A], "start": [B], "stop": []}[then], step
        assert install.read(".state")["NEXT"] == ""


@pytest.mark.parametrize("step", ["network", "create", "start"])
@pytest.mark.parametrize("when", ["before", "after"])
def test_an_interrupted_setup_can_be_repeated(tmp_path, when, step):
    install = Install(tmp_path, ready=False)
    install.patch(kill=[when, step])
    assert install.run("setup", A).returncode != 0
    install.ok("setup", A)
    assert install.running() == [A]


def test_a_copy_of_an_unfinished_setup_does_not_join_the_network(tmp_path):
    install = Install(tmp_path, ready=False)
    install.patch(kill=["before", "create"])
    assert install.run("setup", A).returncode != 0
    assert set(install.read(".state")) == {"NETWORK"}
    original = install.dir
    copied_directory(install, tmp_path)
    install.set(".env", MARGINALIA_PORT=18998)
    assert "copy" in install.refused("setup", A)
    install.dir = original
    install.patch(fail="network inspect")
    install.refused("setup", A)
    install.patch(fail=None)
    install.ok("setup", A)
    assert len(install.state()["networks"]) == 1


def test_a_file_that_happens_to_be_called_images_is_left_alone(tmp_path):
    install = Install(tmp_path, ready=False)
    (install.dir / "images").write_text("holiday")
    install.patch(fail="create")
    assert install.run("setup", A).returncode != 0
    install.patch(fail=None)
    install.ok("setup", A)
    assert (install.dir / "images").read_text() == "holiday"


def test_a_copy_made_of_hard_links_writes_nothing_into_the_original(install, tmp_path):
    copy = tmp_path / "copy"
    shutil.copytree(install.dir, copy, copy_function=os.link)
    before = install.files()
    (copy / ".state").unlink()
    install.dir = copy
    install.set(".env.new", **{**install.read(".env"), "MARGINALIA_PORT": 18998})
    (copy / ".env.new").replace(copy / ".env")
    for command in (["setup", B], ["new-password"], ["backup"], ["update", C]):
        install.ok(*command)
    install.dir = tmp_path / "install"
    assert install.files() == before


def test_only_one_command_changes_the_installation_at_a_time(install):
    with subprocess.Popen(["flock", str(install.dir / ".lock"), "cat"], stdin=subprocess.PIPE) as holder:
        probe = ["flock", "--nonblock", str(install.dir / ".lock"), "true"]
        while subprocess.run(probe, check=False).returncode == 0:
            pass  # until the holder has the lock
        assert "Another" in install.refused("update", B)
        holder.stdin.close()


def test_taking_the_lock_empties_nothing(tmp_path):
    install = Install(tmp_path, ready=False)
    other = tmp_path / "other.txt"
    other.write_text("keep")
    os.link(other, install.dir / ".lock")
    install.ok("setup", A)
    install.ok("stop")
    assert other.read_text() == "keep"


# Images come in under a name made from their content.


def archive(install, tag=f"marginalia:{'1' * 24}", number="1" * 64, manifest="2" * 64, more=(), loads=None):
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
    install.patch(archive=[tag, loads or f"sha256:{number}"])
    return tag


def loaded(install):
    return any(line.startswith("load") for line in install.log())


def test_an_archive_is_loaded_and_run_by_its_id(install):
    archive(install)
    install.ok("update", "marginalia.tar")
    assert install.running() == [f"sha256:{'1' * 64}"]


@pytest.mark.parametrize("digit", ["1", "2"])
def test_an_archive_that_is_loaded_already_is_used_as_it_is(install, digit):
    number = f"sha256:{digit * 64}"
    tag = archive(install)
    install.patch(images={tag: number}, known=[A, number])
    install.ok("update", "marginalia.tar")
    assert install.running() == [number] and not loaded(install)


def test_an_archive_never_replaces_or_stands_for_another_image(install):
    tag = archive(install)
    install.patch(images={tag: B})
    assert tag in install.refused("update", "marginalia.tar")
    assert not loaded(install)


@pytest.mark.parametrize("query", ["image ls", "info"])
def test_a_failed_query_does_not_count_as_absent(install, query):
    tag = archive(install)
    install.patch(images={tag: B}, fail=query)
    install.refused("update", "marginalia.tar")
    assert not loaded(install)


@pytest.mark.parametrize("tag", ["marginalia:second", "somebody/else:1"])
def test_an_archive_with_other_names_is_refused(install, tag):
    archive(install, more=[{"Config": f"blobs/sha256/{'4' * 64}", "RepoTags": [tag], "Layers": []}])
    install.refused("update", "marginalia.tar")
    archive(install, tag=tag)
    install.refused("update", "marginalia.tar")
    assert not loaded(install)


def test_an_image_that_is_not_the_archives_is_not_started(install):
    archive(install, loads=C)
    assert install.run("update", "marginalia.tar").returncode != 0
    assert install.running() == [A] and len(install.state()["containers"]) == 1


def test_too_little_space_refuses_the_update_and_lists_what_could_go(install):
    install.ok("backup")
    archive(install)
    install.set(".env", MARGINALIA_UPDATE_FREE_GB=10**6)
    message = install.refused("update", "marginalia.tar")
    assert "GB free" in message and A in message and install.backups()[0].name in message
    assert not loaded(install)


def test_an_unreadable_free_space_stops_the_command(install):
    df = install.docker / "bin" / "df"
    df.write_text("#!/bin/sh\nexit 1\n")
    df.chmod(0o755)
    assert "free space" in install.refused("update", B)


def test_status_marks_what_current_and_previous_use(install):
    install.set(".env", MARGINALIA_GPU=1, MARGINALIA_DRIVER_DIR="/driver")
    libraries = []
    for number, image in enumerate((A, B, C, A)):
        (install.dir / "gpu-requirements.txt").write_text(f"cublas=={number}\n")
        install.ok("update", image)
        libraries.append(Path(install.current["mounts"]["/opt/nvidia/lib"]).name)
    install.ok("rollback")  # now an older library than the newest is in use
    lines = [line.split() for line in install.ok("status").splitlines()]
    mark = lambda text: {line[0] for line in lines if line[-1] == text or line[1:2] == [text]}
    assert [mark(f"gpu/{name}") for name in libraries[:2]] == [{"old"}, {"old"}]
    lists = lines[next(i for i, line in enumerate(lines) if line[0] == "Images") :]
    assert {line[1]: line[0] for line in lists if line[1].startswith("sha256:")} == {A: "keep", B: "old", C: "keep"}
    kept = [line for line in lines if line[0] in {"current", "previous"}]
    assert {Path(line[-1]).name for line in kept} == set(libraries[2:])
    assert [line[0] for line in lines if line[-1] == f"gpu/{libraries[2]}"] == ["keep"]
    assert [line[0] for line in lines if line[-1] == f"gpu/{libraries[3]}"] == ["keep"]
    for query in ("ps", "container inspect", "image inspect"):
        install.patch(fail=query)
        assert install.run("status").returncode != 0


def test_status_calls_nothing_old_unless_the_recorded_containers_are_there(install, tmp_path):
    install.set(".env", MARGINALIA_GPU=1, MARGINALIA_DRIVER_DIR="/driver")
    for number, image in enumerate((B, C)):
        (install.dir / "gpu-requirements.txt").write_text(f"cublas=={number}\n")
        install.ok("update", image)
    install.ok("rollback")
    before, recorded = install.state(), install.read(".state")
    assert "Clear nothing" not in install.ok("status")

    def unsure(**changes):
        install.save({**before, **changes})
        files = install.files()
        result = install.run("status")
        output = result.stdout
        assert result.returncode != 0 and install.files() == files
        assert "Clear nothing" in output
        assert not re.search(r"^(old|keep) ", output, re.MULTILINE)
        assert len(re.findall(r"^unknown .* gpu/", output, re.MULTILINE)) == 2

    unsure(containers=[], networks=[], images={})  # another, empty Docker
    for name in ("CURRENT", "PREVIOUS"):
        unsure(containers=[c for c in before["containers"] if c["id"] != recorded[name]])
        moved = [{**c, "mounts": {**c["mounts"], "/data/courses": "/elsewhere"}} if c["id"] == recorded[name] else c for c in before["containers"]]
        unsure(containers=moved)
    install.write(".state", {**recorded, "CURRENT": ""})
    unsure()
    (install.dir / ".state").unlink()
    unsure()


@pytest.mark.parametrize("answer", ["none", "complete"])
def test_status_calls_nothing_old_when_any_single_step_fails(install, tmp_path, answer):
    """Every program that status runs fails once, before or after printing its answer."""
    install.set(".env", MARGINALIA_GPU=1, MARGINALIA_DRIVER_DIR="/driver")
    for number, image in enumerate((B, C, A)):
        (install.dir / "gpu-requirements.txt").write_text(f"cublas=={number}\n")
        install.ok("update", image)
    install.ok("rollback")
    install.ok("stop")
    calls, fail_at, shims = tmp_path / "calls", tmp_path / "fail_at", install.docker / "bin"
    (shims / "docker").rename(tmp_path / "docker-real")
    tools = ["docker", "cat", "sed", "grep", "du", "tail", "head", "tr", "cut", "sort", "paste", "awk", "flock"]
    for tool in tools:
        real = tmp_path / "docker-real" if tool == "docker" else shutil.which(tool)
        (shims / tool).write_text(
            f"#!/bin/bash\necho {tool} >>{calls}\nmapfile -t made <{calls}\nfail_at=$(<{fail_at})\n"
            f"[[ ${{#made[@]}} == $fail_at ]] || exec {real} \"$@\"\n"
            + (f'{real} "$@"\n' if answer == "complete" else "")
            + "exit 1\n"
        )
        (shims / tool).chmod(0o755)
    fail_at.write_text("0")
    calls.write_text("")
    healthy = install.ok("status")
    steps = calls.read_text().split()
    assert {"docker", "du"} <= set(steps) and "\nold " in healthy and "\nkeep " in healthy
    for number, tool in enumerate(steps, 1):
        fail_at.write_text(str(number))
        calls.write_text("")
        result = install.run("status")
        assert result.returncode != 0, (number, tool)
        assert not re.search(r"^(old|keep) ", result.stdout, re.MULTILINE), (number, tool)


def test_an_interrupted_rollback_shows_both_roles_in_one_line(install):
    install.ok("update", B)
    install.patch(kill=["after", "stop"])
    assert install.run("rollback").returncode != 0
    previous = install.read(".state")["PREVIOUS"]
    lines = install.ok("status").splitlines()
    assert [line.split()[:2] for line in lines if previous in line] == [["previous,next", previous]]
    assert "previous" not in lines


@pytest.mark.parametrize("query", ["network inspect", "container inspect --format {{.Image}}"])
def test_an_answer_from_a_query_that_failed_does_not_count(install, query):
    install.patch(fail_late=query)
    install.refused("update")


def smoke(install, tmp_path):
    env = {**os.environ, "PATH": f"{install.docker / 'bin'}:{os.environ['PATH']}", "FAKE_DOCKER": str(install.docker)}
    command = ["bash", DEPLOY / "smoke.sh", A]
    subprocess.run(command, env={**env, "TMPDIR": str(tmp_path)}, capture_output=True, text=True, check=False)
    return [line for line in install.log() if line.startswith("image rm")]


def test_smoke_removes_its_images_only_after_an_answer_that_succeeded(install, tmp_path):
    install.patch(built=B, fail_late="image inspect")
    assert not smoke(install, tmp_path)
    install.patch(fail_late=None)
    assert smoke(install, tmp_path)


def test_smoke_keeps_an_image_it_may_not_have_made(install, tmp_path):
    install.patch(built=B, images={"mine:1": B})
    env = {**os.environ, "PATH": f"{install.docker / 'bin'}:{os.environ['PATH']}", "FAKE_DOCKER": str(install.docker)}
    result = subprocess.run(
        ["bash", DEPLOY / "smoke.sh", A], env={**env, "TMPDIR": str(tmp_path)}, capture_output=True, text=True, check=False
    )
    assert result.returncode != 0  # the stand-in cannot save an image, which leads straight to the clean-up
    assert "build" in " ".join(install.log()) and not any(line.startswith("image rm") for line in install.log())


def test_build_refuses_a_name_that_is_taken_or_cannot_be_checked(install, tmp_path):
    work = tmp_path / "repo"
    (work / "deploy").mkdir(parents=True)
    shutil.copy(DEPLOY / "build.sh", work / "deploy")
    git = ["git", "-c", "user.name=t", "-c", "user.email=t@example.com", "-C", str(work)]
    for command in (["init", "-q"], ["add", "."], ["commit", "-qm", "x"]):
        subprocess.run([*git, *command], check=True)
    env = {**os.environ, "PATH": f"{install.docker / 'bin'}:{os.environ['PATH']}", "FAKE_DOCKER": str(install.docker)}
    build = lambda: subprocess.run(["bash", work / "deploy" / "build.sh"], env=env, capture_output=True, text=True, check=False)
    tag = f"marginalia:{'b' * 24}"
    for state in ({"images": {tag: A}}, {"images": {}, "fail": "image ls"}):
        install.patch(built=B, **state)
        assert build().returncode != 0
        assert install.state()["images"] == state["images"]
    install.patch(fail=None)
    assert build().stdout == f"{tag}\n"
    assert install.state()["images"] == {tag: B}


# Password and backups.


def test_new_password_reports_a_failed_restart(install):
    install.patch(restart_code=17)
    result = install.run("new-password")
    assert result.returncode != 0
    assert "may still work" in result.stderr
    assert (install.dir / "auth" / "password").read_text() not in result.stdout + result.stderr


def test_new_password_reports_an_unhealthy_restart(install):
    install.patch(unhealthy=True)
    assert install.run("new-password").returncode != 0


def test_new_password_succeeds_after_a_real_restart(install):
    before = (install.dir / "auth" / "password").read_text()
    output = install.ok("new-password")
    password = install.dir / "auth" / "password"
    assert install.current["started"] == 2
    assert password.stat().st_mode & 0o777 == 0o600
    assert password.read_text() != before and password.read_text() not in output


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


def restore(backup, target, *copy):
    subprocess.run(["tar", "-xpzf", backup / "data.tar.gz", "-C", target, "courses"], check=True)
    subprocess.run([*copy, f"{backup}/media/.", target], check=True)


def digest(folder):
    files = sorted(p for p in folder.rglob("*") if p.is_file())
    return hashlib.sha256(b"".join(str(p).encode() + p.read_bytes() for p in files)).hexdigest()


def test_backup_restores_recordings_and_voiceprints_with_private_modes(install):
    names, recording = fill_courses(install)
    install.clear_log()
    install.ok("backup")
    [backup] = install.backups()
    for path in [install.dir / "backups", backup, *(p for p in backup.rglob("*") if p.is_file())]:
        assert path.stat().st_mode & 0o077 == 0, path
    target = install.dir / "restored"
    target.mkdir(mode=0o700)
    restore(backup, target, "cp", "-a")
    restored = {str(p.relative_to(target / "courses")) for p in (target / "courses").rglob("*") if p.is_file()}
    assert restored == names - {"demo/materials/slides.pptx", "demo/generated/decks/deck/slides/001.webp"}
    voice = target / "courses" / ".recordings" / "voiceprints.json"
    assert voice.stat().st_mode & 0o777 == 0o600
    listing = subprocess.run(["tar", "-tzf", backup / "data.tar.gz"], check=True, capture_output=True, text=True).stdout
    assert "auth" not in listing
    media = backup / "media" / "courses" / "demo" / "materials" / f"rec-{recording}.webm"
    assert media.samefile(install.dir / "courses" / "demo" / "materials" / f"rec-{recording}.webm")  # no extra space
    assert install.current["status"] == "running"
    assert [line.split()[0] for line in install.log() if "pause" in line] == ["pause", "unpause"]


def test_restoring_in_place_leaves_the_chosen_backup_as_it_was(install):
    _, recording = fill_courses(install)
    install.ok("backup")
    [chosen] = install.backups()
    before = digest(chosen)
    courses = install.dir / "courses"
    note = courses / "demo" / "notes" / "deck" / "001.md"
    kept, lost = courses / ".recordings" / recording / "chunks" / "0", courses / "demo" / "materials" / f"rec-{recording}.webm"
    times = kept.stat().st_mtime_ns, lost.stat().st_mtime_ns
    for n in range(2):
        note.write_text(f"changed {n}")
        install.ok("backup")
    lost.unlink()
    restore(chosen, install.dir, "rsync", "-a", "--ignore-existing")
    assert (kept.stat().st_mtime_ns, lost.stat().st_mtime_ns) == times
    assert note.read_text() == "demo/notes/deck/001.md"
    lost.write_text("a restored file is a copy")
    assert digest(chosen) == before


def test_failed_backup_stops_the_update(install):
    fill_courses(install)
    (install.dir / "courses" / "demo" / "notes" / "deck" / "002.md").write_bytes(os.urandom(300_000))
    result = install.run("update", B, preexec_fn=lambda: resource.setrlimit(resource.RLIMIT_FSIZE, (100_000, 100_000)))
    assert result.returncode != 0
    assert install.running() == [A]
    assert [b.suffix for b in install.backups()] == [".partial"]  # listed by status, never taken for a backup


def test_no_backup_is_published_when_the_container_state_is_unknown(install):
    fill_courses(install)
    query = "container inspect --format {{.State.Status}} "
    install.clear_log()
    install.ok("backup")
    asked = sum(line.startswith(query) for line in install.log())
    assert asked
    for skip in range(asked):
        install.patch(fail=query, fail_after=skip)
        result = install.run("backup")
        assert result.returncode != 0 and result.stderr
        assert len([b for b in install.backups() if b.suffix != ".partial"]) == 1


def test_no_backup_while_the_container_may_restart(install):
    state = install.state()
    state["containers"][0]["status"] = "restarting"
    install.save(state)
    assert "restarting" in install.refused("backup")


def test_no_backup_is_published_when_a_recording_cannot_be_copied(install):
    fill_courses(install)
    stub = install.docker / "bin" / "cp"
    stub.write_text("#!/bin/sh\nexit 1\n")
    stub.chmod(0o755)
    assert install.run("backup").returncode != 0
    assert [b.suffix for b in install.backups()] == [".partial"]
    assert install.current["status"] == "running"


def test_each_gpu_library_gets_its_own_directory(install):
    downloads = lambda: sum("-m pip install" in line for line in install.log())
    install.set(".env", MARGINALIA_GPU=1, MARGINALIA_DRIVER_DIR="/driver")
    install.patch(kill=["after", "run"])  # an unfinished download is never used
    assert install.run("update", B).returncode != 0
    install.ok("update", B)
    install.ok("update", C)
    assert downloads() == 2
    first = install.current["mounts"]["/opt/nvidia/lib"]
    (install.dir / "gpu-requirements.txt").write_text("cublas==2\n")
    install.ok("update", A)
    assert downloads() == 3
    assert install.current["mounts"]["/opt/nvidia/lib"] != first and Path(first).is_dir()
