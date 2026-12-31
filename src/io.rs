//! Files: a `.sigma` file is a zip with the document as JSON, its images and a preview.

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::model::*;
use crate::render::Gpu;

const VERSION: u32 = 1;
pub const EXT: &str = "sigma";

#[derive(Serialize, Deserialize)]
struct File {
    version: u32,
    pages: Vec<Id>,
    next: Id,
    nodes: Vec<Arc<Node>>,
}

pub fn to_bytes(doc: &Doc, preview: Option<Vec<u8>>) -> Result<Vec<u8>, String> {
    let mut nodes: Vec<Arc<Node>> = doc.nodes.values().cloned().collect();
    nodes.sort_by_key(|n| n.id);
    // Images that nothing uses any more are left out.
    let mut used: Vec<&String> = nodes
        .iter()
        .flat_map(|n| n.fills.iter().chain(&n.strokes))
        .filter_map(|p| if let PaintKind::Image { image, .. } = &p.kind { Some(image) } else { None })
        .collect();
    used.sort();
    used.dedup();
    let mut zip = zip::ZipWriter::new(Cursor::new(vec![]));
    let packed = zip::write::SimpleFileOptions::default();
    let stored = packed.compression_method(zip::CompressionMethod::Stored);
    let err = |e: &dyn std::fmt::Display| e.to_string();
    zip.start_file("document.json", packed).map_err(|e| err(&e))?;
    let file = File { version: VERSION, pages: doc.pages.clone(), next: doc.next, nodes: nodes.clone() };
    zip.write_all(&serde_json::to_vec(&file).map_err(|e| err(&e))?).map_err(|e| err(&e))?;
    for key in used {
        if let Some(b) = doc.images.get(key) {
            zip.start_file(format!("images/{key}"), stored).map_err(|e| err(&e))?;
            zip.write_all(b).map_err(|e| err(&e))?;
        }
    }
    if let Some(p) = preview {
        zip.start_file("preview.png", stored).map_err(|e| err(&e))?;
        zip.write_all(&p).map_err(|e| err(&e))?;
    }
    Ok(zip.finish().map_err(|e| err(&e))?.into_inner())
}

pub fn from_bytes(bytes: &[u8]) -> Result<Doc, String> {
    let bad = |_| "This is not a Sigma file".to_owned();
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(bad)?;
    let mut json = vec![];
    zip.by_name("document.json").map_err(bad)?.read_to_end(&mut json).map_err(|e| e.to_string())?;
    let file: File = serde_json::from_slice(&json).map_err(|e| format!("The file is damaged: {e}"))?;
    if file.version > VERSION {
        return Err("This file was made with a newer version of Sigma".into());
    }
    let mut doc = Doc { pages: file.pages, next: file.next, ..Default::default() };
    doc.nodes = file.nodes.into_iter().map(|n| (n.id, n)).collect();
    let names: Vec<String> = zip.file_names().flatten().filter_map(|n| n.strip_prefix("images/").map(str::to_owned)).collect();
    for key in names {
        let mut b = vec![];
        let mut f = zip.by_name(&format!("images/{key}")).map_err(|e| e.to_string())?;
        f.read_to_end(&mut b).map_err(|e| e.to_string())?;
        drop(f);
        doc.images.insert(key, Arc::new(b));
    }
    repair(&mut doc);
    if doc.pages.is_empty() {
        doc.add_page("Page 1");
    }
    doc.touch();
    Ok(doc)
}

