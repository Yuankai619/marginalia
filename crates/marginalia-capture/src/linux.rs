//! Wayland grants a single PipeWire connection via the portal. On X11, redirect the
//! selected window to a pixmap so a window covering it never becomes part of the recording.

use std::{
    io::Read,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Result, ensure};
use ashpd::desktop::screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType};
use x11rb::{
    connection::Connection,
    protocol::{
        composite,
        xproto::{AtomEnum, ConnectionExt, ImageFormat, MapState},
    },
};

use crate::{
    Bus, HEIGHT, Source, WIDTH,
    inputs::{MIC, SYSTEM},
};

fn wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
}

fn portal_choice(available: SourceType) -> Result<Source> {
    let types = available & (SourceType::MONITOR | SourceType::WINDOW);
    let title = match types {
        SourceType::MONITOR => "此桌面只支援擷取整個螢幕",
        SourceType::WINDOW => "此桌面只支援擷取單一視窗",
        other if other.is_empty() => anyhow::bail!("no supported portal sources"),
        _ => "從系統選擇螢幕或視窗",
    };
    Ok(Source { title: title.into(), window: false, id: types.bits() as usize })
}

pub fn sources() -> Result<Vec<Source>> {
    if wayland() {
        // The compositor owns the picker. A portal can implement only a subset of source types.
        let available = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async { Screencast::new().await?.available_source_types().await })?;
        return Ok(vec![portal_choice(available)?]);
    }
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let atom = |name| conn.intern_atom(false, name)?.reply().map(|a| a.atom).map_err(anyhow::Error::from);
    let list = conn.get_property(false, root, atom(b"_NET_CLIENT_LIST")?, AtomEnum::WINDOW, 0, 4096)?.reply()?;
    let windows = match list.value32() {
        Some(ids) => ids.collect(),
        None => conn.query_tree(root)?.reply()?.children,
    };
    let mut result = vec![Source { title: "整個螢幕".into(), window: false, id: root as usize }];
    let net_name = atom(b"_NET_WM_NAME")?;
    for id in windows {
        if !conn.get_window_attributes(id)?.reply().is_ok_and(|v| v.map_state == MapState::VIEWABLE) {
            continue;
        }
        for name in [net_name, AtomEnum::WM_NAME.into()] {
            if let Ok(reply) = conn.get_property(false, id, name, AtomEnum::ANY, 0, 256)?.reply() {
                let title = String::from_utf8_lossy(&reply.value).trim().to_string();
                if !title.is_empty() {
                    result.push(Source { title, window: true, id: id as usize });
                    break;
                }
            }
        }
    }
    Ok(result)
}

fn x11(source: Source, bus: &Bus, stop: &AtomicBool) -> Result<()> {
    let (conn, _) = x11rb::connect(None)?;
    x11_on(conn, source, bus, stop)
}

fn x11_on(conn: impl Connection, source: Source, bus: &Bus, stop: &AtomicBool) -> Result<()> {
    let id = source.id as u32;
    if source.window {
        composite::query_version(&conn, 0, 4)?.reply()?;
        composite::redirect_window(&conn, id, composite::Redirect::AUTOMATIC)?.check()?;
    }
    let grab = || -> Result<()> {
        let geometry = conn.get_geometry(id)?.reply()?;
        let (w, h) = (geometry.width, geometry.height);
        ensure!(
            matches!(geometry.depth, 24 | 32) && u64::from(w) * u64::from(h) <= 40_000_000,
            "unsupported X11 format"
        );
        let drawable = if source.window {
            let pixmap = conn.generate_id()?;
            composite::name_window_pixmap(&conn, id, pixmap)?.check()?;
            pixmap
        } else {
            id
        };
        let frame = conn.get_image(ImageFormat::Z_PIXMAP, drawable, 0, 0, w, h, u32::MAX)?.reply();
        if source.window {
            conn.free_pixmap(drawable)?;
        }
        bus.picture(&frame?.data, w.into(), h.into(), w as usize * 4);
        Ok(())
    };
    while !stop.load(Ordering::Acquire) {
        if let Err(error) = grab() {
            if !source.window {
                return Err(error);
            }
            // Minimize, desktop changes and resize races can invalidate the pixmap
            // without destroying the window. Keep the previous frame in that case.
            conn.get_window_attributes(id)?.reply()?;
        }
        thread::sleep(Duration::from_millis(80));
    }
    Ok(())
}

