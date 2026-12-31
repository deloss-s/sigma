//! The window: tabs, panels, and what the commands do.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use egui::{Color32, Event, Sense, Ui, vec2};
use kurbo::{Affine, Point, Vec2};
use lucide_icons::Icon;

use super::canvas::{Canvas, Tool};
use super::commands::Cmd;
use super::home::Home;
use super::left::Left;
use super::picker::Picker;
use super::theme::{self, theme};
use super::widgets::*;
use crate::editor::{Clip, Editor};
use crate::io::{self, Settings};
use crate::model::*;
use crate::render::Gpu;

/// What the canvas and the panels use besides the document.
pub struct Shared {
    pub settings: Settings,
    pub gpu: Option<Gpu>,
    pub render_state: Option<eframe::egui_wgpu::RenderState>,
    pub clip: Option<Clip>,
    /// The style of the last text that was edited: new ones start with it.
    pub text_style: TextStyle,
    pub toast: Option<(String, Instant, bool)>,
    /// A field of a panel had the keyboard when the frame began.
    pub typing: bool,
    pub fonts: super::fonts::Fonts,
}

impl Shared {
    pub fn fail(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), Instant::now(), true));
    }
    pub fn say(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), Instant::now(), false));
    }
}

pub struct Tab {
    pub ed: Editor,
    pub canvas: Canvas,
    pub left: Left,
    pub picker: Option<Picker>,
    pub saving: bool,
    /// Where to put the file on the first page once it is written.
    folder: Option<String>,
    /// Do not try again before the document changes.
    failed: u64,
}

impl Tab {
    fn new(doc: Doc, path: Option<PathBuf>) -> Self {
        Tab { ed: Editor::new(doc, path), canvas: Canvas::default(), left: Left::default(), picker: None, saving: false, folder: None, failed: 0 }
    }
    pub fn name(&self) -> String {
        self.ed.path.as_ref().and_then(|p| p.file_stem()).map_or("Untitled".into(), |s| s.to_string_lossy().into_owned())
    }
}

type Saved = (u64, u64, Result<(), String>);

