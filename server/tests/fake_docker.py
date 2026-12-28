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
line = " ".join(args)
with (root / "log").open("a") as log:
    log.write(line + "\n")


def finish(code=0):
    (root / "state.json").write_text(json.dumps(state))
    if state["kill"] == ["after", args[0]]:
        kill()
    if state["fail_late"] and line.startswith(state["fail_late"]):
        code = 1  # after printing a complete answer
    sys.exit(code)


def kill():
    """The terminal goes away: the script ends without running its traps."""
    state["kill"] = None
    (root / "state.json").write_text(json.dumps(state))
    os.kill(os.getppid(), signal.SIGKILL)
    sys.exit(1)


def new_id():
    state["count"] += 1
    return hashlib.sha256(str(state["count"]).encode()).hexdigest()


def flag(name):
    return args[args.index(name) + 1]


def container(key):
    """By full ID, short ID or name, like docker."""
    found = [c for c in state["containers"] if c["name"] == key or c["id"].startswith(key)]
    return found[0] if found else finish(1)


def image(key):
    found = state["images"].get(key, key)
    return found if found in state["known"] else finish(1)


def start(c):
    bad = c["image"] in state["bad"] or state["unhealthy"]
    c.update(status="running", health="unhealthy" if bad else "healthy", restarts=9 if bad else 0, started=c["started"] + 1)


if state["fail"] and line.startswith(state["fail"]):
    if not state["fail_after"]:
        sys.exit("fake docker: cannot connect")
    state["fail_after"] -= 1
if state["kill"] == ["before", args[0]]:
    kill()
match args:
    case ["info", *_]:
        print(root)
    case ["ps", *_]:
        for c in state["containers"]:
            if "--filter" not in args or flag("--filter") == f"label=io.marginalia.directory={c['dir']}":
                print(c["id"] if "--quiet" in args else f"{c['id'][:12]} {c['status']}")
    case ["container", "inspect", "--format", template, key]:
        c = container(key)
        mount = lambda m: c["mounts"].get(m[1], "")
        text = re.sub(r'\{\{range \.Mounts\}\}\{\{if eq \.Destination "(.+?)"\}\}.*?\{\{end\}\}\{\{end\}\}', mount, template)
        fields = {".Id": "id", ".Image": "image", ".State.Status": "status", ".State.Health.Status": "health", ".RestartCount": "restarts"}
        print(re.sub(r"\{\{(.+?)\}\}", lambda m: str(c[fields[m[1]]]), text))
    case ["start" | "restart" as verb, key]:
        if verb == "restart" and state["restart_code"]:
            finish(state["restart_code"])
        if container(key)["status"] != "running" or verb == "restart":
            start(container(key))
    case ["stop", key]:
        if container(key)["status"] != "created":
            container(key)["status"] = "exited"
    case ["pause" | "unpause" as verb, key]:
        container(key)["status"] = {"pause": "paused", "unpause": "running"}[verb]
    case ["create", *_, source]:
        mounts = dict(re.findall(r"source=([^,]+),target=([^, ]+)", line))
        state["containers"].append({
            "id": new_id(), "name": flag("--name"), "image": image(source), "status": "created", "started": 0, "health": "",
            "restarts": 0, "dir": flag("--label").split("=", 1)[1], "network": flag("--network"), "args": args,
            "mounts": {target: path for path, target in mounts.items()},
        })  # fmt: skip
        print(state["containers"][-1]["id"])
    case ["network", "create", *_]:
        state["networks"].append({"id": new_id(), "dir": flag("--label").split("=", 1)[1]})
        print(state["networks"][-1]["id"])
    case ["network", "inspect", *_, key]:
        found = [n for n in state["networks"] if n["id"].startswith(key)]
        print(found[0]["id"], found[0]["dir"]) if found else finish(1)
    case ["image", "ls", *_]:
        for tag, number in state["images"].items():
            print(tag, number)
    case ["image", "inspect", "--format", template, key] if "marginalia.smoke" in template:
        print(state["smoke"], list(state["images"].values()).count(image(key)))
    case ["image", "inspect", *_, key]:
        print(image(key))
    case ["load", *_]:
        tag, number = state["archive"]
        state["images"][tag] = number
        state["known"].append(number)
    case ["build", *_]:
        Path(flag("--iidfile")).write_text(state["built"])
        if args[-1] == "-":
            state["smoke"] = re.search(r"marginalia\.smoke=(\S+)", sys.stdin.read())[1]
    case ["tag", source, tag]:
        state["images"][tag] = source
    case ["run" | "logs" | "exec", *_] | ["image", "rm", *_]:
        pass
    case _:
        sys.exit(f"fake docker: {args}")
finish()
