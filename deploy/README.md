# Private server

One container runs the web app, the backend and speech recognition for a single owner. It listens on the server's `127.0.0.1` only and asks for a password, because other accounts on the same server can reach that address too.

The login protects against other accounts, not against people who control Docker. Everyone in the `docker` group can act as root: read this directory, the recordings and the Claude login, or enter the container. Check who is in it with `getent group docker` before you install. If you do not trust all of them, use a separate machine or your own rootless Docker daemon.

Requirements on the server: x86-64 Linux, Docker, membership of the `docker` group, about 3 GB on the Docker disk for each version you keep, and 3 GB in the install directory. An install or update must also leave 15 GB free on both. An NVIDIA GPU with a CUDA 12 driver is optional. The NVIDIA container runtime is not needed.

## Install

On your own computer, from a clean checkout:

```sh
deploy/build.sh marginalia.tar
ssh SERVER 'mkdir -p -m 700 ~/marginalia'
scp deploy/{marginalia.sh,gpu-requirements.txt} SERVER:marginalia/
rsync --partial marginalia.tar SERVER:marginalia/marginalia.tar
```

Build elsewhere rather than on a shared server: a build there can push other people's layers out of the build cache. Base images, Python and web packages are pinned, so the same commit gives the same software; the Debian packages (LibreOffice, fonts) are the current ones.

On the server:

```sh
cd ~/marginalia
./marginalia.sh setup marginalia.tar
```

`setup` picks a free port, writes a random password to `auth/password` (mode 600, never printed), downloads the CUDA library, the speech model and the speaker models into this directory, checks them against known hashes, and starts the container. The server itself never downloads a model: if a file is missing later, the job says so and `./marginalia.sh update` fetches it.

The script never deletes anything and never stops a container it did not create. It records the full ID of each container it makes in `.state` and, before using one, checks that it mounts this directory's `courses`. If that does not match, or Docker does not answer, it stops and says why. A second installation only needs another empty directory.

## Open it

```sh
ssh -N -L 18980:127.0.0.1:18980 SERVER
```

Then visit <http://localhost:18980>. Use `localhost`: browsers allow the microphone and camera there without HTTPS. If you change the local port, keep the address `localhost`.

Cookies on `localhost` are shared between ports. While signed in, do not open other people's services through `localhost` tunnels in the same browser profile.

Read the password with `ssh SERVER cat marginalia/auth/password`. `./marginalia.sh new-password` replaces it and ends every session. If it reports an error, the old password may still work until `./marginalia.sh stop` and `start` succeed.

After ten wrong passwords within five minutes, nobody can sign in for a few minutes; people already signed in are not affected. Anyone on the server can cause that. To get in anyway, run `touch auth/unlock` in the install directory and sign in with the right password within ten minutes.

## Claude

Notes, the assistant and exam grading use your own Claude subscription. Sign in once:

```sh
ssh -t SERVER ./marginalia/marginalia.sh claude-login
```

Open the printed address, approve, and paste the code back. The login is stored in `home/` and survives restarts and updates. Until then the app says which features are unavailable; uploads, transcripts, reading and editing work.

## Settings

`.env` next to the script. Run `./marginalia.sh update` without an image after a change: it makes a new container with the new settings.

| Variable | Default | Meaning |
| --- | --- | --- |
| `MARGINALIA_PORT` | first free port from 18980 | Port on `127.0.0.1` |
| `MARGINALIA_GPU` | 1 if a GPU was found | 0 uses the CPU only |
| `MARGINALIA_CPUS` | 8 | CPU limit and thread count |
| `MARGINALIA_MEMORY` | 16g | Memory limit |
| `MARGINALIA_MIN_FREE_GB` | 20 | Uploads and recordings that would leave less free space are refused |
| `MARGINALIA_UPDATE_FREE_GB` | 15 | An install or update that would leave less free space is refused |
| `MARGINALIA_TZ` | Asia/Taipei | Time zone |

Whisper is loaded for each job and its GPU memory is returned as soon as that ends. Speaker recognition runs on the CPU, where it is faster. One GPU job runs at a time. If the card is full, the job waits and retries for about two minutes, then uses the CPU.

On a full disk you can still sign in, edit notes, delete files and answer questions: JSON requests up to 1 MB are always accepted. Jobs that have already started are not stopped.

## Update and roll back

Build and copy the new image as in Install, and copy the two files from `deploy/` again. While the old `marginalia.tar` is still on the server, `rsync` sends only what changed. It writes the new file beside the old one, which takes about 0.7 GB for a moment. Do not add `--inplace`: the unchanged layers move by a few KB between versions, and then nearly everything is sent again. Then:

```sh
./marginalia.sh update marginalia.tar
./marginalia.sh rollback
```

