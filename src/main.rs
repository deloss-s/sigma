#![windows_subsystem = "windows"]

#[cfg(target_os = "macos")]
mod mac;

fn main() -> eframe::Result {
    let window = sigma::io::Settings::load().window;
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Sigma")
        // An empty icon keeps the one of the bundle in the Dock.
        .with_icon(egui::IconData::default())
        // Nothing about maximized: macOS takes a window as large as the screen for a maximized one,
        // and asking for the opposite makes it smaller.
        .with_inner_size(window.size)
        .with_min_inner_size([900.0, 560.0])
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false)
        .with_drag_and_drop(true);
    if let Some(at) = window.place {
        viewport = viewport.with_position(at);
    }
    let options = eframe::NativeOptions { viewport, wgpu_options: sigma::gpu_setup::configuration(), ..Default::default() };
    let files = std::env::args_os().skip(1).map(std::path::PathBuf::from).filter(|p| p.is_file());
    sigma::inbox::put(files);
    let app: eframe::AppCreator = Box::new(|cc| Ok(Box::new(sigma::ui::app::App::new(cc))));
    #[cfg(target_os = "macos")]
    return mac::run(options, app);
    #[cfg(not(target_os = "macos"))]
    eframe::run_native("Sigma", options, app)
}
