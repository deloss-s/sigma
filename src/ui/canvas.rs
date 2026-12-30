//! The canvas: what the pointer does with each tool.

use egui::{CursorIcon, Key, Modifiers, PointerButton, Pos2, Response, Sense, Ui, Vec2 as UVec2};
use kurbo::{Affine, ParamCurve, Point, Rect, Vec2};

use super::app::Shared;
use super::commands::Cmd;
use super::textedit::TextEdit;
use crate::editor::{Editor, View};
use crate::geom;
use crate::layout;
use crate::model::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tool {
    Move,
    Hand,
    Scale,
    Frame,
    Rect,
    Line,
    Arrow,
    Ellipse,
    Polygon,
    Star,
    Image,
    Pen,
    Pencil,
    Text,
    /// Takes a color from the canvas.
    Pick,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Handle {
    /// Which sides move: -1, 0 or 1 for each axis.
    Side(i8, i8),
    Rotate(i8, i8),
    Radius(usize),
    LineEnd(usize),
}

pub enum Drag {
    None,
    Pan,
    /// Pressed, but not moved far enough to be a drag. `pick` is what a plain click selects.
    Press { at: Pos2, p: Point, pick: Option<Id>, area: Id },
    Marquee { from: Point, base: Vec<Id>, area: Id },
    Move { doc: Doc, from: Point, ids: Vec<Id>, copied: bool },
    Resize { doc: Doc, from: Point, handle: (i8, i8), scale: bool },
    Rotate { doc: Doc, from: Point, center: Point },
    Radius { doc: Doc, corner: usize },
    LineEnd { doc: Doc, end: usize },
    Create { doc: Doc, from: Point, parent: Id, made: bool },
    Pencil { pts: Vec<Point> },
    Guide { doc: Doc, vertical: bool, index: Option<usize> },
    Gradient { doc: Doc, end: bool },
    Text,
    Points { doc: Doc, from: Point },
    Bezier { doc: Doc, at: (usize, usize), out: bool, fresh: bool },
    PointMarquee { from: Point, base: Vec<(usize, usize)> },
}

/// Editing the points of one path.
pub struct VecEdit {
    pub id: Id,
    pub sel: Vec<(usize, usize)>,
    /// The open path that the pen is drawing. New points go to its end.
    pub active: Option<usize>,
    /// The shape before it became a path, and that path: it comes back when no point was moved.
    was: Option<(std::sync::Arc<Node>, Kind)>,
}

pub struct SnapLine {
    pub a: Point,
    pub b: Point,
}

pub struct Canvas {
    pub tool: Tool,
    pub drag: Drag,
    pub rect: egui::Rect,
    pub ppp: f32,
    pub text: Option<TextEdit>,
    pub vec: Option<VecEdit>,
    pub hover: Option<Id>,
    pub snaps: Vec<SnapLine>,
    /// Pictures waiting for a place, with their size and name.
    pub placing: Vec<(String, f64, f64, String)>,
    /// The gradient in the open color picker: in the strokes or not, and which paint.
    pub gradient: Option<(bool, usize)>,
    pub picked: Option<Color>,
    pub texture: Option<(vello::wgpu::Texture, egui::TextureId, [u32; 2])>,
    pub drawn: Option<(u64, Id, View, [u32; 2])>,
    pub pointer: Point,
    /// Under the last right click, for the menu.
    pub under: Vec<Id>,
    pub fit: bool,
}

impl Default for Canvas {
    fn default() -> Self {
        Canvas {
            tool: Tool::Move,
            drag: Drag::None,
            rect: egui::Rect::from_min_size(Pos2::ZERO, UVec2::new(800.0, 600.0)),
            ppp: 1.0,
            text: None,
            vec: None,
            hover: None,
            snaps: vec![],
            placing: vec![],
            gradient: None,
            picked: None,
            texture: None,
            drawn: None,
            pointer: Point::ZERO,
            under: vec![],
            fit: true,
        }
    }
}

const SNAP: f64 = 6.0;

impl Canvas {
    // ---- coordinates ----

    pub fn view(&self, ed: &Editor) -> View {
        ed.views.get(&ed.page).copied().unwrap_or(View { origin: Point::new(-100.0, -100.0), zoom: 1.0 })
    }
    pub fn to_page(&self, v: View, p: Pos2) -> Point {
        let d = p - self.rect.min;
        v.origin + Vec2::new(d.x as f64, d.y as f64) / v.zoom
    }
    pub fn to_screen(&self, v: View, p: Point) -> Pos2 {
        let d = (p - v.origin) * v.zoom;
        self.rect.min + UVec2::new(d.x as f32, d.y as f32)
    }
    pub fn visible(&self, v: View) -> Rect {
        Rect::from_points(self.to_page(v, self.rect.min), self.to_page(v, self.rect.max))
    }
    pub fn zoom_to(&self, ed: &mut Editor, zoom: f64, around: Option<Pos2>) {
        let v = self.view(ed);
        let zoom = zoom.clamp(0.01, 256.0);
        let at = around.unwrap_or(self.rect.center());
        let p = self.to_page(v, at);
        let d = at - self.rect.min;
        ed.views.insert(ed.page, View { origin: p - Vec2::new(d.x as f64, d.y as f64) / zoom, zoom });
    }
    pub fn show_rect(&self, ed: &mut Editor, r: Rect, max: f64) {
        let (w, h) = (self.rect.width() as f64, self.rect.height() as f64);
        let zoom = ((w - 120.0) / r.width().max(1.0)).min((h - 160.0) / r.height().max(1.0)).clamp(0.01, max);
        let origin = r.center() - Vec2::new(w, h) / 2.0 / zoom;
        ed.views.insert(ed.page, View { origin, zoom });
    }
    pub fn zoom_fit(&self, ed: &mut Editor) {
        match ed.doc.page_bounds(ed.page) {
            Some(b) => self.show_rect(ed, b, 1.0),
            None => {
                ed.views.insert(ed.page, View { origin: Point::new(-self.rect.width() as f64 / 2.0, -self.rect.height() as f64 / 2.0), zoom: 1.0 });
            }
        }
    }

    pub fn set_tool(&mut self, tool: Tool, ed: &mut Editor) {
        self.end_text(ed);
        if !matches!(tool, Tool::Pen | Tool::Move) {
            self.end_vec(ed);
        } else if let Some(v) = &mut self.vec {
            v.active = None;
        }
        self.tool = tool;
        self.drag = Drag::None;
        if tool != Tool::Image {
            self.placing.clear();
        }
    }

    /// Whether changes are still going on and belong to one step of the history.
    pub fn busy(&self) -> bool {
        !matches!(self.drag, Drag::None | Drag::Press { .. } | Drag::Pan | Drag::Marquee { .. } | Drag::PointMarquee { .. })
    }

    // ---- finding objects ----

    /// The topmost object at a point with everything it is in, from the outside in.
    pub fn hit_chain(&self, ed: &Editor, p: Point) -> Vec<Id> {
        let slack = 4.0 / self.view(ed).zoom;
        let mut chain = vec![];
        hit_in(&ed.doc, ed.page, p, slack, &mut chain);
        chain
    }

    /// What a click at the point selects.
    pub fn pick(&self, ed: &Editor, p: Point, deep: bool) -> Option<Id> {
        let chain = self.hit_chain(ed, p);
        pick_from(ed, &chain, deep)
    }

    /// The innermost frame at a point that can take new children.
    pub fn frame_at(&self, ed: &Editor, p: Point, without: &[Id]) -> Id {
        fn go(doc: &Doc, id: Id, p: Point, without: &[Id]) -> Option<Id> {
            for c in doc.children(id).iter().rev() {
                let n = doc.node(*c);
                if !n.visible || n.locked || n.is_instance() || without.contains(c) || !(n.is_frame() || matches!(n.kind, Kind::Group)) {
                    continue;
                }
                let q = n.transform().inverse() * p;
                let inside = n.local_rect().contains(q);
                if n.is_frame() {
                    if inside {
                        return go(doc, *c, q, without).or(Some(*c));
                    }
                } else if inside && let Some(f) = go(doc, *c, q, without) {
                    return Some(f);
                }
            }
            None
        }
        go(&ed.doc, ed.page, p, without).unwrap_or(ed.page)
    }

    /// The box with the handles: how it lies on the page, and its size.
    pub fn selection_box(&self, ed: &Editor) -> Option<(Affine, f64, f64)> {
        let roots = ed.roots();
        if let [one] = roots[..] {
            let n = ed.doc.node(one);
            return Some((ed.doc.world(one), n.w, n.h));
        }
        ed.doc.bounds_of(&roots).map(|b| (Affine::translate(b.origin().to_vec2()), b.width(), b.height()))
    }

    pub fn can_transform(&self, ed: &Editor) -> bool {
        !ed.sel.is_empty() && ed.sel.iter().all(|i| !ed.doc.node(*i).locked && !ed.doc.in_instance(*i))
    }

    fn handle_at(&self, ed: &Editor, at: Pos2) -> Option<Handle> {
        if !self.can_transform(ed) || self.vec.is_some() || self.text.is_some() || !matches!(self.tool, Tool::Move | Tool::Scale) {
            return None;
        }
        let v = self.view(ed);
        let (t, w, h) = self.selection_box(ed)?;
        let q = |x: f64, y: f64| self.to_screen(v, t * Point::new(x * w, y * h));
        if let Some(n) = ed.single().filter(|n| n.is_line()) {
            let ends = line_ends(n)?;
            return (0..2).find(|i| self.to_screen(v, t * ends[*i]).distance(at) < 8.0).map(Handle::LineEnd);
        }
        for (i, c) in self.radius_handles(ed).into_iter().enumerate() {
            if c.distance(at) < 6.0 {
                return Some(Handle::Radius(i));
            }
        }
        let corners = [(-1, -1, q(0.0, 0.0)), (1, -1, q(1.0, 0.0)), (1, 1, q(1.0, 1.0)), (-1, 1, q(0.0, 1.0))];
        // Small objects keep a middle that can be grabbed.
        let small = corners[0].2.distance(corners[1].2).min(corners[0].2.distance(corners[3].2));
        let inside = {
            let l = t.inverse() * self.to_page(v, at);
            l.x > 0.0 && l.y > 0.0 && l.x < w && l.y < h
        };
        let reach = if inside { (small / 4.0).min(7.0) } else { 7.0 };
        for (x, y, c) in corners {
            if c.distance(at) <= reach {
                return Some(Handle::Side(x, y));
            }
        }
        for (i, (x, y)) in [(0, -1), (1, 0), (0, 1), (-1, 0)].into_iter().enumerate() {
            let (a, b) = (corners[i].2, corners[(i + 1) % 4].2);
            let d = b - a;
            let k = ((at - a).dot(d) / d.length_sq().max(1e-6)).clamp(0.0, 1.0);
            if (a + d * k).distance(at) <= reach.min(5.0) {
                return Some(Handle::Side(x, y));
            }
        }
        if !inside && self.tool == Tool::Move {
            for (x, y, c) in corners {
                if c.distance(at) < 22.0 {
                    return Some(Handle::Rotate(x, y));
                }
            }
        }
        None
    }

    pub fn radius_handles(&self, ed: &Editor) -> Vec<Pos2> {
        let v = self.view(ed);
        let Some(n) = ed.single().filter(|n| n.has_corners() && !n.locked) else { return vec![] };
        if self.tool != Tool::Move || n.w.min(n.h) * v.zoom < 60.0 || ed.doc.in_instance(n.id) {
            return vec![];
        }
        let t = ed.doc.world(n.id);
        let r = geom::clamp_radii(n.local_rect(), n.radii);
        let least = 14.0 / v.zoom;
        let d = |i: usize| r[i].max(least).min(n.w.min(n.h) / 2.0);
        let at = [(d(0), d(0)), (n.w - d(1), d(1)), (n.w - d(2), n.h - d(2)), (d(3), n.h - d(3))];
        at.map(|(x, y)| self.to_screen(v, t * Point::new(x, y))).to_vec()
    }

    /// The names above frames that lie directly on the page, with the place of each.
    pub fn labels(&self, ed: &Editor, ui: &Ui) -> Vec<(Id, egui::Rect, std::sync::Arc<egui::Galley>)> {
        let v = self.view(ed);
        let t = super::theme::theme(ui);
        let mut out = vec![];
        for id in ed.doc.children(ed.page) {
            let n = ed.doc.node(*id);
            if !n.is_frame() || !n.visible {
                continue;
            }
            let b = ed.doc.bounds(*id);
            let (a, z) = (self.to_screen(v, b.origin()), self.to_screen(v, Point::new(b.x1, b.y1)));
            if z.x < self.rect.left() || a.x > self.rect.right() || a.y > self.rect.bottom() + 20.0 || z.y < self.rect.top() {
                continue;
            }
            let color = if ed.is_selected(*id) || self.hover == Some(*id) {
                if n.role == Role::None { t.accent } else { t.component }
            } else if n.role == Role::None {
                egui::Color32::from_gray(if luma(crate::io::background(&ed.doc, ed.page)) > 0.45 { 110 } else { 175 })
            } else {
                t.component
            };
            let mut job = egui::text::LayoutJob::simple_singleline(n.name.clone(), super::theme::body(11.0), color);
            job.wrap = egui::text::TextWrapping::truncate_at_width((z.x - a.x).max(24.0));
            let g = ui.painter().layout_job(job);
            out.push((*id, egui::Rect::from_min_size(a - UVec2::new(0.0, 18.0), g.size()), g));
        }
        out
    }

    // ---- the frame loop ----

    pub fn show(&mut self, ui: &mut Ui, ed: &mut Editor, sh: &mut Shared, cmds: &mut Vec<Cmd>) {
        self.rect = ui.available_rect_before_wrap();
        self.ppp = ui.ctx().pixels_per_point();
        let resp = ui.interact(self.rect, ui.scope_id().with("canvas"), Sense::click_and_drag());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, "Canvas"));
        if self.fit || !ed.views.contains_key(&ed.page) {
            self.fit = false;
            self.zoom_fit(ed);
        }
        if let Some(t) = &self.text
            && (!ed.doc.has(t.id) || ed.doc.node(t.id).text().is_none())
        {
            self.text = None;
        }
        if self.vec.as_ref().is_some_and(|v| !matches!(ed.doc.get(v.id).map(|n| &n.kind), Some(Kind::Vector { .. }))) {
            self.vec = None;
        }
        self.focus(ui, &resp);
        self.navigate(ui, &resp, ed);
        self.pointer(ui, &resp, ed, sh);
        // The Enter that ends the typing in a field is not for the canvas.
        if resp.has_focus() && !sh.typing {
            self.keys(ui, ed, cmds);
        }
        // The layouts must be right before anything is drawn.
        let typing = self.text.as_ref().is_some_and(|t| t.typing(ui));
        ed.settle(self.busy() || typing || ui.input(|i| i.pointer.any_down()));
        self.paint(ui, ed, sh);
        self.menu(&resp, ed, cmds);
    }

    /// The canvas has the keyboard whenever no field wants it.
    fn focus(&mut self, ui: &Ui, resp: &Response) {
        let none = ui.memory(|m| m.focused().is_none());
        if none || (ui.input(|i| i.pointer.any_pressed()) && resp.contains_pointer()) {
            resp.request_focus();
        }
        let filter = egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
        ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, filter));
    }

    fn navigate(&mut self, ui: &Ui, resp: &Response, ed: &mut Editor) {
        if !resp.contains_pointer() {
            return;
        }
        let (scroll, zoom, at, cmd) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta(), i.pointer.hover_pos(), i.modifiers.command));
        let v = self.view(ed);
        if zoom != 1.0 {
            self.zoom_to(ed, v.zoom * zoom as f64, at);
        } else if scroll != UVec2::ZERO && !cmd {
            let origin = v.origin - Vec2::new(scroll.x as f64, scroll.y as f64) / v.zoom;
            ed.views.insert(ed.page, View { origin, ..v });
        }
    }

    fn pointer(&mut self, ui: &mut Ui, resp: &Response, ed: &mut Editor, sh: &mut Shared) {
        let (at, m, space, down, pressed, middle, right, released, double) = ui.input(|i| {
            (
                i.pointer.latest_pos(),
                i.modifiers,
                i.key_down(Key::Space) && self.text.is_none(),
                i.pointer.primary_down() || i.pointer.middle_down(),
                i.pointer.primary_pressed(),
                i.pointer.button_pressed(PointerButton::Middle),
                i.pointer.button_pressed(PointerButton::Secondary),
                i.pointer.any_released(),
                i.pointer.button_double_clicked(PointerButton::Primary),
            )
        });
        let Some(at) = at else {
            self.hover = None;
            return;
        };
        let over = resp.contains_pointer();
        let v = self.view(ed);
        let p = self.to_page(v, at);
        self.pointer = p;

        if over && right {
            self.right_press(ed, p);
        }
        if over && (middle || (pressed && (space || self.tool == Tool::Hand))) {
            self.drag = Drag::Pan;
        } else if over && pressed {
            self.press(ui, ed, sh, at, p, m);
        }
        if down && ui.input(|i| i.pointer.is_moving() || i.pointer.delta() != UVec2::ZERO || !m.is_none()) {
            self.dragged(ui, ed, sh, at, p, m);
        }
        if released {
            self.release(ed, sh, p, m);
        }
        if over && double {
            self.double_click(ed, p, at, m);
        }

        // What lies under the pointer.
        self.hover = None;
        if over && !down && matches!(self.tool, Tool::Move | Tool::Scale) && self.vec.is_none() && self.text.is_none() && self.handle_at(ed, at).is_none() && !space {
            self.hover = self.label_at(ui, ed, at).or_else(|| self.pick(ed, p, m.command));
        }
        if over || self.busy() {
            self.cursor(ui, ed, at, space);
        }
    }

    fn label_at(&self, ui: &Ui, ed: &Editor, at: Pos2) -> Option<Id> {
        self.labels(ed, ui).into_iter().rev().find(|(_, r, _)| r.expand(3.0).contains(at)).map(|x| x.0)
    }

    fn cursor(&self, ui: &Ui, ed: &Editor, at: Pos2, space: bool) {
        let handle = |h: Handle| match h {
            Handle::Side(x, y) => {
                let turn = self.selection_box(ed).map_or(0.0, |(t, ..)| {
                    let c = t.as_coeffs();
                    c[1].atan2(c[0]).to_degrees()
                });
                let a = (y as f64).atan2(x as f64).to_degrees() + turn;
                match ((a / 45.0).round() as i64).rem_euclid(4) {
                    0 => CursorIcon::ResizeHorizontal,
                    1 => CursorIcon::ResizeNwSe,
                    2 => CursorIcon::ResizeVertical,
                    _ => CursorIcon::ResizeNeSw,
                }
            }
            Handle::Rotate(..) => CursorIcon::Alias,
            Handle::Radius(_) | Handle::LineEnd(_) => CursorIcon::PointingHand,
        };
        let icon = match (&self.drag, self.tool) {
            (Drag::Pan, _) => CursorIcon::Grabbing,
            (Drag::Resize { handle: (x, y), .. }, _) => handle(Handle::Side(*x, *y)),
            (Drag::Rotate { .. }, _) => CursorIcon::Alias,
            (Drag::Move { copied: true, .. }, _) => CursorIcon::Copy,
            (_, Tool::Hand) => CursorIcon::Grab,
            _ if space => CursorIcon::Grab,
            (_, Tool::Move | Tool::Scale) => {
                if self.text.as_ref().is_some_and(|t| ed.doc.has(t.id) && inside(ed, t.id, self.pointer)) {
                    CursorIcon::Text
                } else {
                    self.handle_at(ed, at).map_or(CursorIcon::Default, handle)
                }
            }
            (_, Tool::Text) => CursorIcon::Text,
            _ => CursorIcon::Crosshair,
        };
        ui.ctx().set_cursor_icon(icon);
    }

    fn right_press(&mut self, ed: &mut Editor, p: Point) {
        self.under.clear();
        let mut all = vec![];
        everything_at(&ed.doc, ed.page, p, 4.0 / self.view(ed).zoom, &mut all);
        self.under = all;
        if self.vec.is_some() || self.text.is_some() {
            return;
        }
        let chain = self.hit_chain(ed, p);
        if !chain.iter().any(|c| ed.is_selected(*c)) {
            ed.sel = pick_from(ed, &chain, false).into_iter().collect();
        }
    }

    fn press(&mut self, ui: &Ui, ed: &mut Editor, sh: &mut Shared, at: Pos2, p: Point, m: Modifiers) {
        // Whatever was being typed in a panel is applied before the canvas changes.
        self.snaps.clear();
        if sh.settings.rulers && self.press_ruler(ed, at, p) {
            return;
        }
        if let Some(which) = self.gradient_end_at(ed, at) {
            self.drag = Drag::Gradient { doc: ed.doc.clone(), end: which };
            return;
        }
        if let Some(t) = &mut self.text {
            if ed.doc.has(t.id) && inside(ed, t.id, p) {
                t.press(ed, p, m.shift);
                self.drag = Drag::Text;
                return;
            }
            self.end_text(ed);
        }
        match self.tool {
            Tool::Move | Tool::Scale if self.vec.is_some() => self.press_points(ed, at, p, m),
            Tool::Pen => self.press_pen(ed, at, p, m),
            Tool::Move | Tool::Scale => {
                if let Some(h) = self.handle_at(ed, at) {
                    let doc = ed.doc.clone();
                    self.drag = match h {
                        Handle::Side(x, y) => Drag::Resize { doc, from: p, handle: (x, y), scale: self.tool == Tool::Scale },
                        Handle::Rotate(..) => {
                            let (t, w, h) = self.selection_box(ed).expect("there is a handle");
                            Drag::Rotate { doc, from: p, center: t * Point::new(w / 2.0, h / 2.0) }
                        }
                        Handle::Radius(corner) => Drag::Radius { doc, corner },
                        Handle::LineEnd(end) => Drag::LineEnd { doc, end },
                    };
                    return;
                }
                let label = self.label_at(ui, ed, at);
                let chain = if let Some(l) = label { vec![l] } else { self.hit_chain(ed, p) };
                let pick = if label.is_some() { label } else { pick_from(ed, &chain, m.command) };
                let area = chain.iter().copied().find(|c| ed.doc.node(*c).is_frame()).unwrap_or(ed.page);
                let on_selection = !m.command && (chain.iter().any(|c| ed.is_selected(*c)) || (ed.sel.len() > 1 && ed.bounds().is_some_and(|b| b.contains(p)) && pick.is_none()));
                if !on_selection {
                    match pick {
                        Some(i) if m.shift => ed.toggle(i),
                        Some(i) => ed.sel = vec![i],
                        None if !m.shift => ed.sel.clear(),
                        None => {}
                    }
                }
                // A click on something selected changes the selection only when nothing was dragged.
                self.drag = Drag::Press { at, p, pick: on_selection.then_some(pick).flatten(), area: if pick.is_some() || on_selection { 0 } else { area } };
            }
            Tool::Text => {
                if let Some(id) = self.hit_chain(ed, p).last().copied().filter(|i| ed.doc.node(*i).text().is_some()) {
                    self.edit_text(ed, id, Some(p));
                    self.drag = Drag::Text;
                    return;
                }
                self.drag = Drag::Create { doc: ed.doc.clone(), from: p, parent: self.frame_at(ed, p, &[]), made: false };
            }
            Tool::Pencil => self.drag = Drag::Pencil { pts: vec![p] },
            Tool::Pick => {
                self.picked = self.color_at(sh, at);
                self.tool = Tool::Move;
            }
            Tool::Hand => {}
            _ => {
                let from = self.snap_point(ed, sh, p, &[]);
                self.drag = Drag::Create { doc: ed.doc.clone(), from, parent: self.frame_at(ed, p, &[]), made: false };
            }
        }
    }

    pub fn color_at(&self, sh: &Shared, at: Pos2) -> Option<Color> {
        let (t, _, [w, h]) = self.texture.as_ref()?;
        let d = (at - self.rect.min) * self.ppp;
        if d.x < 0.0 || d.y < 0.0 || d.x as u32 >= *w || d.y as u32 >= *h {
            return None;
        }
        let px = sh.gpu.as_ref()?.read(t, d.x as u32, d.y as u32, 1, 1).ok()?;
        Some(Color::from_bytes([px[0], px[1], px[2], 255]))
    }

    fn dragged(&mut self, ui: &Ui, ed: &mut Editor, sh: &mut Shared, at: Pos2, p: Point, m: Modifiers) {
        let v = self.view(ed);
        let px = |v: f64| if sh.settings.snap_pixels { v.round() } else { v };
        self.snaps.clear();
        // Taken out for the time of the call, so that the methods below can use the rest of the canvas.
        let mut drag = std::mem::replace(&mut self.drag, Drag::None);
        match &mut drag {
            Drag::None => {}
            Drag::Pan => {
                let d = ui.input(|i| i.pointer.delta());
                let origin = v.origin - Vec2::new(d.x as f64, d.y as f64) / v.zoom;
                ed.views.insert(ed.page, View { origin, ..v });
            }
            Drag::Press { at: from, p: p0, area, .. } => {
                if from.distance(at) > 3.0 {
                    let (p0, area) = (*p0, *area);
                    drag = if area != 0 {
                        Drag::Marquee { from: p0, base: if m.shift { ed.sel.clone() } else { vec![] }, area }
                    } else {
                        let ids: Vec<Id> = ed.roots().into_iter().filter(|i| !ed.doc.node(*i).locked && !ed.doc.in_instance(*i)).collect();
                        Drag::Move { doc: ed.doc.clone(), from: p0, ids, copied: false }
                    };
                    self.drag = drag;
                    return self.dragged(ui, ed, sh, at, p, m);
                }
            }
            Drag::Marquee { from, base, area } => {
                let r = Rect::from_points(*from, p);
                let mut sel = base.clone();
                self.marquee(ed, *area, r, &mut sel);
                ed.sel = sel;
            }
            Drag::Move { doc, from, ids, copied } => {
                let from = *from;
                ed.rebase(doc);
                ed.sel.clone_from(ids);
                *copied = m.alt;
                let moved = if m.alt { ed.duplicate() } else { ids.clone() };
                let mut d = p - from;
                if m.shift {
                    if d.x.abs() > d.y.abs() { d.y = 0.0 } else { d.x = 0.0 }
                }
                self.move_ids(ed, sh, &moved, d, p, m);
            }
            Drag::Resize { doc, from, handle, scale } => {
                ed.rebase(doc);
                self.resize(ed, sh, *from, p, *handle, *scale, m);
            }
            Drag::Rotate { doc, from, center } => {
                ed.rebase(doc);
                let a = |p: Point| (p - *center).atan2().to_degrees();
                let mut by = a(p) - a(*from);
                if let Some(n) = ed.single() {
                    // Whole degrees of the object, not of the movement.
                    let step = if m.shift { 15.0 } else { 1.0 };
                    by = ((n.rotation + by) / step).round() * step - n.rotation;
                } else if m.shift {
                    by = (by / 15.0).round() * 15.0;
                }
                let t = Affine::rotate_about(by.to_radians(), *center);
                ed.transform(&ed.roots(), t);
            }
            Drag::Radius { doc, corner } => {
                ed.rebase(doc);
                if let Some(id) = ed.sel.first().copied() {
                    let n = ed.doc.node(id).clone();
                    let q = ed.doc.world(id).inverse() * p;
                    let (x, y) = [(q.x, q.y), (n.w - q.x, q.y), (n.w - q.x, n.h - q.y), (q.x, n.h - q.y)][*corner];
                    let r = ((x + y) / 2.0).round().clamp(0.0, n.w.min(n.h) / 2.0);
                    let m2 = ed.doc.node_mut(id);
                    if m.alt { m2.radii[*corner] = r } else { m2.radii = [r; 4] }
                }
            }
            Drag::LineEnd { doc, end } => {
                ed.rebase(doc);
                let id = ed.sel[0];
                let t = ed.doc.world(id);
                if let Some(ends) = line_ends(ed.doc.node(id)) {
                    let other = t * ends[1 - *end];
                    let mut q = self.snap_point(ed, sh, p, &[id]);
                    if m.shift {
                        q = snap_angle(other, p);
                    }
                    let q = t.inverse() * q;
                    let n = ed.doc.node_mut(id);
                    if let Kind::Vector { paths, .. } = &mut n.kind {
                        paths[0].pts[*end].p = q;
                    }
                    geom::refit_vector(n);
                }
            }
            Drag::Create { doc, from, parent, made } => {
                if *made || (p - *from).hypot() * v.zoom > 3.0 {
                    *made = true;
                    ed.rebase(doc);
                    let (from, parent) = (*from, *parent);
                    self.create(ed, sh, from, Some(p), parent, m);
                }
            }
            Drag::Pencil { pts } => {
                if pts.last().is_none_or(|l| l.distance(p) * v.zoom > 2.0) {
                    pts.push(p);
                }
            }
            Drag::Guide { doc, vertical, index } => {
                ed.rebase(doc);
                let page = ed.doc.node_mut(ed.page);
                let at = px(if *vertical { p.x } else { p.y });
                match index {
                    Some(i) => page.guides[*i].1 = at,
                    None => page.guides.push((*vertical, at)),
                }
            }
            Drag::Gradient { doc, end } => {
                ed.rebase(doc);
                if let (Some((stroke, i)), Some(id)) = (self.gradient, ed.sel.first().copied()) {
                    let q = ed.doc.world(id).inverse() * p;
                    let n = ed.doc.node_mut(id);
                    let u = Point::new(q.x / n.w.max(1e-6), q.y / n.h.max(1e-6));
                    let list = if stroke { &mut n.strokes } else { &mut n.fills };
                    if let Some(PaintKind::Gradient(g)) = list.get_mut(i).map(|p| &mut p.kind) {
                        if *end { g.to = u } else { g.from = u }
                    }
                }
            }
            Drag::Text => {
                if let Some(t) = &mut self.text {
                    t.drag(ed, p);
                }
            }
            Drag::Points { doc, from } => {
                let d = p - *from;
                ed.rebase(doc);
                self.move_points(ed, sh, d, m);
            }
            Drag::Bezier { doc, at, out, fresh } => {
                ed.rebase(doc);
                self.pull(ed, *at, *out, *fresh, p, m);
            }
            Drag::PointMarquee { from, base } => {
                let r = Rect::from_points(*from, p);
                let mut sel = base.clone();
                for (k, q) in self.points(ed) {
                    if r.contains(q) && !sel.contains(&k) {
                        sel.push(k);
                    }
                }
                if let Some(e) = &mut self.vec {
                    e.sel = sel;
                }
            }
        }
        self.drag = drag;
    }

    fn release(&mut self, ed: &mut Editor, sh: &mut Shared, p: Point, m: Modifiers) {
        self.snaps.clear();
        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::Press { pick: Some(i), .. } => {
                if m.shift {
                    ed.toggle(i);
                } else {
                    ed.sel = vec![i];
                }
            }
            Drag::Move { doc, ids, copied: true, .. } => {
                let from = ids.iter().map(|i| doc.bounds(*i).origin()).collect();
                ed.remember_copy(ed.roots(), from);
            }
            Drag::Create { from, parent, made, .. } => {
                if !made {
                    self.create(ed, sh, from, None, parent, m);
                } else if let (Tool::Text, [id]) = (self.tool, &ed.sel[..]) {
                    self.edit_text(ed, *id, None);
                }
                if self.tool == Tool::Image && !self.placing.is_empty() {
                    self.placing.remove(0);
                }
                if self.tool != Tool::Image || self.placing.is_empty() {
                    self.tool = Tool::Move;
                }
            }
            Drag::Pencil { pts } => self.finish_pencil(ed, &pts),
            Drag::Guide { vertical, .. } => {
                // A guide that is dropped on its ruler goes away.
                let v = self.view(ed);
                let s = self.to_screen(v, p) - self.rect.min;
                let gone = if vertical { s.x < RULER } else { s.y < RULER };
                if gone {
                    let at = if vertical { p.x } else { p.y };
                    ed.doc.node_mut(ed.page).guides.retain(|g| g.0 != vertical || (g.1 - at).abs() * v.zoom > 2.0);
                }
            }
            _ => {}
        }
    }

    fn double_click(&mut self, ed: &mut Editor, p: Point, at: Pos2, m: Modifiers) {
        if let Some(t) = &mut self.text {
            t.select_word(ed, p);
            return;
        }
        if self.vec.is_some() {
            if self.tool == Tool::Move {
                let v = self.view(ed);
                match self.points(ed).into_iter().find(|(_, q)| self.to_screen(v, *q).distance(at) < 8.0) {
                    Some((k, _)) => self.toggle_smooth(ed, k),
                    None if self.segment_at(ed, p).is_none() => self.end_vec(ed),
                    None => {}
                }
            }
            return;
        }
        if !matches!(self.tool, Tool::Move | Tool::Scale) || self.handle_at(ed, at).is_some_and(|h| !matches!(h, Handle::LineEnd(_))) {
            return;
        }
        let chain = self.hit_chain(ed, p);
        // One step deeper than what is selected.
        let deeper = chain.iter().position(|c| ed.is_selected(*c)).and_then(|i| chain.get(i + 1)).copied();
        match deeper {
            Some(d) if !m.shift => {
                ed.sel = vec![d];
                if ed.doc.node(d).text().is_some() && chain.last() == Some(&d) {
                    self.edit_text(ed, d, Some(p));
                }
            }
            _ => self.edit_object(ed, Some(p)),
        }
    }

    /// Text gets a caret, a shape gets its points.
    pub fn edit_object(&mut self, ed: &mut Editor, at: Option<Point>) {
        let Some(n) = ed.single().cloned() else { return };
        match &n.kind {
            Kind::Text(_) => self.edit_text(ed, n.id, at),
            Kind::Vector { .. } if n.radii[0] == 0.0 => self.vec = Some(VecEdit { id: n.id, sel: vec![], active: None, was: None }),
            Kind::Rect | Kind::Ellipse { .. } | Kind::Polygon { .. } | Kind::Star { .. } | Kind::Vector { .. } if at.is_none() || !is_image(&n) => {
                if ed.doc.in_instance(n.id) {
                    return;
                }
                ed.to_vector(n.id);
                let was = Some((n.clone(), ed.doc.node(n.id).kind.clone()));
                self.vec = Some(VecEdit { id: n.id, sel: vec![], active: None, was });
            }
            Kind::Frame | Kind::Group | Kind::Boolean(_) => ed.select_children(),
            _ => {}
        }
        if self.vec.is_some() {
            self.tool = Tool::Move;
        }
    }

    // ---- moving ----

    fn move_ids(&mut self, ed: &mut Editor, sh: &Shared, ids: &[Id], mut d: Vec2, p: Point, m: Modifiers) {
        let Some(b) = ed.doc.bounds_of(ids) else { return };
        let home = ids.first().map_or(ed.page, |i| ed.doc.parent(*i));
        // Holding space keeps the parent.
        let target = self.frame_at(ed, p, ids);
        let has_layout = |doc: &Doc, id: Id| doc.get(id).is_some_and(|n| n.layout.is_some());
        let absolute = ids.iter().all(|i| ed.doc.node(*i).absolute) && home == target;
        if has_layout(&ed.doc, target) && !absolute {
            let before = slot_at(&ed.doc, target, p, ids);
            for id in ids {
                let index = before.map(|b| ed.doc.index_in_parent(b));
                ed.doc.reparent(*id, target, index);
            }
            ed.sel = ids.to_vec();
            return;
        }
        let v = self.view(ed);
        if sh.settings.snap_pixels {
            let at = b.origin() + d;
            if d.x != 0.0 {
                d.x += at.x.round() - at.x;
            }
            if d.y != 0.0 {
                d.y += at.y.round() - at.y;
            }
        }
        if sh.settings.snap_objects && !m.command {
            let others = self.neighbors(ed, target, ids);
            let locked = (d.x == 0.0 && m.shift, d.y == 0.0 && m.shift);
            let r = b + d;
            let (sx, sy) = snap(r, &others, SNAP / v.zoom, &[0.0, 0.5, 1.0], &[0.0, 0.5, 1.0]);
            if let (Some(s), false) = (sx, locked.0) {
                d.x += s;
            }
            if let (Some(s), false) = (sy, locked.1) {
                d.y += s;
            }
            self.snap_lines(b + d, &others);
        }
        for id in ids {
            ed.move_by(*id, d);
        }
        for id in ids {
            // In a group things stay in the group as long as they are over the same frame.
            let parent = ed.doc.parent(*id);
            let frame = std::iter::once(parent).chain(ed.doc.ancestors(parent)).find(|a| !ed.doc.node(*a).is_group()).unwrap_or(ed.page);
            if frame != target || has_layout(&ed.doc, parent) && !ed.doc.node(*id).absolute {
                ed.doc.reparent(*id, target, None);
            }
        }
        ed.sel = ids.to_vec();
    }

    /// Boxes to line up with: the frame, what is in it, and the guides as boxes without a width.
    fn neighbors(&self, ed: &Editor, parent: Id, without: &[Id]) -> Vec<Rect> {
        let seen = self.visible(self.view(ed));
        let mut out: Vec<Rect> = ed
            .doc
            .children(parent)
            .iter()
            .filter(|c| !without.contains(c) && ed.doc.node(**c).visible)
            .map(|c| ed.doc.bounds(*c))
            .filter(|b| b.overlaps(seen))
            .take(400)
            .collect();
        if parent != ed.page {
            out.push(ed.doc.bounds(parent));
        }
        for (vertical, at) in &ed.doc.node(ed.page).guides {
            out.push(if *vertical { Rect::new(*at, seen.y0, *at, seen.y1) } else { Rect::new(seen.x0, *at, seen.x1, *at) });
        }
        out
    }

    fn snap_lines(&mut self, r: Rect, others: &[Rect]) {
        let near = |a: f64, b: f64| (a - b).abs() < 1e-3;
        for x in [r.x0, r.center().x, r.x1] {
            let hits: Vec<&Rect> = others.iter().filter(|o| [o.x0, o.center().x, o.x1].iter().any(|e| near(*e, x))).collect();
            if !hits.is_empty() {
                let (a, b) = hits.iter().fold((r.y0, r.y1), |(a, b), o| (a.min(o.y0), b.max(o.y1)));
                self.snaps.push(SnapLine { a: Point::new(x, a), b: Point::new(x, b) });
            }
        }
        for y in [r.y0, r.center().y, r.y1] {
            let hits: Vec<&Rect> = others.iter().filter(|o| [o.y0, o.center().y, o.y1].iter().any(|e| near(*e, y))).collect();
            if !hits.is_empty() {
                let (a, b) = hits.iter().fold((r.x0, r.x1), |(a, b), o| (a.min(o.x0), b.max(o.x1)));
                self.snaps.push(SnapLine { a: Point::new(a, y), b: Point::new(b, y) });
            }
        }
    }

    fn snap_point(&mut self, ed: &Editor, sh: &Shared, p: Point, without: &[Id]) -> Point {
        let v = self.view(ed);
        let mut q = if sh.settings.snap_pixels { Point::new(p.x.round(), p.y.round()) } else { p };
        if sh.settings.snap_objects {
            let others = self.neighbors(ed, self.frame_at(ed, p, without), without);
            let r = Rect::from_points(p, p);
            let (x, y) = snap(r, &others, SNAP / v.zoom, &[0.0], &[0.0]);
            q = Point::new(x.map_or(q.x, |d| p.x + d), y.map_or(q.y, |d| p.y + d));
            self.snap_lines(Rect::from_points(q, q), &others);
        }
        q
    }

    // ---- resizing ----

    #[allow(clippy::too_many_arguments)]
    fn resize(&mut self, ed: &mut Editor, sh: &Shared, from: Point, p: Point, (hx, hy): (i8, i8), scale: bool, m: Modifiers) {
        let roots = ed.roots();
        let Some((t, w, h)) = self.selection_box(ed) else { return };
        let inv = t.inverse();
        let mut d = (inv * p) - (inv * from);
        let upright = t.as_coeffs()[1].abs() < 1e-9 && t.as_coeffs()[0] > 0.0;
        let single = roots.len() == 1;
        let node = ed.doc.node(roots[0]).clone();
        let keep = m.shift || scale || (single && node.keep_ratio) || (!single && roots.iter().any(|i| ed.doc.node(*i).rotation % 90.0 != 0.0));
        let v = self.view(ed);
        let own = Rect::new(0.0, 0.0, w, h);
        let moved = |d: Vec2| {
            let mut r = own;
            if hx < 0 { r.x0 += d.x } else if hx > 0 { r.x1 += d.x }
            if hy < 0 { r.y0 += d.y } else if hy > 0 { r.y1 += d.y }
            r
        };
        if upright && !scale {
            let o = t * Point::ZERO;
            let r = moved(d) + o.to_vec2();
            let corner = Point::new(if hx < 0 { r.x0 } else { r.x1 }, if hy < 0 { r.y0 } else { r.y1 });
            let mut to = corner;
            if sh.settings.snap_pixels {
                to = Point::new(to.x.round(), to.y.round());
            }
            if sh.settings.snap_objects && !m.command && !keep {
                let others = self.neighbors(ed, ed.doc.parent(roots[0]), &roots);
                let (sx, sy) = snap(Rect::from_points(corner, corner), &others, SNAP / v.zoom, &[0.0], &[0.0]);
                if let (Some(s), true) = (sx, hx != 0) {
                    to.x = corner.x + s;
                }
                if let (Some(s), true) = (sy, hy != 0) {
                    to.y = corner.y + s;
                }
                let far = 1e9;
                let q = Rect::from_points(Point::new(if hx != 0 { to.x } else { far }, if hy != 0 { to.y } else { far }), Point::new(if hx != 0 { to.x } else { far }, if hy != 0 { to.y } else { far }));
                self.snap_lines(q, &others);
                self.snaps.iter_mut().for_each(|s| {
                    if s.b.x >= far { s.b.x = r.x1 }
                    if s.b.y >= far { s.b.y = r.y1 }
                });
            }
            d += to - corner;
        }
        let mut r = moved(d);
        if keep && w > 0.0 && h > 0.0 {
            let (kx, ky) = (r.width() / w, r.height() / h);
            let k = if hy == 0 { kx } else if hx == 0 { ky } else { if kx.abs() > ky.abs() { kx } else { ky } };
            let (nw, nh) = (w * k, h * k);
            r = Rect {
                x0: if hx < 0 { w - nw } else if hx > 0 { 0.0 } else { (w - nw) / 2.0 },
                y0: if hy < 0 { h - nh } else if hy > 0 { 0.0 } else { (h - nh) / 2.0 },
                x1: 0.0,
                y1: 0.0,
            };
            (r.x1, r.y1) = (r.x0 + nw, r.y0 + nh);
        }
        if m.alt {
            // The middle stays.
            let c = own.center();
            let (nw, nh) = (w + (r.width() - w) * if hx != 0 { 2.0 } else { 1.0 }, h + (r.height() - h) * if hy != 0 { 2.0 } else { 1.0 });
            r = Rect::new(c.x - nw / 2.0, c.y - nh / 2.0, c.x + nw / 2.0, c.y + nh / 2.0);
        }
        if single {
            let id = roots[0];
            let local = node.transform();
            let flip = (r.x1 < r.x0, r.y1 < r.y0);
            let b = r.abs();
            let least = if node.is_line() { 0.0 } else { 0.01 };
            let (nw, nh) = (b.width().max(least), b.height().max(least));
            if scale {
                layout::scale(&mut ed.doc, id, (nw / w.max(1e-9)).max(0.001));
            } else {
                self.free_sizes(ed, id, hx != 0 || keep, hy != 0 || keep);
                layout::resize(&mut ed.doc, id, nw, nh);
            }
            let mut to = local * Affine::translate(b.origin().to_vec2());
            if flip.0 {
                to *= Affine::translate((nw, 0.0)) * Affine::FLIP_X;
            }
            if flip.1 {
                to *= Affine::translate((0.0, nh)) * Affine::FLIP_Y;
            }
            ed.doc.node_mut(id).set_transform(to);
            return;
        }
        let (kx, ky) = ((r.width() / w.max(1e-9)).abs().max(1e-4), (r.height() / h.max(1e-9)).abs().max(1e-4));
        let map = t * Affine::translate(r.abs().origin().to_vec2()) * Affine::scale_non_uniform(kx, ky) * inv;
        for id in roots {
            let n = ed.doc.node(id).clone();
            let center = map * (ed.doc.world(id) * n.local_rect().center());
            if scale {
                layout::scale(&mut ed.doc, id, kx);
            } else {
                // A turned object takes a share of both directions.
                let a = n.rotation.to_radians();
                let (s, c) = a.sin_cos();
                self.free_sizes(ed, id, true, true);
                layout::resize(&mut ed.doc, id, n.w * (kx * c).hypot(ky * s), n.h * (kx * s).hypot(ky * c));
            }
            let c = ed.doc.world(ed.doc.parent(id)).inverse() * center;
            let n = ed.doc.node_mut(id);
            (n.x, n.y) = (c.x - n.w / 2.0, c.y - n.h / 2.0);
        }
    }

    /// A size set by hand no longer hugs or fills.
    fn free_sizes(&self, ed: &mut Editor, id: Id, x: bool, y: bool) {
        let n = ed.doc.node_mut(id);
        if x {
            n.sizing.0 = Sizing::Fixed;
        }
        if y {
            n.sizing.1 = Sizing::Fixed;
        }
        if let Some(t) = n.text_mut() {
            t.auto = if y { AutoSize::Fixed } else if x && t.auto == AutoSize::Width { AutoSize::Height } else { t.auto };
        }
    }

    // ---- making objects ----

    fn create(&mut self, ed: &mut Editor, sh: &Shared, from: Point, to: Option<Point>, parent: Id, m: Modifiers) {
        let inv = ed.doc.world(parent).inverse();
        let line = matches!(self.tool, Tool::Line | Tool::Arrow);
        let size = match (&self.tool, self.placing.first()) {
            (Tool::Image, Some((_, w, h, _))) => Vec2::new(*w, *h),
            _ if line => Vec2::new(100.0, 0.0),
            _ => Vec2::new(100.0, 100.0),
        };
        let clicked = to.is_none();
        let mut q = match to {
            Some(p) => self.snap_point(ed, sh, p, &[]),
            None => from + size,
        };
        if line {
            if m.shift {
                q = snap_angle(from, q);
            }
            let pts = vec![Anchor::corner(inv * from), Anchor::corner(inv * q)];
            let mut n = geom::vector_node(vec![SubPath { pts, closed: false }], false, if self.tool == Tool::Line { "Line" } else { "Arrow" });
            n.strokes = vec![Paint::solid(Color::BLACK)];
            n.stroke.align = StrokeAlign::Center;
            if self.tool == Tool::Arrow {
                n.stroke.end = Tip::Arrow;
            }
            n.name = ed.unique_name(&n.name);
            let id = ed.doc.insert(n, parent, None);
            ed.sel = vec![id];
            return;
        }
        let mut d = q - from;
        if (m.shift || self.tool == Tool::Image) && !clicked {
            let k = if self.tool == Tool::Image { size.y / size.x.max(1.0) } else { 1.0 };
            let w = d.x.abs().max(d.y.abs() / k);
            d = Vec2::new(w.copysign(d.x), (w * k).copysign(d.y));
        }
        let a = if m.alt && !clicked { from - d } else { from };
        let r = Rect::from_points(a, from + d);
        let r = inv.transform_rect_bbox(r);
        let grey = vec![Paint::solid(Color::hex(0xd9d9d9))];
        let (kind, name, fills) = match self.tool {
            Tool::Frame => (Kind::Frame, "Frame", vec![Paint::solid(Color::WHITE)]),
            Tool::Ellipse => (Kind::Ellipse { start: 0.0, sweep: 360.0, inner: 0.0 }, "Ellipse", grey),
            Tool::Polygon => (Kind::Polygon { sides: 3 }, "Polygon", grey),
            Tool::Star => (Kind::Star { points: 5, inner: 0.382 }, "Star", grey),
            Tool::Text => {
                let mut t = TextData::new("", sh.text_style.clone());
                if !clicked {
                    t.auto = AutoSize::Fixed;
                }
                (Kind::Text(t), "Text", vec![Paint::solid(Color::BLACK)])
            }
            Tool::Image => {
                let Some((key, _, _, name)) = self.placing.first() else { return };
                let n = Node { fills: vec![Paint::image(key.clone())], keep_ratio: true, ..Node::new(Kind::Rect, name, r) };
                let id = ed.doc.insert(n, parent, None);
                ed.sel = vec![id];
                return;
            }
            _ => (Kind::Rect, "Rectangle", grey),
        };
        let mut n = Node { fills, clip: self.tool == Tool::Frame, ..Node::new(kind, name, r) };
        if self.tool != Tool::Text {
            n.name = ed.unique_name(name);
        } else if clicked {
            // The click marks the middle of the first line.
            n.h = 0.0;
            n.y = (n.y - sh.text_style.size * 0.6).round();
        }
        let id = ed.doc.insert(n, parent, None);
        if self.tool == Tool::Frame {
            self.swallow(ed, id);
        }
        ed.sel = vec![id];
        if self.tool == Tool::Text && clicked {
            self.edit_text(ed, id, None);
        }
    }

    /// A frame drawn around objects takes them in.
    fn swallow(&self, ed: &mut Editor, frame: Id) {
        let b = ed.doc.bounds(frame);
        for c in ed.doc.children(ed.doc.parent(frame)).to_vec() {
            let r = ed.doc.bounds(c);
            if c != frame && !ed.doc.node(c).locked && b.x0 <= r.x0 && b.y0 <= r.y0 && b.x1 >= r.x1 && b.y1 >= r.y1 {
                ed.doc.reparent(c, frame, None);
            }
        }
    }

    pub fn edit_text(&mut self, ed: &mut Editor, id: Id, at: Option<Point>) {
        ed.sel = vec![id];
        self.tool = Tool::Move;
        self.text = Some(TextEdit::new(ed, id, at));
    }

    pub fn end_text(&mut self, ed: &mut Editor) {
        let Some(t) = self.text.take() else { return };
        let Some(n) = ed.doc.get(t.id).cloned() else { return };
        let Some(data) = n.text() else { return };
        if data.text.is_empty() {
            if ed.doc.in_instance(t.id) {
                return;
            }
            ed.doc.remove(t.id);
            ed.sel.clear();
        } else if n.name == "Text" || t.names {
            // An unnamed text is called by its words.
            let name: String = data.text.lines().next().unwrap_or("").chars().take(60).collect();
            if !name.trim().is_empty() && name != n.name {
                ed.doc.node_mut(t.id).name = name;
            }
        }
    }

    fn finish_pencil(&mut self, ed: &mut Editor, pts: &[Point]) {
        if pts.len() < 2 {
            return;
        }
        let v = self.view(ed);
        let parent = self.frame_at(ed, pts[0], &[]);
        let inv = ed.doc.world(parent).inverse();
        let pts: Vec<Point> = simplify(pts, 1.5 / v.zoom).into_iter().map(|p| inv * p).collect();
        let closed = pts.len() > 3 && pts[0].distance(pts[pts.len() - 1]) * v.zoom < 10.0;
        let pts = if closed { &pts[..pts.len() - 1] } else { &pts[..] };
        let n = pts.len();
        let anchors = (0..n)
            .map(|i| {
                let ends = !closed && (i == 0 || i == n - 1);
                if ends {
                    return Anchor::corner(pts[i]);
                }
                let (a, b) = (pts[(i + n - 1) % n], pts[(i + 1) % n]);
                let dir = (b - a).normalize();
                Anchor { p: pts[i], hin: -dir * (pts[i] - a).hypot() / 3.0, hout: dir * (b - pts[i]).hypot() / 3.0 }
            })
            .collect();
        let mut n = geom::vector_node(vec![SubPath { pts: anchors, closed }], false, "Vector");
        n.name = ed.unique_name("Vector");
        n.strokes = vec![Paint::solid(Color::BLACK)];
        n.stroke = Stroke { weight: 2.0, align: StrokeAlign::Center, cap: Cap::Round, join: Join::Round, ..Default::default() };
        let id = ed.doc.insert(n, parent, None);
        ed.sel = vec![id];
    }

    fn marquee(&self, ed: &Editor, area: Id, r: Rect, sel: &mut Vec<Id>) {
        for c in ed.doc.children(area) {
            let n = ed.doc.node(*c);
            if n.locked || !n.visible {
                continue;
            }
            let b = ed.doc.bounds(*c);
            let touches = b.x0 <= r.x1 && b.x1 >= r.x0 && b.y0 <= r.y1 && b.y1 >= r.y0;
            if !touches {
                continue;
            }
            let whole = r.x0 <= b.x0 && r.y0 <= b.y0 && r.x1 >= b.x1 && r.y1 >= b.y1;
            // Of a frame on the page only the contents are taken, unless all of it is inside.
            if area == ed.page && n.is_frame() && !n.is_instance() && !n.children.is_empty() && !whole {
                self.marquee(ed, *c, r, sel);
            } else if !sel.contains(c) {
                sel.push(*c);
            }
        }
    }

    // ---- points of paths ----

    pub fn paths<'a>(&self, ed: &'a Editor) -> Option<&'a Vec<SubPath>> {
        match &ed.doc.get(self.vec.as_ref()?.id)?.kind {
            Kind::Vector { paths, .. } => Some(paths),
            _ => None,
        }
    }

    /// All points of the edited path on the page.
    pub fn points(&self, ed: &Editor) -> Vec<((usize, usize), Point)> {
        let Some(paths) = self.paths(ed) else { return vec![] };
        let t = ed.doc.world(self.vec.as_ref().expect("there are paths").id);
        paths.iter().enumerate().flat_map(|(s, x)| x.pts.iter().enumerate().map(move |(i, a)| ((s, i), t * a.p))).collect()
    }

    /// Handles of the selected points and their neighbors: the point, whether it is the outgoing one, and the place.
    pub fn beziers(&self, ed: &Editor) -> Vec<((usize, usize), bool, Point)> {
        let (Some(paths), Some(e)) = (self.paths(ed), &self.vec) else { return vec![] };
        let t = ed.doc.world(e.id);
        let mut out = vec![];
        for (s, x) in paths.iter().enumerate() {
            let n = x.pts.len();
            for (i, a) in x.pts.iter().enumerate() {
                let near = e.sel.iter().any(|(ss, ii)| *ss == s && (*ii == i || (*ii + 1) % n == i || (i + 1) % n == *ii));
                if near {
                    for (h, o) in [(a.hin, false), (a.hout, true)] {
                        if h != Vec2::ZERO {
                            out.push(((s, i), o, t * (a.p + h)));
                        }
                    }
                }
            }
        }
        out
    }

    fn segment_at(&self, ed: &Editor, p: Point) -> Option<(usize, usize, f64)> {
        use kurbo::ParamCurveNearest;
        let paths = self.paths(ed)?;
        let t = ed.doc.world(self.vec.as_ref()?.id);
        let q = t.inverse() * p;
        let slack = 6.0 / self.view(ed).zoom;
        let mut best: Option<(f64, (usize, usize, f64))> = None;
        for (s, x) in paths.iter().enumerate() {
            for (i, (a, b)) in geom::sides(x).into_iter().enumerate() {
                let near = geom::segment(&x.pts[a], &x.pts[b]).nearest(q, 0.01);
                if near.distance_sq < slack * slack && best.as_ref().is_none_or(|b| near.distance_sq < b.0) {
                    best = Some((near.distance_sq, (s, i, near.t)));
                }
            }
        }
        best.map(|b| b.1)
    }

    fn press_points(&mut self, ed: &mut Editor, at: Pos2, p: Point, m: Modifiers) {
        let v = self.view(ed);
        let near = |q: Point| self.to_screen(v, q).distance(at) < 8.0;
        let doc = ed.doc.clone();
        if let Some((k, out, _)) = self.beziers(ed).into_iter().find(|b| near(b.2)) {
            self.drag = Drag::Bezier { doc, at: k, out, fresh: false };
            return;
        }
        let point = self.points(ed).into_iter().rev().find(|x| near(x.1)).map(|x| x.0);
        let side = self.segment_at(ed, p);
        let ends = side.and_then(|(s, i, _)| self.paths(ed).map(|x| geom::sides(&x[s])[i]).map(|(a, b)| vec![(s, a), (s, b)]));
        let e = self.vec.as_mut().expect("points are being edited");
        if let Some(k) = point {
            if m.command {
                self.toggle_smooth(ed, k);
                return;
            }
            if m.shift {
                match e.sel.iter().position(|x| *x == k) {
                    Some(i) => drop(e.sel.remove(i)),
                    None => e.sel.push(k),
                }
            } else if !e.sel.contains(&k) {
                e.sel = vec![k];
            }
            self.drag = Drag::Points { doc, from: p };
        } else if let Some(ends) = ends {
            if !ends.iter().all(|k| e.sel.contains(k)) {
                if !m.shift {
                    e.sel.clear();
                }
                e.sel.extend(ends);
            }
            self.drag = Drag::Points { doc, from: p };
        } else {
            if !m.shift {
                e.sel.clear();
            }
            self.drag = Drag::PointMarquee { from: p, base: e.sel.clone() };
        }
    }

    fn change_paths(&mut self, ed: &mut Editor, f: impl FnOnce(&mut Vec<SubPath>)) {
        let Some(e) = &self.vec else { return };
        let n = ed.doc.node_mut(e.id);
        if let Kind::Vector { paths, .. } = &mut n.kind {
            f(paths);
        }
        geom::refit_vector(n);
    }

    fn move_points(&mut self, ed: &mut Editor, sh: &Shared, mut d: Vec2, m: Modifiers) {
        let Some(e) = &self.vec else { return };
        let sel = e.sel.clone();
        if m.shift {
            if d.x.abs() > d.y.abs() { d.y = 0.0 } else { d.x = 0.0 }
        }
        let t = ed.doc.world(e.id);
        // The first point lands on whole pixels, the rest keep their distance to it.
        if let (Some(k), true) = (sel.first(), sh.settings.snap_pixels)
            && let Some(a) = self.paths(ed).and_then(|p| p.get(k.0)?.pts.get(k.1))
        {
            let q = t * a.p + d;
            d += Vec2::new(q.x.round() - q.x, q.y.round() - q.y);
        }
        let d = (t.inverse() * d.to_point()) - (t.inverse() * Point::ZERO);
        self.change_paths(ed, |paths| {
            for (s, i) in &sel {
                if let Some(a) = paths.get_mut(*s).and_then(|x| x.pts.get_mut(*i)) {
                    a.p += d;
                }
            }
        });
    }

    /// Drags a handle. The one on the other side turns with it, unless Alt is held.
    fn pull(&mut self, ed: &mut Editor, (s, i): (usize, usize), out: bool, fresh: bool, p: Point, m: Modifiers) {
        let Some(e) = &self.vec else { return };
        let t = ed.doc.world(e.id);
        let q = t.inverse() * p;
        self.change_paths(ed, |paths| {
            let Some(a) = paths.get_mut(s).and_then(|x| x.pts.get_mut(i)) else { return };
            let mut h = q - a.p;
            if m.shift {
                h = snap_angle(Point::ZERO, h.to_point()).to_vec2();
            }
            let (this, other) = if out { (&mut a.hout, &mut a.hin) } else { (&mut a.hin, &mut a.hout) };
            let straight = this.cross(*other).abs() < 1e-3 * (this.hypot() * other.hypot()).max(1e-9) && this.dot(*other) < 0.0;
            if fresh && !m.alt {
                *other = -h;
            } else if straight && !m.alt {
                *other = if (this.hypot() - other.hypot()).abs() < 1e-3 { -h } else { -h.normalize() * other.hypot() };
            }
            *this = h;
        });
    }

    fn toggle_smooth(&mut self, ed: &mut Editor, (s, i): (usize, usize)) {
        self.change_paths(ed, |paths| {
            let x = &mut paths[s];
            let n = x.pts.len();
            let a = x.pts[i];
            if a.hin != Vec2::ZERO || a.hout != Vec2::ZERO {
                x.pts[i] = Anchor::corner(a.p);
                return;
            }
            let prev = (x.closed || i > 0).then(|| x.pts[(i + n - 1) % n].p);
            let next = (x.closed || i + 1 < n).then(|| x.pts[(i + 1) % n].p);
            let dir = match (prev, next) {
                (Some(p), Some(q)) => q - p,
                (Some(p), None) => a.p - p,
                (None, Some(q)) => q - a.p,
                _ => return,
            };
            if dir.hypot() > 0.0 {
                let dir = dir.normalize();
                x.pts[i].hin = prev.map_or(Vec2::ZERO, |p| -dir * (a.p - p).hypot() / 3.0);
                x.pts[i].hout = next.map_or(Vec2::ZERO, |q| dir * (q - a.p).hypot() / 3.0);
            }
        });
        if let Some(e) = &mut self.vec {
            e.sel = vec![(s, i)];
        }
    }

    pub fn delete_points(&mut self, ed: &mut Editor) {
        let Some(e) = &mut self.vec else { return };
        let mut sel = std::mem::take(&mut e.sel);
        e.active = None;
        sel.sort();
        let id = e.id;
        self.change_paths(ed, |paths| {
            for (s, i) in sel.iter().rev() {
                if *s < paths.len() && *i < paths[*s].pts.len() {
                    paths[*s].pts.remove(*i);
                }
            }
            paths.retain(|x| x.pts.len() > 1);
        });
        if self.paths(ed).is_none_or(|p| p.is_empty()) {
            self.vec = None;
            ed.doc.remove(id);
        }
    }

    pub fn end_vec(&mut self, ed: &mut Editor) {
        let Some(e) = self.vec.take() else { return };
        if let Some((old, kind)) = e.was
            && ed.doc.get(e.id).is_some_and(|n| n.kind == kind)
        {
            let n = ed.doc.node_mut(e.id);
            (n.kind, n.radii) = (old.kind.clone(), old.radii);
            n.set_rect(old.rect());
            return;
        }
        // A lone point is no path.
        let mut empty = false;
        if let Some(Kind::Vector { paths, .. }) = ed.doc.get(e.id).map(|n| &n.kind) {
            if paths.iter().any(|x| x.pts.len() < 2) {
                let n = ed.doc.node_mut(e.id);
                if let Kind::Vector { paths, .. } = &mut n.kind {
                    paths.retain(|x| x.pts.len() > 1);
                    empty = paths.is_empty();
                }
            }
        }
        if empty {
            ed.doc.remove(e.id);
        } else if ed.doc.has(e.id) {
            ed.sel = vec![e.id];
        }
    }

    fn press_pen(&mut self, ed: &mut Editor, at: Pos2, p: Point, m: Modifiers) {
        let v = self.view(ed);
        let whole = Point::new(p.x.round(), p.y.round());
        if self.vec.is_none() {
            let parent = self.frame_at(ed, p, &[]);
            let q = ed.doc.world(parent).inverse() * whole;
            let mut n = Node::new(Kind::Vector { paths: vec![SubPath { pts: vec![Anchor::corner(Point::ZERO)], closed: false }], even_odd: false }, "Vector", Rect::from_points(q, q));
            n.name = ed.unique_name("Vector");
            n.strokes = vec![Paint::solid(Color::BLACK)];
            n.stroke.align = StrokeAlign::Center;
            let id = ed.doc.insert(n, parent, None);
            ed.sel = vec![id];
            self.vec = Some(VecEdit { id, sel: vec![(0, 0)], active: Some(0), was: None });
            self.drag = Drag::Bezier { doc: ed.doc.clone(), at: (0, 0), out: true, fresh: true };
            return;
        }
        let e = self.vec.as_ref().expect("checked above");
        let (id, active) = (e.id, e.active);
        let hit = self.points(ed).into_iter().find(|x| self.to_screen(v, x.1).distance(at) < 8.0).map(|x| x.0);
        let paths = self.paths(ed).cloned().unwrap_or_default();
        let t = ed.doc.world(id).inverse();
        let mut at_point = None;
        match (active, hit) {
            // Back to the start: the path is complete.
            (Some(s), Some((hs, 0))) if hs == s && paths[s].pts.len() > 1 => {
                self.change_paths(ed, |x| x[s].closed = true);
                self.vec.as_mut().expect("still editing").active = None;
                at_point = Some((s, 0, false));
            }
            (Some(s), None) => {
                let mut q = whole;
                if m.shift && let Some(l) = paths[s].pts.last() {
                    q = snap_angle(ed.doc.world(id) * l.p, p);
                }
                self.change_paths(ed, |x| x[s].pts.push(Anchor::corner(t * q)));
                at_point = Some((s, paths[s].pts.len(), true));
            }
            // An end of an open path goes on.
            (None, Some((s, i))) if !paths[s].closed && (i == 0 || i + 1 == paths[s].pts.len()) => {
                if i == 0 {
                    self.change_paths(ed, |x| reverse(&mut x[s]));
                }
                let last = paths[s].pts.len() - 1;
                self.vec.as_mut().expect("still editing").active = Some(s);
                at_point = Some((s, last, true));
            }
            (None, None) => {
                if let Some((s, i, k)) = self.segment_at(ed, p) {
                    self.change_paths(ed, |x| split(&mut x[s], i, k));
                    at_point = Some((s, i + 1, true));
                } else {
                    self.change_paths(ed, |x| x.push(SubPath { pts: vec![Anchor::corner(t * whole)], closed: false }));
                    self.vec.as_mut().expect("still editing").active = Some(paths.len());
                    at_point = Some((paths.len(), 0, true));
                }
            }
            (_, Some((s, i))) if m.alt => {
                self.vec.as_mut().expect("still editing").sel = vec![(s, i)];
                self.delete_points(ed);
            }
            _ => {}
        }
        if let (Some((s, i, out)), Some(e)) = (at_point, &mut self.vec) {
            e.sel = vec![(s, i)];
            self.drag = Drag::Bezier { doc: ed.doc.clone(), at: (s, i), out, fresh: true };
        }
    }

    // ---- guides and gradients ----

    fn press_ruler(&mut self, ed: &Editor, at: Pos2, p: Point) -> bool {
        let d = at - self.rect.min;
        let doc = ed.doc.clone();
        if d.x < RULER || d.y < RULER {
            self.drag = Drag::Guide { doc, vertical: d.x < RULER, index: None };
            return true;
        }
        if self.tool != Tool::Move || self.handle_at(ed, at).is_some() {
            return false;
        }
        let z = self.view(ed).zoom;
        let guides = &ed.doc.node(ed.page).guides;
        if let Some(i) = guides.iter().position(|(v, g)| (if *v { p.x - g } else { p.y - g }).abs() * z < 4.0) {
            self.drag = Drag::Guide { doc, vertical: guides[i].0, index: Some(i) };
            return true;
        }
        false
    }

    /// The two ends of the gradient that is being edited.
    pub fn gradient_ends(&self, ed: &Editor) -> Option<(Gradient, [Pos2; 2])> {
        let (stroke, i) = self.gradient?;
        let n = ed.single()?;
        let list = if stroke { &n.strokes } else { &n.fills };
        let PaintKind::Gradient(g) = &list.get(i)?.kind else { return None };
        let t = ed.doc.world(n.id);
        let v = self.view(ed);
        let at = |p: Point| self.to_screen(v, t * Point::new(p.x * n.w, p.y * n.h));
        Some((g.clone(), [at(g.from), at(g.to)]))
    }

    fn gradient_end_at(&self, ed: &Editor, at: Pos2) -> Option<bool> {
        let (_, ends) = self.gradient_ends(ed)?;
        [true, false].into_iter().find(|e| ends[*e as usize].distance(at) < 9.0)
    }

    // ---- keys ----

    fn keys(&mut self, ui: &Ui, ed: &mut Editor, cmds: &mut Vec<Cmd>) {
        if let Some(t) = &mut self.text {
            if t.keys(ui, ed, cmds) {
                self.end_text(ed);
            }
            return;
        }
        let events = ui.input(|i| i.events.clone());
        for e in events {
            let egui::Event::Key { key, physical_key, pressed: true, modifiers: m, .. } = e else { continue };
            let step = |big: f64| if m.shift { big } else { 1.0 };
            match key {
                Key::Escape => {
                    if !matches!(self.drag, Drag::None) {
                        self.cancel(ed);
                    } else if self.vec.as_ref().is_some_and(|v| v.active.is_some()) {
                        self.vec.as_mut().expect("just seen").active = None;
                    } else if self.vec.is_some() {
                        self.tool = Tool::Move;
                        self.end_vec(ed);
                    } else if self.tool != Tool::Move {
                        self.set_tool(Tool::Move, ed);
                    } else {
                        ed.sel.clear();
                    }
                }
                Key::Enter if self.vec.is_some() => {
                    self.tool = Tool::Move;
                    self.end_vec(ed);
                }
                Key::Backspace | Key::Delete if self.vec.is_some() && !m.command => self.delete_points(ed),
                Key::Enter if m.is_none() && ed.single().is_some_and(|n| !n.is_container()) => self.edit_object(ed, None),
                Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown if !m.command && !m.alt => {
                    let s = step(ui.data(|d| d.get_temp::<f64>(egui::Id::unique("nudge")).unwrap_or(10.0)));
                    let d = match key {
                        Key::ArrowLeft => Vec2::new(-s, 0.0),
                        Key::ArrowRight => Vec2::new(s, 0.0),
                        Key::ArrowUp => Vec2::new(0.0, -s),
                        _ => Vec2::new(0.0, s),
                    };
                    if let Some(e) = &self.vec {
                        let t = ed.doc.world(e.id);
                        let d = (t.inverse() * d.to_point()) - (t.inverse() * Point::ZERO);
                        let sel = e.sel.clone();
                        self.change_paths(ed, |paths| sel.iter().for_each(|(s, i)| paths[*s].pts[*i].p += d));
                    } else {
                        ed.nudge(d);
                    }
                }
                // A number sets the opacity: 5 is 50%, 0 is 100%.
                Key::Num0 | Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Num5 | Key::Num6 | Key::Num7 | Key::Num8 | Key::Num9 if m.is_none() && !ed.sel.is_empty() => {
                    let d = key.symbol_or_name().parse::<f32>().unwrap_or(0.0);
                    ed.each(|n| n.opacity = if d == 0.0 { 1.0 } else { d / 10.0 });
                }
                _ => cmds.extend(super::commands::find(m, key, physical_key)),
            }
        }
    }

    /// Puts everything back as it was before the drag.
    fn cancel(&mut self, ed: &mut Editor) {
        let drag = std::mem::replace(&mut self.drag, Drag::None);
        self.snaps.clear();
        if let Drag::Move { doc, .. }
        | Drag::Resize { doc, .. }
        | Drag::Rotate { doc, .. }
        | Drag::Radius { doc, .. }
        | Drag::LineEnd { doc, .. }
        | Drag::Create { doc, .. }
        | Drag::Guide { doc, .. }
        | Drag::Gradient { doc, .. }
        | Drag::Points { doc, .. } = &drag
        {
            ed.rebase(doc);
            let d = &ed.doc;
            ed.sel.retain(|s| d.has(*s));
        }
    }

    fn menu(&mut self, resp: &Response, ed: &mut Editor, cmds: &mut Vec<Cmd>) {
        egui::Popup::context_menu(resp).width(230.0).show(|ui| super::menus::context(ui, ed, &self.under, cmds));
    }
}

