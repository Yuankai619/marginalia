# Private server

One container runs the web app, the backend and speech recognition for a single owner. It listens on the server's `127.0.0.1` only and asks for a password, because other accounts on the same server can reach that address too.

The login protects against other accounts, not against people who control Docker. Everyone in the `docker` group can act as root: read this directory, the recordings and the Claude login, or enter the container. Check who is in it with `getent group docker` before you install. If you do not trust all of them, use a separate machine or your own rootless Docker daemon.

Requirements on the server: x86-64 Linux, Docker with Compose v2, membership of the `docker` group, about 3 GB on the Docker disk and 3 GB in the install directory. An NVIDIA GPU with a CUDA 12 driver is optional. The NVIDIA container runtime is not needed.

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

`setup` picks a free port, writes a random password to `auth/password` (mode 600, never printed), downloads the CUDA library, the speech model and the speaker models into this directory, checks them against known hashes, and starts the container. The server itself never downloads a model: if a file is missing later, the job says so and `./marginalia.sh repair` fetches it.

Each installation gets a random ID, kept in `.install` and attached as a label to its container, network and images. The script stops, overwrites or deletes only what carries exactly that ID, and refuses otherwise. It also refuses to work in a copy of the directory, or when one of its directories is a symbolic link. A second installation only needs another empty directory.

Always use the script. `docker compose` typed by hand goes by the project name alone and checks nothing.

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

Whisper is loaded for each job and its GPU memory is returned as soon as that ends. Speaker recognition runs on the CPU, where it is faster. One GPU job runs at a time. If the card is full, the job waits and retries for about two minutes, then uses the CPU.

On a full disk you can still sign in, edit notes, delete files and answer questions: JSON requests up to 1 MB are always accepted. Jobs that have already started are not stopped.

## Update and roll back

Build and copy the new image as in Install, and copy the files from `deploy/` again. If the CUDA library changed, `update` downloads it again and needs 2 GB for a moment. While the old `marginalia.tar` is still on the server, `rsync` sends only what changed. Then:

```sh
./marginalia.sh update marginalia.tar
./marginalia.sh rollback
```

`update` makes a backup first and returns to the current image by itself if the new one does not become healthy. It keeps the previous image and removes older ones of this installation. If `update` is interrupted, the next command returns to the version that was running before. Updating or restarting stops a running job; start it again afterwards. `rollback` changes the program, not the data.

### Installations without an ID

If `.install` is missing, every command that changes something asks for `claim`. Copy the current files from `deploy/` as above, then:

```sh
./marginalia.sh claim
./marginalia.sh update marginalia.tar
```

`claim` first checks that exactly one container was started from this directory, that it uses this directory's `courses`, that it runs the image named in `.env`, and that nothing else uses its project or network. If any of that is wrong it changes nothing. Then it replaces the container and network with labelled ones that run the same image. Files, port and password stay, and so does the previous image for `rollback`. The app is away for a few seconds. If `claim` is interrupted, run it again.

This includes the first version, in which every installation was called `marginalia` and `.env` had no `COMPOSE_PROJECT_NAME`.

Older image tags have no ID, so `claim` only prints their names. Check that nothing else uses them, then remove them with `docker image rm`. Backups made before are kept and do not count towards the seven.

## Crashes

Docker restarts the container when the server process ends and when the machine boots. If the server stops answering for five minutes, the health check ends the process so that it restarts. `./marginalia.sh status` and `./marginalia.sh logs` show the state.

## Backup

`./marginalia.sh backup` writes `backups/<time>/` and keeps the newest seven it made. Anything else in `backups/` is left alone. The container pauses for a few seconds meanwhile.

- `data.tar.gz`: notes, chats, exams, transcripts, alignment, settings and voiceprints.
- `media/`: everything recorded in Marginalia, because no other copy exists. These are hard links, so they need no extra space until the original is deleted.

It leaves out uploaded materials, rendered slides, deleted items, the password and the Claude login. Keep your original slides and videos elsewhere.

Voiceprints identify people. Only your account can read the backups, as with the originals. A voiceprint or recording you delete stays in older backups until seven newer ones exist; delete those directories if it has to go at once.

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

`BACKUP` is one `backups/<time>` directory. Do not unpack its `.env`: that belongs to the other installation. Press 產生筆記 on each course page to render the missing slide images again; existing notes and transcripts are kept. When everything is there, run `./marginalia.sh remove` in the old directory.

### Restore in place

Notes and transcripts go back to the time of the backup; files made since then stay. Recordings that still exist are the same files as in the backup, so skip them:

```sh
./marginalia.sh backup
./marginalia.sh stop
tar -xpzf backups/<time>/data.tar.gz courses
rsync -a --ignore-existing --exclude=.marginalia backups/<time>/media/ ./
./marginalia.sh start
```

Copy with `rsync -a` or `cp -a` in both cases: with a changed file time, videos are transcribed again.

## Remove

```sh
./marginalia.sh remove
```

This removes the container, the network and the images of this installation after checking their ID, and leaves everything in the directory. `setup` starts it again. Delete the directory yourself when you no longer need it; it holds all course data.
