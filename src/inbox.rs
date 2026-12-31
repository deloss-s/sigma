//! What comes from the system and not through egui: files to open, for example after a double click
//! in the Finder, and the keys of a paste.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

static FILES: Mutex<Vec<PathBuf>> = Mutex::new(vec![]);
static WINDOW: OnceLock<egui::Context> = OnceLock::new();

pub fn put(files: impl IntoIterator<Item = PathBuf>) {
    FILES.lock().expect("nothing panics with the lock").extend(files);
    if let Some(w) = WINDOW.get() {
        w.request_repaint();
    }
}

pub fn take() -> Vec<PathBuf> {
    std::mem::take(&mut *FILES.lock().expect("nothing panics with the lock"))
}

pub fn wakes(window: &egui::Context) {
    let _ = WINDOW.set(window.clone());
}

static PASTED: AtomicBool = AtomicBool::new(false);

pub fn pasted() {
    PASTED.store(true, Ordering::Relaxed);
}

/// True once for every press of the keys.
pub fn take_pasted() -> bool {
    PASTED.swap(false, Ordering::Relaxed)
}