/// A file from elsewhere may not hold together; the editor counts on a sound tree.
fn repair(doc: &mut Doc) {
    doc.pages.retain(|p| doc.nodes.get(p).is_some_and(|n| n.is_page()));
    let mut seen = std::collections::HashSet::new();
    let mut todo: Vec<Id> = doc.pages.clone();
    seen.extend(todo.iter().copied());
    while let Some(id) = todo.pop() {
        let kids: Vec<Id> = doc.children(id).iter().copied().filter(|c| doc.has(*c) && seen.insert(*c)).collect();
        if kids != doc.children(id) {
            doc.node_mut(id).children.clone_from(&kids);
        }
        for c in kids {
            if doc.parent(c) != id {
                doc.node_mut(c).parent = id;
            }
            if let Some(t) = doc.node(c).text()
                && (t.runs.is_empty() || t.runs.iter().map(|r| r.len).sum::<usize>() != t.text.len())
            {
                let style = t.runs.first().map(|r| r.style.clone()).unwrap_or_default();
                let len = t.text.len();
                doc.node_mut(c).text_mut().expect("it is a text").runs = vec![Run { len, style }];
            }
            todo.push(c);
        }
    }
    doc.nodes.retain(|id, _| seen.contains(id));
    doc.next = doc.next.max(seen.iter().max().copied().unwrap_or(0) + 1);
}

/// Writes next to the file first, so that a crash never leaves half a file.
pub fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let say = |e: std::io::Error| format!("Cannot write {}: {e}", path.display());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(say)?;
    }
    let part = path.with_extension("sigma-part");
    std::fs::write(&part, bytes).map_err(say)?;
    std::fs::rename(&part, path).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        say(e)
    })
}

pub fn open(path: &Path) -> Result<Doc, String> {
    from_bytes(&std::fs::read(path).map_err(|e| format!("Cannot open {}: {e}", path.display()))?)
}

pub fn read_preview(path: &Path) -> Option<image::RgbaImage> {
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(std::fs::File::open(path).ok()?)).ok()?;
    let mut b = vec![];
    zip.by_name("preview.png").ok()?.read_to_end(&mut b).ok()?;
    Some(image::load_from_memory(&b).ok()?.to_rgba8())
}

pub fn preview(gpu: &mut Gpu, doc: &Doc) -> Option<Vec<u8>> {
    let page = doc.pages[0];
    // The first frame says more about a document than everything at once.
    let kids = doc.children(page);
    let one = kids.iter().rev().find(|c| doc.node(**c).is_frame() && doc.node(**c).w >= 200.0).copied();
    let ids = one.map_or_else(|| kids.to_vec(), |f| vec![f]);
    let b = doc.bounds_of(&ids)?;
    if b.width() < 1.0 || b.height() < 1.0 {
        return None;
    }
    // The picture is 4:3. A tall frame shows its top.
    let (w, h) = if one.is_some() { (b.width(), b.width() * 0.75) } else { (b.width().max(b.height() / 0.75) * 1.1, b.height().max(b.width() * 0.75) * 1.1) };
    let area = if one.is_some() {
        kurbo::Rect::from_origin_size(b.origin(), (w, h))
    } else {
        kurbo::Rect::from_center_size(b.center(), (w, h))
    };
    let img = gpu.picture(doc, &ids, area, 480.0 / w, Some(background(doc, page))).ok()?;
    encode(&img, Format::Png).ok()
}

pub fn background(doc: &Doc, page: Id) -> Color {
    doc.get(page).and_then(|p| p.fills.first()).filter(|f| f.visible).map_or(Color::hex(DEFAULT_BACKGROUND), Paint::color)
}

pub fn encode(img: &image::RgbaImage, format: Format) -> Result<Vec<u8>, String> {
    let mut out = Cursor::new(vec![]);
    if format == Format::Jpg {
        let mut rgb = image::RgbImage::new(img.width(), img.height());
        for (a, b) in rgb.pixels_mut().zip(img.pixels()) {
            let k = b[3] as u32;
            a.0 = [0, 1, 2].map(|i| ((b[i] as u32 * k + 255 * (255 - k)) / 255) as u8);
        }
        let e = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92);
        rgb.write_with_encoder(e).map_err(|e| e.to_string())?;
    } else {
        img.write_to(&mut out, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    }
    Ok(out.into_inner())
}

