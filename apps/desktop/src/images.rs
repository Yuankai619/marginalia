//! Course images: fetched from the backend with the session token, decoded off the UI thread, and kept within a
//! memory budget (a deck of full-size slides would otherwise take gigabytes).

use std::{collections::HashMap, sync::Arc};

use gpui_kit::{
    App, AppContext as _, Context, Entity, EntityId, Global, RenderImage, SharedString, Size, Task, Window, size,
};
use image::Frame;
use marginalia_client::{Client, CourseInfo};
use marginalia_core::images::file_url;

use crate::{net, session};

const BUDGET: usize = 320 * 1024 * 1024;
/// Requests at a time.
const AT_ONCE: usize = 6;
/// Waiting for their turn. More than a window shows were scrolled past: they are asked for again when they come back.
const WAITING: usize = 64;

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
    /// `None` until it is its turn.
    task: Option<Task<()>>,
}

/// The same address means another picture in another courses folder.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    folder: SharedString,
    url: SharedString,
}

fn key(url: &SharedString, cx: &App) -> Key {
    Key { folder: session::session(cx).read(cx).folder().to_owned().into(), url: url.clone() }
}

#[derive(Default)]
pub struct Images {
    entries: HashMap<Key, Entry>,
    /// The `uid`s of the courses whose pictures these are, by id.
    courses: HashMap<String, Option<String>>,
    clock: u64,
}

struct Store(Entity<Images>);
impl Global for Store {}

pub fn init(cx: &mut App) {
    let store = cx.new(|_| Images::default());
    cx.set_global(Store(store));
}

/// For another backend: requests to the old one are dropped, and what they were for is asked for again. Pictures of
/// another folder go.
pub fn reconnect(cx: &mut App) {
    let store = cx.global::<Store>().0.clone();
    let folder = session::session(cx).read(cx).folder().to_owned();
    store.update(cx, |images, cx| {
        images.drop_where(|key, entry| key.folder != folder || !matches!(entry.state, Loaded::Ready(_)), cx)
    });
}

/// The image at `url` (`/files/…`), starting to load it the first time. The current view is drawn again when it
/// arrives.
pub fn get(url: &SharedString, window: &Window, cx: &mut App) -> Loaded {
    let view = window.current_view();
    let store = cx.global::<Store>().0.clone();
    let key = key(url, cx);
    store.update(cx, |images, cx| {
        images.clock += 1;
        let now = images.clock;
        if let Some(entry) = images.entries.get_mut(&key) {
            entry.used = now;
            if matches!(entry.state, Loaded::Pending) && !entry.waiting.contains(&view) {
                entry.waiting.push(view);
            }
            return entry.state.clone();
        }
        let entry = Entry { state: Loaded::Pending, bytes: 0, used: now, waiting: vec![view], task: None };
        images.entries.insert(key, entry);
        images.load_next(cx);
        Loaded::Pending
    })
}

/// Forgets the pictures of another course that had the name of this one before.
pub fn loaded(course: &CourseInfo, cx: &mut App) {
    let store = cx.global::<Store>().0.clone();
    let before = store.update(cx, |images, _| images.courses.insert(course.id.clone(), course.uid.clone()));
    if before.is_some_and(|before| before != course.uid) {
        forget(&format!("{}/", file_url(&course.id, &[])), cx);
    }
}

/// Forgets everything under `prefix`, after its files changed.
pub fn forget(prefix: &str, cx: &mut App) {
    let store = cx.global::<Store>().0.clone();
    store.update(cx, |images, cx| images.drop_where(|key, _| key.url.starts_with(prefix), cx));
}

/// How many addresses with `part` in them have been asked for and not forgotten.
#[cfg(test)]
pub fn count(part: &str, cx: &App) -> usize {
    cx.global::<Store>().0.read(cx).entries.keys().filter(|key| key.url.contains(part)).count()
}

/// How wide the picture at `url` is, once it is there.
#[cfg(test)]
pub fn width(url: &'static str, cx: &App) -> Option<u32> {
    match &cx.global::<Store>().0.read(cx).entries.get(&key(&url.into(), cx))?.state {
        Loaded::Ready(image) => Some(dimensions(image).width as u32),
        _ => None,
    }
}

impl Images {
    /// Starts what was drawn last first, as many as may run at once.
    fn load_next(&mut self, cx: &mut Context<Self>) {
        let Some(client) = session::client(cx) else { return };
        let pending = |entry: &Entry| matches!(entry.state, Loaded::Pending);
        let mut running = self.entries.values().filter(|entry| pending(entry) && entry.task.is_some()).count();
        let queued = self.entries.iter().filter(|(_, entry)| pending(entry) && entry.task.is_none());
        let mut queued: Vec<_> = queued.map(|(key, entry)| (entry.used, key.clone())).collect();
        queued.sort_by_key(|(used, _)| std::cmp::Reverse(*used));
        for (n, (_, key)) in queued.into_iter().enumerate() {
            if running < AT_ONCE {
                running += 1;
                let task = Self::load(client.clone(), key.clone(), cx);
                if let Some(entry) = self.entries.get_mut(&key) {
                    entry.task = Some(task);
                }
            } else if n >= WAITING
                && let Some(entry) = self.entries.remove(&key)
            {
                // Whoever still shows it asks again.
                entry.waiting.into_iter().for_each(|view| App::notify(cx, view));
            }
        }
    }

    fn load(client: Client, key: Key, cx: &mut Context<Self>) -> Task<()> {
        let svg = cx.svg_renderer();
        let request = net::send({
            let url = key.url.to_string();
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
        cx.spawn(async move |images, cx| {
            let result = request.await;
            let _ = images.update(cx, |images, cx| {
                images.arrived(&key, result, cx);
                images.load_next(cx);
            });
        })
    }

    fn drop_where(&mut self, stale: impl Fn(&Key, &Entry) -> bool, cx: &mut App) {
        let stale: Vec<_> =
            self.entries.iter().filter(|(key, entry)| stale(key, entry)).map(|(key, _)| key.clone()).collect();
        stale.iter().for_each(|key| self.remove(key, cx));
    }

    fn arrived(&mut self, key: &Key, result: Result<Arc<RenderImage>, String>, cx: &mut App) {
        let Some(entry) = self.entries.get_mut(key) else {
            return;
        };
        entry.state = match result {
            Ok(image) => {
                entry.bytes = image.as_bytes(0).map_or(0, <[u8]>::len);
                Loaded::Ready(image)
            }
            Err(error) => {
                log::warn!("image {}: {error}", key.url);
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

    fn remove(&mut self, key: &Key, cx: &mut App) {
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
