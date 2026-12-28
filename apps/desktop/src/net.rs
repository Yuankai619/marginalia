//! HTTP work runs on its own small tokio runtime; views await it from GPUI tasks.

use std::{
    pin::Pin,
    sync::OnceLock,
    task::{Context as TaskContext, Poll},
};

use gpui_kit::{Context, Task, Window};
use tokio::{runtime::Runtime, task::JoinHandle};

fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("net")
            .enable_all()
            .build()
            .expect("the system can start two threads")
    })
}

/// A request in flight. Dropping it cancels the request.
pub struct Request<T>(JoinHandle<T>);

impl<T> Drop for Request<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl<T> Future for Request<T> {
    type Output = T;

    fn poll(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<T> {
        // Only dropping this future aborts the task, so a join error is a panic in it: pass it on.
        Pin::new(&mut self.0).poll(cx).map(|result| result.expect("a request does not panic"))
    }
}

pub fn send<T: Send + 'static>(work: impl Future<Output = T> + Send + 'static) -> Request<T> {
    Request(runtime().spawn(work))
}

/// Runs `work` and hands its result to the view. Dropping the task cancels it, as does the view going away.
pub fn load<V: 'static, T: Send + 'static>(
    window: &Window,
    cx: &mut Context<V>,
    work: impl Future<Output = T> + Send + 'static,
    done: impl FnOnce(&mut V, T, &mut Window, &mut Context<V>) + 'static,
) -> Task<()> {
    let request = send(work);
    cx.spawn_in(window, async move |view, cx| {
        let result = request.await;
        let _ = view.update_in(cx, |view, window, cx| {
            done(view, result, window, cx);
            cx.notify();
        });
    })
}
