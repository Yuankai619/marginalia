#!/usr/bin/env bash
# Manage one Marginalia installation: this directory, plus the containers, images and network that carry its ID.
# setup draws the ID and writes it to .install. Everything that stops, overwrites or deletes something goes through the
# "Ownership" section below, which refuses whatever does not carry exactly that ID.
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
  repair           Check the models and GPU libraries and download what is missing
  claude-login     Sign in to Claude (interactive)
  new-password     Replace the login password and end every session
  unlock           Accept the right password for 10 minutes while too many failed logins block everyone
  backup           Save notes, transcripts, recordings and settings into backups/ (keeps the newest 7)
  claim            Once, for an installation without an ID: check that it is this directory's, then add the ID
  remove           Remove the container, network and images of this installation; all files here stay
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
  replace "$next" .env
}

# --- Ownership -------------------------------------------------------------------------------------------------------
# The only part of this script that may call a docker command or a file command that stops, overwrites or deletes.
# test_deploy_script.py checks that, and runs every command against things that belong to somebody else.

LABEL=io.marginalia.install
install='' project='' container=''

read_install() { # sets $install; .install holds the ID and the directory it was made for
  local dir
  [[ -f .install ]] || return 1
  { read -r install; read -r dir; } <.install || true
  [[ "$install" =~ ^[0-9a-f]{32}$ ]] || die ".install is damaged. Nothing was changed."
  [[ "$dir" == "$PWD" ]] || die "This is a copy of the installation in $dir. For a separate one, start from an empty directory."
}

no_links() { # what is reached through a link is outside this directory
  local path
  for path in .install .env .lock .pending .work images courses home models auth tmp gpu backups auth/password auth/unlock; do
    [[ ! -L "$path" ]] || die "$PWD/$path is a symbolic link. Nothing was changed."
  done
}

label_of() { docker inspect --type "$1" --format "{{index $([[ "$1" == network ]] || echo .Config).Labels \"$3\"}}" "$2"; }

project_objects() { # project_objects container|network NAME: every one that Compose would take for part of the project
  if [[ "$1" == container ]]; then
    docker ps --all --quiet --no-trunc --filter "label=com.docker.compose.project=$2"
  else
    docker network ls --quiet --no-trunc --filter "label=com.docker.compose.project=$2"
    docker network ls --quiet --no-trunc --filter "name=^${2}_default\$"
  fi | sort --unique
}

check_project() { # sets $container (empty when there is none); dies if anything in the project is not ours
  local id ids kind
  container=''
  for kind in container network; do
    ids="$(project_objects "$kind" "$project")" || die "Docker does not answer."
    for id in $ids; do
      [[ "$(label_of "$kind" "$id" "$LABEL")" == "$install" ]] ||
        die "The $kind $id in project $project does not belong to this installation. Nothing was changed. If this directory was installed before .install existed, run ./marginalia.sh claim."
      [[ "$kind" == container ]] || continue
      [[ -z "$container" ]] || die "Project $project has more than one container. Nothing was changed."
      container="$id"
    done
  done
}

compose() {
  local files=(--file compose.yaml)
  [[ "$(setting MARGINALIA_GPU)" != 1 ]] || files+=(--file compose.gpu.yaml)
  check_project
  MARGINALIA_INSTALL_ID="$install" docker compose --project-name "$project" --project-directory "$PWD" "${files[@]}" "$@"
}

change_container() { # change_container pause|unpause|stop|rm
  [[ -n "$container" && "$(label_of container "$container" "$LABEL")" == "$install" ]] || die "Not our container. Nothing was changed."
  docker "$1" "$container" >/dev/null
}

remove_networks() {
  local id ids
  check_project
  ids="$(project_objects network "$project")"
  for id in $ids; do docker network rm "$id" >/dev/null; done
}

image_id() { # docker prints an empty line for a missing image
  local id
  id="$(docker image inspect --format '{{.Id}}' "$1" 2>/dev/null)" && [[ -n "$id" ]] && echo "$id"
}

