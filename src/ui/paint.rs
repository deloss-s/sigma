//! Draws the page and, on top of it, everything that belongs to the editor: outlines, handles, rulers.

use egui::{Align2, Color32, Pos2, Rect as URect, Shape, Stroke, StrokeKind, Ui, vec2};
use kurbo::{Affine, BezPath, Point, Rect, Vec2};
use vello::wgpu;

use super::app::Shared;
use super::canvas::{Canvas, Drag, RULER, Tool};
use super::theme::{body, theme};
use crate::editor::{Editor, View};
use crate::geom;
use crate::model::*;

const RED: Color32 = Color32::from_rgb(0xf2, 0x48, 0x22);
const ACCENT: Color32 = Color32::from_rgb(0x0d, 0x99, 0xff);
const VIOLET: Color32 = Color32::from_rgb(0x97, 0x47, 0xff);

impl Canvas {
    pub fn paint(&mut self, ui: &mut Ui, ed: &mut Editor, sh: &mut Shared) {
        self.paint_page(ui, ed, sh);
        let p = ui.painter().with_clip_rect(self.rect);
        let v = self.view(ed);
        if sh.settings.pixel_grid && v.zoom >= 8.0 {
            self.pixel_grid(&p, v);
        }
        if sh.settings.layout_grids {
            for id in ed.doc.children(ed.page) {
                self.layout_grids(&p, ed, v, *id);
            }
        }
        for (_, r, g) in self.labels(ed, ui) {
            p.galley(r.min, g, Color32::WHITE);
        }
        for (vertical, at) in &ed.doc.node(ed.page).guides {
            if !sh.settings.rulers {
                break;
            }
            let q = self.to_screen(v, Point::new(*at, *at));
            let line = Stroke::new(1.0, RED);
            if *vertical { p.vline(q.x, self.rect.y_range(), line) } else { p.hline(self.rect.x_range(), q.y, line) };
        }
        if self.vec.is_some() {
            self.paint_points(&p, ed, v);
        } else {
            self.paint_selection(ui, &p, ed, v);
        }
        self.paint_gradient(&p, ed);
        for s in &self.snaps {
            let (a, b) = (self.to_screen(v, s.a), self.to_screen(v, s.b));
            p.line_segment([a, b], Stroke::new(1.0, RED));
            for c in [a, b] {
                p.line_segment([c - vec2(2.5, 2.5), c + vec2(2.5, 2.5)], Stroke::new(1.0, RED));
                p.line_segment([c - vec2(2.5, -2.5), c + vec2(2.5, -2.5)], Stroke::new(1.0, RED));
            }
        }
        match &self.drag {
            Drag::Marquee { from, .. } | Drag::PointMarquee { from, .. } => {
                let r = URect::from_two_pos(self.to_screen(v, *from), self.to_screen(v, self.pointer));
                p.rect(r, 0.0, ACCENT.gamma_multiply(0.1), Stroke::new(1.0, ACCENT), StrokeKind::Inside);
            }
            Drag::Pencil { pts } => {
                let line: Vec<Pos2> = pts.iter().map(|q| self.to_screen(v, *q)).collect();
                p.add(Shape::line(line, Stroke::new((2.0 * v.zoom) as f32, Color32::BLACK)));
            }
            _ => {}
        }
        if let Some(t) = &self.text {
            t.paint(ui, &p, self, ed, v);
        }
        if self.tool == Tool::Pick {
            self.paint_loupe(ui, sh);
        }
        if sh.settings.rulers {
            self.rulers(ui, ed, v);
        }
    }