pub const RULER: f32 = 20.0;

pub fn luma(c: Color) -> f32 {
    0.3 * c.r + 0.59 * c.g + 0.11 * c.b
}

fn is_image(n: &Node) -> bool {
    n.fills.iter().any(|f| matches!(f.kind, PaintKind::Image { .. }))
}

fn inside(ed: &Editor, id: Id, p: Point) -> bool {
    ed.doc.node(id).local_rect().contains(ed.doc.world(id).inverse() * p)
}

pub fn line_ends(n: &Node) -> Option<[Point; 2]> {
    match &n.kind {
        Kind::Vector { paths, .. } if n.is_line() => Some([paths[0].pts[0].p, paths[0].pts[1].p]),
        _ => None,
    }
}

fn snap_angle(from: Point, to: Point) -> Point {
    let d = to - from;
    let step = std::f64::consts::FRAC_PI_4;
    let a = (d.atan2() / step).round() * step;
    let dir = Vec2::from_angle(a);
    from + dir * d.dot(dir)
}

/// Finds the topmost object at `p`, which is in the space of `id`, and adds the way to it.
fn hit_in(doc: &Doc, id: Id, p: Point, slack: f64, chain: &mut Vec<Id>) -> bool {
    for c in doc.children(id).iter().rev() {
        let n = doc.node(*c);
        if !n.visible || n.locked {
            continue;
        }
        let q = n.transform().inverse() * p;
        chain.push(*c);
        if (n.is_frame() && (!n.clip || n.local_rect().contains(q))) || matches!(n.kind, Kind::Group) {
            if hit_in(doc, *c, q, slack, chain) {
                return true;
            }
        } else if matches!(n.kind, Kind::Boolean(_)) {
            // The shapes of a boolean are reached by a double click.
            if geom::hit(doc, n, q, slack) {
                hit_in(doc, *c, q, slack, chain);
                return true;
            }
        }
        let own = !matches!(n.kind, Kind::Group | Kind::Boolean(_))
            && (geom::hit(doc, n, q, slack) || (n.is_frame() && n.local_rect().contains(q) && (n.role != Role::None || n.layout.is_some())));
        if own {
            return true;
        }
        chain.pop();
    }
    false
}

