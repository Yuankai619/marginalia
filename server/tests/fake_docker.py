#!/usr/bin/env python3
"""A stand-in for the docker CLI with containers and images in a JSON file, for test_deploy_script.py."""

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


def finish(code=0):
    (root / "state.json").write_text(json.dumps(state))
    sys.exit(code)


def setting(name):
    lines = Path(".env").read_text().splitlines() if Path(".env").exists() else []
    values = dict(line.split("=", 1) for line in lines if "=" in line)
    return os.environ.get(name) or values.get(name)


def flag(name, default=None):
    return args[args.index(name) + 1] if name in args else default


def find(key):
    return next((c for c in state["containers"] if key in (c["id"], c["name"])), None)


def render(template, fields):
    print(re.sub(r"\{\{(.+?)\}\}", lambda m: str(fields.get(m[1].strip(), "")), template))


if args[0] == "compose":
    project = flag("--project-name") or setting("COMPOSE_PROJECT_NAME") or "marginalia"
    mine = next((c for c in state["containers"] if c["project"] == project), None)
    if "up" in args:
        image = setting("MARGINALIA_IMAGE")
        if state.get("kill_on_up"):  # the terminal goes away before docker did anything
            state["kill_on_up"] = False
            (root / "state.json").write_text(json.dumps(state))
            os.kill(os.getppid(), signal.SIGKILL)
            sys.exit(1)
        if "--remove-orphans" in args:
            state["containers"] = [c for c in state["containers"] if c["project"] != project or c is mine]
        if not mine:
            mine = {"id": f"id-{project}", "name": "marginalia", "project": project, "dir": os.getcwd()}
            state["containers"].append(mine)
        mine.update(image=image, status="running", health="unhealthy" if "broken" in image else "healthy")
        mine["restarts"] = 9 if "broken" in image else 0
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
elif args[0] in {"pause", "unpause"}:
    find(args[1])["status"] = "paused" if args[0] == "pause" else "running"
elif args[0] == "inspect":
    c = find(args[-1]) or finish(1)
    render(flag("--format"), {
        ".State.Health.Status": c["health"], ".State.Status": c["status"], ".RestartCount": c["restarts"],
        ".Config.Image": c["image"], 'index .Config.Labels "com.docker.compose.project.working_dir"': c["dir"],
    })  # fmt: skip
elif args[:2] == ["image", "inspect"]:
    if args[-1] not in state["images"]:
        print()
        finish(1)
    render(flag("--format", ""), {".Id": state["images"][args[-1]]})
elif args[:2] == ["image", "ls"]:
    print("\n".join(state["images"]))
elif args[:2] == ["image", "rm"]:
    state["images"].pop(args[2], None) or finish(1)
elif args[0] == "tag":
    state["images"][args[2]] = state["images"][args[1]]
elif args[0] == "load":
    state["images"]["marginalia:from-tar"] = "sha-tar"
finish()