fn tool(name: &str) -> Command {
    let path = ["/usr/bin", "/bin", "/usr/local/bin"]
        .into_iter()
        .map(|dir| std::path::Path::new(dir).join(name))
        .find(|file| file.is_file())
        .unwrap_or_else(|| std::path::Path::new("/usr/bin").join(name));
    let mut cmd = Command::new(path);
    cmd.stdout(Stdio::piped()).stdin(Stdio::null()).stderr(Stdio::null());
    cmd
}

struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn in_session(
    stop: &AtomicBool,
    stream: impl Future<Output = Result<()>>,
    close: impl Future<Output = ()>,
) -> Result<()> {
    let result = tokio::select! {
        result = stream => result,
        _ = async {
            while !stop.load(Ordering::Acquire) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        } => Ok(()),
    };
    let _ = tokio::time::timeout(Duration::from_secs(2), close).await;
    result
}

async fn portal(source: Source, bus: Arc<Bus>, stop: &AtomicBool) -> Result<()> {
    let proxy = Screencast::new().await?;
    let session = proxy.create_session(Default::default()).await?;
    let stream = async {
        let embed = proxy.available_cursor_modes().await.is_ok_and(|modes| modes.contains(CursorMode::EMBEDDED));
        let options = SelectSourcesOptions::default()
            .set_cursor_mode(embed.then_some(CursorMode::EMBEDDED))
            .set_sources(SourceType::from_bits_truncate(source.id as u32))
            .set_multiple(false);
        proxy.select_sources(&session, options).await?.response()?;
        let result = proxy.start(&session, None, Default::default()).await?.response()?;
        let stream = result.streams().first().ok_or_else(|| anyhow::anyhow!("no stream"))?;
        let target = stream
            .pipewire_serial()
            .map_or_else(|| format!("path={}", stream.pipe_wire_node_id()), |serial| format!("target-object={serial}"));
        let remote = proxy.open_pipe_wire_remote(&session, Default::default()).await?;
        // Pass only the granted fd. The session and proxy must outlive the GStreamer process.
        let mut gst = Process(
            tool("gst-launch-1.0")
                .stdin(Stdio::from(remote))
                .args([
                    "-q",
                    "pipewiresrc",
                    "fd=0",
                    &target,
                    "!",
                    // Limit conversion work, but keep the newest frame even if no other
                    // buffer arrives after it (a static slide on an event-driven desktop).
                    "queue",
                    "leaky=downstream",
                    "max-size-buffers=1",
                    "!",
                    "identity",
                    "sleep-time=80000",
                    "!",
                    "videoconvert",
                    "!",
                    "videoscale",
                    "add-borders=true",
                    "!",
                    "video/x-raw,format=BGRA,width=1280,height=720,pixel-aspect-ratio=1/1",
                    "!",
                    "fdsink",
                    "fd=1",
                    "sync=false",
                ])
                .spawn()?,
        );
        let mut raw = gst.0.stdout.take().unwrap();
        thread::spawn(move || {
            let mut buf = vec![0; WIDTH * HEIGHT * 4];
            while raw.read_exact(&mut buf).is_ok() {
                bus.picture(&buf, WIDTH, HEIGHT, WIDTH * 4);
            }
            bus.screen_lost();
        });
        while gst.0.try_wait()?.is_none() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Ok(())
    };
    in_session(stop, stream, async {
        let _ = session.close().await;
    })
    .await
}

fn default_monitor() -> Option<String> {
    let sink = tool("pactl").arg("get-default-sink").output().ok()?;
    let name = std::str::from_utf8(&sink.stdout).ok()?.trim();
    (sink.status.success() && !name.is_empty()).then(|| format!("{name}.monitor"))
}

