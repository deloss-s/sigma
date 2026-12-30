//! Draws assets/icon.svg into the PNG given as the argument. Used by the build script.

use sigma::model::Doc;

fn main() {
    let to = std::env::args().nth(1).expect("the path of the PNG");
    let mut doc = Doc::default();
    let page = doc.pages[0];
    let id = sigma::svg::import(&mut doc, include_bytes!("../assets/icon.svg"), "icon", page).expect("a good SVG");
    let mut gpu = sigma::render::Gpu::standalone().expect("a graphics card");
    let img = gpu.picture(&doc, &[id], kurbo::Rect::new(0.0, 0.0, 1024.0, 1024.0), 1.0, None).expect("a picture");
    img.save(to).expect("the PNG is written");
}