our_image() { # recorded when we made it, still the same image, and labelled: images built on ours inherit the label
  local id
  id="$(image_id "$1")" && recorded "$1" "$id" && [[ "$(label_of image "$id" "$LABEL")" == "$install" ]]
}

recorded() { grep -qxF "$1 $2" images 2>/dev/null; }

record_image() { # record_image TAG [ID]: replace the line for TAG, or drop it
  local next
  next="$(mktemp .images.XXXXXX)"
  [[ ! -f images ]] || awk -v tag="$1" '$1 != tag' images >"$next"
  [[ $# -lt 2 ]] || echo "$1 $2" >>"$next"
  replace "$next" images
}

remove_image() {
  our_image "$1" || die "$1 is not an image of this installation. Nothing was changed."
  docker image rm "$1" >/dev/null && record_image "$1"
}

label_image() { # label_image TAG SOURCE-ID: a copy of the image that carries our ID, under a tag nobody uses yet
  local tag="$1" source="$2" temporary id
  # Not a build: on a shared server that could push other people's layers out of the build cache.
  temporary="$(docker create --name "$project-label-$$" --label "$LABEL=$install" "$source")"
  id="$(docker commit --change "LABEL $LABEL=$install $LABEL.source=$source" "$temporary")" || id=''
  docker rm "$temporary" >/dev/null # by the ID docker returned two lines above
  [[ -n "$id" ]] || die "Docker could not copy the image."
  ! image_id "$tag" >/dev/null || die "$tag already names an image. Nothing was changed."
  record_image "$tag" "$id" # first, so that no tag of ours is ever without a record
  docker tag "$id" "$tag"
}

load_archive() { # sets $source; never replaces a tag, and accepts one that exists only if it is the archive's image
  local file="$1" manifest index names ids id
  manifest="$(tar --extract --to-stdout --file "$file" manifest.json 2>/dev/null)" || die "$file is not an image made by build.sh."
  index="$(tar --extract --to-stdout --file "$file" index.json 2>/dev/null)" || index=''
  # Every name in it, because loading would move each of them. A second image would add a second line.
  names="$(grep -oE '"RepoTags": ?(\[[^]]*\]|null)' <<<"$manifest" | sed -E 's/^"RepoTags": ?//; s/[]"[]//g')"
  [[ "$names" =~ ^(marginalia:[A-Za-z0-9._-]+)$ ]] || die "$file does not hold exactly one image made by build.sh."
  source="${BASH_REMATCH[1]}"
  names="$(grep -oE '"io\.containerd\.image\.name": ?"[^"]*"' <<<"$index" | sed -E 's/^"[^"]*": ?//; s/"//g' | sort --unique)" || true
  [[ -z "$names" || "$names" == "docker.io/library/$source" ]] || die "$file names more than one image."
  # An image ID is the digest of its configuration, or with the containerd image store that of its manifest.
  ids="$(sed -nE 's/.*"Config":"(blobs\/sha256\/)?([0-9a-f]{64})(\.json)?".*/sha256:\2/p' <<<"$manifest")
$(grep -oE 'sha256:[0-9a-f]{64}' <<<"$index" || true)"
  if ! id="$(image_id "$source")"; then
    docker load --input "$file" >/dev/null
    id="$(image_id "$source")" || die "Docker did not load $source."
    loaded="$id"
  fi
  grep -qxF "$id" <<<"$ids" || die "$source on this machine is not the image in $file. Remove or rename one of them."
}

unload_archive() { # drop the tag that load_archive just added; our own tag keeps the image
  [[ -z "$loaded" || "$(image_id "$1")" != "$loaded" ]] || docker image rm "$1" >/dev/null
}

started_here() { docker ps --all --quiet --no-trunc --filter "label=com.docker.compose.project.working_dir=$PWD"; }

legacy_container() { # sets $container and $project: the one container without an ID that this directory started
  local id used
  container="$(started_here)"
  [[ "$container" =~ ^[0-9a-f]+$ ]] || die "There is not exactly one container started from $PWD. Nothing was changed."
  [[ -z "$(label_of container "$container" "$LABEL")" ]] || die "Container $container already carries an ID."
  [[ "$(mounted_at /data/courses)" == "$PWD/courses" ]] || die "Container $container does not use $PWD/courses. Nothing was changed."
  project="$(label_of container "$container" com.docker.compose.project)"
  [[ "$(project_objects container "$project")" == "$container" ]] || die "Project $project has other containers. Nothing was changed."
  for id in $(project_objects network "$project"); do
    used="$(docker network inspect --format '{{range $id, $_ := .Containers}}{{$id}} {{end}}' "$id")"
    [[ -z "$(label_of network "$id" "$LABEL")" && ( -z "${used// /}" || "${used// /}" == "$container" ) ]] ||
      die "Network $id is not only used by $container. Nothing was changed."
  done
}

mounted_at() { docker inspect --format "{{range .Mounts}}{{if eq .Destination \"$1\"}}{{.Source}}{{end}}{{end}}" "$container"; }

remove_legacy() { # what legacy_container has just verified
  local id networks
  legacy_container
  networks="$(project_objects network "$project")"
  docker stop "$container" >/dev/null
  docker rm "$container" >/dev/null
  for id in $networks; do docker network rm "$id" >/dev/null; done
}

mark() { # mark DIRECTORY FINAL-PATH: allow this script to delete a directory it just made
  [[ -d "$1" && ! -L "$1" ]] || die "$1 is not a directory."
  echo "$install $(stat --format %i "$1") $2" >"$1/.marginalia"
}

marked() { # made by this installation, not a copy (other inode), and where we put it or still in .work/
  local id inode path
  [[ -d "$1" && ! -L "$1" && -f "$1/.marginalia" && ! -L "$1/.marginalia" ]] || return 1
  read -r id inode path <"$1/.marginalia" || return 1
  [[ "$id" == "$install" && "$inode" == "$(stat --format %i "$1")" ]] && [[ "$path" == "$1" || "$1" == .work/* ]]
}

inside() { # a relative path below this directory, reached without links
  local path="$1"
  [[ -n "$path" && "$path" != /* && "/$path/" != */../* && "/$path/" != */./* ]] || return 1
  while [[ "$path" == */* ]]; do
    path="${path%/*}"
    [[ ! -L "$path" ]] || return 1
  done
}

erase() { # a directory we marked, or an empty one; anything else stays and is an error
  [[ -e "$1" || -L "$1" ]] || return 0
  if inside "$1"; then
    if marked "$1"; then
      rm --recursive --force --one-file-system -- "$1"
      return
    fi
    [[ -L "$1" ]] || ! rmdir -- "$1" 2>/dev/null || return 0
  fi
  echo "$PWD/$1 was not made by this installation. Move it away and try again." >&2
  return 1
}

replace() { # replace TEMPORARY FILE: only settings, records and the password are ever overwritten
  case "$2" in .env | .install | images | auth/password) ;; *) die "Refusing to overwrite $2." ;; esac
  { inside "$2" && [[ ! -L "$2" && ! -d "$2" ]]; } || die "$PWD/$2 is not a regular file. Nothing was changed."
  mv --no-target-directory -- "$1" "$2"
}