fn output_changed(device: &str, current: Option<&str>) -> bool {
    current.is_some_and(|name| name != device)
}

fn audio(source: usize) -> Result<(Process, String)> {
    let mut command = tool("parec");
    let device = if source == MIC {
        "@DEFAULT_SOURCE@".to_string()
    } else {
        // Ask this exact stream for its actual device, including moves by the server.
        command.env("LC_ALL", "C").arg("--verbose").stderr(Stdio::piped());
        default_monitor().ok_or_else(|| anyhow::anyhow!("cannot find monitor"))?
    };
    let child = command
        .args([
            "--raw",
            "--format=s16le",
            "--channels=1",
            "--rate=48000",
            "--latency-msec=40",
            "--client-name=Marginalia",
            "--device",
            &device,
        ])
        .spawn()?;
    Ok((Process(child), device))
}

/// The name in `<name> (index: 2, suspended: no).` or `<name> (2, not suspended).`. On PipeWire the name itself may hold
/// spaces and parentheses, so only the last ones count.
fn device_name(report: &[u8]) -> &[u8] {
    let end = report.windows(2).rposition(|pair| pair == b" (").unwrap_or(report.len());
    &report[..end]
}

/// Returns true on a move away from a previously confirmed monitor.
fn monitor_reports(input: impl Read, device: &str, connected: &AtomicBool) -> bool {
    // PulseAudio may move a running stream to the microphone. The C-locale
    // connection and move reports name the device. Clock updates end in CR.
    let mut line = Vec::new();
    for byte in std::io::BufReader::new(input).bytes().map_while(Result::ok) {
        if !matches!(byte, b'\r' | b'\n') {
            if line.len() < 512 {
                line.push(byte);
            }
            continue;
        }
        let actual =
            line.strip_prefix(b"Connected to device ").or_else(|| line.strip_prefix(b"Stream moved to device "));
        if let Some(actual) = actual {
            if device_name(actual) != device.as_bytes() {
                return connected.swap(false, Ordering::AcqRel);
            }
            connected.store(true, Ordering::Release);
        }
        line.clear();
    }
    false
}

fn read_audio(mut child: Process, device: &str, source: usize, bus: &Bus, stop: &AtomicBool) -> bool {
    let mut pcm = child.0.stdout.take().unwrap();
    let connected = AtomicBool::new(source == MIC);
    thread::scope(|scope| {
        let reports = child.0.stderr.take().map(|input| scope.spawn(|| monitor_reports(input, device, &connected)));
        let reader = scope.spawn(|| {
            let mut buf = [0; 1920];
            while pcm.read_exact(&mut buf).is_ok() {
                if connected.load(Ordering::Acquire) {
                    bus.samples(
                        source,
                        buf.as_chunks::<2>().0.iter().copied().map(|s| i16::from_le_bytes(s) as f32 / 32768.),
                    );
                }
            }
        });
        let mut checked = Instant::now();
        let mut changed = false;
        while !reader.is_finished() && !stop.load(Ordering::Acquire) {
            if let Some(reports) = &reports {
                if reports.is_finished() {
                    break;
                }
                if checked.elapsed() >= Duration::from_secs(1) {
                    changed = output_changed(device, default_monitor().as_deref());
                    if changed || !connected.load(Ordering::Acquire) {
                        break;
                    }
                    checked = Instant::now();
                }
            }
            thread::sleep(Duration::from_millis(50));
        }
        // Close both pipes and join before clearing the old samples.
        drop(child);
        changed || reports.is_some_and(|task| task.join().unwrap())
    })
}

fn listen_audio(source: usize, bus: &Bus, stop: &AtomicBool, mut open: impl FnMut() -> Result<(Process, String)>) {
    while !stop.load(Ordering::Acquire) {
        let changed = open().is_ok_and(|(child, device)| read_audio(child, &device, source, bus, stop));
        if stop.load(Ordering::Acquire) {
            return;
        }
        bus.lost(source);
        // Let the new route settle briefly. Back off for a full second on EOF or failure.
        thread::sleep(if changed { Duration::from_millis(200) } else { Duration::from_secs(1) });
    }
}