/// One node, or a whole page, as a file.
pub fn export(gpu: &mut Gpu, doc: &Doc, id: Id, e: &Export) -> Result<Vec<u8>, String> {
    let n = doc.get(id).ok_or("Nothing to export")?;
    let (ids, area, base) = if n.is_page() {
        let all = n.children.clone();
        let area = all.iter().map(|c| crate::svg::ink_bounds(doc, *c)).reduce(|a, b| a.union(b)).ok_or("The page is empty")?;
        (all, area, Some(background(doc, id)))
    } else {
        (vec![id], crate::svg::ink_bounds(doc, id), None)
    };
    match e.format {
        Format::Png | Format::Jpg => encode(&gpu.picture(doc, &ids, area, e.scale, base)?, e.format),
        Format::Svg => Ok(crate::svg::export(doc, &ids, area, e.scale, base).into_bytes()),
        Format::Pdf => crate::svg::pdf(&crate::svg::export(doc, &ids, area, e.scale, base)),
    }
}

pub fn safe_name(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '-' } else { c }).collect();
    let s = s.trim().trim_matches('.').to_owned();
    if s.is_empty() { "Untitled".into() } else { s }
}

/// A path in `dir` that is not taken yet.
pub fn free_path(dir: &Path, name: &str, ext: &str) -> PathBuf {
    let name = safe_name(name);
    (1..)
        .map(|i| dir.join(if i == 1 { format!("{name}.{ext}") } else { format!("{name} {i}.{ext}") }))
        .find(|p| !p.exists())
        .expect("some name is free")
}

/// Where the program keeps drafts and settings. `SIGMA_DATA` moves it, which the tests use.
pub fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("SIGMA_DATA") {
        return d.into();
    }
    let home = PathBuf::from(std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).unwrap_or_default());
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support/Sigma")
    } else if let Some(a) = std::env::var_os("APPDATA") {
        PathBuf::from(a).join("Sigma")
    } else {
        home.join(".local/share/sigma")
    }
}

/// Folders on the first page only sort the files. On the disk every file stays where it is.
#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Folder {
    pub name: String,
    pub files: Vec<PathBuf>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub recent: Vec<PathBuf>,
    pub folders: Vec<Folder>,
    /// `None` follows the system.
    pub dark: Option<bool>,
    pub snap_objects: bool,
    pub snap_pixels: bool,
    pub rulers: bool,
    pub pixel_grid: bool,
    pub layout_grids: bool,
    pub nudge: f64,
    pub window: Window,
}

/// The size and the place of the window, in points. Full screen is not kept.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(default)]
pub struct Window {
    pub size: [f32; 2],
    /// Of the top left corner. `None` before the first start.
    pub place: Option<[f32; 2]>,
}

impl Default for Window {
    fn default() -> Self {
        Window { size: [1440.0, 900.0], place: None }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings { recent: vec![], folders: vec![], dark: None, snap_objects: true, snap_pixels: true, rulers: false, pixel_grid: true, layout_grids: true, nudge: 10.0, window: Window::default() }
    }
}

