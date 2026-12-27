#!/usr/bin/env bash
# Manage one Marginalia container. Everything it owns is named marginalia* and lives in this script's directory.
set -euo pipefail
umask 077
cd "$(dirname "$(readlink -f "$0")")"

usage() {
  cat <<'TEXT'
Usage: ./marginalia.sh <command>
  setup <image>    First install: settings, password, GPU libraries, speech model, start
  update <image>   Switch to another image; returns to the current one if it does not become healthy
  rollback         Switch back to the previous image
  start | stop | restart | status | logs
  claude-login     Sign in to Claude (interactive)
  new-password     Replace the login password and end every session
  backup           Archive notes, transcripts and settings into backups/ (keeps the newest 7)
TEXT
}

die() { echo "$*" >&2; exit 1; }
setting() { sed -n "s/^$1=//p" .env | tail -n 1; }

put() { # replace one setting without touching the others
  local next
  next="$(mktemp .env.XXXXXX)"
  { [[ ! -f .env ]] || grep -v "^$1=" .env || true; echo "$1=$2"; } >"$next"
  mv "$next" .env
}

compose() {
  local files=(--file compose.yaml)
  [[ "$(setting MARGINALIA_GPU)" != 1 ]] || files+=(--file compose.gpu.yaml)
  docker compose --project-directory . "${files[@]}" "$@"
}

check_image() {
  [[ "$1" == marginalia:* ]] || die "The image must be named marginalia:<version>."
  docker image inspect "$1" >/dev/null 2>&1 || die "Image $1 is not loaded. Run: docker load --input marginalia.tar"
}

wait_healthy() {
  local state
  for _ in $(seq 60); do
    state="$(docker inspect --format '{{.State.Health.Status}} {{.State.Status}} {{.RestartCount}}' marginalia)"
    [[ "$state" != healthy\ running\ * ]] || return 0
    [[ "$state" =~ \ [0-2]$ ]] || return 1 # crash loop
    sleep 2
  done
  return 1
}

up() { compose up --detach --remove-orphans && wait_healthy; }

write_password() {
  local next
  next="$(mktemp auth/.password.XXXXXX)" # mode 0600
  head -c 24 /dev/urandom | base64 | tr '+/' '-_' >"$next"
  mv "$next" auth/password
}

one_off() { # run a tool from the image with nothing but the given mounts
  docker run --rm --name "marginalia-setup-$$" --user "$(id -u):$(id -g)" --cap-drop ALL \
    --security-opt no-new-privileges:true --cpus 4 --memory 4g "$@"
}

