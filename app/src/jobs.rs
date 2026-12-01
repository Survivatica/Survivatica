//! Background jobs with progress and cancellation, polled from the UI thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui;

/// Handed to the job closure.
#[derive(Clone)]
pub struct JobHandle {
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    ctx: egui::Context,
}

impl JobHandle {
    /// Report progress in [0, 1] and wake the UI.
    pub fn set_progress(&self, p: f32) {
        self.progress.store(p.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        self.ctx.request_repaint();
    }

    pub fn cancel_flag(&self) -> &AtomicBool {
        &self.cancel
    }

    /// The job was cancelled (or dropped): stop as soon as convenient.
    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

pub struct Job<T> {
    pub label: String,
    rx: Receiver<Result<T, String>>,
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
}

impl<T: Send + 'static> Job<T> {
    pub fn spawn(
        label: impl Into<String>,
        ctx: &egui::Context,
        work: impl FnOnce(&JobHandle) -> Result<T, String> + Send + 'static,
    ) -> Self {
        let (tx, rx) = channel();
        let handle = JobHandle { progress: Arc::default(), cancel: Arc::default(), ctx: ctx.clone() };
        let job = Self { label: label.into(), rx, progress: handle.progress.clone(), cancel: handle.cancel.clone() };
        std::thread::Builder::new()
            .name("litestudio-job".into())
            .spawn(move || {
                // A panic (malformed file...) becomes an error with its message.
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&handle)))
                    .unwrap_or_else(|payload| Err(panic_message(payload.as_ref())));
                // The receiver may be gone if the job was dropped; that's fine.
                let _ = tx.send(result);
                handle.ctx.request_repaint();
            })
            .expect("spawning a thread");
        job
    }

    /// `Some` once the job has finished (successfully or not).
    pub fn poll(&mut self) -> Option<Result<T, String>> {
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("la tâche s'est arrêtée de façon inattendue".into())),
        }
    }

    pub fn progress(&self) -> f32 {
        f32::from_bits(self.progress.load(Ordering::Relaxed))
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// A job nobody waits for any more stops (if it checks its cancel flag).
impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    let what = payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "erreur inconnue".to_owned());
    log::error!("background job panicked: {what}");
    format!("erreur interne : {what}")
}
