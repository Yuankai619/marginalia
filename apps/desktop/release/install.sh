#!/bin/sh
# Installs Marginalia for this user, without sudo:
#   ~/.local/opt/marginalia, plus an entry and an icon for the application menu.
# Remove with: ~/.local/opt/marginalia/install.sh --remove (courses and settings stay)
# Only files that belong to Marginalia are ever replaced or deleted: crates/marginalia-update/src/setup.rs.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
# `exec`, as this file is one of those that go.
case "${1:-}" in
  "") exec "$here/marginalia-updater" --install "$here" ;;
  --remove) exec "$here/marginalia-updater" --uninstall ;;
  *) echo "usage: install.sh [--remove]" >&2; exit 2 ;;
esac
