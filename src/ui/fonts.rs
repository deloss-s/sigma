//! Fonts in the window: the list to choose from, the loading in the background, the question after a transfer from Figma.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, mpsc};

use egui::{Color32, Pos2, Rect, Response, Sense, Ui, vec2};
use kurbo::Point;
use lucide_icons::Icon;

use super::theme::{body, bold, theme};
use super::widgets::*;
use crate::model::Id;

/// What came from Figma without its fonts, to bring it in anew once they are here.
pub struct Again {
    pub uid: u64,
    /// The document right after the transfer. If it is another one now, it stays as it is.
    pub rev: u64,
    pub bytes: Vec<u8>,
    /// Where a paste went and the middle of it. `None` for a whole file.
    pub place: Option<(Id, Point)>,
}

pub struct Ask {
    pub fonts: Vec<String>,
    pub again: Again,
    /// The answer was yes.
    pub yes: bool,
}

pub struct Fonts {
    channel: (mpsc::Sender<Result<String, String>>, mpsc::Receiver<Result<String, String>>),
    /// How many are still loading.
    left: usize,
    good: Vec<String>,
    bad: Vec<String>,
    pub ask: Option<Ask>,
    list: List,
    samples: Samples,
    /// Chosen for a text before it was here: the document, its selection and the family.
    wanted: Option<(u64, Vec<Id>, String)>,
    /// The line with the spinner.
    loading: Option<String>,
}

