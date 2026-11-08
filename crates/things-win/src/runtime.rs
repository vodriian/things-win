//! Bridges tokio (needed by reqwest) and GPUI's executors.
//!
//! GPUI runs its own executors, and reqwest futures need a tokio reactor.
//! The app owns a tokio runtime as a Global; work is spawned there and the
//! JoinHandle is awaited from a GPUI task. Same idea as Zed's `gpui_tokio`
//! crate (Apache-2.0), which isn't published.

use std::future::Future;

use gpui_kit::{App, AppContext as _, Global, Task};

pub struct TokioRt(pub tokio::runtime::Runtime);

impl Global for TokioRt {}

pub fn init(cx: &mut App) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("things-tokio")
        .enable_all()
        .build()
        .expect("starting tokio runtime");
    cx.set_global(TokioRt(rt));
}

pub fn handle(cx: &App) -> tokio::runtime::Handle {
    cx.global::<TokioRt>().0.handle().clone()
}

/// Runs `fut` on tokio; the returned GPUI task resolves with its output.
/// The tokio task is aborted if the returned task is dropped.
pub fn spawn<R: Send + 'static>(
    cx: &App,
    fut: impl Future<Output = R> + Send + 'static,
) -> Task<Option<R>> {
    let join = cx.global::<TokioRt>().0.spawn(fut);
    let abort = join.abort_handle();
    let guard = AbortOnDrop(abort);
    cx.background_spawn(async move {
        let result = join.await.ok();
        drop(guard);
        result
    })
}

struct AbortOnDrop(tokio::task::AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}