pub struct App {
    pub tabs: Vec<Tab>,
    /// `None` is the list of files.
    pub active: Option<usize>,
    pub shared: Shared,
    home: Home,
    saved: (mpsc::Sender<Saved>, mpsc::Receiver<Saved>),
    panels: bool,
    actions: Option<String>,
    shortcuts: bool,
    /// Of the Figma files opened so far. A paste from Figma only names its pictures.
    pictures: crate::figma::Pictures,
    window_changed: Option<Instant>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext) -> Self {
        crate::inbox::wakes(&cc.egui_ctx);
        theme::setup(&cc.egui_ctx);
        let settings = Settings::load();
        let mut shared = Shared { settings, gpu: None, render_state: cc.wgpu_render_state.clone(), clip: None, text_style: TextStyle::default(), toast: None, typing: false, fonts: Default::default() };
        apply_theme(&cc.egui_ctx, &shared.settings);
        match &cc.wgpu_render_state {
            Some(rs) => match Gpu::new(rs.device.clone(), rs.queue.clone()) {
                Ok(g) => shared.gpu = Some(g),
                Err(e) => shared.fail(format!("The graphics card cannot draw the canvas: {e}")),
            },
            None => shared.fail("There is no graphics card to draw with"),
        }
        App {
            tabs: vec![],
            active: None,
            shared,
            home: Home::default(),
            saved: mpsc::channel(),
            panels: true,
            actions: None,
            shortcuts: false,
            pictures: Default::default(),
            window_changed: None,
        }
    }

    pub fn tab(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.active?)
    }

    pub fn new_file(&mut self) {
        self.tabs.push(Tab::new(Doc::default(), None));
        self.active = Some(self.tabs.len() - 1);
    }

    pub fn open_path(&mut self, path: &Path) {
        if let Some(i) = self.tabs.iter().position(|t| t.ed.path.as_deref() == Some(path)) {
            self.active = Some(i);
            return;
        }
        match io::open(path) {
            Ok(doc) => {
                self.tabs.push(Tab::new(doc, Some(path.to_owned())));
                self.active = Some(self.tabs.len() - 1);
                self.shared.settings.remember(path);
            }
            Err(e) => self.shared.fail(e),
        }
    }

    // ---- saving ----

    fn path_for(tab: &mut Tab) -> PathBuf {
        tab.ed.path.get_or_insert_with(|| io::free_path(&io::data_dir().join("Drafts"), "Untitled", io::EXT)).clone()
    }

    /// Writes changed documents a moment after the last change, on another thread.
    fn autosave(&mut self, ctx: &egui::Context) {
        while let Ok((uid, rev, result)) = self.saved.1.try_recv() {
            if let Some(t) = self.tabs.iter_mut().find(|t| t.ed.uid == uid) {
                t.saving = false;
                match result {
                    Ok(()) => t.ed.saved_rev = rev,
                    Err(e) => {
                        t.failed = rev;
                        self.shared.fail(e);
                    }
                }
            }
        }
        let wait = Duration::from_millis(1200);
        for t in &mut self.tabs {
            if !t.ed.dirty() || t.saving || t.failed == t.ed.doc.rev {
                continue;
            }
            let since = t.ed.changed.elapsed();
            if since < wait || t.canvas.busy() {
                ctx.request_repaint_after(wait.saturating_sub(since).max(Duration::from_millis(100)));
                continue;
            }
            let new = t.ed.path.is_none();
            let path = Self::path_for(t);
            if new {
                self.shared.settings.remember(&path);
            }
            if let Some(f) = t.folder.take() {
                self.shared.settings.put_in(&path, Some(&f));
            }
            t.saving = true;
            let preview = self.shared.gpu.as_mut().and_then(|g| io::preview(g, &t.ed.doc));
            let (doc, uid, tx, ctx) = (t.ed.doc.clone(), t.ed.uid, self.saved.0.clone(), ctx.clone());
            std::thread::spawn(move || {
                let result = io::to_bytes(&doc, preview).and_then(|b| io::write_file(&path, &b));
                let _ = tx.send((uid, doc.rev, result));
                ctx.request_repaint();
            });
        }
    }

    /// Gives the file the name typed in the left panel, once nothing is being written to it.
    fn rename_file(&mut self, i: usize) {
        let t = &mut self.tabs[i];
        if t.saving {
            return;
        }
        let Some(name) = t.left.file_name.take().map(|n| io::safe_name(&n)).filter(|n| *n != t.name()) else { return };
        let old = Self::path_for(t);
        let new = io::free_path(old.parent().unwrap_or(Path::new(".")), &name, io::EXT);
        if old.exists()
            && let Err(e) = std::fs::rename(&old, &new)
        {
            return self.shared.fail(format!("Cannot rename the file: {e}"));
        }
        t.ed.path = Some(new.clone());
        self.shared.settings.moved(&old, &new);
    }

    /// Writes one document at once. Used when its tab closes and when the program ends.
    fn save_now(&mut self, i: usize) -> bool {
        // A save in the background must not finish after this one.
        while self.tabs[i].saving {
            match self.saved.1.recv_timeout(Duration::from_secs(20)) {
                Ok((uid, rev, result)) => {
                    if let Some(t) = self.tabs.iter_mut().find(|t| t.ed.uid == uid) {
                        t.saving = false;
                        if result.is_ok() {
                            t.ed.saved_rev = rev;
                        }
                    }
                }
                Err(_) => break,
            }
        }
        let t = &mut self.tabs[i];
        let mut canvas = std::mem::take(&mut t.canvas);
        canvas.end_text(&mut t.ed);
        canvas.end_vec(&mut t.ed);
        t.canvas = Canvas { fit: false, ..canvas };
        t.ed.settle(false);
        if !t.ed.dirty() {
            return true;
        }
        let path = Self::path_for(t);
        let preview = self.shared.gpu.as_mut().and_then(|g| io::preview(g, &t.ed.doc));
        match io::to_bytes(&t.ed.doc, preview).and_then(|b| io::write_file(&path, &b)) {
            Ok(()) => {
                t.ed.saved_rev = t.ed.doc.rev;
                self.shared.settings.remember(&path);
                if let Some(f) = self.tabs[i].folder.take() {
                    self.shared.settings.put_in(&path, Some(&f));
                }
                true
            }
            Err(e) => {
                self.shared.fail(e);
                false
            }
        }
    }

    pub fn save_all(&mut self) {
        for i in 0..self.tabs.len() {
            self.save_now(i);
        }
    }

    fn close_tab(&mut self, i: usize) {
        if i >= self.tabs.len() || !self.save_now(i) {
            return;
        }
        let t = self.tabs.remove(i);
        if let (Some((_, id, _)), Some(rs)) = (&t.canvas.texture, &self.shared.render_state) {
            rs.renderer.write().free_texture(id);
        }
        self.home.refresh();
        self.active = match self.active {
            Some(a) if a > i => Some(a - 1),
            Some(a) if a == i => (!self.tabs.is_empty()).then(|| i.min(self.tabs.len() - 1)),
            a => a,
        };
    }

    // ---- files from outside ----

    /// Pictures go onto the page around `at`; SVG files become shapes, Sigma files open in tabs.
    pub fn import_files(&mut self, paths: &[PathBuf], at: Option<Point>) {
        let mut list = vec![];
        for p in paths {
            if p.extension().is_some_and(|e| e.eq_ignore_ascii_case(io::EXT)) {
                self.open_path(p);
                continue;
            }
            match std::fs::read(p) {
                Ok(b) if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("fig")) || crate::figma::is_fig(&b) => self.open_fig(p, &b),
                Ok(b) => list.push((p.file_stem().map_or("Image".into(), |s| s.to_string_lossy().into_owned()), b)),
                Err(e) => self.shared.fail(format!("Cannot open {}: {e}", p.display())),
            }
        }
        if !list.is_empty() && self.active.is_none() {
            self.new_file();
        }
        self.import(list, at);
    }

    /// A Figma file becomes a new Sigma file in the drafts.
    fn open_fig(&mut self, path: &Path, bytes: &[u8]) {
        let name = path.file_stem().map_or("Figma".into(), |s| s.to_string_lossy().into_owned());
        let (doc, pictures, notes) = match crate::figma::open(bytes) {
            Ok(r) => r,
            Err(e) => return self.shared.fail(format!("{name}: {e}")),
        };
        // Objects pasted before may have waited for these pictures.
        for t in &mut self.tabs {
            crate::figma::fill_in(&mut t.ed.doc, &pictures);
        }
        self.pictures.extend(pictures);
        let mut t = Tab::new(doc, Some(io::free_path(&io::data_dir().join("Drafts"), &name, io::EXT)));
        t.ed.saved_rev = 0;
        t.folder = if self.active.is_none() { self.home.folder.clone() } else { None };
        self.tabs.push(t);
        let i = self.tabs.len() - 1;
        self.active = Some(i);
        self.save_now(i);
        self.tell(&notes, false);
        self.ask_for_fonts(i, notes.fonts, bytes, None);
    }

    /// `place` says where a paste went.
    fn ask_for_fonts(&mut self, i: usize, fonts: Vec<String>, bytes: &[u8], place: Option<(Id, Point)>) {
        if fonts.is_empty() || self.shared.fonts.busy() {
            return;
        }
        let ed = &mut self.tabs[i].ed;
        // What comes next must not count as a change by hand.
        ed.settle(false);
        let again = super::fonts::Again { uid: ed.uid, rev: ed.doc.rev, bytes: bytes.to_vec(), place };
        self.shared.fonts.ask = Some(super::fonts::Ask { fonts, again, yes: false });
    }

    /// Fonts have arrived: what came from Figma without them comes in anew, now with real text.
    fn fonts_arrived(&mut self) {
        let Some((good, bad)) = self.shared.fonts.done() else { return };
        let mut say = vec![];
        if !good.is_empty() {
            say.push(format!("Installed: {}.", good.join(", ")));
        }
        if let Some(ask) = self.shared.fonts.ask.take_if(|a| a.yes)
            && !good.is_empty()
        {
            let a = ask.again;
            match self.tabs.iter().position(|t| t.ed.uid == a.uid && t.ed.doc.rev == a.rev && !t.canvas.busy() && t.canvas.text.is_none()) {
                Some(i) if a.place.is_some() => {
                    self.tabs[i].ed.undo();
                    if let Err(e) = self.put_figma(i, &a.bytes, a.place) {
                        self.tabs[i].ed.redo();
                        say.push(e);
                    }
                }
                Some(i) => {
                    if let Ok((doc, _, _)) = crate::figma::open(&a.bytes) {
                        let ed = &mut self.tabs[i].ed;
                        let page = ed.doc.pages.iter().position(|p| *p == ed.page).unwrap_or(0);
                        let next = ed.doc.next.max(doc.next);
                        ed.sel.clear();
                        ed.doc = doc;
                        ed.doc.next = next;
                        ed.doc.touch();
                        ed.page = ed.doc.pages[page.min(ed.doc.pages.len() - 1)];
                        ed.settle(false);
                    }
                }
                None => say.push("To get text instead of shapes, bring the objects over from Figma again.".into()),
            }
        }
        if !bad.is_empty() {
            say.extend(bad);
            self.shared.fail(say.join("\n"));
        } else {
            self.shared.say(say.join("\n"));
        }
    }

    /// Keeps the size and the place of the window for the next start. Written once they stay the same for a moment.
    fn remember_window(&mut self, ctx: &egui::Context) {
        let (new, lost) = ctx.input(|i| {
            let v = i.viewport();
            if v.fullscreen == Some(true) || v.minimized == Some(true) {
                return (None, false);
            }
            let new = v.inner_rect.zip(v.outer_rect).map(|(inner, outer)| {
                let (size, at) = (inner.size().round(), outer.min.round());
                io::Window { size: [size.x, size.y], place: Some([at.x, at.y]) }
            });
            // The screen it was on is not connected any more.
            (new.filter(|w| w.size[0] >= 100.0 && w.size[1] >= 100.0), new.is_some() && v.monitor_size.is_none())
        });
        if lost {
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(40.0, 60.0)));
            return;
        }
        let Some(new) = new else { return };
        if new != self.shared.settings.window {
            self.shared.settings.window = new;
            self.window_changed = Some(Instant::now());
        }
        let wait = Duration::from_millis(500);
        match self.window_changed.map(|t| t.elapsed()) {
            Some(d) if d >= wait => {
                self.window_changed = None;
                self.shared.settings.save();
            }
            Some(d) => ctx.request_repaint_after(wait - d),
            None => {}
        }
    }

    fn tell(&mut self, notes: &crate::figma::Notes, pasted: bool) {
        let mut say = vec![];
        if notes.pictures > 0 && pasted {
            say.push("Figma does not copy pictures. To get them, save the file in Figma (File → Save local copy…) and open it here once.".to_owned());
        }
        if !say.is_empty() {
            self.shared.say(say.join("\n"));
        }
    }

    /// Objects copied in Figma. Says no if the clipboard holds something else.
    pub fn paste_figma(&mut self, html: &str) -> bool {
        let Some(bytes) = crate::figma::in_html(html) else { return false };
        let Some(i) = self.active else { return true };
        match self.put_figma(i, &bytes, None) {
            Ok((notes, place)) => {
                self.tell(&notes, true);
                self.ask_for_fonts(i, notes.fonts, &bytes, Some(place));
            }
            Err(e) => self.shared.fail(e),
        }
        true
    }

    /// Into the middle of the view, or to the `place` where the same objects were before.
    fn put_figma(&mut self, i: usize, bytes: &[u8], place: Option<(Id, Point)>) -> Result<(crate::figma::Notes, (Id, Point)), String> {
        let mut pictures = self.pictures.clone();
        for t in &self.tabs {
            pictures.extend(t.ed.doc.images.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
        let t = &mut self.tabs[i];
        let ed = &mut t.ed;
        let page = ed.page;
        let (ids, notes) = crate::figma::paste(&mut ed.doc, bytes, page, &pictures)?;
        crate::layout::settle(&mut ed.doc, page);
        let view = t.canvas.visible(t.canvas.view(ed));
        let b = ed.doc.bounds_of(&ids).unwrap_or(view);
        let (into, middle) = place.unwrap_or_else(|| {
            // Small things go into the selected frame, whole screens next to the others.
            let into = ed.paste_target();
            let room = ed.doc.bounds(into);
            if into != page && b.width() <= room.width() && b.height() <= room.height() { (into, room.center()) } else { (page, view.center()) }
        });
        let d = middle - b.center();
        let d = Vec2::new(d.x.round(), d.y.round());
        for id in &ids {
            let n = ed.doc.node_mut(*id);
            (n.x, n.y) = (n.x + d.x, n.y + d.y);
            if into != page {
                ed.doc.reparent(*id, into, None);
            }
        }
        ed.sel = ids;
        if place.is_none() && (b.width() > view.width() || b.height() > view.height()) {
            t.canvas.show_rect(&mut t.ed, b + d, 1.0);
        }
        Ok((notes, (into, middle)))
    }

    fn import(&mut self, list: Vec<(String, Vec<u8>)>, at: Option<Point>) {
        let Some(i) = self.active else { return };
        let t = &mut self.tabs[i];
        let mut at = at.unwrap_or_else(|| t.canvas.visible(t.canvas.view(&t.ed)).center());
        let mut sel = vec![];
        for (name, bytes) in list {
            let head = String::from_utf8_lossy(&bytes[..bytes.len().min(2000)]).into_owned();
            let ed = &mut t.ed;
            let id = if head.contains("<svg") {
                match crate::svg::import(&mut ed.doc, &bytes, &name, ed.page) {
                    Ok(id) => id,
                    Err(e) => {
                        self.shared.fail(format!("{name}: {e}"));
                        continue;
                    }
                }
            } else if let Some(img) = crate::render::decode(&bytes) {
                let key = ed.doc.add_image(bytes);
                let size = kurbo::Rect::new(0.0, 0.0, img.width() as f64, img.height() as f64);
                let n = Node { fills: vec![Paint::image(key)], keep_ratio: true, ..Node::new(Kind::Rect, &name, size) };
                ed.doc.insert(n, ed.page, None)
            } else {
                self.shared.fail(format!("{name} is not a picture that Sigma can read"));
                continue;
            };
            let n = ed.doc.node_mut(id);
            (n.x, n.y) = ((at.x - n.w / 2.0).round(), (at.y - n.h / 2.0).round());
            at += Vec2::new(n.w + 20.0, 0.0);
            sel.push(id);
        }
        if !sel.is_empty() {
            t.ed.sel = sel;
        }
    }

    fn export_selection(&mut self) {
        let Some(i) = self.active else { return };
        let t = &mut self.tabs[i];
        let ids = if t.ed.sel.is_empty() { vec![t.ed.page] } else { t.ed.roots() };
        let mut jobs: Vec<(Id, Export)> = vec![];
        for id in ids {
            let n = t.ed.doc.node(id);
            if n.exports.is_empty() {
                jobs.push((id, Export { scale: 2.0, suffix: String::new(), format: Format::Png }));
            }
            jobs.extend(n.exports.iter().map(|e| (id, e.clone())));
        }
        self.export(jobs);
    }

    /// One file asks for its name, several ask for a folder.
    pub fn export(&mut self, jobs: Vec<(Id, Export)>) {
        let Some(i) = self.active else { return };
        let doc = self.tabs[i].ed.doc.clone();
        let Some(gpu) = &mut self.shared.gpu else { return };
        let name = |id: Id, e: &Export| io::safe_name(&format!("{}{}", doc.node(id).name, e.suffix));
        let targets: Vec<PathBuf> = if let [(id, e)] = &jobs[..] {
            let ext = e.format.ext();
            let Some(p) = rfd::FileDialog::new().set_file_name(format!("{}.{ext}", name(*id, e))).add_filter(ext.to_uppercase(), &[ext]).save_file() else { return };
            vec![p]
        } else {
            let Some(dir) = rfd::FileDialog::new().pick_folder() else { return };
            let mut out: Vec<PathBuf> = vec![];
            for (id, e) in &jobs {
                let mut p = io::free_path(&dir, &name(*id, e), e.format.ext());
                let mut k = 2;
                while out.contains(&p) {
                    p = io::free_path(&dir, &format!("{} {k}", name(*id, e)), e.format.ext());
                    k += 1;
                }
                out.push(p);
            }
            out
        };
        let mut done = 0;
        let mut error = None;
        for ((id, e), path) in jobs.iter().zip(&targets) {
            match io::export(gpu, &doc, *id, e).and_then(|b| std::fs::write(path, b).map_err(|e| format!("Cannot write {}: {e}", path.display()))) {
                Ok(()) => done += 1,
                Err(e) => error = Some(e),
            }
        }
        match error {
            Some(e) => self.shared.fail(e),
            None => self.shared.say(if done == 1 { format!("Exported {}", targets[0].file_name().unwrap_or_default().to_string_lossy()) } else { format!("Exported {done} files") }),
        }
    }

    // ---- commands ----

    pub fn run(&mut self, cmd: Cmd, ctx: &egui::Context) {
        match cmd {
            Cmd::New => return self.new_file(),
            Cmd::Open => {
                let files = rfd::FileDialog::new()
                    .add_filter("Sigma, Figma and pictures", &["sigma", "fig", "svg", "png", "jpg", "jpeg", "gif", "webp", "bmp"])
                    .pick_files()
                    .unwrap_or_default();
                return self.import_files(&files, None);
            }
            Cmd::QuickActions => return self.actions = Some(String::new()),
            Cmd::Shortcuts => return self.shortcuts = !self.shortcuts,
            Cmd::HidePanels => return self.panels = !self.panels,
            Cmd::Theme => {
                self.shared.settings.dark = Some(ctx.theme() != egui::Theme::Dark);
                apply_theme(ctx, &self.shared.settings);
                return self.shared.settings.save();
            }
            _ => {}
        }
        let s = &mut self.shared.settings;
        let flag = match cmd {
            Cmd::PixelGrid => Some(&mut s.pixel_grid),
            Cmd::LayoutGrids => Some(&mut s.layout_grids),
            Cmd::Rulers => Some(&mut s.rulers),
            Cmd::SnapObjects => Some(&mut s.snap_objects),
            Cmd::SnapPixels => Some(&mut s.snap_pixels),
            _ => None,
        };
        if let Some(f) = flag {
            *f = !*f;
            return s.save();
        }
        let Some(i) = self.active else { return };
        let t = &mut self.tabs[i];
        let (ed, c, sh) = (&mut t.ed, &mut t.canvas, &mut self.shared);
        let text_only = matches!(cmd, Cmd::Bold | Cmd::Italic | Cmd::Underline | Cmd::Strike | Cmd::Bigger | Cmd::Smaller | Cmd::ZoomIn | Cmd::ZoomOut | Cmd::Zoom100 | Cmd::ZoomFit | Cmd::ZoomSelection | Cmd::Undo | Cmd::Redo);
        if !text_only {
            c.end_text(ed);
        }
        match cmd {
            Cmd::SaveCopy => {
                let name = format!("{}.sigma", t.name());
                if let Some(mut p) = rfd::FileDialog::new().set_file_name(name).add_filter("Sigma", &[io::EXT]).save_file() {
                    p.set_extension(io::EXT);
                    t.ed.path = Some(p);
                    t.ed.saved_rev = 0;
                    if self.save_now(i) {
                        self.shared.say("Saved");
                    }
                }
            }
            Cmd::ImportFile | Cmd::PlaceImage => {
                let files = rfd::FileDialog::new().add_filter("Pictures", &["svg", "png", "jpg", "jpeg", "gif", "webp", "bmp"]).pick_files().unwrap_or_default();
                if cmd == Cmd::ImportFile {
                    return self.import_files(&files, None);
                }
                let mut placing = vec![];
                for f in &files {
                    let read = std::fs::read(f).ok().and_then(|b| crate::render::decode(&b).map(|i| (b, i.width() as f64, i.height() as f64)));
                    match read {
                        Some((b, w, h)) => placing.push((ed.doc.add_image(b), w, h, f.file_stem().map_or("Image".into(), |s| s.to_string_lossy().into_owned()))),
                        None => return self.import_files(&files, None),
                    }
                }
                if !placing.is_empty() {
                    c.set_tool(Tool::Image, ed);
                    c.placing = placing;
                }
            }
            Cmd::ExportSelection => self.export_selection(),
            Cmd::CloseTab => self.close_tab(i),
            Cmd::Undo | Cmd::Redo => {
                if cmd == Cmd::Undo { ed.undo() } else { ed.redo() }
                if let Some(x) = &mut c.text {
                    match ed.doc.get(x.id).is_some_and(|n| n.text().is_some()) {
                        true => x.refresh(ed),
                        false => c.text = None,
                    }
                }
                if let Some(v) = &mut c.vec {
                    v.sel.clear();
                    v.active = None;
                }
            }
            Cmd::Copy | Cmd::Cut => {
                if let Some(clip) = ed.copy() {
                    ctx.copy_text(clip.text.clone());
                    sh.clip = Some(clip);
                    if cmd == Cmd::Cut {
                        ed.delete();
                    }
                }
            }
            Cmd::Paste | Cmd::PasteHere => {
                // From a menu. The keys bring the text of the clipboard with them.
                if self.paste_figma(&clipboard_html()) {
                    return;
                }
                let text = arboard::Clipboard::new().ok().and_then(|mut c| c.get_text().ok()).unwrap_or_default();
                self.paste(&text, cmd == Cmd::PasteHere);
            }
            Cmd::CopySvg => {
                let ids = ed.roots();
                if let Some(b) = ids.iter().map(|i| crate::svg::ink_bounds(&ed.doc, *i)).reduce(|a, b| a.union(b)) {
                    ctx.copy_text(crate::svg::export(&ed.doc, &ids, b, 1.0, None));
                    sh.say("Copied as SVG");
                }
            }
            Cmd::CopyPng => {
                let ids = ed.roots();
                if let (Some(b), Some(g)) = (ids.iter().map(|i| crate::svg::ink_bounds(&ed.doc, *i)).reduce(|a, b| a.union(b)), &mut sh.gpu) {
                    match g.picture(&ed.doc, &ids, b, 2.0, None) {
                        Ok(img) => {
                            let data = arboard::ImageData { width: img.width() as usize, height: img.height() as usize, bytes: img.into_raw().into() };
                            match arboard::Clipboard::new().and_then(|mut c| c.set_image(data)) {
                                Ok(()) => sh.say("Copied as PNG"),
                                Err(e) => sh.fail(e.to_string()),
                            }
                        }
                        Err(e) => sh.fail(e),
                    }
                }
            }
            Cmd::CopyProps => {
                if let Some(clip) = ed.copy() {
                    sh.clip = Some(clip);
                    sh.say("Properties copied");
                }
            }
            Cmd::PasteProps => {
                if let Some(clip) = &sh.clip {
                    ed.paste_properties(clip);
                }
            }
            Cmd::Duplicate => ed.duplicate_step(),
            Cmd::Delete => ed.delete(),
            Cmd::SelectAll => match &mut c.vec {
                Some(_) => {
                    let all = c.points(ed).into_iter().map(|p| p.0).collect();
                    c.vec.as_mut().expect("just seen").sel = all;
                }
                None => ed.select_all(),
            },
            Cmd::SelectNone => ed.sel.clear(),
            Cmd::SelectChildren => ed.select_children(),
            Cmd::SelectParent => ed.select_parents(),
            Cmd::NextSibling => ed.select_sibling(1),
            Cmd::PreviousSibling => ed.select_sibling(-1),
            Cmd::Rename => t.left.rename = ed.sel.first().copied(),
            Cmd::ZoomIn | Cmd::ZoomOut => {
                let z = c.view(ed).zoom;
                c.zoom_to(ed, if cmd == Cmd::ZoomIn { z * 1.5 } else { z / 1.5 }, None);
            }
            Cmd::Zoom100 => c.zoom_to(ed, 1.0, None),
            Cmd::ZoomFit => c.zoom_fit(ed),
            Cmd::ZoomSelection => match ed.bounds() {
                Some(b) => c.show_rect(ed, b, 8.0),
                None => c.zoom_fit(ed),
            },
            Cmd::Group => ed.group(),
            Cmd::Ungroup => ed.ungroup(),
            Cmd::FrameSelection => ed.frame_selection(),
            Cmd::AutoLayout => ed.toggle_auto_layout(),
            Cmd::Component => ed.create_component(),
            Cmd::Detach => ed.detach(),
            Cmd::ResetInstance => ed.reset_instance(),
            Cmd::MainComponent => {
                let main = ed.sel.first().and_then(|s| ed.doc.instance_root(*s)).and_then(|r| match ed.doc.node(r).role {
                    Role::Instance(m) if ed.doc.has(m) => Some(m),
                    _ => None,
                });
                if let Some(m) = main {
                    ed.set_page(ed.doc.page_of(m));
                    ed.sel = vec![m];
                    let b = ed.doc.bounds(m);
                    c.show_rect(ed, b, 1.0);
                }
            }
            Cmd::Mask => ed.each(|n| n.mask = !n.mask),
            Cmd::Bool(op) => ed.boolean(op),
            Cmd::Flatten => ed.flatten(),
            Cmd::OutlineStroke => ed.outline_stroke(),
            Cmd::EditObject => c.edit_object(ed, None),
            Cmd::FlipH => ed.flip(true),
            Cmd::FlipV => ed.flip(false),
            Cmd::Rotate90 => {
                if let Some(b) = ed.bounds() {
                    ed.transform(&ed.roots(), Affine::rotate_about(std::f64::consts::FRAC_PI_2, b.center()));
                }
            }
            Cmd::ShowHide => {
                let any = ed.sel.iter().any(|s| ed.doc.node(*s).visible);
                ed.each(|n| n.visible = !any);
            }
            Cmd::LockUnlock => {
                let any = ed.sel.iter().any(|s| ed.doc.node(*s).locked);
                ed.each(|n| n.locked = !any);
            }
            Cmd::SwapFillStroke => ed.swap_fill_and_stroke(),
            Cmd::RemoveFill => ed.each(|n| n.fills.clear()),
            Cmd::RemoveStroke => ed.each(|n| n.strokes.clear()),
            Cmd::Order(o) => ed.order(o),
            Cmd::Align(e) => ed.align(e),
            Cmd::DistributeH => ed.distribute(true),
            Cmd::DistributeV => ed.distribute(false),
            Cmd::TidyUp => ed.tidy_up(),
            Cmd::Bold | Cmd::Italic | Cmd::Underline | Cmd::Strike | Cmd::Bigger | Cmd::Smaller => {
                let now = super::right::text_styles(ed, c);
                let on = match cmd {
                    Cmd::Bold => now.iter().all(|s| s.weight >= 600),
                    Cmd::Italic => now.iter().all(|s| s.italic),
                    Cmd::Underline => now.iter().all(|s| s.underline),
                    _ => now.iter().all(|s| s.strike),
                };
                super::right::restyle(ed, c, sh, &mut |s| match cmd {
                    Cmd::Bold => s.weight = if on { 400 } else { 700 },
                    Cmd::Italic => s.italic = !on,
                    Cmd::Underline => s.underline = !on,
                    Cmd::Strike => s.strike = !on,
                    Cmd::Bigger => s.size += 1.0,
                    _ => s.size = (s.size - 1.0).max(1.0),
                });
            }
            Cmd::Tool(tool) => c.set_tool(tool, ed),
            _ => {}
        }
    }

    pub fn paste(&mut self, text: &str, in_place: bool) {
        let Some(t) = self.active.map(|i| &mut self.tabs[i]) else { return };
        let view = t.canvas.visible(t.canvas.view(&t.ed));
        if let Some(clip) = self.shared.clip.as_ref().filter(|c| c.text == text) {
            t.ed.paste(clip, view, None, in_place);
            return;
        }
        if text.trim().is_empty() {
            return;
        }
        if text.trim_start().starts_with('<') && text.contains("<svg") {
            return self.import(vec![("SVG".into(), text.as_bytes().to_vec())], None);
        }
        let parent = t.ed.paste_target();
        let mut n = Node { fills: vec![Paint::solid(Color::BLACK)], ..Node::new(Kind::Text(TextData::new(text, self.shared.text_style.clone())), "Text", kurbo::Rect::ZERO) };
        n.name = text.lines().next().unwrap_or("Text").chars().take(60).collect();
        crate::text::autosize(&mut n);
        if n.w > 800.0
            && let Some(x) = n.text_mut()
        {
            x.auto = AutoSize::Height;
            n.w = 600.0;
            crate::text::autosize(&mut n);
        }
        let c = t.ed.doc.world(parent).inverse() * if parent == t.ed.page { view.center() } else { t.ed.doc.bounds(parent).center() };
        (n.x, n.y) = ((c.x - n.w / 2.0).round(), (c.y - n.h / 2.0).round());
        let id = t.ed.doc.insert(n, parent, None);
        t.ed.sel = vec![id];
    }

    /// Copy, cut, paste and dropped files do not come as plain keys.
    fn events(&mut self, ctx: &egui::Context) {
        // Escape closes the color window first and leaves the selection alone.
        if !ctx.text_edit_focused()
            && let Some(t) = self.active.and_then(|i| self.tabs.get_mut(i)).filter(|t| t.picker.is_some())
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            t.picker = None;
            if t.canvas.tool == Tool::Pick {
                t.canvas.tool = Tool::Move;
            }
        }
        let keys = crate::inbox::take_pasted();
        self.shared.typing = ctx.text_edit_focused() || self.actions.is_some() || egui::Popup::is_any_open(ctx);
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_owned()).collect());
        if !dropped.is_empty() {
            let at = self.tab().map(|t| t.canvas.pointer);
            self.import_files(&dropped, at);
        }
        if ctx.text_edit_focused() || self.active.is_none() {
            // The list of files knows only a few keys.
            if self.active.is_none() && !ctx.text_edit_focused() {
                // Taken out, so that the canvas of a new file does not see the same keys.
                let keys = ctx.input_mut(|i| std::mem::take(&mut i.events));
                for e in keys {
                    if let Event::Key { key, physical_key, pressed: true, modifiers, .. } = e
                        && let Some(c @ (Cmd::New | Cmd::Open | Cmd::Theme | Cmd::Shortcuts)) = super::commands::find(modifiers, key, physical_key)
                    {
                        self.run(c, ctx);
                    }
                }
            }
            return;
        }
        if self.tab().is_some_and(|t| t.canvas.text.is_some()) {
            return;
        }
        // Before the text that may come with it.
        let figma = keys && self.paste_figma(&clipboard_html());
        for e in ctx.input(|i| i.events.clone()) {
            match e {
                Event::Paste(_) | Event::PasteImage(_) if figma => {}
                Event::Copy => self.run(Cmd::Copy, ctx),
                Event::Cut => self.run(Cmd::Cut, ctx),
                Event::Paste(s) => self.paste(&s, false),
                Event::PasteImage(img) => {
                    let [w, h] = img.resolution();
                    let px: Vec<u8> = img.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
                    if let Some(png) = image::RgbaImage::from_raw(w as u32, h as u32, px).and_then(|i| io::encode(&i, Format::Png).ok()) {
                        self.import(vec![("Image".into(), png)], None);
                    }
                }
                _ => {}
            }
        }
    }

    // ---- the window ----

    fn tab_bar(&mut self, ui: &mut Ui) {
        let t = theme(ui);
        let full = ui.max_rect();
        let drag = ui.interact(full, ui.scope_id().with("titlebar"), Sense::click_and_drag());
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if drag.double_clicked() {
            let max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
        }
        ui.painter().hline(full.x_range(), full.bottom() - 0.5, egui::Stroke::new(1.0, t.border));
        let mut close = None;
        let mut new = false;
        ui.horizontal_centered(|ui| {
            // Room for the buttons of the window.
            ui.add_space(if cfg!(target_os = "macos") && !ui.input(|i| i.viewport().fullscreen.unwrap_or(false)) { 78.0 } else { 8.0 });
            ui.spacing_mut().item_spacing.x = 2.0;
            if icon_button_sized(ui, Icon::House, "Files", self.active.is_none(), vec2(32.0, 28.0), 15.0).clicked() {
                self.home.refresh();
                self.home.settings = false;
                self.active = None;
            }
            let width = ((ui.available_width() - 60.0) / self.tabs.len().max(1) as f32).clamp(60.0, 180.0);
            for (i, tab) in self.tabs.iter().enumerate() {
                let (rect, r) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
                let name = tab.name();
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Tab {name}")));
                let on = self.active == Some(i);
                if on {
                    ui.painter().rect_filled(rect, 6.0, t.panel);
                } else if r.hovered() {
                    ui.painter().rect_filled(rect, 6.0, t.hover);
                }
                let mut job = egui::text::LayoutJob::simple_singleline(name, theme::body(12.0), if on { t.text } else { t.muted });
                job.wrap = egui::text::TextWrapping::truncate_at_width(width - 36.0);
                let g = ui.painter().layout_job(job);
                ui.painter().galley(egui::pos2(rect.left() + 10.0, rect.center().y - g.size().y / 2.0), g, t.text);
                let x = egui::Rect::from_center_size(egui::pos2(rect.right() - 13.0, rect.center().y), vec2(18.0, 18.0));
                let xr = ui.interact(x, r.id.with("close"), Sense::click());
                if on || r.hovered() || xr.hovered() {
                    if xr.hovered() {
                        ui.painter().rect_filled(x, 4.0, t.border);
                    }
                    icon_text(ui, x.center(), Icon::X, 11.0, t.muted);
                }
                if xr.clicked() || r.middle_clicked() {
                    close = Some(i);
                } else if r.clicked() {
                    self.active = Some(i);
                }
            }
            new = icon_button_sized(ui, Icon::Plus, "New file", false, vec2(28.0, 28.0), 15.0).clicked();
        });
        if let Some(i) = close {
            self.close_tab(i);
        }
        if new {
            self.new_file();
        }
    }

    fn editor(&mut self, ui: &mut Ui) {
        let Some(i) = self.active else { return };
        let t = theme(ui);
        let mut cmds: Vec<Cmd> = vec![];
        let mut jobs = vec![];
        let side = egui::Frame::NONE.fill(t.panel).inner_margin(egui::Margin::symmetric(12, 0));
        let tab = &mut self.tabs[i];
        if self.panels {
            egui::Panel::left("left").default_size(240.0).size_range(200.0..=480.0).frame(side).show(ui, |ui| {
                super::left::show(ui, tab, &mut self.shared, &mut cmds);
            });
            // The scroll bar has its place between the controls and the edge.
            let side = side.inner_margin(egui::Margin { left: 12, right: 2, ..Default::default() });
            egui::Panel::right("right").exact_size(240.0).resizable(false).frame(side).show(ui, |ui| {
                super::right::show(ui, tab, &mut self.shared, &mut cmds, &mut jobs);
            });
        }
        let nudge = self.shared.settings.nudge;
        ui.data_mut(|d| d.insert_temp(egui::Id::unique("nudge"), nudge));
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            tab.canvas.show(ui, &mut tab.ed, &mut self.shared, &mut cmds);
            super::toolbar::show(ui, tab, &mut cmds);
        });
        super::picker::show(ui, tab, &mut self.shared);
        if !jobs.is_empty() {
            self.export(jobs);
        }
        self.rename_file(i);
        for c in cmds {
            self.run(c, ui.ctx());
            ui.ctx().request_repaint();
        }
    }

    fn quick_actions(&mut self, ctx: &egui::Context) {
        let Some(q) = &mut self.actions else { return };
        let mut run = None;
        let mut close = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let words: Vec<String> = q.to_lowercase().split_whitespace().map(str::to_owned).collect();
        let hits: Vec<_> = super::commands::ALL.iter().filter(|e| e.cmd != Cmd::QuickActions && words.iter().all(|w| e.name.to_lowercase().contains(w.as_str()))).take(12).collect();
        let area = egui::Area::new(egui::Id::unique("actions")).order(egui::Order::Foreground).anchor(egui::Align2::CENTER_TOP, vec2(0.0, 120.0)).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(380.0);
                let r = ui.add(egui::TextEdit::singleline(q).hint_text("Search actions").desired_width(f32::INFINITY).margin(egui::Margin::symmetric(8, 7)));
                r.request_focus();
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    run = hits.first().map(|e| e.cmd);
                    close = true;
                }
                for e in &hits {
                    if menu_item(ui, e.name, &super::commands::keys(e.cmd), None, true).clicked() {
                        run = Some(e.cmd);
                        close = true;
                    }
                }
            });
        });
        if area.response.clicked_elsewhere() {
            close = true;
        }
        if close {
            self.actions = None;
            // The canvas gets the keyboard back.
            ctx.memory_mut(|m| {
                if let Some(f) = m.focused() {
                    m.surrender_focus(f);
                }
            });
        }
        if let Some(c) = run {
            self.run(c, ctx);
        }
    }

    fn toast(&mut self, ctx: &egui::Context) {
        let Some((text, since, bad)) = &self.shared.toast else { return };
        // Long enough to read it.
        let life = Duration::from_secs(if *bad { 8 } else { 3 } + text.len() as u64 / 20);
        let age = since.elapsed();
        if age > life {
            self.shared.toast = None;
            return;
        }
        ctx.request_repaint_after(life - age);
        let fill = if *bad { theme::of(ctx).danger } else { Color32::from_gray(30) };
        // Above the question about fonts, not on its buttons.
        let up = if self.shared.fonts.ask.is_some() { 260.0 } else { 80.0 };
        let r = egui::Area::new(egui::Id::unique("toast")).order(egui::Order::Tooltip).anchor(egui::Align2::CENTER_BOTTOM, vec2(0.0, -up)).show(ctx, |ui| {
            let r = egui::Frame::NONE.fill(fill).corner_radius(8.0).inner_margin(egui::Margin::symmetric(14, 9)).show(ui, |ui| {
                ui.set_max_width(520.0);
                ui.label(egui::RichText::new(text.as_str()).color(Color32::WHITE));
            });
            ui.interact(r.response.rect, ui.scope_id().with("close"), Sense::click()).clicked()
        });
        if r.inner {
            self.shared.toast = None;
        }
    }
}