/// One line of the list.
#[derive(Clone)]
enum Line {
    Title(&'static str),
    Font { name: String, state: State },
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    /// Of the system or installed here before.
    Here,
    /// Installed here, in the settings, where it can be removed.
    Own,
    Remote,
}

pub enum Pick {
    Use(String),
    Load(String),
    Remove(String),
}

#[derive(Default)]
struct List {
    query: String,
    kind: Option<&'static str>,
    lines: Vec<Line>,
    /// What the lines were made for. Empty after fonts came or went.
    made_for: Option<(String, Option<&'static str>, bool)>,
    open: bool,
}

const KINDS: [(&str, Option<&str>); 6] = [("All", None), ("Sans", Some("sans")), ("Serif", Some("serif")), ("Display", Some("display")), ("Script", Some("script")), ("Mono", Some("mono"))];
const LINE: f32 = 30.0;

impl List {
    /// `own` is the list of the settings: without the fonts of the system.
    fn update(&mut self, own: bool) {
        let now = (self.query.clone(), self.kind, own);
        if self.made_for.as_ref() == Some(&now) {
            return;
        }
        let q = crate::fonts::Query::new(&self.query);
        let kinds: HashMap<&str, &str> = crate::fonts::catalog().iter().copied().collect();
        let all = crate::text::families();
        let known: HashSet<&str> = all.iter().map(String::as_str).collect();
        let fits = |n: &str| self.kind.is_none_or(|k| kinds.get(n) == Some(&k));
        let find = |names: &mut dyn Iterator<Item = &str>| {
            let mut v: Vec<(usize, String)> = names.filter(|n| fits(n)).filter_map(|n| Some((q.rank(n)?, n.to_owned()))).collect();
            v.sort_by_key(|x| x.0);
            v
        };
        let mine = crate::fonts::installed();
        let mut here = find(&mut (if own { &mine } else { &*all }).iter().map(String::as_str));
        let mut more = find(&mut crate::fonts::catalog().iter().map(|f| f.0).filter(|n| !known.contains(n)));
        // The settings name the fonts of the system only to say that they are there.
        let mut system = if own && !q.is_empty() { find(&mut all.iter().map(String::as_str).filter(|n| !mine.iter().any(|m| m == n))) } else { vec![] };
        // Names that only look alike are for when nothing else is found.
        if here.iter().chain(&more).chain(&system).any(|x| x.0 <= 4) {
            here.retain(|x| x.0 <= 4);
            more.retain(|x| x.0 <= 4);
            system.retain(|x| x.0 <= 4);
        }
        self.lines.clear();
        let first = if own { ("Installed in Sigma", State::Own, here) } else { ("On this computer", State::Here, here) };
        for (title, state, v) in [first, ("On this computer", State::Here, system), ("Google Fonts", State::Remote, more)] {
            if !v.is_empty() {
                self.lines.push(Line::Title(title));
                self.lines.extend(v.into_iter().map(|(_, name)| Line::Font { name, state }));
            }
        }
        self.made_for = Some(now);
    }
}

/// The families that are waiting for a sample, the latest last.
type Queue = Arc<(Mutex<Vec<String>>, Condvar)>;

/// The names drawn in their own fonts.
struct Samples {
    /// `None` if there is none: then the name is in the font of the window.
    all: HashMap<String, Option<egui::TextureHandle>>,
    scale: f32,
    asked: HashSet<String>,
    queue: Option<Queue>,
    channel: (mpsc::Sender<(String, Option<Vec<u8>>)>, mpsc::Receiver<(String, Option<Vec<u8>>)>),
}

impl Samples {
    fn get(&mut self, ui: &Ui, name: &str, here: bool) -> Option<egui::TextureHandle> {
        let ctx = ui.ctx();
        let scale = ctx.pixels_per_point();
        if self.scale != scale {
            self.scale = scale;
            self.all.clear();
            self.asked.clear();
        }
        let (size, h, w) = ((16.0 * scale) as f64, ((LINE - 4.0) * scale).round() as usize, (600.0 * scale) as usize);
        let show = |name: &str, m: Option<crate::sample::Mask>| {
            let m = m?;
            // White, to be tinted with the color of the text.
            let img = egui::ColorImage::new([m.w, m.h], m.px.iter().map(|a| Color32::from_white_alpha(*a)).collect());
            Some(ctx.load_texture(format!("font {name}"), img, egui::TextureOptions::LINEAR))
        };
        while let Ok((n, bytes)) = self.channel.1.try_recv() {
            let t = show(&n, bytes.and_then(|b| crate::sample::from_file(&n, &b, size, h, w)));
            self.all.insert(n, t);
        }
        if let Some(t) = self.all.get(name) {
            return t.clone();
        }
        if here {
            let t = show(name, crate::sample::installed(name, size, h, w));
            self.all.insert(name.to_owned(), t.clone());
            return t;
        }
        if self.asked.insert(name.to_owned()) {
            let q = self.queue.get_or_insert_with(|| {
                let q = Queue::default();
                for _ in 0..6 {
                    let (q, tx, ctx) = (q.clone(), self.channel.0.clone(), ctx.clone());
                    std::thread::spawn(move || {
                        loop {
                            let mut names = q.0.lock().unwrap_or_else(|e| e.into_inner());
                            let name = loop {
                                match names.pop() {
                                    Some(n) => break n,
                                    None => names = q.1.wait(names).unwrap_or_else(|e| e.into_inner()),
                                }
                            };
                            drop(names);
                            let bytes = crate::fonts::sample(&name);
                            if tx.send((name, bytes)).is_err() {
                                return;
                            }
                            ctx.request_repaint();
                        }
                    });
                }
                q
            });
            let mut names = q.0.lock().unwrap_or_else(|e| e.into_inner());
            names.push(name.to_owned());
            // Scrolled past long ago. They get another chance when they are seen again.
            if names.len() > 60 {
                self.asked.remove(&names.remove(0));
            }
            q.1.notify_one();
        }
        None
    }
}

impl Default for Fonts {
    fn default() -> Self {
        Fonts { channel: mpsc::channel(), left: 0, good: vec![], bad: vec![], ask: None, list: List::default(), samples: Samples { all: HashMap::new(), scale: 0.0, asked: HashSet::new(), queue: None, channel: mpsc::channel() }, wanted: None, loading: None }
    }
}

impl Fonts {
    pub fn busy(&self) -> bool {
        self.left > 0
    }

    pub fn install(&mut self, families: Vec<String>, ctx: &egui::Context) {
        self.left += families.len();
        let (tx, ctx) = (self.channel.0.clone(), ctx.clone());
        std::thread::spawn(move || {
            for f in families {
                // The window waits for an answer to each one, whatever happens.
                let r = std::panic::catch_unwind(|| crate::fonts::install(&f)).unwrap_or_else(|_| Err(format!("Cannot install {f}")));
                let _ = tx.send(r);
                ctx.request_repaint();
            }
        });
    }

    /// Once everything is loaded: the families that are new and what went wrong.
    pub fn done(&mut self) -> Option<(Vec<String>, Vec<String>)> {
        let before = self.left;
        while let Ok(r) = self.channel.1.try_recv() {
            self.left -= 1;
            match r {
                Ok(f) => self.good.push(f),
                Err(e) => self.bad.push(e),
            }
        }
        if before == 0 || self.left > 0 {
            return None;
        }
        self.list.made_for = None;
        self.bad.dedup();
        // The exact name may differ in the case of its letters.
        self.wanted = self.wanted.take().and_then(|(d, s, f)| Some((d, s, self.good.iter().find(|g| g.eq_ignore_ascii_case(&f))?.clone())));
        if !self.good.is_empty() {
            crate::text::reload();
        }
        Some((std::mem::take(&mut self.good), std::mem::take(&mut self.bad)))
    }

