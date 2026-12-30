//! The window where colors, gradients and pictures of fills are chosen.

use egui::{Color32, Mesh, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, vec2};
use kurbo::Point;
use lucide_icons::Icon;

use super::app::{Shared, Tab};
use super::canvas::Tool;
use super::theme::{color32, theme};
use super::widgets::*;
use crate::editor::Editor;
use crate::model::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Target {
    Fill(usize),
    Stroke(usize),
    Effect(usize),
    Grid(usize),
    /// The letters selected in the text.
    Text,
    Page,
}

pub struct Picker {
    pub target: Target,
    y: f32,
    sel: Vec<Id>,
    /// Hue, saturation and value are kept, because grey has no hue.
    hsv: [f32; 3],
    last: Option<Color>,
    stop: usize,
    new: bool,
}

impl Picker {
    pub fn new(target: Target, y: f32, ed: &Editor) -> Self {
        Picker { target, y, sel: ed.sel.clone(), hsv: [0.0; 3], last: None, stop: 0, new: true }
    }
}

pub fn to_hsv(c: Color) -> [f32; 3] {
    let (max, min) = (c.r.max(c.g).max(c.b), c.r.min(c.g).min(c.b));
    let d = max - min;
    let h = if d <= 0.0 {
        0.0
    } else if max == c.r {
        ((c.g - c.b) / d).rem_euclid(6.0)
    } else if max == c.g {
        (c.b - c.r) / d + 2.0
    } else {
        (c.r - c.g) / d + 4.0
    };
    [h / 6.0, if max > 0.0 { d / max } else { 0.0 }, max]
}

pub fn from_hsv([h, s, v]: [f32; 3]) -> Color {
    let f = |n: f32| {
        let k = (n + h * 6.0).rem_euclid(6.0);
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    Color::rgb(f(5.0), f(3.0), f(1.0))
}

pub fn paint_of(ed: &Editor, target: Target) -> Option<Paint> {
    let id = if target == Target::Page { ed.page } else { *ed.sel.first()? };
    let n = ed.doc.get(id)?;
    match target {
        Target::Fill(i) => n.fills.get(i).cloned(),
        Target::Stroke(i) => n.strokes.get(i).cloned(),
        Target::Effect(i) => n.effects.get(i).map(|e| Paint::solid(e.color)),
        Target::Grid(i) => n.grids.get(i).map(|e| Paint::solid(e.color)),
        Target::Page => Some(Paint::solid(crate::io::background(&ed.doc, ed.page))),
        Target::Text => None,
    }
}

fn change(tab: &mut Tab, sh: &mut Shared, target: Target, f: &mut dyn FnMut(&mut Paint)) {
    let ed = &mut tab.ed;
    if target == Target::Page {
        let mut p = Paint::solid(crate::io::background(&ed.doc, ed.page));
        f(&mut p);
        ed.doc.node_mut(ed.page).fills = vec![p];
        return;
    }
    if target == Target::Text {
        let c = super::right::text_color(ed, &tab.canvas);
        let mut p = Paint::solid(c);
        f(&mut p);
        super::right::restyle(ed, &mut tab.canvas, sh, &mut |s| s.color = Some(p.color()));
        return;
    }
    ed.each(|n| match target {
        Target::Fill(i) => n.fills.get_mut(i).into_iter().for_each(&mut *f),
        Target::Stroke(i) => n.strokes.get_mut(i).into_iter().for_each(&mut *f),
        Target::Effect(i) => {
            if let Some(e) = n.effects.get_mut(i) {
                let mut p = Paint::solid(e.color);
                f(&mut p);
                e.color = p.color();
            }
        }
        Target::Grid(i) => {
            if let Some(e) = n.grids.get_mut(i) {
                let mut p = Paint::solid(e.color);
                f(&mut p);
                e.color = p.color();
            }
        }
        _ => {}
    });
}

pub fn show(ui: &mut Ui, tab: &mut Tab, sh: &mut Shared) {
    let Some(mut p) = tab.picker.take() else {
        tab.canvas.gradient = None;
        return;
    };
    let paint = if p.target == Target::Text { Some(Paint::solid(super::right::text_color(&tab.ed, &tab.canvas))) } else { paint_of(&tab.ed, p.target) };
    let picked = tab.canvas.picked.take();
    let Some(paint) = paint.filter(|_| p.sel == tab.ed.sel) else {
        tab.canvas.gradient = None;
        return;
    };
    let is_gradient = matches!(paint.kind, PaintKind::Gradient(_));
    let mut open = true;
    let x = tab.canvas.rect.right() - 8.0;
    let y = p.y.min(ui.ctx().content_rect().bottom() - 470.0).max(48.0);
    let area = egui::Area::new(ui.scope_id().with("picker")).order(egui::Order::Foreground).pivot(egui::Align2::RIGHT_TOP).fixed_pos(Pos2::new(x, y)).show(ui.ctx(), |ui| {
        egui::Frame::popup(ui.style()).inner_margin(12.0).show(ui, |ui| {
            ui.set_width(216.0);
            content(ui, &mut p, &paint, tab, sh, &mut open);
        });
    });
    if let Some(c) = picked {
        set_color(&mut p, &paint, tab, sh, Color { a: 1.0, ..c });
    }
    let outside = ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|q| !area.response.rect.contains(q)));
    let menu = egui::Popup::is_any_open(ui.ctx());
    // The canvas is in use for the ends of a gradient and for the dropper.
    let canvas = picked.is_some() || tab.canvas.tool == Tool::Pick || (is_gradient && ui.input(|i| i.pointer.interact_pos()).is_some_and(|q| tab.canvas.rect.contains(q)));
    if (outside && !p.new && !menu && !canvas) || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        open = false;
    }
    p.new = false;
    tab.canvas.gradient = match p.target {
        Target::Fill(i) if is_gradient && open => Some((false, i)),
        Target::Stroke(i) if is_gradient && open => Some((true, i)),
        _ => None,
    };
    if open {
        tab.picker = Some(p);
    } else if tab.canvas.tool == Tool::Pick {
        tab.canvas.tool = Tool::Move;
    }
}

