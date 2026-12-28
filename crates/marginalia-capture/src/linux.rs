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
    time::Duration,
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

use crate::{Bus, HEIGHT, Source, WIDTH, inputs::MIC};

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
    let id = source.id as u32;
    if source.window {
        composite::query_version(&conn, 0, 4)?.reply()?;
        composite::redirect_window(&conn, id, composite::Redirect::AUTOMATIC)?.check()?;
    }
    while !stop.load(Ordering::Acquire) {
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
        let frame = conn.get_image(ImageFormat::Z_PIXMAP, drawable, 0, 0, w, h, u32::MAX)?.reply()?;
        if source.window {
            conn.free_pixmap(drawable)?;
        }
        bus.picture(&frame.data, w.into(), h.into(), w as usize * 4);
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

async fn portal(source: Source, bus: Arc<Bus>, stop: &AtomicBool) -> Result<()> {
    let proxy = Screencast::new().await?;
    let session = proxy.create_session(Default::default()).await?;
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
                "videorate",
                "drop-only=true",
                "max-rate=10",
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
    while !stop.load(Ordering::Acquire) && gst.0.try_wait()?.is_none() {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let _ = session.close().await;
    Ok(())
}

fn audio(source: usize, bus: Arc<Bus>) -> Result<Process> {
    let device = if source == MIC {
        "@DEFAULT_SOURCE@".to_string()
    } else {
        let sink = tool("pactl").arg("get-default-sink").output()?;
        ensure!(sink.status.success(), "cannot find monitor");
        format!("{}.monitor", String::from_utf8(sink.stdout)?.trim())
    };
    let mut child = Process(
        tool("parec")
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
            .spawn()?,
    );
    let mut pcm = child.0.stdout.take().unwrap();
    thread::spawn(move || {
        let mut buf = [0; 1920];
        while pcm.read_exact(&mut buf).is_ok() {
            bus.samples(
                source,
                buf.as_chunks::<2>().0.iter().map(|s| i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.),
            );
        }
        bus.lost(source);
    });
    Ok(child)
}

pub fn listen(source: Option<Source>, bus: Arc<Bus>, stop: Arc<AtomicBool>) {
    let mut devices = Vec::new();
    for channel in 0..=usize::from(source.is_some()) {
        match audio(channel, bus.clone()) {
            Ok(device) => devices.push(device),
            Err(_) => bus.lost(channel),
        }
    }
    if let Some(source) = source {
        let screen = bus.clone();
        let done = stop.clone();
        thread::spawn(move || {
            if wayland() {
                if let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() {
                    rt.block_on(async {
                        tokio::select! {
                            _ = portal(source, screen.clone(), &done) => {},
                            _ = async {
                                while !done.load(Ordering::Acquire) {
                                    tokio::time::sleep(Duration::from_millis(100)).await;
                                }
                            } => {},
                        }
                    });
                }
            } else {
                let _ = x11(source, &screen, &done);
            }
            screen.screen_lost();
        });
    }
    while !stop.load(Ordering::Acquire) {
        thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
