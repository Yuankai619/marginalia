#!/usr/bin/env bash
# Manage one Marginalia installation: this directory, plus containers, images and a network named after its project.
# Other installations and other people's Docker objects are never touched, whatever they are called.
set -euo pipefail
umask 077
cd "$(dirname "$(readlink -f "$0")")"
unset "${!MARGINALIA_@}" "${!COMPOSE_@}" # settings come from .env, not from the caller's shell

usage() {
  cat <<'TEXT'
Usage: ./marginalia.sh <command>
  setup <image>    First install: settings, password, GPU libraries, models, start
  update <image>   Switch to another image; returns to the current one if it does not become healthy
  rollback         Switch back to the previous image
  start | stop | restart | status | logs
  claude-login     Sign in to Claude (interactive)
  new-password     Replace the login password and end every session
  unlock           Accept the right password for 10 minutes while too many failed logins block everyone
  backup           Save notes, transcripts, recordings and settings into backups/ (keeps the newest 7)
<image> is a file made by build.sh, or the name of a loaded image such as marginalia:1a2b3c4d5e6f.
TEXT
}

die() { echo "$*" >&2; exit 1; }
setting() { [[ ! -f .env ]] || sed -n "s/^$1=//p" .env | tail -n 1; }

put() { # put NAME VALUE [NAME VALUE...]: replace settings together, or not at all
  local next
  next="$(mktemp .env.XXXXXX)"
  [[ ! -f .env ]] || cat .env >"$next"
  while [[ $# -gt 0 ]]; do
    sed -i "/^$1=/d" "$next"
    echo "$1=$2" >>"$next"
    shift 2
  done
  mv "$next" .env
}

compose() {
  local files=(--file compose.yaml)
  [[ "$(setting MARGINALIA_GPU)" != 1 ]] || files+=(--file compose.gpu.yaml)
  docker compose --project-name "$project" --project-directory "$PWD" "${files[@]}" "$@"
}

find_container() { # sets $container, empty when there is none
  local owner
  container="$(compose ps --all --quiet app)"
  [[ -n "$container" ]] || return 0
  owner="$(docker inspect --format '{{index .Config.Labels "com.docker.compose.project.working_dir"}}' "$container")"
  [[ "$owner" == "$PWD" ]] || die "$project belongs to $owner. For a separate installation, start from an empty directory."
}

state() { docker inspect --format "{{$1}}" "$container"; }

wait_healthy() {
  local now
  find_container
  for _ in $(seq 60); do
    now="$(docker inspect --format '{{.State.Health.Status}} {{.State.Status}} {{.RestartCount}}' "$container")" || return 1
    [[ "$now" != healthy\ running\ * ]] || return 0
    [[ "$now" =~ \ [0-2]$ ]] || return 1 # crash loop
    sleep 2
  done
  return 1
}

up() { compose up --detach && wait_healthy; }

image_id() { # docker prints an empty line for a missing image
  local id
  id="$(docker image inspect --format '{{.Id}}' "$1" 2>/dev/null)" && echo "$id"
}

adopt() { # give an image this installation's own tag, in $candidate, and remember that we made it
  local source="$1" id loaded=
  if [[ -f "$source" ]]; then
    source="$(tar --extract --to-stdout --file "$source" manifest.json | grep -o '"marginalia:[A-Za-z0-9._-]*"' | head -n 1 | tr -d '"')" ||
      die "$1 is not an image made by build.sh."
    if ! image_id "$source" >/dev/null; then # a tag that already exists may be somebody else's: use it, never replace it
      docker load --input "$1" >/dev/null
      loaded=1
    fi
  fi
  [[ "$source" == marginalia:* || "$source" == "$project":* ]] || die "The image must be a file or be named marginalia:<version>."
  id="$(image_id "$source")" || die "Image $source is not loaded."
  candidate="$project:${source##*:}"
  if [[ "$source" != "$candidate" ]]; then
    [[ "$(image_id "$candidate" || echo "$id")" == "$id" ]] || die "$candidate already names a different image."
    grep -qxF "$candidate $id" images 2>/dev/null || echo "$candidate $id" >>images
    docker tag "$source" "$candidate"
    [[ -z "$loaded" ]] || docker image rm "$source" >/dev/null # only the tag; $candidate keeps the image
  fi
}

remove_old_images() { # only tags recorded by adopt, only while they still name the same image
  local tag id next
  next="$(mktemp .images.XXXXXX)"
  while read -r tag id; do
    if [[ "$tag" == "$(setting MARGINALIA_IMAGE)" || "$tag" == "$(setting MARGINALIA_PREVIOUS)" ]]; then
      echo "$tag $id" >>"$next"
    elif [[ "$(image_id "$tag")" == "$id" ]]; then
      docker image rm "$tag" >/dev/null || echo "$tag $id" >>"$next"
    fi
  done <images
  mv "$next" images
}

write_password() {
  local next
  next="$(mktemp auth/.password.XXXXXX)" # mode 0600
  head -c 24 /dev/urandom | base64 | tr '+/' '-_' >"$next"
  mv "$next" auth/password
}

one_off() { # run a tool from the image with nothing but the given mounts
  docker run --rm --name "$project-setup-$$" --user "$(id -u):$(id -g)" --cap-drop ALL \
    --security-opt no-new-privileges:true --cpus 4 --memory 4g "$@"
}

fetch_gpu_libraries() { # again only when the list changed; the running container keeps the old directory until it restarts
  [[ "$(setting MARGINALIA_GPU)" == 1 ]] || return 0
  ! cmp --silent gpu-requirements.txt gpu/installed.txt || return 0
  local keep free
  keep="$(setting MARGINALIA_MIN_FREE_GB)"
  free="$(df --output=avail --block-size=1G . | tail -n 1)"
  [[ $((free - 6)) -ge "${keep:-20}" ]] || die "The CUDA libraries need 6 GB for a moment, more than MARGINALIA_MIN_FREE_GB allows."
  echo "Downloading CUDA libraries (about 1.7 GB, 3 GB unpacked)"
  rm -rf gpu.next gpu.old
  mkdir gpu.next
  # Through tmp/: the default would fill the container layer on the system disk.
  one_off --volume "$PWD/gpu.next:/gpu" --volume "$PWD/tmp:/data/tmp" \
    --volume "$PWD/gpu-requirements.txt:/requirements.txt:ro" --entrypoint /usr/local/bin/python "$candidate" \
    -m pip install --no-cache-dir --no-deps --require-hashes --only-binary :all: --target /gpu --requirement /requirements.txt
  cp gpu-requirements.txt gpu.next/installed.txt
  mv gpu gpu.old
  mv gpu.next gpu
  rm -rf gpu.old
}

fetch_models() { # the exact files this image expects; quick when they are already here
  [[ "$(setting MARGINALIA_FETCH_MODEL)" != 0 ]] || return 0
  echo "Checking the speech and speaker models (about 1.7 GB on first use)"
  one_off --volume "$PWD/models:/data/models" "$candidate" python /app/fetch_models.py
}

free_port() {
  local port
  for port in $(seq 18980 19080); do
    if ! (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null; then echo "$port"; return; fi
  done
  die "No free port between 18980 and 19080."
}

setup() {
  local dir
  [[ "$(id -u)" != 0 ]] || die "Run this as a normal user."
  adopt "$1"
  [[ -z "$container" || "$(state .Config.Image)" == "$candidate" ]] || die "Already installed. Use: ./marginalia.sh update <image>"
  mkdir -p courses home models auth tmp gpu backups
  [[ -s auth/password ]] || write_password
  put MARGINALIA_IMAGE "$candidate" MARGINALIA_UID "$(id -u)" MARGINALIA_GID "$(id -g)"
  [[ -n "$(setting MARGINALIA_PORT)" ]] || put MARGINALIA_PORT "$(free_port)"
  if [[ -z "$(setting MARGINALIA_GPU)" ]]; then
    dir="$(dirname "$(ldconfig -p | sed -n 's/.*libcuda\.so\.1 (.*x86-64.*=> //p' | head -n 1)")"
    if [[ -c /dev/nvidia0 && -c /dev/nvidia-uvm && -e "$dir/libnvidia-ptxjitcompiler.so.1" ]]; then
      put MARGINALIA_DRIVER_DIR "$dir" MARGINALIA_GPU 1
    else
      put MARGINALIA_GPU 0
    fi
  fi
  fetch_gpu_libraries
  fetch_models
  up || die "The container did not become healthy. See: ./marginalia.sh logs"
  echo "Running on http://127.0.0.1:$(setting MARGINALIA_PORT)"
  echo "Login password file: $PWD/auth/password"
}

switch() { # .env names the new image only once it is healthy; .pending marks everything in between
  local image="$1" current
  current="$(setting MARGINALIA_IMAGE)"
  [[ "$image" != "$current" ]] || die "$image is already running."
  echo "$image" >.pending
  if MARGINALIA_IMAGE="$image" up; then
    put MARGINALIA_IMAGE "$image" MARGINALIA_PREVIOUS "$current"
    rm .pending
    echo "Now running $image (previous: $current)"
    return
  fi
  echo "$image did not become healthy; its last log lines:" >&2
  docker logs --tail 20 "$container" >&2 || true
  up || die "Returning to $current failed as well."
  rm .pending
  die "Returned to $current."
}

recover() { # finish what an interrupted command left behind
  rm -rf -- backups/.partial-*
  [[ -d gpu || ! -d gpu.old ]] || mv gpu.old gpu
  [[ -z "$container" || "$(state .State.Status)" != paused ]] || docker unpause "$container" >/dev/null
  if [[ -f .pending && "$1" != stop ]]; then
    echo "An update was interrupted; returning to $(setting MARGINALIA_IMAGE)" >&2
    if up; then rm .pending; else echo "It did not become healthy. See: ./marginalia.sh logs" >&2; fi
  fi
}

partial='' paused=''
end_backup() {
  [[ -z "$paused" ]] || docker unpause "$container" >/dev/null
  paused=''
  [[ -z "$partial" ]] || rm -rf -- "$partial"
  partial=''
}

backup() { # <time>/data.tar.gz holds small files; <time>/media holds recordings as hard links, which take no extra space
  local target kept
  chmod 700 backups
  trap end_backup EXIT
  trap 'exit 1' INT TERM HUP
  while target="backups/$(date +%Y%m%d-%H%M%S)"; [[ -e "$target" ]]; do sleep 1; done
  partial="$(mktemp -d backups/.partial-XXXXXX)" # mode 0700, which also covers the links below it
  mkdir "$partial/media"
  if [[ -n "$container" && "$(state .State.Status)" == running ]]; then
    paused=1 # a few seconds in which no file changes; requests wait
    docker pause "$container" >/dev/null
  fi
  # A recording exists nowhere else. Other uploads can be supplied again, and everything excluded below rebuilt or
  # already deleted (.trash).
  find courses -regextype posix-extended -type f \
    \( -regex 'courses/[^/.][^/]*/materials/rec-[0-9a-f]{32}\.[^/]+' -o -regex 'courses/\.recordings/[^/]+/chunks/[^/]+' \) -print0 |
    xargs --null --no-run-if-empty cp --link --parents --target-directory "$partial/media"
  tar --create --gzip --file "$partial/data.tar.gz" \
    --exclude='courses/*/materials' --exclude='courses/.recordings/*/chunks' \
    --exclude='courses/*/generated/decks/*/slides' --exclude='courses/*/generated/decks/*/thumbs' \
    --exclude='courses/*/generated/decks/*/deck.pdf' --exclude='courses/*/generated/videos/*/frames.npz' \
    --exclude='courses/*/generated/videos/*/audio.wav' --exclude='courses/*/generated/export' --exclude='courses/.trash' courses .env
  mv --no-target-directory "$partial" "$target"
  partial=''
  end_backup
  mapfile -t kept < <(find backups -mindepth 1 -maxdepth 1 -type d -regex 'backups/[0-9]+-[0-9]+' | sort --reverse)
  [[ ${#kept[@]} -le 7 ]] || rm -rf -- "${kept[@]:7}"
  echo "$PWD/$target"
}

new_password() {
  write_password
  echo "New password written to $PWD/auth/password"
  { compose restart && wait_healthy; } ||
    die "The server did not restart, so the old password and sessions may still work. Run: ./marginalia.sh restart"
}

command="${1:-}"
case "$command" in
  '' | help | --help) usage; exit ;;
  setup | update) [[ -n "${2:-}" ]] || die "Usage: ./marginalia.sh $command <image>" ;;
  rollback | start | stop | restart | status | logs | claude-login | new-password | unlock | backup) ;;
  *) usage >&2; exit 1 ;;
esac

case "$command" in
  status | logs | claude-login | unlock) ;;
  *)
    exec 9>.lock
    flock --nonblock 9 || die "Another marginalia.sh command is changing this installation."
    ;;