    fn paint_page(&mut self, ui: &Ui, ed: &Editor, sh: &mut Shared) {
        let bg = crate::io::background(&ed.doc, ed.page);
        let size = [(self.rect.width() * self.ppp).round().max(1.0) as u32, (self.rect.height() * self.ppp).round().max(1.0) as u32];
        let v = self.view(ed);
        let (Some(gpu), Some(rs)) = (&mut sh.gpu, &sh.render_state) else {
            ui.painter().rect_filled(self.rect, 0.0, super::theme::color32(bg));
            return;
        };
        if self.texture.as_ref().is_none_or(|t| t.2 != size) {
            let tex = gpu.texture(size[0], size[1]);
            let view = tex.create_view(&Default::default());
            let mut r = rs.renderer.write();
            let id = match &self.texture {
                Some((_, id, _)) => {
                    r.update_egui_texture_from_wgpu_texture(&gpu.device, &view, wgpu::FilterMode::Nearest, *id);
                    *id
                }
                None => r.register_native_texture(&gpu.device, &view, wgpu::FilterMode::Nearest),
            };
            self.texture = Some((tex, id, size));
            self.drawn = None;
        }
        let (tex, id, _) = self.texture.as_ref().expect("just made");
        let key = (ed.doc.rev, ed.page, v, size);
        if self.drawn != Some(key) {
            let t = Affine::scale(v.zoom * self.ppp as f64) * Affine::translate(-v.origin.to_vec2());
            let scene = gpu.page_scene(&ed.doc, ed.page, t, self.visible(v), None);
            if let Err(e) = gpu.draw(&scene, &tex.create_view(&Default::default()), size[0], size[1], bg) {
                sh.fail(format!("Cannot draw the page: {e}"));
            }
            self.drawn = Some(key);
        }
        ui.painter().image(*id, self.rect, URect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
    }

    fn quad(&self, v: View, t: Affine, w: f64, h: f64) -> [Pos2; 4] {
        [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(x, y)| self.to_screen(v, t * Point::new(x, y)))
    }

    /// A path in the space `t` as lines on the screen.
    fn stroke_path(&self, p: &egui::Painter, v: View, t: Affine, path: &BezPath, stroke: Stroke) {
        let mut line: Vec<Pos2> = vec![];
        let mut start = Pos2::ZERO;
        let flush = |line: &mut Vec<Pos2>| {
            if line.len() > 1 {
                p.add(Shape::line(std::mem::take(line), stroke));
            }
            line.clear();
        };
        let k = v.zoom * t.determinant().abs().sqrt();
        kurbo::flatten(path, 0.25 / k.max(1e-6), |e| match e {
            kurbo::PathEl::MoveTo(q) => {
                flush(&mut line);
                start = self.to_screen(v, t * q);
                line.push(start);
            }
            kurbo::PathEl::LineTo(q) => line.push(self.to_screen(v, t * q)),
            kurbo::PathEl::ClosePath => {
                line.push(start);
                flush(&mut line);
                line.push(start);
            }
            _ => {}
        });
        flush(&mut line);
    }

    fn outline_node(&self, p: &egui::Painter, ed: &Editor, v: View, id: Id, width: f32) {
        let Some(n) = ed.doc.get(id) else { return };
        let color = if ed.doc.instance_root(id).is_some() || n.role == Role::Component { VIOLET } else { ACCENT };
        let t = ed.doc.world(id);
        let stroke = Stroke::new(width, color);
        if matches!(n.kind, Kind::Vector { .. } | Kind::Ellipse { .. } | Kind::Polygon { .. } | Kind::Star { .. } | Kind::Boolean(_)) {
            self.stroke_path(p, v, t, &geom::outline(&ed.doc, n), stroke);
        } else {
            let q = self.quad(v, t, n.w, n.h);
            p.add(Shape::closed_line(q.to_vec(), stroke));
        }
    }

    fn paint_selection(&self, ui: &Ui, p: &egui::Painter, ed: &Editor, v: View) {
        if let Some(h) = self.hover
            && !ed.is_selected(h)
        {
            self.outline_node(p, ed, v, h, 2.0);
            if ui.input(|i| i.modifiers.alt) && !ed.sel.is_empty() {
                self.distances(p, ed, v, h);
            }
        }
        // While something moves only the result is of interest.
        let moving = matches!(self.drag, Drag::Move { .. });
        for id in &ed.sel {
            self.outline_node(p, ed, v, *id, 1.0);
        }
        if let (true, [one, ..]) = (moving, &ed.sel[..]) {
            // The frame that will take the object.
            let parent = ed.doc.parent(*one);
            if parent != ed.page {
                self.outline_node(p, ed, v, parent, 1.5);
            }
        }
        let Some((t, w, h)) = self.selection_box(ed) else { return };
        let component = ed.sel.iter().all(|i| ed.doc.instance_root(*i).is_some() || ed.doc.node(*i).role != Role::None);
        let color = if component { VIOLET } else { ACCENT };
        let q = self.quad(v, t, w, h);
        if self.text.is_some() || moving {
            return;
        }
        let line = ed.single().is_some_and(|n| n.is_line());
        if !line {
            p.add(Shape::closed_line(q.to_vec(), Stroke::new(1.0, color)));
        }
        if self.can_transform(ed) && matches!(self.tool, Tool::Move | Tool::Scale) {
            let knobs: Vec<Pos2> = match ed.single().filter(|n| n.is_line()).and_then(|n| super::canvas::line_ends(n)) {
                Some(e) => e.iter().map(|e| self.to_screen(v, t * *e)).collect(),
                None => q.to_vec(),
            };
            for c in knobs {
                p.rect(URect::from_center_size(c, vec2(8.0, 8.0)), 1.0, Color32::WHITE, Stroke::new(1.0, color), StrokeKind::Inside);
            }
            let hovered = ui.input(|i| i.pointer.latest_pos()).is_some_and(|m| URect::from_points(&q).contains(m));
            if hovered || matches!(self.drag, Drag::Radius { .. }) {
                for c in self.radius_handles(ed) {
                    p.circle(c, 4.0, Color32::WHITE, Stroke::new(1.0, color));
                }
            }
        }
        // The size below the box.
        let text = format!("{} × {}", super::widgets::trim(w), super::widgets::trim(h));
        let g = p.layout_no_wrap(text, body(11.0), Color32::WHITE);
        let lowest = q.iter().copied().reduce(|a, b| if b.y > a.y { b } else { a }).expect("four corners");
        let x = q.iter().map(|c| c.x).sum::<f32>() / 4.0;
        let r = URect::from_center_size(Pos2::new(x, lowest.y + 16.0), g.size() + vec2(10.0, 4.0));
        p.rect_filled(r, 3.0, color);
        p.galley(r.center() - g.size() / 2.0, g, Color32::WHITE);
    }

    /// The gaps between the selection and the object under the pointer.
    fn distances(&self, p: &egui::Painter, ed: &Editor, v: View, other: Id) {
        let Some(a) = ed.bounds() else { return };
        let b = ed.doc.bounds(other);
        let line = |from: Point, to: Point| {
            let d = from.distance(to);
            if d < 0.01 {
                return;
            }
            let (s, e) = (self.to_screen(v, from), self.to_screen(v, to));
            p.line_segment([s, e], Stroke::new(1.0, RED));
            let g = p.layout_no_wrap(super::widgets::trim(d), body(11.0), Color32::WHITE);
            let r = URect::from_center_size(s + (e - s) / 2.0, g.size() + vec2(8.0, 3.0));
            p.rect_filled(r, 3.0, RED);
            p.galley(r.center() - g.size() / 2.0, g, Color32::WHITE);
        };
        let c = a.center();
        let holds = |o: Rect, i: Rect| o.x0 <= i.x0 && o.y0 <= i.y0 && o.x1 >= i.x1 && o.y1 >= i.y1;
        if holds(a, b) || holds(b, a) {
            let (i, o) = if holds(b, a) { (a, b) } else { (b, a) };
            let c = i.center();
            line(Point::new(i.x0, c.y), Point::new(o.x0, c.y));
            line(Point::new(i.x1, c.y), Point::new(o.x1, c.y));
            line(Point::new(c.x, i.y0), Point::new(c.x, o.y0));
            line(Point::new(c.x, i.y1), Point::new(c.x, o.y1));
            return;
        }
        if b.x0 >= a.x1 {
            line(Point::new(a.x1, c.y), Point::new(b.x0, c.y));
        } else if b.x1 <= a.x0 {
            line(Point::new(a.x0, c.y), Point::new(b.x1, c.y));
        }
        if b.y0 >= a.y1 {
            line(Point::new(c.x, a.y1), Point::new(c.x, b.y0));
        } else if b.y1 <= a.y0 {
            line(Point::new(c.x, a.y0), Point::new(c.x, b.y1));
        }
        p.add(Shape::closed_line(self.quad(v, Affine::translate(b.origin().to_vec2()), b.width(), b.height()).to_vec(), Stroke::new(1.0, RED)));
    }

    fn paint_points(&self, p: &egui::Painter, ed: &Editor, v: View) {
        let Some(e) = &self.vec else { return };
        let Some(paths) = self.paths(ed) else { return };
        let t = ed.doc.world(e.id);
        for s in paths {
            self.stroke_path(p, v, t, &geom::subpath(s), Stroke::new(1.0, ACCENT));
        }
        // The side that a click with the pen would add.
        if let (Tool::Pen, Some(s), Drag::None) = (self.tool, e.active, &self.drag)
            && let Some(last) = paths.get(s).and_then(|s| s.pts.last())
        {
            let next = Anchor::corner(t.inverse() * self.pointer);
            let mut b = BezPath::new();
            b.move_to(last.p);
            b.push(geom::segment(last, &next).as_path_el());
            self.stroke_path(p, v, t, &b, Stroke::new(1.0, ACCENT.gamma_multiply(0.7)));
        }
        for ((s, i), _, q) in self.beziers(ed) {
            let (a, b) = (self.to_screen(v, t * paths[s].pts[i].p), self.to_screen(v, q));
            p.line_segment([a, b], Stroke::new(1.0, ACCENT));
            p.add(Shape::convex_polygon(vec![b + vec2(-4.0, 0.0), b + vec2(0.0, -4.0), b + vec2(4.0, 0.0), b + vec2(0.0, 4.0)], Color32::WHITE, Stroke::new(1.0, ACCENT)));
        }
        for (k, q) in self.points(ed) {
            let on = e.sel.contains(&k);
            let (fill, line) = if on { (ACCENT, Color32::WHITE) } else { (Color32::WHITE, ACCENT) };
            p.circle(self.to_screen(v, q), 4.0, fill, Stroke::new(1.0, line));
        }
    }

    fn paint_gradient(&self, p: &egui::Painter, ed: &Editor) {
        let Some((g, [a, b])) = self.gradient_ends(ed) else { return };
        p.line_segment([a, b], Stroke::new(3.0, Color32::from_black_alpha(60)));
        p.line_segment([a, b], Stroke::new(1.5, Color32::WHITE));
        for (at, c) in [(a, g.color_at(0.0)), (b, g.color_at(1.0))] {
            p.circle(at, 7.0, super::theme::color32(c.alpha(1.0)), Stroke::new(2.0, Color32::WHITE));
            p.circle_stroke(at, 8.0, Stroke::new(1.0, Color32::from_black_alpha(60)));
        }
    }

    fn paint_loupe(&self, ui: &Ui, sh: &Shared) {
        let Some(at) = ui.input(|i| i.pointer.latest_pos()).filter(|p| self.rect.contains(*p)) else { return };
        if let Some(c) = self.color_at(sh, at) {
            let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("loupe")));
            let r = URect::from_min_size(at + vec2(14.0, 14.0), vec2(84.0, 26.0));
            p.rect(r, 6.0, theme(ui).panel, Stroke::new(1.0, theme(ui).border), StrokeKind::Outside);
            p.rect_filled(URect::from_min_size(r.min + vec2(5.0, 5.0), vec2(16.0, 16.0)), 3.0, super::theme::color32(c));
            p.text(r.left_center() + vec2(27.0, 0.0), Align2::LEFT_CENTER, c.to_hex(), body(11.0), theme(ui).text);
        }
        ui.ctx().request_repaint();
    }

    fn pixel_grid(&self, p: &egui::Painter, v: View) {
        let r = self.visible(v);
        let line = Stroke::new(1.0 / self.ppp, Color32::from_rgba_unmultiplied(128, 128, 128, 70));
        for x in r.x0.ceil() as i64..=r.x1 as i64 {
            p.vline(self.to_screen(v, Point::new(x as f64, 0.0)).x, self.rect.y_range(), line);
        }
        for y in r.y0.ceil() as i64..=r.y1 as i64 {
            p.hline(self.rect.x_range(), self.to_screen(v, Point::new(0.0, y as f64)).y, line);
        }
    }

    fn layout_grids(&self, p: &egui::Painter, ed: &Editor, v: View, id: Id) {
        let n = ed.doc.node(id);
        if !n.visible || !n.is_container() {
            return;
        }
        let t = ed.doc.world(id);
        for g in n.grids.iter().filter(|g| g.visible) {
            let color = super::theme::color32(g.color);
            let fill = |r: Rect| {
                let q = [(r.x0, r.y0), (r.x1, r.y0), (r.x1, r.y1), (r.x0, r.y1)].map(|(x, y)| self.to_screen(v, t * Point::new(x, y)));
                p.add(Shape::convex_polygon(q.to_vec(), color, Stroke::NONE));
            };
            match g.kind {
                GridKind::Grid => {
                    let step = g.size.max(1.0);
                    if step * v.zoom < 3.0 {
                        continue;
                    }
                    let line = Stroke::new(1.0, color);
                    let seg = |a: Point, b: Point| p.line_segment([self.to_screen(v, t * a), self.to_screen(v, t * b)], line);
                    for i in 1..(n.w / step).ceil().min(2000.0) as i64 {
                        seg(Point::new(i as f64 * step, 0.0), Point::new(i as f64 * step, n.h));
                    }
                    for i in 1..(n.h / step).ceil().min(2000.0) as i64 {
                        seg(Point::new(0.0, i as f64 * step), Point::new(n.w, i as f64 * step));
                    }
                }
                GridKind::Columns | GridKind::Rows => {
                    let cols = g.kind == GridKind::Columns;
                    let long = if cols { n.w } else { n.h };
                    let count = g.count.clamp(1, 200) as f64;
                    let each = (long - 2.0 * g.margin - g.gutter * (count - 1.0)) / count;
                    if each <= 0.0 {
                        continue;
                    }
                    for i in 0..count as i64 {
                        let a = g.margin + i as f64 * (each + g.gutter);
                        fill(if cols { Rect::new(a, 0.0, a + each, n.h) } else { Rect::new(0.0, a, n.w, a + each) });
                    }
                }
            }
        }
        for c in &n.children {
            self.layout_grids(p, ed, v, *c);
        }
    }

    fn rulers(&self, ui: &Ui, ed: &Editor, v: View) {
        let t = theme(ui);
        let p = ui.painter().with_clip_rect(self.rect);
        let (top, left) = (URect::from_min_size(self.rect.min, vec2(self.rect.width(), RULER)), URect::from_min_size(self.rect.min, vec2(RULER, self.rect.height())));
        p.rect_filled(top, 0.0, t.panel);
        p.rect_filled(left, 0.0, t.panel);
        if let Some(b) = ed.bounds() {
            let (a, z) = (self.to_screen(v, b.origin()), self.to_screen(v, Point::new(b.x1, b.y1)));
            p.rect_filled(URect::from_x_y_ranges(a.x..=z.x, top.y_range()), 0.0, t.accent_soft);
            p.rect_filled(URect::from_x_y_ranges(left.x_range(), a.y..=z.y), 0.0, t.accent_soft);
        }
        // A step of 1, 2 or 5 times a power of ten that leaves room for the numbers.
        let raw = 60.0 / v.zoom;
        let ten = 10f64.powf(raw.log10().floor());
        let step = [1.0, 2.0, 5.0, 10.0].map(|k| k * ten).into_iter().find(|s| *s >= raw).unwrap_or(raw).max(1.0);
        let seen = self.visible(v);
        let line = Stroke::new(1.0, t.border);
        let mut x = (seen.x0 / step).floor() * step;
        while x < seen.x1 {
            let q = self.to_screen(v, Point::new(x, 0.0)).x;
            p.vline(q, top.bottom() - 5.0..=top.bottom(), Stroke::new(1.0, t.faint));
            p.text(Pos2::new(q + 3.0, top.center().y), Align2::LEFT_CENTER, format!("{x}"), body(9.0), t.muted);
            x += step;
        }
        let mut y = (seen.y0 / step).floor() * step;
        while y < seen.y1 {
            let q = self.to_screen(v, Point::new(0.0, y)).y;
            p.hline(left.right() - 5.0..=left.right(), q, Stroke::new(1.0, t.faint));
            let g = p.layout_no_wrap(format!("{y}"), body(9.0), t.muted);
            let at = Pos2::new(left.left() + 4.0, q - 3.0);
            p.add(egui::epaint::TextShape::new(at, g, t.muted).with_angle(-std::f32::consts::FRAC_PI_2));
            y += step;
        }
        p.hline(top.x_range(), top.bottom(), line);
        p.vline(left.right(), left.y_range(), line);
        p.rect_filled(URect::from_min_size(self.rect.min, vec2(RULER, RULER)), 0.0, t.panel);
    }
}

/// Used by the text editor: a box of the text layout on the screen.
pub fn text_box(c: &Canvas, v: View, t: Affine, b: Rect) -> Vec<Pos2> {
    [(b.x0, b.y0), (b.x1, b.y0), (b.x1, b.y1), (b.x0, b.y1)].map(|(x, y)| c.to_screen(v, t * (Point::ZERO + Vec2::new(x, y)))).to_vec()
}