fn everything_at(doc: &Doc, id: Id, p: Point, slack: f64, out: &mut Vec<Id>) {
    for c in doc.children(id).iter().rev() {
        let n = doc.node(*c);
        if !n.visible {
            continue;
        }
        let q = n.transform().inverse() * p;
        everything_at(doc, *c, q, slack, out);
        if n.local_rect().inflate(slack, slack).contains(q) {
            out.push(*c);
        }
    }
}

fn pick_from(ed: &Editor, chain: &[Id], deep: bool) -> Option<Id> {
    let last = *chain.last()?;
    let top = ed.doc.node(chain[0]);
    // The empty part of a frame on the page is for drawing a selection, not for picking the frame.
    let backdrop = |id: Id| {
        let n = ed.doc.node(id);
        n.parent == ed.page && n.is_frame() && !n.is_instance() && !n.children.is_empty()
    };
    if chain.len() == 1 {
        return (!backdrop(last) || ed.is_selected(last)).then_some(last);
    }
    if deep {
        return Some(last);
    }
    // Next to something that is selected, or inside of a frame on the page.
    let open: Vec<Id> = ed.sel.iter().flat_map(|s| ed.doc.ancestors(*s)).collect();
    let near = chain.iter().rposition(|c| open.contains(&ed.doc.parent(*c))).unwrap_or(0);
    let first = usize::from(backdrop(top.id));
    Some(chain[near.max(first)])
}

