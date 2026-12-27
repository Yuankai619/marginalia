#!/bin/sh
# Installs Marginalia for this user, without sudo:
#   ~/.local/opt/marginalia, plus an entry and an icon for the application menu.
# Remove with: ~/.local/opt/marginalia/install.sh --remove (courses and settings in ~/.local/share/marginalia stay)
set -eu
here=$(cd "$(dirname "$0")" && pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}
app=$HOME/.local/opt/marginalia
entry=$data/applications/marginalia.desktop
icon=$data/icons/hicolor/512x512/apps/marginalia.png

if [ "${1:-}" = --remove ]; then
  rm -f "$entry" "$icon"
  rm -rf "$app"
  echo "Removed. Courses and settings are still in $data/marginalia"
  exit 0
fi

if [ "$here" != "$app" ]; then
  # Copy completely before replacing an older version.
  mkdir -p "$(dirname "$app")"
  new=$(mktemp -d "$app.XXXXXX")
  trap 'rm -rf "$new"' EXIT
  cp -a "$here/." "$new/"
  chmod 755 "$new"
  rm -rf "$app"
  mv "$new" "$app"
fi
mkdir -p "$(dirname "$entry")" "$(dirname "$icon")"
cp "$app/marginalia.png" "$icon"
sed "s|@PROGRAM@|\"$app/marginalia\"|" "$app/marginalia.desktop" > "$entry"
update-desktop-database "$(dirname "$entry")" 2>/dev/null || true
echo "Installed in $app. Open Marginalia from the application menu."