fn current(p: &Picker, paint: &Paint) -> Color {
    match &paint.kind {
        PaintKind::Gradient(g) => g.stops.get(p.stop).or(g.stops.last()).map_or(Color::BLACK, |s| s.color),
        _ => paint.color(),
    }
}

fn set_color(p: &mut Picker, paint: &Paint, tab: &mut Tab, sh: &mut Shared, c: Color) {
    let stop = p.stop;
    if current(p, paint) == c {
        return;
    }
    change(tab, sh, p.target, &mut |q| match &mut q.kind {
        PaintKind::Solid(s) => *s = c,
        PaintKind::Gradient(g) => {
            if let Some(s) = g.stops.get_mut(stop) {
                s.color = c;
            }
        }
        _ => {}
    });
}

fn content(ui: &mut Ui, p: &mut Picker, paint: &Paint, tab: &mut Tab, sh: &mut Shared, open: &mut bool) {
    let t = theme(ui);
    let is_paint = matches!(p.target, Target::Fill(_) | Target::Stroke(_));
    ui.horizontal(|ui| {
        if is_paint {
            let kinds = [(Icon::Square, "Solid"), (Icon::Blend, "Linear gradient"), (Icon::CircleDot, "Radial gradient"), (Icon::Rainbow, "Angular gradient"), (Icon::Image, "Image")];
            let now = match &paint.kind {
                PaintKind::Solid(_) => 0,
                PaintKind::Gradient(g) => 1 + g.ty as usize,
                PaintKind::Image { .. } => 4,
            };
            if let Some(k) = segments(ui, Some(now), &kinds, 184.0).filter(|k| *k != now) {
                set_kind(k, p, paint, tab, sh);
            }
        } else {
            ui.add_sized([184.0, ROW], egui::Label::new(egui::RichText::new("Color").font(super::theme::bold(12.0))).halign(egui::Align::LEFT));
        }
        if icon_button(ui, Icon::X, "Close", false).clicked() {
            *open = false;
        }
    });
    if let PaintKind::Image { image, mode, scale } = &paint.kind {
        return picture(ui, p, image, *mode, *scale, tab, sh);
    }
    if let PaintKind::Gradient(g) = &paint.kind {
        gradient(ui, p, g, tab, sh);
    }

    let c = current(p, paint);
    if p.last != Some(c) {
        let [h, s, v] = to_hsv(c);
        p.hsv = [if s > 0.0 && v > 0.0 { h } else { p.hsv[0] }, if v > 0.0 { s } else { p.hsv[1] }, v];
        p.last = Some(c);
    }
    let mut hsv = p.hsv;
    let mut a = c.a;
    let mut changed = false;

    let (rect, r) = ui.allocate_exact_size(vec2(216.0, 170.0), Sense::click_and_drag());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, "Saturation and brightness"));
    let n = 16;
    let mut m = Mesh::default();
    for j in 0..=n {
        for i in 0..=n {
            let (s, v) = (i as f32 / n as f32, 1.0 - j as f32 / n as f32);
            m.colored_vertex(rect.min + rect.size() * vec2(s, 1.0 - v), color32(from_hsv([hsv[0], s, v])));
            if i > 0 && j > 0 {
                let k = (j * (n + 1) + i) as u32;
                let up = k - n as u32 - 1;
                m.add_triangle(k, k - 1, up);
                m.add_triangle(k - 1, up, up - 1);
            }
        }
    }
    ui.painter().add(m);
    if let Some(at) = r.interact_pointer_pos().filter(|_| r.is_pointer_button_down_on() || r.clicked()) {
        let k = ((at - rect.min) / rect.size()).clamp(egui::Vec2::ZERO, egui::Vec2::splat(1.0));
        (hsv[1], hsv[2]) = (k.x, 1.0 - k.y);
        changed = true;
    }
    knob(ui, rect.min + rect.size() * vec2(hsv[1], 1.0 - hsv[2]), from_hsv(hsv));

    ui.horizontal(|ui| {
        let drop = icon_button_sized(ui, Icon::Pipette, "Pick a color from the canvas", tab.canvas.tool == Tool::Pick, vec2(28.0, 34.0), 15.0);
        if drop.clicked() {
            tab.canvas.tool = if tab.canvas.tool == Tool::Pick { Tool::Move } else { Tool::Pick };
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            if let Some(h) = slider(ui, "Hue", hsv[0], from_hsv([hsv[0], 1.0, 1.0]), &|k| from_hsv([k, 1.0, 1.0])) {
                hsv[0] = h;
                changed = true;
            }
            let base = from_hsv(hsv);
            if let Some(v) = slider(ui, "Opacity of the color", a, base.alpha(a), &|k| base.alpha(k)) {
                a = v;
                changed = true;
            }
        });
    });
    let mut new = from_hsv(hsv).alpha(a);
    ui.horizontal(|ui| {
        if let Some(s) = text_field(ui, "Hex", &c.to_hex(), 150.0, None)
            && let Some(v) = Color::parse(&s)
        {
            new = if s.trim().trim_start_matches('#').len() == 8 { v } else { v.alpha(a) };
            changed = true;
            hsv = to_hsv(new);
        }
        if let Some(v) = Num::new("Alpha", Lead::None, Some((a as f64 * 100.0).round()), 60.0).range(0.0, 100.0).unit("%").show(ui) {
            new.a = v as f32 / 100.0;
            changed = true;
        }
    });
    if changed {
        p.hsv = hsv;
        // As the document will have it, so that the hue is not worked out again.
        p.last = Some(new);
        set_color(p, paint, tab, sh, new);
    }

    let all = ui.data_mut(|d| {
        let id = egui::Id::unique("page colors");
        let old = d.get_temp::<(u64, Vec<Color>)>(id);
        // Not while dragging: the colors under the pointer would change.
        match old {
            Some((rev, list)) if rev == tab.ed.doc.rev || changed => list,
            _ => {
                let list = tab.ed.doc.colors(tab.ed.page);
                d.insert_temp(id, (tab.ed.doc.rev, list.clone()));
                list
            }
        }
    });
    if !all.is_empty() {
        ui.add_space(2.0);
        small(ui, "On this page");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for (i, c) in all.iter().take(27).enumerate() {
                let (rect, r) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Color {i} {}", c.to_hex())));
                swatch(ui, rect, *c);
                if r.hovered() {
                    ui.painter().rect_stroke(rect.expand(1.0), 4.0, Stroke::new(1.5, t.accent), StrokeKind::Outside);
                }
                if r.on_hover_text(c.to_hex()).clicked() {
                    set_color(p, paint, tab, sh, *c);
                }
            }
        });
    }
}

