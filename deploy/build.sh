#!/usr/bin/env bash
# Build the image from the current commit and name it after its own hash. Usage: deploy/build.sh [output.tar]
# Build on your own computer: a build on a shared server can evict other people's build cache.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ -n "$(git status --porcelain)" ]]; then
  echo "Commit your changes first: the image records its commit." >&2
  exit 1
fi
work="$(mktemp --directory)"
trap 'rm "$work/id"; rmdir "$work"' EXIT
docker build --platform linux/amd64 --file deploy/Dockerfile --iidfile "$work/id" \
  --label "org.opencontainers.image.revision=$(git rev-parse HEAD)" . >&2
id="$(cat "$work/id")"
image="marginalia:${id:7:24}"
images="$(docker image ls --no-trunc --format '{{.Repository}}:{{.Tag}} {{.ID}}')" # a failed query ends the script
taken="$(awk -v tag="$image" '$1 == tag {print $2}' <<<"$images")"
if [[ -n "$taken" && "$taken" != "$id" ]]; then
  echo "$image already names a different image." >&2
  exit 1
fi
docker tag "$id" "$image"
if [[ $# -gt 0 ]]; then
  docker save --output "$1" "$image"
fi
echo "$image"