fn clipboard_html() -> String {
    arboard::Clipboard::new().ok().and_then(|mut c| c.get().html().ok()).unwrap_or_default()
}

pub fn apply_theme(ctx: &egui::Context, s: &Settings) {
    ctx.set_theme(match s.dark {
        None => egui::ThemePreference::System,
        Some(true) => egui::ThemePreference::Dark,
        Some(false) => egui::ThemePreference::Light,
    });
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        // For checks that drive the window while other windows cover it.
        if std::env::var_os("SIGMA_PAINT_HIDDEN").is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let files = crate::inbox::take();
        if !files.is_empty() {
            self.import_files(&files, None);
        }
        self.events(&ctx);
        let t = theme(ui);
        egui::Panel::top("tabs").exact_size(40.0).resizable(false).show_separator_line(false).frame(egui::Frame::NONE.fill(t.bar)).show(ui, |ui| self.tab_bar(ui));
        if self.active.is_some_and(|i| i >= self.tabs.len()) {
            self.active = None;
        }
        if self.active.is_some() {
            self.editor(ui);
        } else {
            let mut open = None;
            let mut cmds = vec![];
            egui::CentralPanel::default().frame(egui::Frame::NONE.fill(t.panel)).show(ui, |ui| {
                super::home::show(ui, &mut self.home, &mut self.shared, &mut open, &mut cmds);
            });
            if let Some(p) = open {
                self.open_path(&p);
            }
            let before = self.tabs.len();
            for c in cmds {
                self.run(c, &ctx);
            }
            // What is made in a folder belongs there.
            for t in self.tabs.iter_mut().skip(before).filter(|t| t.ed.path.is_none()) {
                t.folder = self.home.folder.clone();
            }
        }
        self.quick_actions(&ctx);
        if self.shortcuts {
            super::menus::shortcuts(&ctx, &mut self.shortcuts);
        }
        self.fonts_arrived();
        // The file was closed without an answer.
        self.shared.fonts.ask.take_if(|a| !a.yes && !self.tabs.iter().any(|t| t.ed.uid == a.again.uid));
        self.shared.fonts.question(&ctx);
        self.toast(&ctx);
        self.autosave(&ctx);
        self.remember_window(&ctx);
    }

    fn on_exit(&mut self) {
        self.save_all();
        if self.window_changed.is_some() {
            self.shared.settings.save();
        }
    }
}