fn knob(ui: &Ui, at: Pos2, c: Color) {
    ui.painter().circle(at, 7.0, color32(c.alpha(1.0)), Stroke::new(2.5, Color32::WHITE));
    ui.painter().circle_stroke(at, 8.5, Stroke::new(1.0, Color32::from_black_alpha(70)));
}

fn slider(ui: &mut Ui, label: &str, value: f32, at: Color, f: &dyn Fn(f32) -> Color) -> Option<f32> {
    let (rect, r) = ui.allocate_exact_size(vec2(182.0, 14.0), Sense::click_and_drag());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, label));
    let bar = rect.shrink2(vec2(7.0, 1.0));
    checker(ui, bar, 4.0);
    let mut m = Mesh::default();
    for i in 0..=36u32 {
        let k = i as f32 / 36.0;
        let x = bar.left() + bar.width() * k;
        m.colored_vertex(Pos2::new(x, bar.top()), color32(f(k)));
        m.colored_vertex(Pos2::new(x, bar.bottom()), color32(f(k)));
        if i > 0 {
            m.add_triangle(i * 2 - 2, i * 2 - 1, i * 2);
            m.add_triangle(i * 2 - 1, i * 2, i * 2 + 1);
        }
    }
    ui.painter().add(m);
    knob(ui, Pos2::new(bar.left() + bar.width() * value, bar.center().y), at);
    r.interact_pointer_pos().filter(|_| r.is_pointer_button_down_on() || r.clicked()).map(|p| ((p.x - bar.left()) / bar.width()).clamp(0.0, 1.0))
}