pub fn listen(source: Option<Source>, bus: Arc<Bus>, stop: Arc<AtomicBool>) {
    if let Some(source) = source {
        let system = bus.clone();
        let done = stop.clone();
        thread::spawn(move || listen_audio(SYSTEM, &system, &done, || audio(SYSTEM)));
        let screen = bus.clone();
        let done = stop.clone();
        thread::spawn(move || {
            if wayland() {
                if let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() {
                    let _ = rt.block_on(portal(source, screen.clone(), &done));
                }
            } else {
                let _ = x11(source, &screen, &done);
            }
            screen.screen_lost();
        });
    }
    listen_audio(MIC, &bus, &stop, || audio(MIC));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait_for(test: &dyn Fn() -> bool) {
        for _ in 0..100 {
            if test() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("capture did not reach expected state");
    }

    #[test]
    fn a_running_monitor_follows_the_default_output_and_never_accepts_the_mic() {
        let monitor = "headset.monitor";
        assert!(!output_changed(monitor, None), "a failed query should not stop a good stream");
        assert!(!output_changed(monitor, Some(monitor)));
        assert!(output_changed(monitor, Some("speakers.monitor")));
        // parec reports the actual device on connect and when the server moves a live stream.
        let status = b"Connected to device headset.monitor (index: 2, suspended: no).\nTime: 0.0 sec\r";
        let moved = b"Stream moved to device class_mic (3, not suspended).\x1b[K\n";
        let live = AtomicBool::new(false);
        assert!(!monitor_reports(status.as_slice(), "head.monitor", &live));
        assert!(!live.load(Ordering::Acquire));
        assert!(!monitor_reports(status.as_slice(), monitor, &live));
        assert!(live.load(Ordering::Acquire));
        assert!(monitor_reports(moved.as_slice(), monitor, &live), "reopen promptly on a move");
        assert!(!live.load(Ordering::Acquire));

        let spaced = b"Connected to device my sink.monitor (index: 3, suspended: no).\n";
        assert!(!monitor_reports(spaced.as_slice(), "my sink.monitor", &live));
        assert!(live.load(Ordering::Acquire));
        assert!(monitor_reports(spaced.as_slice(), "my", &live));

        let (monitor, other) = ("Review output.monitor", "Review output.monitor (二).monitor");
        let connected = |name: &str| format!("Connected to device {name} (index: 4, suspended: no).\n");
        let moved = |name: &str| format!("Stream moved to device {name} (5, not suspended).\n");
        assert!(!monitor_reports(connected(other).as_bytes(), other, &live));
        assert!(live.load(Ordering::Acquire));
        assert!(!monitor_reports(connected(monitor).as_bytes(), monitor, &live));
        assert!(monitor_reports(moved(other).as_bytes(), monitor, &live), "a longer name is another device");
    }

    #[test]
    fn audio_reconnects_after_eof_even_if_the_first_retry_fails() {
        use crate::{Preview, State};
        use std::{io::Write as _, sync::mpsc, time::Instant};

        // Substitute a pipe for parec. Closing its input ends just this source.
        let bus = Arc::new(Bus::default());
        let stop = Arc::new(AtomicBool::new(false));
        let preview = Preview { bus: bus.clone(), stop: stop.clone(), video: false };
        let (tx, rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            let mut attempts = 0;
            listen_audio(MIC, &bus, &stop, || {
                attempts += 1;
                if attempts == 2 {
                    anyhow::bail!("audio service still restarting");
                }
                let mut pipe = Process(tool("cat").stdin(Stdio::piped()).spawn()?);
                tx.send(pipe.0.stdin.take().unwrap()).unwrap();
                Ok((pipe, "mic".into()))
            });
            attempts
        });
        let connect = || {
            let mut pipe = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            pipe.write_all(&[32; 1920]).unwrap();
            wait_for(&|| preview.levels().mic == State::Live);
            pipe
        };
        let first = connect();
        let lost = Instant::now();
        drop(first);
        wait_for(&|| preview.levels().mic == State::Lost);
        let _second = connect();
        assert!(lost.elapsed() >= Duration::from_secs(2));
        drop(preview);
        assert_eq!(worker.join().unwrap(), 3);
    }

    #[test]
    fn a_hidden_window_resumes_after_mapping_and_stops_on_destroy() {
        use std::io::BufRead;
        use x11rb::protocol::xproto::{ChangeWindowAttributesAux, CreateWindowAux, WindowClass};

        // Never use the caller's display, even on a developer's desktop.
        let xvfb = Command::new("Xvfb")
            .args(["-displayfd", "1", "-screen", "0", "320x240x24", "-nolisten", "tcp"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        if matches!(&xvfb, Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
            eprintln!("Xvfb is not installed");
            return;
        }
        let mut server = Process(xvfb.unwrap());
        let number = std::io::BufReader::new(server.0.stdout.take().unwrap()).lines().next().unwrap().unwrap();
        let display = format!(":{number}");
        let (ctrl, n) = x11rb::connect(Some(&display)).unwrap();
        let screen = &ctrl.setup().roots[n];
        let id = ctrl.generate_id().unwrap();
        ctrl.create_window(
            screen.root_depth,
            id,
            screen.root,
            0,
            0,
            32,
            18,
            0,
            WindowClass::INPUT_OUTPUT,
            screen.root_visual,
            &CreateWindowAux::new().background_pixel(0x112233),
        )
        .unwrap()
        .check()
        .unwrap();
        ctrl.map_window(id).unwrap().check().unwrap();
        let (conn, _) = x11rb::connect(Some(&display)).unwrap();
        let capture = Source { title: "test".into(), window: true, id: id as usize };
        let bus = Arc::new(Bus::default());
        let receiver = bus.clone();
        let worker = thread::spawn(move || x11_on(conn, capture, &receiver, &AtomicBool::new(false)));
        wait_for(&|| bus.frame().is_some_and(|frame| frame[0] == 0x33));
        ctrl.unmap_window(id).unwrap().check().unwrap();
        thread::sleep(Duration::from_millis(300));
        assert!(!worker.is_finished(), "unmapped window is still alive");
        ctrl.change_window_attributes(id, &ChangeWindowAttributesAux::new().background_pixel(0xaabbcc))
            .unwrap()
            .check()
            .unwrap();
        ctrl.map_window(id).unwrap().check().unwrap();
        wait_for(&|| bus.frame().is_some_and(|frame| frame[0] == 0xcc));
        ctrl.destroy_window(id).unwrap().check().unwrap();
        wait_for(&|| worker.is_finished());
        worker.join().unwrap().ok();
    }

    #[tokio::test]
    async fn ending_a_preview_closes_the_portal_even_during_selection() {
        let stop = AtomicBool::new(true);
        let closed = AtomicBool::new(false);
        in_session(&stop, std::future::pending(), async {
            closed.store(true, Ordering::Release);
        })
        .await
        .unwrap();
        assert!(closed.load(Ordering::Acquire));
        closed.store(false, Ordering::Release);
        let error = in_session(&AtomicBool::new(false), async { anyhow::bail!("declined") }, async {
            closed.store(true, Ordering::Release);
        })
        .await;
        assert!(error.is_err() && closed.load(Ordering::Acquire));
    }

    #[test]
    fn picker_only_offers_sources_the_portal_exposes() {
        assert!(portal_choice(SourceType::VIRTUAL).is_err());
        let monitor = portal_choice(SourceType::MONITOR | SourceType::VIRTUAL).unwrap();
        assert_eq!(monitor.id, SourceType::MONITOR.bits() as usize);
        assert!(!monitor.title.contains("視窗"));
        let window = portal_choice(SourceType::WINDOW).unwrap();
        assert!(!window.title.contains("螢幕"));
        let both = portal_choice(SourceType::MONITOR | SourceType::WINDOW).unwrap();
        assert!(both.title.contains("螢幕或視窗"));
    }
}