place() { # place DIRECTORY NEW-PATH: move a directory we marked to a path that is free
  marked "$1" && inside "$2" && [[ ! -e "$2" && ! -L "$2" ]] || die "Cannot move $1 to $2."
  mv --no-target-directory -- "$1" "$2"
}

pending() { # the image being switched to, or nothing once that is over
  if [[ -n "$1" ]]; then echo "$1" >.pending; else rm --force -- .pending; fi
}

# --- End of ownership ------------------------------------------------------------------------------------------------

state() { docker inspect --format "{{$1}}" "$container"; }

wait_healthy() {
  local now
  check_project
  for _ in $(seq 60); do
    now="$(docker inspect --format '{{.State.Health.Status}} {{.State.Status}} {{.RestartCount}}' "$container")" || return 1
    [[ "$now" != healthy\ running\ * ]] || return 0
    [[ "$now" =~ \ [0-2]$ ]] || return 1 # crash loop
    sleep 2
  done
  return 1
}

up() {
  local image="${MARGINALIA_IMAGE:-$(setting MARGINALIA_IMAGE)}"
  our_image "$image" || die "$image is missing or is not an image of this installation."
  compose up --detach && wait_healthy
}

adopt() { # give an image this installation's own tag, in $candidate
  local source="$1" id loaded=''
  [[ ! -f "$source" ]] || load_archive "$source"
  [[ "$source" == marginalia:* || "$source" == "$project":* ]] || die "The image must be a file or be named marginalia:<version>."
  id="$(image_id "$source")" || die "Image $source is not loaded."
  candidate="$project:${source##*:}"
  if ! image_id "$candidate" >/dev/null; then
    label_image "$candidate" "$id"
  elif ! our_image "$candidate" || [[ "$source" != "$candidate" && "$(label_of image "$candidate" "$LABEL.source")" != "$id" ]]; then
    die "$candidate already names a different image. Nothing was changed."
  fi
  unload_archive "$source"
}