fn set_kind(k: usize, p: &mut Picker, paint: &Paint, tab: &mut Tab, sh: &mut Shared) {
    p.stop = 0;
    let c = paint.color();
    let old = match &paint.kind {
        PaintKind::Gradient(g) => Some(g.clone()),
        _ => None,
    };
    let kind = match k {
        0 => PaintKind::Solid(c),
        1..=3 => {
            let ty = [GradientType::Linear, GradientType::Radial, GradientType::Angular][k - 1];
            let (from, to) = if k == 1 { (Point::new(0.5, 0.0), Point::new(0.5, 1.0)) } else { (Point::new(0.5, 0.5), Point::new(1.0, 0.5)) };
            let stops = old.map_or_else(|| vec![Stop { at: 0.0, color: c }, Stop { at: 1.0, color: c.alpha(0.0) }], |g| g.stops);
            PaintKind::Gradient(Gradient { ty, from, to, stops })
        }
        _ => {
            let Some(image) = choose(tab, sh) else { return };
            PaintKind::Image { image, mode: ImageMode::Fill, scale: 1.0 }
        }
    };
    change(tab, sh, p.target, &mut |q| q.kind = kind.clone());
}

/// Asks for a picture file and puts it into the document.
fn choose(tab: &mut Tab, sh: &mut Shared) -> Option<String> {
    let path = rfd::FileDialog::new().add_filter("Pictures", &["png", "jpg", "jpeg", "gif", "webp", "bmp"]).pick_file()?;
    match std::fs::read(&path) {
        Ok(b) if crate::render::decode(&b).is_some() => Some(tab.ed.doc.add_image(b)),
        _ => {
            sh.fail("Sigma cannot read this picture");
            None
        }
    }
}

fn picture(ui: &mut Ui, p: &mut Picker, image: &str, mode: ImageMode, scale: f64, tab: &mut Tab, sh: &mut Shared) {
    let (rect, _) = ui.allocate_exact_size(vec2(216.0, 150.0), Sense::hover());
    checker(ui, rect, 8.0);
    let slot = egui::Id::unique("picker image");
    let old = ui.data(|d| d.get_temp::<(String, egui::TextureHandle)>(slot)).filter(|o| o.0 == image);
    let tex = old.map(|o| o.1).or_else(|| {
        let img = crate::render::decode(tab.ed.doc.images.get(image)?)?.thumbnail(432, 300).to_rgba8();
        let img = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], &img);
        let h = ui.ctx().load_texture("picker", img, egui::TextureOptions::LINEAR);
        ui.data_mut(|d| d.insert_temp(slot, (image.to_owned(), h.clone())));
        Some(h)
    });
    if let Some(h) = tex {
        let s = h.resolution_vec2();
        let k = (rect.width() / s.x).min(rect.height() / s.y);
        ui.painter().image(h.id(), Rect::from_center_size(rect.center(), s * k), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
    }
    ui.horizontal(|ui| {
        let names = ["Fill", "Fit", "Stretch", "Tile"];
        let modes = [ImageMode::Fill, ImageMode::Fit, ImageMode::Stretch, ImageMode::Tile];
        if let Some(i) = select(ui, "How the picture fits", None, names[mode as usize], &names, 105.0) {
            change(tab, sh, p.target, &mut |q| {
                if let PaintKind::Image { mode, .. } = &mut q.kind {
                    *mode = modes[i];
                }
            });
        }
        if mode == ImageMode::Tile
            && let Some(v) = Num::new("Tile size", Lead::None, Some(scale * 100.0), 105.0).range(1.0, 10000.0).unit("%").show(ui)
        {
            change(tab, sh, p.target, &mut |q| {
                if let PaintKind::Image { scale, .. } = &mut q.kind {
                    *scale = v / 100.0;
                }
            });
        }
    });
    if text_button(ui, "Choose image…", false, Some(216.0)).clicked()
        && let Some(key) = choose(tab, sh)
    {
        change(tab, sh, p.target, &mut |q| {
            if let PaintKind::Image { image, .. } = &mut q.kind {
                *image = key.clone();
            }
        });
    }
}