impl Settings {
    pub fn load() -> Self {
        std::fs::read(data_dir().join("settings.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub fn save(&self) {
        if let Ok(b) = serde_json::to_vec_pretty(self) {
            let _ = write_file(&data_dir().join("settings.json"), &b);
        }
    }
    pub fn remember(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_owned());
        self.recent.truncate(100);
        self.save();
    }
    /// The file got another name or place.
    pub fn moved(&mut self, old: &Path, new: &Path) {
        self.recent.retain(|p| p != old);
        for f in self.folders.iter_mut().flat_map(|f| &mut f.files).filter(|f| *f == old) {
            *f = new.to_owned();
        }
        self.remember(new);
    }
    pub fn folder_of(&self, path: &Path) -> Option<&str> {
        self.folders.iter().find(|f| f.files.iter().any(|p| p == path)).map(|f| &*f.name)
    }
    /// A file is in one folder at most.
    pub fn put_in(&mut self, path: &Path, folder: Option<&str>) {
        for f in &mut self.folders {
            f.files.retain(|p| p != path);
            if Some(&*f.name) == folder {
                f.files.push(path.to_owned());
            }
        }
        self.save();
    }
    /// Every folder has a name of its own.
    fn free_name(&self, name: &str) -> String {
        let name = name.trim();
        let taken = |n: &str| self.folders.iter().any(|f| f.name == n);
        std::iter::once(name.to_owned()).chain((2..).map(|i| format!("{name} {i}"))).find(|n| !taken(n)).unwrap_or_default()
    }
    pub fn add_folder(&mut self, name: &str) -> String {
        let name = self.free_name(name);
        self.folders.push(Folder { name: name.clone(), files: vec![] });
        self.save();
        name
    }
    pub fn rename_folder(&mut self, old: &str, name: &str) -> String {
        if old == name.trim() {
            return old.to_owned();
        }
        let name = self.free_name(name);
        if let Some(f) = self.folders.iter_mut().find(|f| f.name == old) {
            f.name = name.clone();
        }
        self.save();
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::Rect;

    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="80">
        <defs><linearGradient id="g"><stop offset="0" stop-color="#f00"/><stop offset="1" stop-color="#00f"/></linearGradient></defs>
        <g transform="translate(10 10) scale(2)" opacity="0.5"><rect width="20" height="10" fill="url(#g)"/><circle cx="5" cy="5" r="3" fill="none" stroke="#0f0"/></g>
        <path d="M0 0L10 0L10 10Z" fill="#123456"/></svg>"##;

    #[test]
    fn files_round_trip() {
        let mut d = Doc::default();
        let p = d.pages[0];
        let img = encode(&image::RgbaImage::from_pixel(2, 2, image::Rgba([1, 2, 3, 255])), Format::Png).unwrap();
        let key = d.add_image(img);
        let id = d.insert(Node { fills: vec![Paint::image(key.clone())], ..Node::new(Kind::Rect, "pic", Rect::new(0.0, 0.0, 9.0, 9.0)) }, p, None);
        d.insert(Node::new(Kind::Text(TextData::new("Привет", TextStyle::default())), "t", Rect::new(0.0, 0.0, 9.0, 9.0)), p, None);
        d.add_image(vec![1, 2, 3]);
        let back = from_bytes(&to_bytes(&d, None).unwrap()).unwrap();
        assert_eq!((back.nodes.len(), back.images.len()), (3, 1));
        assert_eq!(back.node(id), d.node(id));
        assert!(from_bytes(b"junk").is_err());
    }

    #[test]
    fn broken_trees_are_repaired() {
        let mut d = Doc::default();
        let p = d.pages[0];
        let a = d.insert(Node::new(Kind::Group, "a", Rect::ZERO), p, None);
        d.node_mut(a).children = vec![a, 999];
        let back = from_bytes(&to_bytes(&d, None).unwrap()).unwrap();
        assert!(back.children(a).is_empty());
    }

    #[test]
    fn svg_in_and_out() {
        let mut d = Doc::default();
        let p = d.pages[0];
        let f = crate::svg::import(&mut d, SVG.as_bytes(), "x", p).unwrap();
        crate::layout::settle(&mut d, p);
        let g = d.children(f)[0];
        assert_eq!((d.node(f).w, d.node(g).opacity, d.children(g).len()), (100.0, 0.5, 2));
        assert_eq!(d.bounds(g), Rect::new(10.0, 10.0, 50.0, 30.0));
        assert!(matches!(d.node(d.children(g)[0]).fills[0].kind, PaintKind::Gradient(_)));
        let out = crate::svg::export(&d, &[f], d.bounds(f), 1.0, None);
        let again = crate::svg::import(&mut d, out.as_bytes(), "y", p).unwrap();
        assert_eq!(d.node(again).h, 80.0);
        assert!(crate::svg::pdf(&out).unwrap().starts_with(b"%PDF"));
    }
}
