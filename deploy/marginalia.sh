#!/usr/bin/env bash
# Run one Marginalia installation in this directory. An update makes a new container and keeps the old one for a
# rollback. The script never deletes containers, images, networks, backups or directories: `status` lists what has piled
# up, and the README says how to clear it by hand. It only touches containers whose full ID it wrote to .state, and only
# while they use this directory's courses, so a copy of the directory cannot control the original.
set -euo pipefail
umask 077
cd "$(dirname "$(readlink -f "$0")")"

usage() {
  cat <<'TEXT'
Usage: ./marginalia.sh <command>
  setup <image>    First install: settings, password, GPU library, models, start
  update [image]   Back up, then switch to another image, or to the same one with changed settings
  rollback         Switch back to the previous container
  start | stop
  status           What is running, and what could be cleared by hand
  new-password     Replace the login password and end every session
  claude-login     Sign in to Claude (interactive)
  backup           Save notes, transcripts, recordings and settings into backups/
<image> is a file made by build.sh, or the ID of an image that is already loaded.
TEXT
}

die() { echo "$*" >&2; exit 1; }
get() { [[ ! -f "$1" ]] || sed -n "s/^$2=//p" "$1" | tail -n 1; } # get FILE NAME
option() { local value; value="$(get .env "$1")"; echo "${value:-$2}"; } # option NAME DEFAULT