fn gradient(ui: &mut Ui, p: &mut Picker, g: &Gradient, tab: &mut Tab, sh: &mut Shared) {
    let t = theme(ui);
    let mut new = g.clone();
    p.stop = p.stop.min(g.stops.len().saturating_sub(1));
    let (rect, r) = ui.allocate_exact_size(vec2(216.0, 40.0), Sense::click_and_drag());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, "Gradient stops"));
    let bar = Rect::from_min_max(rect.min + vec2(8.0, 22.0), rect.max - vec2(8.0, 2.0));
    checker(ui, bar, 4.0);
    gradient_strip(ui, bar, g);
    let x = |at: f32| bar.left() + bar.width() * at;
    let press = ui.input(|i| i.pointer.primary_pressed()) && r.contains_pointer();
    if let Some(at) = r.interact_pointer_pos().or(ui.input(|i| i.pointer.interact_pos()).filter(|_| press)) {
        let k = ((at.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
        if press {
            match (0..g.stops.len()).filter(|i| (x(g.stops[*i].at) - at.x).abs() < 9.0).min_by(|a, b| (x(g.stops[*a].at) - at.x).abs().total_cmp(&(x(g.stops[*b].at) - at.x).abs())) {
                Some(i) => p.stop = i,
                None => {
                    let i = g.stops.iter().position(|s| s.at > k).unwrap_or(g.stops.len());
                    new.stops.insert(i, Stop { at: k, color: g.color_at(k) });
                    p.stop = i;
                }
            }
        } else if r.dragged() {
            let mut s = new.stops.remove(p.stop);
            s.at = k;
            let i = new.stops.iter().position(|s| s.at > k).unwrap_or(new.stops.len());
            new.stops.insert(i, s);
            p.stop = i;
        }
    }
    for (i, s) in new.stops.iter().enumerate() {
        let b = Rect::from_center_size(Pos2::new(x(s.at), rect.top() + 11.0), vec2(16.0, 16.0));
        ui.painter().rect_filled(b.expand(2.0), 4.0, if i == p.stop { t.accent } else { Color32::WHITE });
        ui.painter().rect_stroke(b.expand(2.0), 4.0, Stroke::new(1.0, Color32::from_black_alpha(60)), StrokeKind::Outside);
        swatch(ui, b, s.color);
    }
    ui.horizontal(|ui| {
        let at = new.stops.get(p.stop).map(|s| (s.at as f64 * 100.0).round());
        if let Some(v) = Num::new("Stop position", Lead::None, at, 78.0).range(0.0, 100.0).unit("%").show(ui) {
            let mut s = new.stops.remove(p.stop);
            s.at = v as f32 / 100.0;
            let i = new.stops.iter().position(|q| q.at > s.at).unwrap_or(new.stops.len());
            new.stops.insert(i, s);
            p.stop = i;
        }
        if icon_button(ui, Icon::ArrowLeftRight, "Reverse", false).clicked() {
            new.stops.reverse();
            new.stops.iter_mut().for_each(|s| s.at = 1.0 - s.at);
            p.stop = new.stops.len() - 1 - p.stop;
        }
        if icon_button(ui, Icon::RotateCw, "Rotate by 90°", false).clicked() {
            // A radial gradient turns around its center, a linear one around its middle.
            let c = if g.ty == GradientType::Linear { g.from.midpoint(g.to) } else { g.from };
            let turn = |q: Point| Point::new(c.x - (q.y - c.y), c.y + (q.x - c.x));
            (new.from, new.to) = (turn(g.from), turn(g.to));
        }
        ui.add_enabled_ui(g.stops.len() > 2, |ui| {
            if icon_button(ui, Icon::Minus, "Remove the stop", false).clicked() {
                new.stops.remove(p.stop);
                p.stop = p.stop.saturating_sub(1);
            }
        });
    });
    if new != *g {
        change(tab, sh, p.target, &mut |q| {
            if let PaintKind::Gradient(g) = &mut q.kind {
                g.clone_from(&new);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsv_there_and_back() {
        for v in [0xff0000, 0x00ff00, 0x0000ff, 0x123456, 0xfedcba, 0x808080, 0, 0xffffff, 0xff00ff] {
            assert_eq!(from_hsv(to_hsv(Color::hex(v))).to_hex(), Color::hex(v).to_hex());
        }
    }
}
