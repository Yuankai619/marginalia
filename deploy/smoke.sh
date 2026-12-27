#!/usr/bin/env bash
# Install an image the way a server does (CPU only, no models, throwaway data) and check the login, crash
# recovery, a password change, an update, a rollback and a failed update. Removes only what it made.
# Usage: deploy/smoke.sh <image>
set -euo pipefail
image="${1:?Usage: deploy/smoke.sh <image>}"
work="$(mktemp -d "${TMPDIR:-/tmp}/marginalia-smoke.XXXXXX")"
cp "$(dirname "$0")"/{marginalia.sh,compose.yaml,compose.gpu.yaml} "$work"
cd "$work"
tag="smoke-$(od -An -N4 -tx4 /dev/urandom | tr -d ' ')"
declare -A made
container() { # the one with the ID in .install
  docker ps --all --quiet --filter "label=io.marginalia.install=$(head -n 1 .install)"
}
cleanup() {
  local code=$? name id
  [[ $code -eq 0 ]] || ./marginalia.sh logs 40 >&2 || true
  if [[ -f .install ]] && ! ./marginalia.sh remove; then
    echo "Could not remove the test installation; it is still in $work" >&2
    exit 1
  fi
  for name in "${!made[@]}"; do
    id="${made[$name]}"
    [[ -z "$id" || "$(docker image inspect --format '{{.Id}}' "marginalia:$tag-$name")" != "$id" ]] ||
      docker image rm "marginalia:$tag-$name" >/dev/null
  done
  rm -rf "$work"
  exit "$code"
}
trap cleanup EXIT

port=18979
printf '%s\n' "MARGINALIA_PORT=$port" MARGINALIA_GPU=0 MARGINALIA_FETCH_MODEL=0 \
  MARGINALIA_CPUS=2 MARGINALIA_MEMORY=2g MARGINALIA_MIN_FREE_GB=1 >.env
printf 'FROM %s\nLABEL marginalia.smoke=next\n' "$image" | docker build --quiet --tag "marginalia:$tag-next" - >/dev/null
made[next]="$(docker image inspect --format '{{.Id}}' "marginalia:$tag-next")"
printf 'FROM %s\nCMD ["false"]\n' "$image" | docker build --quiet --tag "marginalia:$tag-broken" - >/dev/null
made[broken]="$(docker image inspect --format '{{.Id}}' "marginalia:$tag-broken")"
docker save --output image.tar "$image"
./marginalia.sh setup image.tar # its tag exists already, so this also checks how the archive's image ID is read
project="$(sed -n 's/^COMPOSE_PROJECT_NAME=//p' .env)"

base="http://localhost:$port"
expect() { # expected-status curl-arguments...
  local want="$1" got
  shift
  got="$(curl --silent --max-time 10 --output /dev/null --write-out '%{http_code}' "$@")"
  [[ "$got" == "$want" ]] || { echo "Expected $want, got $got: ${*: -1}" >&2; exit 1; }
}
sign_in() { # expected-status password-file; curl would send the file's line break, so it goes through a pipe
  tr -d '\n' <"$2" | expect "$1" --header "Origin: $base" --cookie-jar cookies --data-urlencode password@- "$base/login"
}
running() { [[ "$(docker inspect --format '{{.Config.Image}}' "$(container)")" == "$project:$1" ]]; }

for path in / /api/courses /api/events /files/x/materials/y.mp4 /openapi.json; do expect 401 "$base$path"; done
expect 403 --data password=x "$base/login"
expect 401 --header "Origin: $base" --data password=wrong "$base/login"
sign_in 303 auth/password
expect 200 --cookie cookies "$base/"
expect 200 --cookie cookies --header "Origin: $base" --header 'Content-Type: application/json' --data '{"title":"smoke"}' "$base/api/courses"
[[ "$(stat -c %a auth/password auth/sessions.json | sort -u)" == 600 ]]
recording="$(curl --silent --cookie cookies --header "Origin: $base" --header "X-Recording-Writer: $(printf 'd%.0s' {1..32})" \
  --json '{"kind":"audio","format":"webm"}' "$base/api/recordings" | sed 's/.*"id":"\([0-9a-f]*\)".*/\1/')"
part() { # expected-status index curl-arguments...
  expect "$1" --request PUT --header "Origin: $base" --header "X-Recording-Writer: $(printf 'd%.0s' {1..32})" \
    --header 'Content-Type: application/octet-stream' --data-binary part "${@:3}" "$base/api/recordings/$recording/chunks/$2"
}
part 200 0 --cookie cookies
part 401 1
expect 401 "$base/api/recordings"
expect 401 "$base/api/voiceprints"
docker exec "$(container)" python -c '
import pathlib, tempfile
from marginalia import reader
out = pathlib.Path(tempfile.mkdtemp()) / "site"
assert reader.install(out, "/demo/") and "\"/demo/assets/" in (out / "index.html").read_text()
assert not any(b"__MARGINALIA" in p.read_bytes() for p in out.rglob("*") if p.is_file())'

# The restart policy only counts an exit from inside, so end the server process rather than the container.
docker exec "$(container)" python -c '
import os
for pid in filter(str.isdigit, os.listdir("/proc")):
    if pid != "1" and b"uvicorn" in open(f"/proc/{pid}/cmdline", "rb").read().split(b"\0", 2)[1]:
        os.kill(int(pid), 9)'
for _ in $(seq 60); do
  [[ "$(curl --silent --output /dev/null --write-out '%{http_code}' --cookie cookies "$base/api/courses/smoke")" != 200 ]] || break
  sleep 0.5
done
expect 200 --cookie cookies "$base/api/courses/smoke"
[[ "$(docker inspect --format '{{.RestartCount}}' "$(container)")" == 1 ]]

cp auth/password old-password
cp cookies cookies.old
./marginalia.sh new-password
expect 401 --cookie cookies "$base/api/courses/smoke"
sign_in 401 old-password
part 401 1 --cookie cookies.old
sign_in 303 auth/password
part 200 1 --cookie cookies # the same part goes through after signing in again
expect 409 --cookie cookies --request PUT --header "Origin: $base" --data-binary part "$base/api/recordings/$recording/chunks/2"

first="${image##*:}"
./marginalia.sh update "marginalia:$tag-next"
running "$tag-next"
expect 200 --cookie cookies "$base/api/courses/smoke"
./marginalia.sh rollback
running "$first"
if ./marginalia.sh update "marginalia:$tag-broken"; then echo "A broken image was accepted" >&2; exit 1; fi
running "$first"
expect 200 --cookie cookies "$base/api/courses/smoke"
[[ "$(find backups -mindepth 1 -maxdepth 1 | wc -l)" == 2 ]]
[[ "$(find backups/*/media/courses/.recordings -name 1 -perm 600 | wc -l)" == 2 ]]

# The script in a copy of the installation must not reach the original.
cp -a . "$work.copy"
if "$work.copy/marginalia.sh" stop || "$work.copy/marginalia.sh" remove; then echo "Not refused" >&2; exit 1; fi
rm -rf "$work.copy"
running "$first"
./marginalia.sh remove
[[ -z "$(container)$(docker network ls --quiet --filter "name=$project")$(docker image ls --quiet "$project")" ]]
[[ -f auth/password && -d courses/smoke ]]
echo "Smoke test passed"