free_port() {
  local port
  for port in $(seq 18980 19080); do
    if ! (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null; then echo "$port"; return; fi
  done
  die "No free port between 18980 and 19080."
}

setup() {
  local image="${1:-}" dir
  [[ -n "$image" ]] || die "Usage: ./marginalia.sh setup <image>"
  check_image "$image"
  [[ "$(id -u)" != 0 ]] || die "Run this as a normal user."
  mkdir -p courses home models auth tmp gpu backups
  [[ -s auth/password ]] || write_password
  put MARGINALIA_IMAGE "$image"
  put MARGINALIA_UID "$(id -u)"
  put MARGINALIA_GID "$(id -g)"
  [[ -n "$(setting MARGINALIA_PORT)" ]] || put MARGINALIA_PORT "$(free_port)"
  if [[ -z "$(setting MARGINALIA_GPU)" ]]; then
    dir="$(dirname "$(ldconfig -p | sed -n 's/.*libcuda\.so\.1 (.*x86-64.*=> //p' | head -n 1)")"
    if [[ -c /dev/nvidia0 && -c /dev/nvidia-uvm && -e "$dir/libnvidia-ptxjitcompiler.so.1" ]]; then
      put MARGINALIA_DRIVER_DIR "$dir"
      put MARGINALIA_GPU 1
    else
      put MARGINALIA_GPU 0
    fi
  fi
  if [[ "$(setting MARGINALIA_GPU)" == 1 && ! -d gpu/nvidia/cublas/lib ]]; then
    echo "Downloading CUDA libraries (about 0.4 GB, 0.6 GB unpacked)"
    # Through tmp/: the default would fill the container layer on the system disk.
    one_off --volume "$PWD/gpu:/gpu" --volume "$PWD/tmp:/data/tmp" \
      --volume "$PWD/gpu-requirements.txt:/requirements.txt:ro" --entrypoint /usr/local/bin/python "$image" \
      -m pip install --no-cache-dir --no-deps --require-hashes --only-binary :all: --target /gpu --requirement /requirements.txt
  fi
  echo "Downloading the speech model (about 1.6 GB)"
  one_off --volume "$PWD/models:/data/models" "$image" \
    python -c 'from faster_whisper import download_model; from marginalia import config; download_model(config.WHISPER_MODEL)'
  up || die "The container did not become healthy. See: ./marginalia.sh logs"
  echo "Running on http://127.0.0.1:$(setting MARGINALIA_PORT)"
  echo "Login password file: $PWD/auth/password"
}

remove_old_images() { # only this project's tags, keeping the current and the previous one
  local tag
  docker image ls --filter 'reference=marginalia:*' --format '{{.Repository}}:{{.Tag}}' | while read -r tag; do
    [[ "$tag" == "$(setting MARGINALIA_IMAGE)" || "$tag" == "$(setting MARGINALIA_PREVIOUS)" ]] || docker image rm "$tag" || true
  done
}

switch() {
  local image="$1" current
  check_image "$image"
  current="$(setting MARGINALIA_IMAGE)"
  [[ "$image" != "$current" ]] || die "$image is already running."
  put MARGINALIA_IMAGE "$image"
  if up; then
    put MARGINALIA_PREVIOUS "$current"
    echo "Now running $image (previous: $current)"
    return
  fi
  echo "$image did not become healthy; its last log lines:" >&2
  docker logs --tail 20 marginalia >&2 || true
  put MARGINALIA_IMAGE "$current"
  up || die "Returning to $current failed as well."
  die "Returned to $current."
}

backup() {
  local file kept
  file="backups/marginalia-$(date +%Y%m%d-%H%M%S).tar.gz"
  # Uploads, rendered slides and capture chunks are large and can be supplied or built again.
  tar --create --gzip --file "$file.part" \
    --exclude='courses/*/materials' --exclude='courses/*/generated/decks/*/slides' \
    --exclude='courses/*/generated/decks/*/thumbs' --exclude='deck.pdf' --exclude='frames.npz' --exclude='audio.wav' \
    --exclude='courses/.recordings/*/chunks' courses .env
  mv "$file.part" "$file"
  mapfile -t kept < <(ls -1t backups/marginalia-*.tar.gz)
  [[ ${#kept[@]} -le 7 ]] || rm -- "${kept[@]:7}"
  echo "$PWD/$file"
}

command="${1:-}"
[[ "$command" =~ ^(setup|)$ || -f .env ]] || die "Run ./marginalia.sh setup <image> first."
case "$command" in
  setup) setup "${2:-}" ;;
  update) [[ -n "${2:-}" ]] || die "Usage: ./marginalia.sh update <image>"; backup; switch "$2"; remove_old_images ;;
  rollback) [[ -n "$(setting MARGINALIA_PREVIOUS)" ]] || die "There is no previous image."; switch "$(setting MARGINALIA_PREVIOUS)" ;;
  start) up ;;
  stop) compose stop ;;
  restart) compose restart && wait_healthy ;;
  status) compose ps; docker stats --no-stream marginalia ;;
  logs) docker logs --tail "${2:-100}" marginalia ;;
  claude-login) docker exec --interactive --tty marginalia claude auth login ;;
  new-password) write_password; compose restart && wait_healthy; echo "New password written to $PWD/auth/password" ;;
  backup) backup ;;
  *) usage; [[ -z "$command" ]] || exit 1 ;;
esac
