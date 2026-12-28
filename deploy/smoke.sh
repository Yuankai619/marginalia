#!/usr/bin/env bash
# Install an image the way a server does (CPU only, no models, throwaway data) and check the login, crash
# recovery, a password change, an update, a rollback and a failed update. Removes only what it made.
# Usage: deploy/smoke.sh <image>
set -euo pipefail
image="${1:?Usage: deploy/smoke.sh <image>}"
work="$(mktemp --directory "${TMPDIR:-/tmp}/marginalia-smoke.XXXXXX")"
dir="$work/install" # everything this test makes is below $work or carries this path in a label
mkdir "$dir"
cp "$(dirname "$0")"/{marginalia.sh,gpu-requirements.txt} "$dir"
cd "$dir"
made=()
run="$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')" # labels the images of this run, so that a build cannot return an older one
state() { sed -n "s/^$1=//p" .state; }
cleanup() {
  local code=$? id found
  [[ $code -eq 0 ]] || docker logs --tail 40 "$(state CURRENT)" >&2 || true
  for id in $(docker ps --all --quiet --filter "label=io.marginalia.directory=$dir"); do docker rm --force "$id" >/dev/null; done
  for id in $(docker network ls --quiet --filter "label=io.marginalia.directory=$dir"); do docker network rm "$id" >/dev/null; done
  for id in "${made[@]}"; do # keep whatever is not certainly from this run, or has been given a name
    found="$(docker image inspect --format '{{index .Config.Labels "marginalia.smoke"}} {{len .RepoTags}}' "$id")" || found=''
    [[ "$found" != "$run 0" ]] || docker image rm "$id" >/dev/null
  done
  rm -rf "$work"
  exit "$code"
}
trap cleanup EXIT

port=18979
printf '%s\n' "MARGINALIA_PORT=$port" MARGINALIA_GPU=0 MARGINALIA_FETCH_MODEL=0 MARGINALIA_UPDATE_FREE_GB=1 \
  MARGINALIA_CPUS=2 MARGINALIA_MEMORY=2g MARGINALIA_MIN_FREE_GB=1 >.env
derive() { # a variant of the image, without a tag; sets $derived
  printf 'FROM %s\nLABEL marginalia.smoke=%s\n%s\n' "$image" "$run" "$1" | docker build --quiet --iidfile "$work/id" - >/dev/null
  derived="$(cat "$work/id")"
  made+=("$derived")
}
derive 'LABEL marginalia.smoke.version=next'
next="$derived"
derive 'CMD ["false"]'
broken="$derived"
docker save --output image.tar "$image"
./marginalia.sh setup image.tar # it is loaded already, so this also checks how the archive's image ID is read
first="$(docker image inspect --format '{{.Id}}' "$image")"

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
running() { [[ "$(docker inspect --format '{{.Image}} {{.State.Status}}' "$(state CURRENT)")" == "$1 running" ]]; }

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

# The image has no Node.js, so the export job uses the reader built beforehand.
version="$(curl --silent --cookie cookies "$base/api/courses/smoke/export" | sed 's/.*"version":"\([^"]*\)".*/\1/')"
job="$(curl --silent --cookie cookies --header "Origin: $base" \
  --json "{\"kind\":\"export\",\"options\":{\"base\":\"/demo/\",\"version\":\"$version\",\"videoUrls\":{}}}" \
  "$base/api/courses/smoke/jobs" | sed 's/.*"id":"\([^"]*\)".*/\1/')"
for _ in $(seq 40); do
  [[ "$(curl --silent --cookie cookies "$base/api/jobs/$job")" != *'"finishedAt":"'* ]] || break
  sleep 0.5
done
curl --silent --fail --cookie cookies --output site.zip "$base/api/courses/smoke/export/$job"
python3 -c '
import zipfile
site = zipfile.ZipFile("site.zip")
assert b"\"/demo/assets/" in site.read("index.html") and "data/courses.json" in site.namelist()
assert not any(b"__MARGINALIA" in site.read(name) for name in site.namelist())'

# The restart policy only counts an exit from inside, so end the server process rather than the container.
docker exec "$(state CURRENT)" python -c '
import os
for pid in filter(str.isdigit, os.listdir("/proc")):
    if pid != "1" and b"uvicorn" in open(f"/proc/{pid}/cmdline", "rb").read().split(b"\0", 2)[1]:
        os.kill(int(pid), 9)'
for _ in $(seq 60); do
  [[ "$(curl --silent --output /dev/null --write-out '%{http_code}' --cookie cookies "$base/api/courses/smoke")" != 200 ]] || break
  sleep 0.5
done
expect 200 --cookie cookies "$base/api/courses/smoke"
[[ "$(docker inspect --format '{{.RestartCount}}' "$(state CURRENT)")" == 1 ]]

cp auth/password old-password
cp cookies cookies.old
./marginalia.sh new-password
expect 401 --cookie cookies "$base/api/courses/smoke"
sign_in 401 old-password
part 401 1 --cookie cookies.old
sign_in 303 auth/password
part 200 1 --cookie cookies # the same part goes through after signing in again
expect 409 --cookie cookies --request PUT --header "Origin: $base" --data-binary part "$base/api/recordings/$recording/chunks/2"

original="$(state CURRENT)"
./marginalia.sh update "$next"
running "$next"
expect 200 --cookie cookies "$base/api/courses/smoke"
[[ "$(docker inspect --format '{{.State.Status}}' "$original")" == exited ]]
./marginalia.sh rollback
running "$first"
[[ "$(state CURRENT)" == "$original" ]]
if ./marginalia.sh update "$broken"; then echo "A broken image was accepted" >&2; exit 1; fi
running "$first"
expect 200 --cookie cookies "$base/api/courses/smoke"
./marginalia.sh status
[[ "$(find backups -mindepth 1 -maxdepth 1 | wc -l)" == 2 ]]
[[ "$(find backups/*/media/courses/.recordings -name 1 -perm 600 | wc -l)" == 2 ]]

# The script in a copy of the installation must not reach the original.
cp -a . "$work/copy"
for command in stop rollback backup new-password "update $next"; do
  # shellcheck disable=SC2086 # two words
  if "$work/copy/marginalia.sh" $command; then echo "Not refused: $command" >&2; exit 1; fi
done
running "$first"
./marginalia.sh stop
[[ "$(docker inspect --format '{{.State.Status}}' "$original")" == exited ]]
echo "Smoke test passed"
