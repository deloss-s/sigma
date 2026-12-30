//! Files that the system asks to open, for example after a double click in the Finder.

use std::path::PathBuf;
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