/// In a layout: the child that a dropped object goes before.
fn slot_at(doc: &Doc, frame: Id, p: Point, moving: &[Id]) -> Option<Id> {
    let n = doc.node(frame);
    let l = n.layout.as_ref()?;
    let q = doc.world(frame).inverse() * p;
    n.children.iter().copied().filter(|c| !moving.contains(c)).find(|c| {
        let c = doc.node(*c);
        let r = c.transform().transform_rect_bbox(c.local_rect());
        match l.dir {
            Dir::Horizontal if l.wrap => q.y < r.y0 || (q.y < r.y1 && q.x < r.center().x),
            Dir::Horizontal => q.x < r.center().x,
            Dir::Vertical => q.y < r.center().y,
        }
    })
}

/// The smallest move that lines up one of the places `ax`, `ay` of the box with an edge or a middle of another.
fn snap(r: Rect, others: &[Rect], reach: f64, ax: &[f64], ay: &[f64]) -> (Option<f64>, Option<f64>) {
    let best = |own: Vec<f64>, to: &mut dyn Iterator<Item = f64>| {
        let mut out: Option<f64> = None;
        for t in to {
            for o in &own {
                let d = t - o;
                if d.abs() <= reach && out.is_none_or(|b| d.abs() < b.abs()) {
                    out = Some(d);
                }
            }
        }
        out
    };
    let x = ax.iter().map(|k| r.x0 + r.width() * k).collect();
    let y = ay.iter().map(|k| r.y0 + r.height() * k).collect();
    (best(x, &mut others.iter().flat_map(|o| [o.x0, o.center().x, o.x1])), best(y, &mut others.iter().flat_map(|o| [o.y0, o.center().y, o.y1])))
}