esac

project="$(setting COMPOSE_PROJECT_NAME)"
if [[ -z "$project" ]]; then
  [[ "$command" == setup ]] || die "Run ./marginalia.sh setup <image> first."
  project="marginalia-$(od -An -N4 -tx4 /dev/urandom | tr -d ' ')"
  put COMPOSE_PROJECT_NAME "$project"
fi
[[ "$project" =~ ^marginalia-[a-z0-9]+$ ]] || die "COMPOSE_PROJECT_NAME in .env is not valid."
container=''
[[ -z "$(setting MARGINALIA_IMAGE)" ]] || find_container # before the first setup there is nothing to find

case "$command" in
  status | logs | claude-login | unlock | setup) ;;
  *) recover "$command" ;;
esac
case "$command" in
  setup) setup "$2" ;;
  update) adopt "$2"; fetch_gpu_libraries; fetch_models; backup; switch "$candidate"; remove_old_images ;;
  rollback) [[ -n "$(setting MARGINALIA_PREVIOUS)" ]] || die "There is no previous image."; switch "$(setting MARGINALIA_PREVIOUS)" ;;
  start) up ;;
  stop) compose stop ;;
  restart) compose restart && wait_healthy ;;
  status)
    [[ ! -f .pending ]] || echo "An update was interrupted. Run ./marginalia.sh start to return to $(setting MARGINALIA_IMAGE)."
    compose ps --all
    [[ -z "$container" ]] || docker stats --no-stream "$container"
    ;;
  logs) docker logs --tail "${2:-100}" "${container:?There is no container}" ;;
  claude-login) docker exec --interactive --tty "${container:?There is no container}" claude auth login ;;
  new-password) new_password ;;
  unlock) touch auth/unlock; echo "For 10 minutes the right password works even while logins are blocked." ;;
  backup) backup ;;
esac
