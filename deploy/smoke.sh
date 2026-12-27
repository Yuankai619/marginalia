#!/usr/bin/env bash
# Start an image the way a server does (CPU only, throwaway data) and check the login and crash recovery.
# Usage: deploy/smoke.sh <image>
set -euo pipefail
image="${1:?Usage: deploy/smoke.sh <image>}"
if docker container inspect marginalia >/dev/null 2>&1; then
  echo "A marginalia container already exists here; refusing to touch it." >&2
  exit 1
fi
work="$(mktemp -d "${TMPDIR:-/tmp}/marginalia-smoke.XXXXXX")"
cp "$(dirname "$0")"/{marginalia.sh,compose.yaml,compose.gpu.yaml} "$work"
cd "$work"
cleanup() {
  [[ $? -eq 0 ]] || docker logs --tail 40 marginalia >&2 || true
  docker rm --force marginalia >/dev/null
  docker network rm marginalia_default >/dev/null
  rm -rf "$work"
}
trap cleanup EXIT

mkdir courses home models auth tmp gpu backups
(umask 077 && head -c 24 /dev/urandom | base64 | tr -d '\n' >auth/password)
port=18979
printf 'MARGINALIA_%s\n' "IMAGE=$image" "UID=$(id -u)" "GID=$(id -g)" "PORT=$port" GPU=0 CPUS=2 MEMORY=2g >.env
./marginalia.sh start

base="http://localhost:$port"
expect() { # expected-status curl-arguments...
  local want="$1" got
  shift
  got="$(curl --silent --max-time 10 --output /dev/null --write-out '%{http_code}' "$@")"
  [[ "$got" == "$want" ]] || { echo "Expected $want, got $got: ${*: -1}" >&2; exit 1; }
}
for path in / /api/courses /api/events /files/x/materials/y.mp4 /openapi.json; do expect 401 "$base$path"; done
expect 403 --data password=x "$base/login"
expect 401 --header "Origin: $base" --data password=wrong "$base/login"
expect 303 --header "Origin: $base" --cookie-jar cookies --data-urlencode password@auth/password "$base/login"
expect 200 --cookie cookies "$base/"
expect 200 --cookie cookies --header "Origin: $base" --header 'Content-Type: application/json' --data '{"title":"smoke"}' "$base/api/courses"
[[ "$(stat -c %a auth/password auth/sessions.json | sort -u)" == 600 ]]

# The restart policy only counts an exit from inside, so end the server process rather than the container.
docker exec marginalia python -c '
import os
for pid in filter(str.isdigit, os.listdir("/proc")):
    if pid != "1" and b"uvicorn" in open(f"/proc/{pid}/cmdline", "rb").read().split(b"\0", 2)[1]:
        os.kill(int(pid), 9)'
for _ in $(seq 60); do
  [[ "$(curl --silent --output /dev/null --write-out '%{http_code}' --cookie cookies "$base/api/courses/smoke")" != 200 ]] || break
  sleep 0.5
done
expect 200 --cookie cookies "$base/api/courses/smoke"
[[ "$(docker inspect --format '{{.RestartCount}}' marginalia)" == 1 ]]
echo "Smoke test passed"
