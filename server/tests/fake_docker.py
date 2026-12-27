#!/usr/bin/env python3
"""A stand-in for the docker CLI with its objects in a JSON file, for test_deploy_script.py."""

import hashlib
import json
import os
import re
import signal
import sys
from pathlib import Path

root = Path(os.environ["FAKE_DOCKER"])
state = json.loads((root / "state.json").read_text())
args = sys.argv[1:]
with (root / "log").open("a") as log:
    log.write(" ".join(args) + "\n")

PROJECT = "com.docker.compose.project"
OWNER = "io.marginalia.install"


def finish(code=0):
    (root / "state.json").write_text(json.dumps(state))
    sys.exit(code)


def setting(name):
    lines = Path(".env").read_text().splitlines() if Path(".env").exists() else []
    values = dict(line.split("=", 1) for line in lines if "=" in line)
    return os.environ.get(name) or values.get(name)


def flag(name, default=None):
    return args[args.index(name) + 1] if name in args else default


def new_id():
    state["count"] = state.get("count", 0) + 1
    return hashlib.sha256(str(state["count"]).encode()).hexdigest()


def find(kind, key):
    return next((o for o in state[kind] if key in (o["id"], o["name"])), None) or finish(1)


def image(key):
    """An image by tag or ID; docker prints an empty line for one that does not exist."""
    number = state["images"].get(key, key)
    if number not in state["labels"]:
        print()
        finish(1)
    return {"id": number, "labels": state["labels"][number]}


def listed(kind):
    found = state[kind]
    for i, arg in enumerate(args):
        if arg != "--filter":
            continue
        key, value = args[i + 1].split("=", 1)
        if key == "label":
            name, _, wanted = value.partition("=")
            found = [o for o in found if o["labels"].get(name) == wanted]
        else:
            found = [o for o in found if re.search(value, o["name"])]
    for item in found:
        print(item["id"])


def render(template, thing):
    if "range" in template:  # the mount at a path, or the containers of a network
        wanted = re.search(r'\.Destination "(.+?)"', template)
        print(thing["mounts"].get(wanted[1], "") if wanted else " ".join(thing["containers"]))
        return
    fields = {
        ".Id": thing["id"], ".State.Health.Status": thing.get("health"), ".State.Status": thing.get("status"),
        ".RestartCount": thing.get("restarts"), ".Config.Image": thing.get("image"), ".Image": thing.get("image_id"),
    }  # fmt: skip

    def value(match):
        label = re.fullmatch(r'index (?:\.Config)?\.Labels "(.+)"', match[1].strip())
        return thing["labels"].get(label[1], "") if label else str(fields[match[1].strip()])

    print(re.sub(r"\{\{(.+?)\}\}", value, template))


def compose():
    project = flag("--project-name") or setting("COMPOSE_PROJECT_NAME") or "marginalia"
    mine = next((c for c in state["containers"] if c["labels"].get(PROJECT) == project), None)
    if "up" in args:
        tag = setting("MARGINALIA_IMAGE")
        if state.get("kill_on_up"):  # the terminal goes away before docker did anything
            state["kill_on_up"] = False
            (root / "state.json").write_text(json.dumps(state))
            os.kill(os.getppid(), signal.SIGKILL)
            sys.exit(1)
        owner = {OWNER: setting("MARGINALIA_INSTALL_ID")} if setting("MARGINALIA_INSTALL_ID") else {}
        labels = {PROJECT: project, f"{PROJECT}.working_dir": os.getcwd(), **owner}
        if not mine:
            mine = {"id": new_id(), "name": f"{project}-app-1"}
            state["containers"].append(mine)
        name = f"{project}_default"
        if not any(n["name"] == name for n in state["networks"]):
            state["networks"].append({"id": new_id(), "name": name, "labels": {PROJECT: project, **owner}})
        next(n for n in state["networks"] if n["name"] == name)["containers"] = [mine["id"]]
        bad = "broken" in tag
        mine.update(labels=labels, image=tag, image_id=image(tag)["id"], status="running", restarts=9 if bad else 0)
        mine.update(health="unhealthy" if bad else "healthy", mounts={"/data/courses": f"{os.getcwd()}/courses"})
        if setting("MARGINALIA_GPU") == "1":
            mine["mounts"]["/opt/nvidia/lib"] = f"{os.getcwd()}/gpu"
    elif "restart" in args:
        if state.get("restart_code"):
            finish(state["restart_code"])
        mine["started"] = mine.get("started", 0) + 1
        mine["health"] = state.get("health_after_restart", "healthy")
        mine["restarts"] = 9 if mine["health"] != "healthy" else 0
    elif "stop" in args:
        mine["status"] = "exited"
    elif "ps" in args and mine and "--quiet" in args:
        print(mine["id"])


match args:
    case ["compose", *_]:
        compose()
    case ["pause" | "unpause" | "stop" as verb, key]:
        find("containers", key)["status"] = {"pause": "paused", "unpause": "running", "stop": "exited"}[verb]
    case ["ps", *_]:
        listed("containers")
    case ["create", *_]:
        source = image(args[-1])
        owner = dict([flag("--label").split("=", 1)])
        made = {"id": new_id(), "name": flag("--name"), "labels": {**source["labels"], **owner}, "status": "created"}
        state["containers"].append(made)
        print(made["id"])
    case ["commit", *_, key]:
        number = f"sha256:{new_id()}"
        changes = dict(pair.split("=", 1) for pair in flag("--change").split()[1:])
        state["labels"][number] = {**find("containers", key)["labels"], **changes}
        print(number)
    case ["rm", key]:
        if find("containers", key)["status"] == "running":
            finish(1)
        state["containers"].remove(find("containers", key))
    case ["network", "ls", *_]:
        listed("networks")
    case ["network", "inspect", *_, key]:
        render(flag("--format"), find("networks", key))
    case ["network", "rm", key]:
        state["networks"].remove(find("networks", key))
    case ["image", "inspect", *_, key]:
        render(flag("--format", ""), image(key))
    case ["image", "ls", *_, key]:
        print("\n".join(number for tag, number in state["images"].items() if tag.split(":")[0] == key))
    case ["image", "rm", key]:
        state["images"].pop(key, None) or finish(1)
    case ["inspect", "--type", "image", *_, key]:
        render(flag("--format"), image(key))
    case ["inspect", *_, key]:
        render(flag("--format"), find("networks" if flag("--type") == "network" else "containers", key))
    case ["tag", source, tag]:
        state["images"][tag] = image(source)["id"]
    case ["load", *_]:
        tag, number = state["archive"]
        state["images"][tag] = number
        state["labels"].setdefault(number, {})
    case ["run" | "logs" | "stats" | "exec", *_]:
        pass
    case _:
        sys.exit(f"fake docker: {args}")
finish()
