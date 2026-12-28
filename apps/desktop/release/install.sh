#!/bin/sh
# Installs Marginalia for this user, without sudo:
#   ~/.local/opt/marginalia, plus an entry and an icon for the application menu.
# Remove with: ~/.local/opt/marginalia/install.sh --remove (courses and settings in ~/.local/share/marginalia stay)
# Only what belongs to Marginalia is ever deleted, whatever else is in its folder.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}
app=$HOME/.local/opt/marginalia
versions=$HOME/.local/opt/marginalia-versions
entry=$data/applications/marginalia.desktop
icon=$data/icons/hicolor/512x512/apps/marginalia.png
parts="marginalia marginalia-updater reader backend THIRD-PARTY.txt LICENSE.txt marginalia.png marginalia.desktop install.sh"

if [ -L "$app" ]; then
  echo "$app is a link; remove it or install by hand." >&2
  exit 1
fi

# Whatever is in folder $1 and not ours.
others() {
  for path in "$1"/* "$1"/.[!.]* "$1"/..?*; do
    name=${path##*/}
    case " $parts " in *" $name "*) ;; *) if [ -e "$path" ] || [ -L "$path" ]; then echo "$name"; fi ;; esac
  done
}

# Deletes our parts of folder $1, and the folder when nothing else is in it.
clear() {
  for name in $parts; do rm -rf "${1:?}/$name"; done
  rmdir "$1" 2>/dev/null || echo "Left alone: $1 has other files"
}

if [ "${1:-}" = --remove ]; then
  rm -f "$entry" "$icon"
  # Versions downloaded since; the app gives each of its folders an `id`.
  for folder in "$versions"/[0-9]*-*; do
    if [ -f "$folder/id" ] && [ ! -L "$folder" ]; then rm -rf "$folder"; fi
  done
  if [ -d "$versions" ]; then
    rm -f "$versions/state.json" "$versions/lock" "$versions/updater.log"
    rmdir "$versions" 2>/dev/null || echo "Left alone: $versions has other files"
  fi
  if [ -d "$app" ]; then clear "$app"; fi
  echo "Removed. Courses and settings are still in $data/marginalia"
  exit 0
fi

if [ "$here" != "$app" ]; then
  if [ -d "$app" ] && [ -n "$(others "$app")" ]; then
    echo "$app has files that are not part of Marginalia. Move them elsewhere first:" >&2
    others "$app" >&2
    exit 1
  fi
  # Copy completely before replacing an older version.
  mkdir -p "$(dirname "$app")"
  new=$(mktemp -d "$app.XXXXXX")
  trap 'rm -rf "$new"' EXIT
  for name in $parts; do cp -a "$here/$name" "$new/"; done
  chmod 755 "$new"
  if [ -d "$app" ]; then
    old=$(mktemp -d "$app.old.XXXXXX")
    mv "$app" "$old/marginalia"
    mv "$new" "$app"
    clear "$old/marginalia"
    rmdir "$old" 2>/dev/null || true
  else
    mv "$new" "$app"
  fi
fi
mkdir -p "$(dirname "$entry")" "$(dirname "$icon")"
cp "$app/marginalia.png" "$icon"
sed "s|@PROGRAM@|\"$app/marginalia\"|" "$app/marginalia.desktop" > "$entry"
update-desktop-database "$(dirname "$entry")" 2>/dev/null || true
echo "Installed in $app. Open Marginalia from the application menu."