put() { # put FILE NAME VALUE [NAME VALUE...]: replace values together, or not at all
  local file="$1" next
  shift
  next="$(mktemp "$file.XXXXXX")"
  [[ ! -f "$file" ]] || cat "$file" >"$next"
  while [[ $# -gt 0 ]]; do
    sed -i "/^$1=/d" "$next"
    echo "$1=$2" >>"$next"
    shift 2
  done
  mv --no-target-directory "$next" "$file"
}

ours() { # stop unless Docker confirms that this full ID is a container using this directory's courses
  local found
  found="$(docker container inspect --format \
    '{{.Id}} {{range .Mounts}}{{if eq .Destination "/data/courses"}}{{.Source}}{{end}}{{end}}' "$1")" ||
    die "Docker cannot show container $1 from .state. Nothing was changed."
  [[ "$found" == "$1 $PWD/courses" ]] ||
    die "Container $1 from .state uses '${found#* }', not $PWD/courses. This looks like a copy of another installation. Nothing was changed."
}

read_status() { # sets $status; a failed query is never taken for "not running"
  status="$(docker container inspect --format '{{.State.Status}}' "$1")" || die "Docker cannot show the status of container $1."
}

act() { ours "$2"; docker "$1" "$2" >/dev/null; } # act start|stop|restart|pause|unpause ID

healthy() {
  local now
  for _ in $(seq 60); do
    now="$(docker container inspect --format '{{.State.Health.Status}} {{.State.Status}} {{.RestartCount}}' "$1")" || return 1
    [[ "$now" != healthy\ running\ * ]] || return 0
    [[ "$now" =~ \ [0-2]$ ]] || return 1 # crash loop
    sleep 2
  done
  return 1
}

check_state() { # sets $current; forgets a container only when Docker's full list does not have it
  local name id all network found
  network="$(get .state NETWORK)"
  if [[ -n "$network" ]]; then # it may be all there is, after an interrupted setup
    found="$(docker network inspect --format '{{.Id}} {{index .Labels "io.marginalia.directory"}}' "$network")" || found=''
    [[ "$found" == "$network $PWD" ]] ||
      die "Docker does not confirm that network $network from .state was made for $PWD. This looks like a copy of another installation; see the README. Nothing was changed."
  fi
  all="$(docker ps --all --quiet --no-trunc)" || die "Docker does not answer. Nothing was changed."
  for name in CURRENT PREVIOUS NEXT; do
    id="$(get .state "$name")"
    [[ -n "$id" ]] || continue
    if grep -qxF "$id" <<<"$all"; then
      ours "$id"
    else
      echo "Container $id no longer exists." >&2
      put .state "$name" ''
    fi
  done
  current="$(get .state CURRENT)"
}

recover() { # .state still names the version that worked when a command was interrupted or a new version failed
  local next
  next="$(get .state NEXT)"
  if [[ -n "$next" ]]; then
    act stop "$next"
    [[ -z "$current" || "${1:-}" == stop ]] || { act start "$current" && healthy "$current"; } || die "Container $current does not become healthy."
    put .state NEXT ''
  elif [[ -n "$current" ]]; then
    read_status "$current"
    [[ "$status" != paused ]] || act unpause "$current"
  fi
}

switch_to() { # switch_to ID: .state names it as current only once it is healthy
  put .state NEXT "$1"
  [[ -z "$current" ]] || act stop "$current"
  if act start "$1" && healthy "$1"; then
    put .state CURRENT "$1" PREVIOUS "$current" NEXT ''
    echo "Running on http://127.0.0.1:$(get .env MARGINALIA_PORT)"
    return
  fi
  echo "The new container did not become healthy; its last log lines:" >&2
  docker logs --tail 20 "$1" >&2 || true
  recover
  die "${current:+Returned to the container that was running before.}"
}

need_room() { # need_room PATH MEGABYTES
  local path="$1" keep free
  while [[ ! -e "$path" ]]; do path="$(dirname "$path")"; done
  free="$(df --output=avail --block-size=1MB "$path" | tail -n 1 | tr -d ' ')" || free=''
  [[ "$free" =~ ^[0-9]+$ ]] || die "Cannot read the free space of $path. Nothing was changed."
  keep="$(option MARGINALIA_UPDATE_FREE_GB 15)"
  [[ "$free" -lt $((keep * 1000 + $2)) ]] || return 0
  echo "$1 has $((free / 1000)) GB free. This needs $2 MB and must leave $keep GB (MARGINALIA_UPDATE_FREE_GB)." >&2
  leftovers >&2 || true
  die "Nothing was changed. Clear something by hand first; see the README."
}

find_image() { # sets $image to an image ID
  local file="$1" root manifest index tag names ids tags
  root="$(docker info --format '{{.DockerRootDir}}')"
  need_room "$root" 0
  if [[ ! -f "$file" ]]; then
    image="$(docker image inspect --format '{{.Id}}' "$file")" || die "$file is neither a file nor a loaded image."
    return
  fi
  manifest="$(tar --extract --to-stdout --file "$file" manifest.json 2>/dev/null)" || die "$file was not made by build.sh."
  index="$(tar --extract --to-stdout --file "$file" index.json 2>/dev/null)" || index=''
  # Loading moves every tag in the file, so there must be just the one that build.sh made from the image's own hash.
  names="$(grep -oE '"RepoTags": ?(\[[^]]*\]|null)' <<<"$manifest" | sed -E 's/^"RepoTags": ?//; s/[]"[]//g')"
  [[ "$names" =~ ^marginalia:[0-9a-f]{24}$ ]] || die "$file does not hold exactly one image made by build.sh."
  tag="$names"
  names="$(grep -oE '"io\.containerd\.image\.name": ?"[^"]*"' <<<"$index" | sed -E 's/^"[^"]*": ?//; s/"//g' | sort --unique)" || true
  [[ -z "$names" || "$names" == "docker.io/library/$tag" ]] || die "$file does not hold exactly one image made by build.sh."
  # An image ID is the digest of its configuration, or with the containerd image store that of its manifest.
  ids="$(grep -oE '"Config": ?"[^"]*"' <<<"$manifest" | grep -oE '[0-9a-f]{64}' | sed 's/^/sha256:/')
$(grep -oE 'sha256:[0-9a-f]{64}' <<<"$index" || true)"
  tags="$(docker image ls --no-trunc --format '{{.Repository}}:{{.Tag}} {{.ID}}')" || die "Docker cannot list its images. Nothing was changed."
  image="$(awk -v tag="$tag" '$1 == tag {print $2}' <<<"$tags")"
  if [[ -z "$image" ]]; then
    need_room "$root" $((4 * $(stat --format %s "$file") / 1000000)) # unpacked, and once more meanwhile
    docker load --input "$file" >/dev/null
    image="$(docker image inspect --format '{{.Id}}' "$tag")" || die "Docker did not load $tag."
  fi
  grep -qxF "$image" <<<"$ids" || die "$tag on this machine is not the image in $file. Nothing was started."
}

one_off() { # run a tool from the image with nothing but the given mounts
  docker run --rm --user "$(id -u):$(id -g)" --cap-drop ALL --security-opt no-new-privileges:true --cpus 4 --memory 4g "$@"
}

prepare() { # what the image needs besides itself; each version of the GPU library gets a directory of its own
  local partial
  library="gpu/$(sha256sum gpu-requirements.txt | cut -c 1-16)"
  need_room "$PWD" 1000
  if [[ "$(get .env MARGINALIA_GPU)" == 1 && ! -d "$library" ]]; then
    echo "Downloading the CUDA library (about 0.4 GB, 0.6 GB unpacked)"
    partial="$(mktemp --directory "$library.partial.XXXXXX")"
    # Through tmp/: the default would fill the container layer on the system disk.
    one_off --volume "$PWD/$partial:/gpu" --volume "$PWD/tmp:/data/tmp" --volume "$PWD/gpu-requirements.txt:/requirements.txt:ro" \
      --entrypoint /usr/local/bin/python "$image" \
      -m pip install --no-cache-dir --no-deps --require-hashes --only-binary :all: --target /gpu --requirement /requirements.txt
    mv --no-target-directory "$partial" "$library"
  fi
  [[ "$(get .env MARGINALIA_FETCH_MODEL)" != 0 ]] || return 0
  echo "Checking the speech and speaker models (about 1.7 GB on first use)"
  one_off --volume "$PWD/models:/data/models" "$image" python /app/fetch_models.py
}

create() { # sets $new to the ID of a container that has not been started
  local name network cpus memory driver folder args
  name="marginalia-$(od -An -N4 -tx4 /dev/urandom | tr -d ' ')"
  network="$(get .state NETWORK)"
  if [[ -z "$network" ]]; then
    network="$(docker network create --label "io.marginalia.directory=$PWD" "$name")"
    put .state NETWORK "$network"
  fi
  cpus="$(option MARGINALIA_CPUS 8)"
  memory="$(option MARGINALIA_MEMORY 16g)"
  args=(
    --name "$name" --label "io.marginalia.directory=$PWD" --network "$network" --pull never
    --publish "127.0.0.1:$(get .env MARGINALIA_PORT):8765" # through an SSH tunnel; never publish on another address
    --restart unless-stopped --stop-timeout 30 --user "$(id -u):$(id -g)"
    --read-only --tmpfs "/tmp:size=256m,mode=1777" --cap-drop ALL --security-opt no-new-privileges:true
    --cpus "$cpus" --memory "$memory" --memory-swap "$memory" --pids-limit 1024
    --log-driver json-file --log-opt max-size=10m --log-opt max-file=3
    --env "MARGINALIA_CLAUDE_LOGIN_COMMAND=./marginalia.sh claude-login"
    --env "MARGINALIA_MIN_FREE_GB=$(option MARGINALIA_MIN_FREE_GB 20)" --env "TZ=$(option MARGINALIA_TZ Asia/Taipei)"
    --env "MARGINALIA_WHISPER_THREADS=$cpus" --env "OMP_NUM_THREADS=$cpus" --env "OPENBLAS_NUM_THREADS=$cpus"
  )
  for folder in courses home models auth tmp; do args+=(--mount "type=bind,source=$PWD/$folder,target=/data/$folder"); done
  if [[ "$(get .env MARGINALIA_GPU)" == 1 ]]; then
    # Works without the NVIDIA container runtime. The unversioned names are links, so a driver update is picked up.
    driver="$(get .env MARGINALIA_DRIVER_DIR)"
    args+=(
      --env MARGINALIA_GPU=1 --env LD_LIBRARY_PATH=/opt/nvidia/driver:/opt/nvidia/lib/nvidia/cublas/lib
      --device /dev/nvidia0 --device /dev/nvidiactl --device /dev/nvidia-uvm
      --mount "type=bind,source=$PWD/$library,target=/opt/nvidia/lib,readonly"
    )
    for name in libcuda.so.1 libnvidia-ptxjitcompiler.so.1; do
      args+=(--mount "type=bind,source=$driver/$name,target=/opt/nvidia/driver/$name,readonly")
    done
  fi
  new="$(docker create "${args[@]}" "$image")"
}

leftovers() { # "old" is said only of what the containers in .state provably do not use; any doubt makes everything "unknown"
  local state name id answer found courses status image gpu sizes size path label doubt='' seen='' ids='' containers=() images=()
  local -A role=() used=() size_of=()
  # Collect and check everything first, reading .state only once. A failed step must never look like "not in use".
  state="$(cat .state)" || doubt='.state cannot be read'
  while IFS='=' read -r name id; do
    [[ "$name" =~ ^(CURRENT|PREVIOUS|NEXT)$ ]] || continue
    seen+="$name${id:++} " # CURRENT+ has a value
    [[ -z "$id" ]] || role[$id]+="${role[$id]:+,}${name,,}"
  done <<<"$state"
  [[ "$seen" == *CURRENT+* && "$seen" == *PREVIOUS* && "$seen" == *NEXT* ]] || doubt="${doubt:-.state names no current container}"
  ids="$(docker ps --all --quiet --no-trunc --filter "label=io.marginalia.directory=$PWD")" || doubt='Docker cannot list the containers'
  for id in $ids; do
    answer="$(docker container inspect --format '{{.Id}}|{{range .Mounts}}{{if eq .Destination "/data/courses"}}{{.Source}}{{end}}{{end}}|{{.State.Status}}|{{.Image}}|{{range .Mounts}}{{if eq .Destination "/opt/nvidia/lib"}}{{.Source}}{{end}}{{end}}' "$id")" ||
      doubt="Docker cannot show container $id"
    IFS='|' read -r found courses status image gpu <<<"$answer" || doubt="Docker cannot show container $id"
    [[ "$found" == "$id" && "$image" == sha256:* ]] || doubt="Docker cannot show container $id"
    containers+=("$id|$status $image $gpu")
    if [[ -n "${role[$id]:-}" ]]; then
      [[ "$courses" == "$PWD/courses" ]] || doubt="container $id does not use $PWD/courses"
      [[ -z "$gpu" || "$gpu" == "$PWD"/gpu/* ]] || doubt="container $id uses a GPU library outside $PWD/gpu"
      used[$id]=1 used[${image:-none}]=1 used[${gpu:-none}]=1
    fi
    [[ -n "$image" && -z "${size_of[$image]:-}" ]] || continue
    images+=("$image")
    size_of[$image]="$(docker image inspect --format '{{.Size}} bytes, commit {{index .Config.Labels "org.opencontainers.image.revision"}}' "$image")" ||
      doubt="Docker cannot show image $image"
  done
  for id in "${!role[@]}"; do
    [[ -n "${used[$id]:-}" ]] || doubt="Docker does not show container $id from .state"
  done
  shopt -s nullglob
  sizes="$(du --human-readable --summarize courses backups/* gpu/*)" || doubt='the directories cannot be read' # a file with two names counts only once

  mark() { # sets $label
    label=unknown
    [[ -z "$doubt" ]] || return 0
    if [[ -n "${used[$1]:-}" ]]; then label=keep; else label=old; fi
  }
  [[ "$seen" != *NEXT+* ]] || echo "An update was interrupted. The next command returns to the version before it."
  [[ -z "$doubt" ]] || echo "What is in use is unknown: $doubt. Clear nothing. Check that you use the same Docker daemon as before; see the README."
  echo "Containers of this directory, with their image and GPU library:"
  for answer in "${containers[@]}"; do
    id="${answer%%|*}"
    mark "$id"
    [[ "$label" != keep ]] || label="${role[$id]}"
    echo "$label $id ${answer#*|}"
  done
  echo "Images of these containers:"
  for image in "${images[@]}"; do
    mark "$image"
    echo "$label $image ${size_of[$image]}"
  done
  echo "Courses, then what each backup and GPU library takes on top:"
  while IFS=$'\t' read -r size path; do
    mark "$PWD/$path"
    [[ "$path" != gpu/* ]] || size="$label $size"
    echo "$size $path"
  done <<<"$sizes"
  [[ -z "$doubt" ]]
}

backup() { # <time>/data.tar.gz holds small files; <time>/media holds recordings as hard links, which take no extra space
  local target
  if [[ -n "$current" ]]; then
    read_status "$current"
    [[ "$status" =~ ^(running|exited|created)$ ]] || die "Container $current is $status and may write at any moment. No backup was made."
  fi
  while target="backups/$(date +%Y%m%d-%H%M%S)"; [[ -e "$target" || -e "$target.partial" ]]; do sleep 1; done
  mkdir "$target.partial" "$target.partial/media" # mode 0700, which also covers the links below it
  if [[ -n "$current" && "$status" == running ]]; then
    trap 'act unpause "$current"' EXIT
    trap 'exit 1' INT TERM HUP
    act pause "$current" # a few seconds in which no file changes; requests wait
  fi
  # A recording exists nowhere else. Other uploads can be supplied again, and everything excluded below rebuilt or
  # already deleted (.trash).
  find courses -regextype posix-extended -type f \
    \( -regex 'courses/[^/.][^/]*/materials/rec-[0-9a-f]{32}\.[^/]+' -o -regex 'courses/\.recordings/[^/]+/chunks/[^/]+' \) -print0 |
    xargs --null --no-run-if-empty cp --link --parents --target-directory "$target.partial/media"
  tar --create --gzip --file "$target.partial/data.tar.gz" \
    --exclude='courses/*/materials' --exclude='courses/.recordings/*/chunks' \
    --exclude='courses/*/generated/decks/*/slides' --exclude='courses/*/generated/decks/*/thumbs' \
    --exclude='courses/*/generated/decks/*/deck.pdf' --exclude='courses/*/generated/videos/*/frames.npz' \
    --exclude='courses/*/generated/videos/*/audio.wav' --exclude='courses/*/generated/export' --exclude='courses/.trash' courses .env
  mv --no-target-directory "$target.partial" "$target"
  if [[ -n "$(trap -p EXIT)" ]]; then
    trap - EXIT INT TERM HUP
    act unpause "$current"
  fi
  echo "$PWD/$target"
}

write_password() {
  local next
  next="$(mktemp auth/.password.XXXXXX)" # mode 0600
  head -c 24 /dev/urandom | base64 | tr '+/' '-_' >"$next"
  mv --no-target-directory "$next" auth/password
}

first_settings() {
  local port dir
  [[ -s auth/password ]] || write_password
  if [[ -z "$(get .env MARGINALIA_PORT)" ]]; then
    for port in $(seq 18980 19081); do (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null || break; done
    [[ "$port" -le 19080 ]] || die "No free port between 18980 and 19080."
    put .env MARGINALIA_PORT "$port"
  fi
  [[ -z "$(get .env MARGINALIA_GPU)" ]] || return 0
  dir="$(dirname "$(ldconfig -p | sed -n 's/.*libcuda\.so\.1 (.*x86-64.*=> //p' | head -n 1)")"
  if [[ -c /dev/nvidia0 && -c /dev/nvidia-uvm && -e "$dir/libnvidia-ptxjitcompiler.so.1" ]]; then
    put .env MARGINALIA_DRIVER_DIR "$dir" MARGINALIA_GPU 1
  else
    put .env MARGINALIA_GPU 0
  fi
}

command="${1:-}"
case "$command" in
  '' | help | --help) usage; exit ;;
  setup) [[ -n "${2:-}" ]] || die "Usage: ./marginalia.sh setup <image>" ;;
  update | rollback | start | stop | status | new-password | claude-login | backup) ;;
  *) usage >&2; exit 1 ;;
esac
[[ "$(id -u)" != 0 ]] || die "Run this as a normal user."
for path in .env .state .lock courses home models auth tmp gpu backups; do # a link leads out of this directory
  [[ ! -L "$path" ]] || die "$PWD/$path is a symbolic link. Nothing was changed."
done

lock() {
  exec 9<>.lock # opens without emptying it
  flock --nonblock 9 || die "Another marginalia.sh command is changing this installation."
}
if [[ "$command" == status ]]; then
  lock
  leftovers
  exit
fi
current="$(get .state CURRENT)"
[[ "$command" == setup || -n "$current" ]] || die "Nothing is installed here. Run ./marginalia.sh setup <image> first."
if [[ "$command" == claude-login ]]; then
  ours "$current"
  exec docker exec --interactive --tty "$current" claude auth login
fi

lock
check_state
[[ "$command" == setup || -n "$current" ]] || die "Its container is gone. Run ./marginalia.sh setup <image> to make a new one; all files here are kept."
recover "$command"
case "$command" in
  setup)
    [[ -z "$current" ]] || die "Already installed. Use: ./marginalia.sh update <image>"
    find_image "$2"
    mkdir -p courses home models auth tmp gpu backups
    first_settings
    prepare
    create
    switch_to "$new"
    echo "Login password file: $PWD/auth/password"
    ;;
  update)
    wanted="${2:-}"
    [[ -n "$wanted" ]] || wanted="$(docker container inspect --format '{{.Image}}' "$current")" || die "Docker cannot show the image of container $current."
    find_image "$wanted"
    prepare
    backup
    create
    switch_to "$new"
    ;;
  rollback)
    [[ -n "$(get .state PREVIOUS)" ]] || die "There is no previous container."
    switch_to "$(get .state PREVIOUS)"
    ;;
  start) { act start "$current" && healthy "$current"; } || die "It does not become healthy. See: docker logs --tail 50 $current" ;;
  stop) act stop "$current" ;;
  backup) backup ;;
  new-password)
    write_password
    echo "New password written to $PWD/auth/password"
    { act restart "$current" && healthy "$current"; } ||
      die "The server did not restart, so the old password and sessions may still work. Run ./marginalia.sh stop, then start."
    ;;
esac