remove_old_images() { # keep the current and the previous one; a tag that is no longer ours stays, without a record
  local tag tags
  mapfile -t tags < <(cut --delimiter ' ' --fields 1 images)
  for tag in "${tags[@]}"; do
    [[ "$tag" != "$(setting MARGINALIA_IMAGE)" && "$tag" != "$(setting MARGINALIA_PREVIOUS)" ]] || continue
    if our_image "$tag"; then remove_image "$tag" || true; else record_image "$tag"; fi
  done
}

write_password() {
  local next
  next="$(mktemp auth/.password.XXXXXX)" # mode 0600
  head -c 24 /dev/urandom | base64 | tr '+/' '-_' >"$next"
  replace "$next" auth/password
}

one_off() { # run a tool from the image with nothing but the given mounts
  docker run --rm --name "$project-setup-$$" --label "$LABEL=$install" --user "$(id -u):$(id -g)" --cap-drop ALL \
    --security-opt no-new-privileges:true --cpus 4 --memory 4g "$@"
}

clean_work() { # leftovers of an interrupted command, and the previous GPU libraries once nothing uses them
  local dir
  for dir in .work/*; do
    marked "$dir" || continue
    if [[ "$dir" == .work/old-gpu.* && ! -e gpu ]]; then place "$dir" gpu; else erase "$dir"; fi
  done
}

fetch_gpu_libraries() { # again only when the list changed; the running container keeps the old directory until it restarts
  local keep free next
  [[ "$(setting MARGINALIA_GPU)" == 1 ]] || return 0
  ! cmp --silent gpu-requirements.txt gpu/installed.txt || return 0
  marked gpu || erase gpu || exit 1 # before the download
  keep="$(setting MARGINALIA_MIN_FREE_GB)"
  free="$(df --output=avail --block-size=1G . | tail -n 1)"
  [[ $((free - 2)) -ge "${keep:-20}" ]] || die "The CUDA libraries need 2 GB for a moment, more than MARGINALIA_MIN_FREE_GB allows."
  echo "Downloading CUDA libraries (about 0.4 GB, 0.6 GB unpacked)"
  mkdir -p .work
  next="$(mktemp --directory .work/gpu.XXXXXX)"
  mark "$next" gpu
  # Through tmp/: the default would fill the container layer on the system disk.
  one_off --volume "$PWD/$next:/gpu" --volume "$PWD/tmp:/data/tmp" \
    --volume "$PWD/gpu-requirements.txt:/requirements.txt:ro" --entrypoint /usr/local/bin/python "$candidate" \
    -m pip install --no-cache-dir --no-deps --require-hashes --only-binary :all: --target /gpu --requirement /requirements.txt
  cp gpu-requirements.txt "$next/installed.txt"
  [[ ! -e gpu ]] || place gpu ".work/old-gpu.$$"
  place "$next" gpu
  new_libraries=1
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

random() { od -An -N"$1" -tx1 /dev/urandom | tr -d ' \n'; }

new_project() { # sets $project to a name that nothing on this machine uses
  [[ -n "$project" ]] || project="marginalia-$(random 4)"
  valid_project
  [[ -z "$(project_objects container "$project")$(project_objects network "$project")$(docker image ls --quiet "$project")" ]] ||
    die "Something on this machine already uses the project name $project. Remove COMPOSE_PROJECT_NAME from .env to get a new one."
}

new_id() {
  local next
  install="$(random 16)"
  next="$(mktemp .install.XXXXXX)"
  printf '%s\n' "$install" "$PWD" >"$next"
  replace "$next" .install
}

valid_project() { [[ "$project" =~ ^marginalia(-[a-z0-9]+)+$ ]] || die "COMPOSE_PROJECT_NAME in .env is not valid."; }

setup() {
  local dir
  adopt "$1"
  [[ -z "$container" || "$(state .Config.Image)" == "$candidate" ]] || die "Already installed. Use: ./marginalia.sh update <image>"
  mkdir -p courses home models auth tmp backups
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
  our_image "$image" || die "$image is missing or is not an image of this installation."
  pending "$image"
  if MARGINALIA_IMAGE="$image" up; then
    put MARGINALIA_IMAGE "$image" MARGINALIA_PREVIOUS "$current"
    pending ''
    echo "Now running $image (previous: $current)"
    return
  fi
  echo "$image did not become healthy; its last log lines:" >&2
  docker logs --tail 20 "$container" >&2 || true
  up || die "Returning to $current failed as well."
  pending ''
  die "Returned to $current."
}

recover() { # finish what an interrupted command left behind
  clean_work
  [[ -z "$container" || "$(state .State.Status)" != paused ]] || change_container unpause
  if [[ -f .pending && "$1" != stop && "$1" != remove ]]; then
    echo "An update was interrupted; returning to $(setting MARGINALIA_IMAGE)" >&2
    if up; then pending ''; else echo "It did not become healthy. See: ./marginalia.sh logs" >&2; fi
  fi
}

partial='' paused=''
end_backup() {
  [[ -z "$paused" ]] || change_container unpause
  paused=''
  [[ -z "$partial" ]] || erase "$partial"
  partial=''
}

backup() { # <time>/data.tar.gz holds small files; <time>/media holds recordings as hard links, which take no extra space
  local target dir kept=0
  mkdir -p .work backups
  chmod 700 .work backups
  trap end_backup EXIT
  trap 'exit 1' INT TERM HUP
  while target="backups/$(date +%Y%m%d-%H%M%S)"; [[ -e "$target" || -L "$target" ]]; do sleep 1; done
  partial="$(mktemp --directory .work/backup.XXXXXX)" # mode 0700, which also covers the links below it
  mark "$partial" "$target"
  mkdir "$partial/media"
  if [[ -n "$container" && "$(state .State.Status)" == running ]]; then
    paused=1 # a few seconds in which no file changes; requests wait
    change_container pause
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
  place "$partial" "$target"
  partial=''
  end_backup
  while read -r dir; do # newest first; only backups this script made here count, and only they are ever deleted
    marked "$dir" || continue
    kept=$((kept + 1))
    [[ $kept -le 7 ]] || erase "$dir"
  done < <(find backups -mindepth 1 -maxdepth 1 -type d -regex 'backups/[0-9]+-[0-9]+' | sort --reverse)
  echo "$PWD/$target"
}

new_password() {
  write_password
  echo "New password written to $PWD/auth/password"
  { compose restart && wait_healthy; } ||
    die "The server did not restart, so the old password and sessions may still work. Run: ./marginalia.sh restart"
}

repair() {
  candidate="$(setting MARGINALIA_IMAGE)"
  our_image "$candidate" || die "$candidate is missing or is not an image of this installation."
  fetch_gpu_libraries
  fetch_models
  [[ -z "$new_libraries" ]] || { compose restart && wait_healthy && clean_work; }
}

claim() { # give an installation made before .install existed an ID; can be repeated after an interruption
  local image previous id old='' unlabelled=''
  read_install || true
  for id in $(started_here); do [[ "$(label_of container "$id" "$LABEL")" == "$install" ]] || unlabelled=1; done
  if [[ -n "$install" && -z "$unlabelled" ]]; then
    check_project
    up # everything else was done
    return
  fi
  legacy_container
  image="$(setting MARGINALIA_IMAGE)"
  if [[ -z "$install" ]] || ! our_image "$image"; then
    id="$(image_id "$image")" && [[ "$(state .Image)" == "$id" && "$(state .Config.Image)" == "$image" ]] ||
      die "Container $container does not run the image named in .env. Nothing was changed."
    echo "Verified: container $container of project $project was started from $PWD and runs $image"
    [[ -n "$install" ]] || new_id
    project=''
    new_project
    label_image "$project:${image##*:}" "$id"
    previous="$(setting MARGINALIA_PREVIOUS)"
    old="$image $previous"
    if [[ -n "$previous" ]] && id="$(image_id "$previous")"; then
      label_image "$project:${previous##*:}" "$id"
      previous="$project:${previous##*:}"
    else
      previous=''
    fi
    put COMPOSE_PROJECT_NAME "$project" MARGINALIA_IMAGE "$project:${image##*:}" MARGINALIA_PREVIOUS "$previous"
  fi
  [[ -e gpu/.marginalia || ! -s gpu/installed.txt || "$(mounted_at /opt/nvidia/lib)" != "$PWD/gpu" ]] || mark gpu gpu
  remove_legacy
  project="$(setting COMPOSE_PROJECT_NAME)"
  up || die "The container did not become healthy. See: ./marginalia.sh logs"
  echo "This installation now has an ID. Its files, port and password are unchanged."
  [[ -z "$old" ]] || echo "Image tags without an ID stay until you remove them yourself: $old"
}

remove() {
  local tag tags
  if [[ -n "$container" ]]; then
    change_container stop
    change_container rm
  fi
  remove_networks
  mapfile -t tags < <(cut --delimiter ' ' --fields 1 images 2>/dev/null)
  for tag in "${tags[@]}"; do
    if our_image "$tag"; then remove_image "$tag"; else record_image "$tag"; fi
  done
  put MARGINALIA_IMAGE '' MARGINALIA_PREVIOUS ''
  pending ''
  echo "Removed. Courses, recordings, backups and settings are still in $PWD"
}

command="${1:-}"
candidate='' new_libraries=''
case "$command" in
  '' | help | --help) usage; exit ;;
  setup | update) [[ -n "${2:-}" ]] || die "Usage: ./marginalia.sh $command <image>" ;;
  rollback | start | stop | restart | status | logs | claude-login | new-password | unlock | backup | repair | claim | remove) ;;
  *) usage >&2; exit 1 ;;
esac

no_links
case "$command" in
  status | logs | claude-login | unlock) ;;
  *)
    exec 9>.lock
    flock --nonblock 9 || die "Another marginalia.sh command is changing this installation."
    ;;
esac

project="$(setting COMPOSE_PROJECT_NAME)"
if [[ "$command" == claim ]]; then claim; exit; fi
if ! read_install; then
  [[ -z "$(setting MARGINALIA_IMAGE)" ]] || die "This installation has no ID yet. Run ./marginalia.sh claim first."
  [[ "$command" == setup ]] || die "Run ./marginalia.sh setup <image> first."
  [[ "$(id -u)" != 0 ]] || die "Run this as a normal user."
  new_project
  put COMPOSE_PROJECT_NAME "$project"
  new_id
fi
valid_project
check_project
case "$command" in
  status | logs | claude-login | unlock | setup) ;;
  *)
    [[ -n "$(setting MARGINALIA_IMAGE)" || "$command" == remove ]] || die "Run ./marginalia.sh setup <image> first."
    recover "$command"
    ;;
esac
case "$command" in
  setup) setup "$2" ;;
  update) adopt "$2"; fetch_gpu_libraries; fetch_models; backup; switch "$candidate"; clean_work; remove_old_images ;;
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
  repair) repair ;;
  remove) remove ;;
esac