    /// The question at the bottom of the window.
    pub fn question(&mut self, ctx: &egui::Context) {
        let Some(ask) = &self.ask else { return };
        let (yes, n) = (ask.yes, ask.fonts.len());
        let names = ask.fonts.join(", ");
        let (mut install, mut close) = (false, false);
        egui::Area::new(egui::Id::unique("missing fonts")).order(egui::Order::Foreground).anchor(egui::Align2::CENTER_BOTTOM, vec2(0.0, -80.0)).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).inner_margin(16.0).show(ui, |ui| {
                ui.set_width(380.0);
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.label(egui::RichText::new(if n == 1 { "A font is missing".into() } else { format!("{n} fonts are missing") }).font(bold(13.0)));
                ui.label(names);
                small(ui, if n == 1 { "Text in it came in as shapes. With the font it becomes text." } else { "Text in them came in as shapes. With the fonts it becomes text." });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if yes {
                        ui.add(egui::Spinner::new().size(16.0));
                        ui.label("Installing from Google Fonts…");
                    } else {
                        install = text_button(ui, if n == 1 { "Install font" } else { "Install fonts" }, true, None).clicked();
                        close = text_button(ui, "Keep shapes", false, None).clicked();
                    }
                });
            });
        });
        if close {
            self.ask = None;
        } else if install && let Some(a) = &mut self.ask {
            a.yes = true;
            let fonts = a.fonts.clone();
            self.install(fonts, ctx);
        }
    }

    /// In the settings. Returns what went wrong.
    pub fn settings(&mut self, ui: &mut Ui, height: f32) -> Option<String> {
        ui.label(egui::RichText::new("Fonts").font(bold(13.0)));
        ui.add_space(8.0);
        ui.scope(|ui| {
            ui.set_width(534.0);
            match self.browse(ui, height, None, true, false)? {
                Pick::Use(_) => {}
                Pick::Load(f) => self.install(vec![f], ui.ctx()),
                Pick::Remove(f) => {
                    let wrong = crate::fonts::remove(&f).err();
                    self.list.made_for = None;
                    crate::text::reload();
                    return wrong;
                }
            }
            None
        })
        .inner
    }

    /// The font of the selected text. Returns the new one, once it is here.
    pub fn choose(&mut self, ui: &mut Ui, current: &str, width: f32, uid: u64, sel: &[Id]) -> Option<String> {
        let r = select_button(ui, "Font", None, current, width);
        let mut out = None;
        egui::Popup::menu(&r).width(300.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_width(300.0);
            let fresh = !self.list.open;
            if fresh {
                (self.list.open, self.list.query, self.list.kind) = (true, String::new(), None);
            }
            match self.browse(ui, 420.0, Some(current), false, fresh) {
                Some(Pick::Use(f)) => {
                    self.wanted = None;
                    out = Some(f);
                    ui.close();
                }
                Some(Pick::Load(f)) => {
                    self.wanted = Some((uid, sel.to_vec(), f.clone()));
                    self.install(vec![f], ui.ctx());
                }
                _ => {}
            }
        });
        let popup = egui::Popup::default_response_id(&r);
        if !egui::Popup::is_id_open(ui.ctx(), popup) {
            self.list.open = false;
        }
        if !self.busy()
            && let Some((d, s, f)) = self.wanted.take()
            && d == uid
            && s == sel
        {
            egui::Popup::close_id(ui.ctx(), popup);
            out = Some(f);
        }
        out
    }

    /// The field to search in, the kinds and the names.
    fn browse(&mut self, ui: &mut Ui, height: f32, current: Option<&str>, own: bool, fresh: bool) -> Option<Pick> {
        let t = theme(ui);
        ui.spacing_mut().item_spacing.y = 6.0;
        let field = ui.add(egui::TextEdit::singleline(&mut self.list.query).hint_text("Search fonts").desired_width(f32::INFINITY).margin(egui::Margin::symmetric(8, 6)));
        if fresh {
            field.request_focus();
        }
        let mut back = field.changed();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (label, kind) in KINDS {
                let on = self.list.kind == kind;
                let g = ui.painter().layout_no_wrap(label.to_owned(), body(11.5), if on { t.accent } else { t.muted });
                let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + 14.0, 22.0), Sense::click());
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, format!("Kind {label}")));
                if on || r.hovered() {
                    ui.painter().rect_filled(rect, 5.0, if on { t.accent_soft } else { t.hover });
                }
                ui.painter().galley(rect.center() - g.size() / 2.0, g, t.text);
                if r.clicked() {
                    self.list.kind = kind;
                    field.request_focus();
                    back = true;
                }
            }
        });
        self.list.update(own);
        let lines = std::mem::take(&mut self.list.lines);
        let pick = |name: &str, state: State| match state {
            State::Remote => Pick::Load(name.to_owned()),
            _ => Pick::Use(name.to_owned()),
        };
        let mut out = None;
        if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !self.list.query.trim().is_empty() && !self.busy() {
            out = lines.iter().find_map(|l| if let Line::Font { name, state } = l { Some(pick(name, *state)) } else { None });
        }
        if lines.is_empty() {
            small(ui, "No font with such a name");
        }
        // The window of the list keeps its height, or else it would jump to another place while someone types.
        let mut area = egui::ScrollArea::vertical().id_salt(("fonts", own)).max_height(height).auto_shrink([false, own]);
        if back {
            area = area.vertical_scroll_offset(0.0);
        } else if fresh && let Some(i) = lines.iter().position(|l| matches!(l, Line::Font { name, .. } if Some(&**name) == current)) {
            area = area.vertical_scroll_offset((i as f32 * LINE - 150.0).max(0.0));
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        area.show_rows(ui, LINE, lines.len(), |ui, range| {
            for l in &lines[range] {
                match l {
                    Line::Title(s) => {
                        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), LINE), Sense::hover());
                        ui.painter().text(Pos2::new(rect.left() + 8.0, rect.bottom() - 6.0), egui::Align2::LEFT_BOTTOM, s, body(11.0), t.muted);
                    }
                    Line::Font { name, state } => {
                        let (r, remove) = self.line(ui, name, *state, current == Some(name));
                        if remove {
                            out = Some(Pick::Remove(name.clone()));
                        } else if r.clicked() && !(self.busy() && *state == State::Remote) {
                            out = Some(pick(name, *state));
                        }
                    }
                }
            }
        });
        self.list.lines = lines;
        if let Some(Pick::Load(f)) = &out {
            self.loading = Some(f.clone());
        }
        out
    }

    /// Returns yes if the font is to be removed.
    fn line(&mut self, ui: &mut Ui, name: &str, state: State, current: bool) -> (Response, bool) {
        let t = theme(ui);
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), LINE), if state == State::Own { Sense::hover() } else { Sense::click() });
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, current, format!("Font {name}")));
        if current || r.contains_pointer() {
            ui.painter().rect_filled(rect, 5.0, if current { t.accent_soft } else { t.hover });
        }
        let clip = Rect::from_min_max(rect.min + vec2(8.0, 0.0), rect.max - vec2(30.0, 0.0));
        let painter = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
        match self.samples.get(ui, name, state != State::Remote) {
            Some(tex) => {
                let size = tex.resolution_vec2() / ui.ctx().pixels_per_point();
                let size = size * (clip.width() / size.x).min(1.0);
                let at = Pos2::new(clip.left(), rect.center().y - size.y / 2.0);
                painter.image(tex.id(), Rect::from_min_size(at, size), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), t.text);
            }
            None => {
                painter.text(clip.left_center(), egui::Align2::LEFT_CENTER, name, body(13.0), t.text);
            }
        }
        // Letters of some fonts cannot be read.
        let r = r.on_hover_text(name);
        let end = Pos2::new(rect.right() - 15.0, rect.center().y);
        let mut remove = false;
        if self.busy() && self.loading.as_deref() == Some(name) {
            ui.put(Rect::from_center_size(end, vec2(14.0, 14.0)), egui::Spinner::new().size(14.0));
        } else if state == State::Own {
            ui.scope_builder(egui::UiBuilder::new().max_rect(Rect::from_center_size(end, vec2(24.0, 24.0))), |ui| {
                remove = icon_button(ui, Icon::Trash2, &format!("Remove {name}"), false).clicked();
            });
        } else if state == State::Remote {
            icon_text(ui, end, Icon::Download, 13.0, if r.hovered() { t.accent } else { t.muted });
        } else if current {
            icon_text(ui, end, Icon::Check, 13.0, t.accent);
        }
        (r, remove)
    }
}
