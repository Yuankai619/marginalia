#!/usr/bin/env bash
# Build the image from the current commit. Usage: deploy/build.sh [output.tar.gz]
# Build on your own computer: a build on a shared server can evict other people's build cache.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ -n "$(git status --porcelain)" ]]; then
  echo "Commit your changes first: the image tag names a commit." >&2
  exit 1
fi
image="marginalia:$(git rev-parse --short=12 HEAD)"
docker build --platform linux/amd64 --file deploy/Dockerfile --tag "$image" .
if [[ $# -gt 0 ]]; then
  docker save "$image" | gzip -1 >"$1"
fi
echo "$image"