`update` checks the free space, makes a backup, and starts a new container. The old one is stopped and kept for `rollback`. If the new one does not become healthy, or `update` is interrupted, the script returns to the version that was running before; after an interruption the next command does that. An update stops a running job; start it again afterwards. `rollback` changes the program and its settings, not the data. Running it again goes forward.

`build.sh` names an image after its content. If that name already belongs to a different image, or Docker cannot say, building and loading are refused.

## Clear old versions by hand

Every update leaves a stopped container, an image and a backup behind. `./marginalia.sh status` lists them with their sizes. Look before you delete:

1. Save the output of `status` and work from it. An image is listed only while a container of this directory uses it. Touch nothing marked `current`, `previous`, `next` or `keep`: the running version or `rollback` needs it. That is not always the newest. If anything is marked `unknown`, clear nothing: the first lines say what could not be checked, and `status` ends with an error. Usually Docker does not show the containers recorded in `.state` because `docker` talks to another daemon (check `docker context show` and `DOCKER_HOST`). If you removed the previous container yourself, `./marginalia.sh start` updates the record.
2. Delete the containers marked `old` by their ID with `docker rm ID`. Without `-f`, Docker refuses if one is running.
3. Delete the images marked `old` with `docker image rm ID`. Without `-f`, Docker refuses if a container still needs one.
4. Delete the `gpu/` directories marked `old`, but only after every `old` container that mounts one is gone.
5. Delete directories in `backups/` that you no longer need. A name ending in `.partial` is left over from an interrupted command and is not a backup.

Do not use `docker system prune` or `docker image prune` on a shared server: they also delete other people's things.

## Move or copy the directory

A container belongs to the path it was made for. In a moved or copied directory the script refuses to work, so that a copy cannot stop the original. To make it an installation of its own, delete `.state` there, also if the first `setup` was interrupted, choose another `MARGINALIA_PORT` in `.env` if the original still runs, and run `./marginalia.sh setup` with the image. Files, password and Claude login are used as they are.

If only `.state` was lost, find the old container with `docker ps -a --filter label=io.marginalia.directory="$PWD"`, stop it by its ID, and run `setup` again.

## Crashes

Docker restarts the container when the server process ends and when the machine boots. If the server stops answering for five minutes, the health check ends the process so that it restarts. `./marginalia.sh status` shows the state, and `docker logs --tail 50 ID` the log of the container it lists.

## Backup

`./marginalia.sh backup` writes `backups/<time>/`. Every backup is kept until you delete it. The container pauses for a few seconds meanwhile.

- `data.tar.gz`: notes, chats, exams, transcripts, alignment, settings and voiceprints.
- `media/`: everything recorded in Marginalia, because no other copy exists. These are hard links, so they need no extra space until the original is deleted.

It leaves out uploaded materials, rendered slides, deleted items, the password and the Claude login. Keep your original slides and videos elsewhere.

Voiceprints identify people. Only your account can read the backups, as with the originals. A voiceprint or recording you delete stays in the backups made before; delete those directories too if it has to go.

Hard links do not protect against a broken disk, so copy the backups off the server, to a place that is just as private:

```sh
rsync -aH SERVER:marginalia/backups/ ./marginalia-backups/
```

### Restore into an empty directory

This is the safe way: the current installation stays as it is until you have looked at the result. Install into a new directory as described above (it gets its own port and password), then:

```sh
./marginalia.sh stop
tar -xpzf BACKUP/data.tar.gz courses
cp -a BACKUP/media/. .
rsync -a SLIDES-AND-VIDEOS/ courses/<course>/materials/
./marginalia.sh start
```

`BACKUP` is one `backups/<time>` directory. Do not unpack its `.env`: that belongs to the other installation. Press 產生筆記 on each course page to render the missing slide images again; existing notes and transcripts are kept. When everything is there, remove the old installation as described below.

### Restore in place

Notes and transcripts go back to the time of the backup; files made since then stay, and so does the backup itself. Recordings that still exist are the same files as in the backup, so skip them:

```sh
./marginalia.sh backup
./marginalia.sh stop
tar -xpzf backups/<time>/data.tar.gz courses
rsync -a --ignore-existing backups/<time>/media/ ./
./marginalia.sh start
```

Copy with `rsync -a` or `cp -a` in both cases: with a changed file time, videos are transcribed again.

## Remove

Run `./marginalia.sh stop`, then delete every container `status` lists with `docker rm ID` and its images with `docker image rm ID`. The network's ID is the `NETWORK` line in `.state`; check with `docker network inspect ID` that no container uses it, then `docker network rm ID`. An interrupted first `setup` can leave a second one; find it with `docker network ls --filter label=io.marginalia.directory="$PWD"`. The directory still holds all course data. Keep it and delete `.state` to install again later, or delete the directory when you no longer need anything in it.
