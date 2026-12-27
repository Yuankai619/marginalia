# Private server

One container runs the web app, the backend and speech recognition for a single owner. It listens on the server's `127.0.0.1` only and asks for a password, because other accounts on the same server can reach that address too.

Requirements on the server: x86-64 Linux, Docker with Compose v2, membership of the `docker` group, about 3 GB on the Docker disk and 3 GB in the install directory. An NVIDIA GPU with a CUDA 12 driver is optional. The NVIDIA container runtime is not needed.

## Install

On your own computer, from a clean checkout:

```sh
deploy/build.sh marginalia.tar           # prints the image name, marginalia:<commit>
ssh SERVER 'mkdir -p -m 700 ~/marginalia'
scp deploy/{marginalia.sh,compose.yaml,compose.gpu.yaml,gpu-requirements.txt} SERVER:marginalia/
rsync --inplace --partial marginalia.tar SERVER:marginalia/marginalia.tar
ssh SERVER 'docker load --input marginalia/marginalia.tar'
```

Build elsewhere rather than on a shared server: a build there can push other people's layers out of the build cache.

On the server:

```sh
cd ~/marginalia
./marginalia.sh setup marginalia:<commit>
```

`setup` picks a free port, writes a random password to `auth/password` (mode 600, never printed), downloads the CUDA library and the speech model into this directory, and starts the container.

## Open it

```sh
ssh -N -L 18980:127.0.0.1:18980 SERVER
```

Then visit <http://localhost:18980>. Use `localhost`: browsers allow the microphone and camera there without HTTPS. If you change the local port, keep the address `localhost`.

Cookies on `localhost` are shared between ports. While signed in, do not open other people's services through `localhost` tunnels in the same browser profile.

Read the password with `ssh SERVER cat marginalia/auth/password`.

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
| `MARGINALIA_MIN_FREE_GB` | 20 | Uploads that would leave less free space are refused |
| `MARGINALIA_TZ` | Asia/Taipei | Time zone |

The speech model is loaded for each transcription and its GPU memory is returned as soon as that ends. One GPU job runs at a time. If the card is full, the job waits and retries for about two minutes, then uses the CPU.

## Update and roll back

Build, copy and load the new image as in Install, and copy the files from `deploy/` again if they changed. While the old `marginalia.tar` is still on the server, `rsync` sends only what changed. Then:

```sh
./marginalia.sh update marginalia:<new commit>
./marginalia.sh rollback
```

`update` makes a backup first and returns to the current image by itself if the new one does not become healthy. It keeps the previous image and removes older `marginalia:*` images. Updating or restarting stops a running job; start it again afterwards. `rollback` changes the program, not the data.

## Crashes

Docker restarts the container when the server process ends and when the machine boots. If the server stops answering for five minutes, the health check ends the process so that it restarts. `./marginalia.sh status` and `./marginalia.sh logs` show the state.

## Backup

`./marginalia.sh backup` writes `backups/marginalia-<time>.tar.gz` with notes, chats, exams, transcripts, alignment and settings, and keeps the newest seven. It leaves out uploaded materials, rendered slides, the password and the Claude login. Keep your original slides and recordings elsewhere, and copy the archives off the server:

```sh
rsync -a SERVER:marginalia/backups/ ./marginalia-backups/
```

To restore, stop the container, unpack the archive in the install directory, put the materials back and start it:

```sh
./marginalia.sh stop
tar -xzf backups/marginalia-<time>.tar.gz courses
./marginalia.sh start
```

## Remove

```sh
./marginalia.sh stop
docker rm marginalia
docker network rm marginalia_default
docker image ls 'marginalia'   # then docker image rm each tag
```

Delete the install directory last; it holds all course data.
