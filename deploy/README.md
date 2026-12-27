# Private server

One container runs the web app, the backend and speech recognition for a single owner. It listens on the server's `127.0.0.1` only and asks for a password, because other accounts on the same server can reach that address too.

The login protects against other accounts, not against people who control Docker. Everyone in the `docker` group can act as root: read this directory, the recordings and the Claude login, or enter the container. Check who is in it with `getent group docker` before you install. If you do not trust all of them, use a separate machine or your own rootless Docker daemon.

Requirements on the server: x86-64 Linux, Docker with Compose v2, membership of the `docker` group, about 3 GB on the Docker disk and 6 GB in the install directory (2 GB without a GPU). An NVIDIA GPU with a CUDA 12 driver is optional. The NVIDIA container runtime is not needed.

## Install

On your own computer, from a clean checkout:

```sh
deploy/build.sh marginalia.tar
ssh SERVER 'mkdir -p -m 700 ~/marginalia'
scp deploy/{marginalia.sh,compose.yaml,compose.gpu.yaml,gpu-requirements.txt} SERVER:marginalia/
rsync --inplace --partial marginalia.tar SERVER:marginalia/marginalia.tar
```

Build elsewhere rather than on a shared server: a build there can push other people's layers out of the build cache. Base images, Python and web packages are pinned, so the same commit gives the same software; the Debian packages (LibreOffice, fonts) are the current ones.

On the server:

```sh
cd ~/marginalia
./marginalia.sh setup marginalia.tar
```

`setup` picks a free port, writes a random password to `auth/password` (mode 600, never printed), downloads the CUDA libraries, the speech model and the speaker models into this directory, checks them against known hashes, and starts the container. The server itself never downloads a model.

Each installation gets its own random name, `marginalia-<8 characters>`, stored in `.env`. Its container, network and image tags start with that name, and the script manages nothing else. A second installation only needs another empty directory; a copied directory is refused as long as the original is installed.

## Open it

```sh
ssh -N -L 18980:127.0.0.1:18980 SERVER
```

Then visit <http://localhost:18980>. Use `localhost`: browsers allow the microphone and camera there without HTTPS. If you change the local port, keep the address `localhost`.

Cookies on `localhost` are shared between ports. While signed in, do not open other people's services through `localhost` tunnels in the same browser profile.

Read the password with `ssh SERVER cat marginalia/auth/password`. `./marginalia.sh new-password` replaces it and ends every session. If it reports an error, the old password may still work until `./marginalia.sh restart` succeeds.

After ten wrong passwords within five minutes, nobody can sign in for a few minutes; people already signed in are not affected. Anyone on the server can cause that. To get in anyway, run `./marginalia.sh unlock` and sign in with the right password within ten minutes.

## Claude

Notes, the assistant and exam grading use your own Claude subscription. Sign in once:

```sh
ssh -t SERVER ./marginalia/marginalia.sh claude-login
```

Open the printed address, approve, and paste the code back. The login is stored in `home/` and survives restarts and updates. Until then the app says which features are unavailable; uploads, transcripts, reading and editing work.

## Settings

`.env` next to the script. Run `./marginalia.sh start` after a change.

| Variable | Default | Meaning |
| --- | --- | --- |
| `MARGINALIA_PORT` | first free port from 18980 | Port on `127.0.0.1` |
| `MARGINALIA_GPU` | 1 if a GPU was found | 0 uses the CPU only |
| `MARGINALIA_CPUS` | 8 | CPU limit and thread count |
| `MARGINALIA_MEMORY` | 16g | Memory limit |
| `MARGINALIA_MIN_FREE_GB` | 20 | Uploads and recordings that would leave less free space are refused |
| `MARGINALIA_TZ` | Asia/Taipei | Time zone |

The speech and speaker models are loaded for each job and their GPU memory is returned as soon as that ends. One GPU job runs at a time. If the card is full, the job waits and retries for about two minutes, then uses the CPU.

On a full disk you can still sign in, edit notes, delete files and answer questions: JSON requests up to 1 MB are always accepted. Jobs that have already started are not stopped.

## Update and roll back

Build and copy the new image as in Install, and copy the files from `deploy/` again. If the list of CUDA libraries changed, `update` downloads them again and needs 6 GB for a moment. While the old `marginalia.tar` is still on the server, `rsync` sends only what changed. Then:

```sh
./marginalia.sh update marginalia.tar
./marginalia.sh rollback
```

`update` makes a backup first and returns to the current image by itself if the new one does not become healthy. It keeps the previous image and removes older ones that this installation loaded. If `update` is interrupted, the next command returns to the version that was running before. Updating or restarting stops a running job; start it again afterwards. `rollback` changes the program, not the data.

## Crashes

Docker restarts the container when the server process ends and when the machine boots. If the server stops answering for five minutes, the health check ends the process so that it restarts. `./marginalia.sh status` and `./marginalia.sh logs` show the state.

## Backup

`./marginalia.sh backup` writes `backups/<time>/` and keeps the newest seven. The container pauses for a few seconds meanwhile.

- `data.tar.gz`: notes, chats, exams, transcripts, alignment, settings and voiceprints.
- `media/`: everything recorded in Marginalia, because no other copy exists. These are hard links, so they need no extra space until the original is deleted.

It leaves out uploaded materials, rendered slides, deleted items, the password and the Claude login. Keep your original slides and videos elsewhere.

Voiceprints identify people. Only your account can read the backups, as with the originals. A voiceprint or recording you delete stays in older backups until seven newer ones exist; delete those directories if it has to go at once.

Hard links do not protect against a broken disk, so copy the backups off the server, to a place that is just as private:

```sh
rsync -aH SERVER:marginalia/backups/ ./marginalia-backups/
```

To restore, stop the container, unpack both parts in the install directory, put your uploaded files back and start it. Copy with `rsync -a` or `cp -p`: with a changed file time, videos are transcribed again.

```sh
./marginalia.sh stop
tar -xpzf backups/<time>/data.tar.gz courses
cp -a backups/<time>/media/. .
rsync -a SLIDES-AND-VIDEOS/ courses/<course>/materials/
./marginalia.sh start
```

Then press 產生筆記 on each course page. It renders the missing slide images again and keeps existing notes and transcripts.

## Remove

```sh
project=$(sed -n 's/^COMPOSE_PROJECT_NAME=//p' .env)
docker compose --project-name "$project" down
cut -d ' ' -f 1 images | xargs docker image rm
```

Delete the install directory last; it holds all course data.