fn reverse(s: &mut SubPath) {
    s.pts.reverse();
    s.pts.iter_mut().for_each(|a| std::mem::swap(&mut a.hin, &mut a.hout));
}

/// Adds a point on a side without changing the shape.
fn split(s: &mut SubPath, side: usize, t: f64) {
    let (a, b) = geom::sides(s)[side];
    match geom::segment(&s.pts[a], &s.pts[b]) {
        kurbo::PathSeg::Cubic(c) => {
            let (l, r) = (c.subsegment(0.0..t), c.subsegment(t..1.0));
            s.pts[a].hout = l.p1 - l.p0;
            s.pts[b].hin = r.p2 - r.p3;
            s.pts.insert(a + 1, Anchor { p: l.p3, hin: l.p2 - l.p3, hout: r.p1 - r.p0 });
        }
        other => s.pts.insert(a + 1, Anchor::corner(other.eval(t))),
    }
}

/// Drops the points that are closer than `e` to the line between their neighbors.
fn simplify(pts: &[Point], e: f64) -> Vec<Point> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let (a, b) = (pts[0], pts[pts.len() - 1]);
    let d = b - a;
    let far = |p: Point| if d.hypot() < 1e-9 { p.distance(a) } else { (d.cross(p - a) / d.hypot()).abs() };
    let (i, most) = pts.iter().enumerate().map(|(i, p)| (i, far(*p))).max_by(|x, y| x.1.total_cmp(&y.1)).expect("not empty");
    if most <= e {
        return vec![a, b];
    }
    let mut out = simplify(&pts[..=i], e);
    out.pop();
    out.extend(simplify(&pts[i..], e));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitting_keeps_the_shape() {
        let mut s = SubPath {
            pts: vec![
                Anchor { p: Point::ZERO, hin: Vec2::ZERO, hout: Vec2::new(0.0, 50.0) },
                Anchor { p: Point::new(100.0, 0.0), hin: Vec2::new(0.0, 50.0), hout: Vec2::ZERO },
            ],
            closed: true,
        };
        use kurbo::Shape;
        let before = geom::subpath(&s).area();
        split(&mut s, 0, 0.3);
        split(&mut s, 2, 0.5);
        assert_eq!(s.pts.len(), 4);
        assert!((geom::subpath(&s).area() - before).abs() < 1e-6);
    }

    #[test]
    fn snapping_takes_the_nearest() {
        let r = Rect::new(0.0, 0.0, 10.0, 10.0);
        let (x, y) = snap(r, &[Rect::new(12.0, 100.0, 20.0, 110.0), Rect::new(-1.0, 50.0, 30.0, 60.0)], 3.0, &[0.0, 0.5, 1.0], &[0.0, 0.5, 1.0]);
        assert_eq!((x, y), (Some(-1.0), None));
    }

    #[test]
    fn simplified_lines() {
        let pts: Vec<Point> = (0..50).map(|i| Point::new(i as f64, if i < 25 { 0.0 } else { (i - 25) as f64 })).collect();
        assert_eq!(simplify(&pts, 0.6).len(), 3);
    }
}
