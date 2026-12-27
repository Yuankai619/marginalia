//! Course images: fetched from the backend with the session token, decoded off the UI thread, and kept within a
//! memory budget (a deck of full-size slides would otherwise take gigabytes).

use std::{collections::HashMap, sync::Arc};

use gpui_kit::{App, AppContext as _, Entity, EntityId, Global, RenderImage, SharedString, Size, Task, Window, size};
use image::Frame;

use crate::{net, session};

const BUDGET: usize = 320 * 1024 * 1024;

#[derive(Clone)]
pub enum Loaded {
    Pending,
    Ready(Arc<RenderImage>),
    Failed,
}

struct Entry {
    state: Loaded,
    bytes: usize,
    used: u64,
    waiting: Vec<EntityId>,
    _task: Option<Task<()>>,
}

#[derive(Default)]
pub struct Images {
    entries: HashMap<SharedString, Entry>,
    clock: u64,
}

struct Store(Entity<Images>);
impl Global for Store {}

pub fn init(cx: &mut App) {
    let store = cx.new(|_| Images::default());
    cx.set_global(Store(store));
}

/// The image at `url` (`/files/…`), starting to load it the first time. The current view is drawn again when it
/// arrives.
pub fn get(url: &SharedString, window: &Window, cx: &mut App) -> Loaded {
    let view = window.current_view();
    let store = cx.global::<Store>().0.clone();
    store.update(cx, |images, cx| {
        images.clock += 1;
        let now = images.clock;
        if let Some(entry) = images.entries.get_mut(url) {
            entry.used = now;
            if matches!(entry.state, Loaded::Pending) && !entry.waiting.contains(&view) {
                entry.waiting.push(view);
            }
            return entry.state.clone();
        }
        let Some(client) = session::client(cx) else {
            return Loaded::Pending;
        };
        let svg = cx.svg_renderer();
        let key = url.clone();
        let request = net::send({
            let url = url.to_string();
            async move {
                let bytes = client.file(&url).await.map_err(|error| error.to_string())?;
                tokio::task::spawn_blocking(move || {
                    if url.to_ascii_lowercase().ends_with(".svg") {
                        svg.render_single_frame(&bytes, 2.).map_err(|error| error.to_string())
                    } else {
                        decode(&bytes).map(Arc::new)
                    }
                })
                .await
                .map_err(|error| error.to_string())?
            }
        });
        let task = cx.spawn(async move |images, cx| {
            let result = request.await;
            let _ = images.update(cx, |images, cx| images.arrived(&key, result, cx));
        });
        let entry = Entry { state: Loaded::Pending, bytes: 0, used: now, waiting: vec![view], _task: Some(task) };
        images.entries.insert(url.clone(), entry);
        Loaded::Pending
    })
}

/// Forgets everything under `prefix`, after its files changed.
pub fn forget(prefix: &str, cx: &mut App) {
    let store = cx.global::<Store>().0.clone();
    store.update(cx, |images, cx| {
        let stale: Vec<_> = images.entries.keys().filter(|key| key.starts_with(prefix)).cloned().collect();
        stale.iter().for_each(|key| images.remove(key, cx));
    });
}

impl Images {
    fn arrived(&mut self, key: &SharedString, result: Result<Arc<RenderImage>, String>, cx: &mut App) {
        let Some(entry) = self.entries.get_mut(key) else {
            return;
        };
        entry.state = match result {
            Ok(image) => {
                entry.bytes = image.as_bytes(0).map_or(0, <[u8]>::len);
                Loaded::Ready(image)
            }
            Err(error) => {
                log::warn!("image {key}: {error}");
                Loaded::Failed
            }
        };
        for view in std::mem::take(&mut entry.waiting) {
            cx.notify(view);
        }
        let mut total: usize = self.entries.values().map(|entry| entry.bytes).sum();
        while total > BUDGET {
            let oldest = self
                .entries
                .iter()
                .filter(|(other, entry)| entry.bytes > 0 && *other != key)
                .min_by_key(|(_, entry)| entry.used)
                .map(|(oldest, entry)| (oldest.clone(), entry.bytes));
            let Some((oldest, bytes)) = oldest else { break };
            total -= bytes;
            self.remove(&oldest, cx);
        }
    }

    fn remove(&mut self, key: &SharedString, cx: &mut App) {
        if let Some(Entry { state: Loaded::Ready(image), .. }) = self.entries.remove(key) {
            cx.drop_image(image, None);
        }
    }
}

fn decode(bytes: &[u8]) -> Result<RenderImage, String> {
    let mut reader =
        image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let pixels = reader.decode().map_err(|error| error.to_string())?.into_rgba8();
    Ok(from_rgba(pixels))
}

pub fn from_rgba(mut pixels: image::RgbaImage) -> RenderImage {
    // GPUI draws BGRA.
    pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel.swap(0, 2));
    RenderImage::new(smallvec::smallvec![Frame::new(pixels)])
}

pub fn dimensions(image: &RenderImage) -> Size<f32> {
    let pixels = image.size(0);
    size(i32::from(pixels.width) as f32, i32::from(pixels.height) as f32)
}

/// An image element for the course file at `url`.
pub fn course_image(url: impl Into<SharedString>) -> gpui_kit::Img {
    let url = url.into();
    gpui_kit::img(move |window: &mut Window, cx: &mut App| match get(&url, window, cx) {
        Loaded::Pending => None,
        Loaded::Ready(image) => Some(Ok(image)),
        Loaded::Failed => Some(Err(gpui_kit::ImageCacheError::Asset("not loaded".into()))),
    })
}
