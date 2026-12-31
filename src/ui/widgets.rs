//! The controls of the panels.

use egui::{Align2, Color32, CornerRadius, CursorIcon, Id, Key, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, Role, vec2};
use lucide_icons::Icon;

use super::theme::{body, bold, color32, icons, theme};
use crate::model::{Color, Paint, PaintKind};

pub const ROW: f32 = 24.0;

pub fn icon_text(ui: &Ui, at: Pos2, icon: Icon, size: f32, color: Color32) {
    ui.painter().text(at, Align2::CENTER_CENTER, icon.unicode(), icons(size), color);
}

fn name(r: &Response, kind: Role, label: &str) {
    let (label, on) = (label.to_owned(), r.enabled());
    r.widget_info(move || WidgetInfo::labeled(kind, on, &label));
}

pub fn icon_button(ui: &mut Ui, icon: Icon, tip: &str, active: bool) -> Response {
    icon_button_sized(ui, icon, tip, active, vec2(ROW, ROW), 14.0)
}

pub fn icon_button_sized(ui: &mut Ui, icon: Icon, tip: &str, active: bool, size: Vec2, glyph: f32) -> Response {
    let t = theme(ui);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    name(&r, Role::Button, tip);
    let bg = match (active, r.hovered() && ui.is_enabled()) {
        (true, _) => t.accent_soft,
        (_, true) => t.hover,
        _ => Color32::TRANSPARENT,
    };
    ui.painter().rect_filled(rect, 5.0, bg);
    let color = if !ui.is_enabled() {
        t.faint
    } else if active {
        t.accent
    } else {
        t.text
    };
    icon_text(ui, rect.center(), icon, glyph, color);
    if tip.is_empty() { r } else { r.on_hover_text(tip) }
}

pub fn text_button(ui: &mut Ui, label: &str, primary: bool, width: Option<f32>) -> Response {
    let t = theme(ui);
    let color = if primary { Color32::WHITE } else { t.text };
    let g = ui.painter().layout_no_wrap(label.to_owned(), body(12.0), color);
    let w = width.unwrap_or(g.size().x + 20.0);
    let (rect, r) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
    name(&r, Role::Button, label);
    let bg = match (primary, r.hovered()) {
        (true, h) => t.accent.gamma_multiply(if h { 0.88 } else { 1.0 }),
        (_, true) => t.hover,
        _ => t.field,
    };
    ui.painter().rect_filled(rect, 5.0, bg);
    ui.painter().galley(rect.center() - g.size() / 2.0, g, color);
    r
}

/// The title of a part of the panel. Returns the space on its right side, to put buttons there.
pub fn section(ui: &mut Ui, title: &str, muted: bool, buttons: impl FnOnce(&mut Ui)) {
    let t = theme(ui);
    ui.add_space(8.0);
    let y = ui.cursor().top();
    ui.painter().hline(ui.max_rect().x_range().expand(12.0), y, Stroke::new(1.0, t.border));
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.set_height(ROW);
        ui.label(egui::RichText::new(title).font(bold(12.0)).color(if muted { t.muted } else { t.text }));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            buttons(ui);
        });
    });
}

pub fn small(ui: &mut Ui, text: &str) {
    let t = theme(ui);
    ui.label(egui::RichText::new(text).size(10.5).color(t.muted));
}

pub enum Lead<'a> {
    None,
    Text(&'a str),
    Icon(Icon),
}

pub struct Num<'a> {
    pub label: &'a str,
    pub lead: Lead<'a>,
    /// `None` when the selected objects differ.
    pub value: Option<f64>,
    pub width: f32,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub unit: &'a str,
}

impl<'a> Num<'a> {
    pub fn new(label: &'a str, lead: Lead<'a>, value: Option<f64>, width: f32) -> Self {
        Num { label, lead, value, width, min: f64::MIN, max: f64::MAX, step: 1.0, unit: "" }
    }
    pub fn at_least(mut self, min: f64) -> Self {
        self.min = min;
        self
    }
    pub fn range(mut self, min: f64, max: f64) -> Self {
        (self.min, self.max) = (min, max);
        self
    }
    pub fn unit(mut self, unit: &'a str) -> Self {
        self.unit = unit;
        self
    }

    /// Returns a new value when there is one. Dragging the lead changes the value too.
    pub fn show(self, ui: &mut Ui) -> Option<f64> {
        let t = theme(ui);
        let shown = self.value.map_or("Mixed".to_owned(), |v| format!("{}{}", trim(v), self.unit));
        let (rect, _) = ui.allocate_exact_size(vec2(self.width, ROW), Sense::hover());
        let id = ui.scope_id().with(("num", self.label));
        let mut out = None;
        let mut left = 7.0;
        let lead = Rect::from_min_size(rect.min, vec2(24.0, ROW));
        ui.painter().rect_filled(rect, 5.0, t.field);
        if !matches!(self.lead, Lead::None) {
            left = 24.0;
            let r = ui.interact(lead, id.with("drag"), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal).on_hover_text(self.label);
            match self.lead {
                Lead::Text(s) => {
                    ui.painter().text(lead.center(), Align2::CENTER_CENTER, s, body(11.0), t.muted);
                }
                Lead::Icon(i) => icon_text(ui, lead.center(), i, 13.0, t.muted),
                Lead::None => {}
            }
            let base = id.with("base");
            if r.drag_started() {
                ui.data_mut(|d| d.insert_temp(base, (self.value.unwrap_or(0.0), 0.0f64)));
            }
            if r.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                let (from, moved) = ui.data(|d| d.get_temp::<(f64, f64)>(base)).unwrap_or_default();
                let speed = ui.input(|i| if i.modifiers.shift { 10.0 } else { 1.0 });
                let moved = moved + r.drag_delta().x as f64 * speed;
                ui.data_mut(|d| d.insert_temp(base, (from, moved)));
                let steps = (moved / 2.0).trunc();
                let v = (((from + steps * self.step) / self.step).round() * self.step).clamp(self.min, self.max);
                if Some(v) != self.value && steps != 0.0 {
                    out = Some(v);
                }
            }
        }
        let field = Rect::from_min_max(rect.min + vec2(left, 0.0), rect.max - vec2(4.0, 0.0));
        let typed = edit_line(ui, id, field, &shown, self.label, None, |ui, buf| {
            let step = ui.input_mut(|i| {
                let big = if i.modifiers.shift { 10.0 } else { 1.0 };
                let k = |i: &mut egui::InputState, k| i.count_and_consume_key(egui::Modifiers::SHIFT, k) + i.count_and_consume_key(egui::Modifiers::NONE, k);
                (k(i, Key::ArrowUp) as f64 - k(i, Key::ArrowDown) as f64) * big
            });
            if step != 0.0 {
                let v = (eval(buf, self.value).unwrap_or(0.0) + step * self.step).clamp(self.min, self.max);
                *buf = trim(v);
                return true;
            }
            false
        });
        ring(ui, rect, id);
        if let Some(s) = typed
            && let Some(v) = eval(&s, self.value)
        {
            let v = v.clamp(self.min, self.max);
            if self.value.is_none_or(|o| (o - v).abs() > 1e-4) {
                out = Some(v);
            }
        }
        out
    }
}

/// The blue line around the field in use.
fn ring(ui: &Ui, rect: Rect, id: Id) {
    let t = theme(ui);
    if ui.memory(|m| m.has_focus(id)) {
        ui.painter().rect_stroke(rect, 5.0, Stroke::new(1.0, t.accent), StrokeKind::Inside);
    }
}

/// One line of text that reports what was typed when it loses focus, or when `keys` says so.
fn edit_line(ui: &mut Ui, id: Id, rect: Rect, shown: &str, label: &str, hint: Option<&str>, mut keys: impl FnMut(&mut Ui, &mut String) -> bool) -> Option<String> {
    let slot = id.with("text");
    let t = theme(ui);
    let mut buf = ui.data(|d| d.get_temp::<String>(slot)).unwrap_or_else(|| shown.to_owned());
    let had = ui.memory(|m| m.has_focus(id));
    let mut now = false;
    if had {
        now = keys(ui, &mut buf);
    }
    let cancel = had && ui.input(|i| i.key_pressed(Key::Escape));
    let mut edit = egui::TextEdit::singleline(&mut buf).id(id).frame(egui::Frame::NONE).margin(egui::Margin::ZERO).font(body(12.0)).text_color(t.text).align(egui::Align2::LEFT_CENTER).desired_width(rect.width());
    if let Some(h) = hint {
        edit = edit.hint_text(h);
    }
    // Not `put`: that would move the place of the next control.
    let r = ui.new_child(egui::UiBuilder::new().max_rect(rect)).put(rect, edit);
    name(&r, Role::TextInput, label);
    if r.gained_focus() {
        // A click in a field is most often followed by a new value.
        let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(buf.chars().count()));
        let mut s = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        s.cursor.set_char_range(Some(all));
        egui::TextEdit::store_state(ui.ctx(), id, s);
    }
    if r.has_focus() {
        ui.data_mut(|d| d.insert_temp(slot, buf.clone()));
        return now.then_some(buf);
    }
    ui.data_mut(|d| d.remove::<String>(slot));
    (r.lost_focus() && !cancel && buf != shown).then_some(buf)
}

pub fn text_field(ui: &mut Ui, label: &str, value: &str, width: f32, hint: Option<&str>) -> Option<String> {
    let t = theme(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(width, ROW), Sense::hover());
    let id = ui.scope_id().with(("text", label));
    ui.painter().rect_filled(rect, 5.0, t.field);
    let out = edit_line(ui, id, rect.shrink2(vec2(7.0, 0.0)), value, label, hint, |_, _| false);
    ring(ui, rect, id);
    out
}

/// A field in place of a name, focused from the start. `Some(None)` means it was cancelled.
pub fn rename(ui: &mut Ui, rect: Rect, value: &str) -> Option<Option<String>> {
    let t = theme(ui);
    let id = ui.scope_id().with("rename");
    let slot = id.with("open");
    let fresh = ui.data(|d| d.get_temp::<bool>(slot)).is_none();
    if fresh {
        ui.data_mut(|d| {
            d.insert_temp(slot, true);
            d.insert_temp(id.with("text"), value.to_owned());
        });
        ui.memory_mut(|m| m.request_focus(id));
    }
    ui.painter().rect_filled(rect, 3.0, t.panel);
    ui.painter().rect_stroke(rect, 3.0, Stroke::new(1.0, t.accent), StrokeKind::Inside);
    let out = edit_line(ui, id, rect.shrink2(vec2(4.0, 0.0)), value, "Name", None, |_, _| false);
    if !fresh && !ui.memory(|m| m.has_focus(id)) {
        ui.data_mut(|d| {
            d.remove::<bool>(slot);
            d.remove::<String>(id.with("text"));
        });
        return Some(out.filter(|s| !s.trim().is_empty()));
    }
    None
}

pub fn trim(v: f64) -> String {
    let s = format!("{:.2}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

/// Reads a number or a sum such as `100/3+8`. After an operator in front, as in `*2`, comes the old value.
pub fn eval(s: &str, old: Option<f64>) -> Option<f64> {
    let s: Vec<char> = s.replace(',', ".").chars().filter(|c| !c.is_whitespace() && !"%°px".contains(*c)).collect();
    struct P<'a>(&'a [char], usize);
    impl P<'_> {
        fn peek(&self) -> Option<char> {
            self.0.get(self.1).copied()
        }
        fn sum(&mut self) -> Option<f64> {
            let v = self.product()?;
            self.rest_of_sum(v)
        }
        fn rest_of_sum(&mut self, mut v: f64) -> Option<f64> {
            while let Some(c @ ('+' | '-')) = self.peek() {
                self.1 += 1;
                let r = self.product()?;
                v = if c == '+' { v + r } else { v - r };
            }
            Some(v)
        }
        fn product(&mut self) -> Option<f64> {
            let v = self.atom()?;
            self.rest_of_product(v)
        }
        fn rest_of_product(&mut self, mut v: f64) -> Option<f64> {
            while let Some(c @ ('*' | '/')) = self.peek() {
                self.1 += 1;
                let r = self.atom()?;
                v = if c == '*' { v * r } else { v / r };
            }
            Some(v)
        }
        fn atom(&mut self) -> Option<f64> {
            match self.peek()? {
                '-' => {
                    self.1 += 1;
                    Some(-self.atom()?)
                }
                '(' => {
                    self.1 += 1;
                    let v = self.sum()?;
                    (self.peek() == Some(')')).then(|| self.1 += 1)?;
                    Some(v)
                }
                _ => {
                    let from = self.1;
                    while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
                        self.1 += 1;
                    }
                    self.0[from..self.1].iter().collect::<String>().parse().ok()
                }
            }
        }
    }
    let mut p = P(&s, 0);
    let v = match (p.peek()?, old) {
        ('*' | '/' | '+', Some(o)) => {
            let v = p.rest_of_product(o)?;
            p.rest_of_sum(v)?
        }
        _ => p.sum()?,
    };
    (p.1 == s.len() && v.is_finite()).then_some(v)
}

/// A drop-down list. Returns the index of the chosen option.
pub fn select(ui: &mut Ui, label: &str, icon: Option<Icon>, current: &str, options: &[&str], width: f32) -> Option<usize> {
    let r = select_button(ui, label, icon, current, width);
    let mut out = None;
    egui::Popup::menu(&r).width(width.max(130.0)).show(|ui| {
        egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
            for (i, o) in options.iter().enumerate() {
                if menu_item(ui, o, "", Some(*o == current), true).clicked() {
                    out = Some(i);
                    ui.close();
                }
            }
        });
    });
    out
}

pub fn select_button(ui: &mut Ui, label: &str, icon: Option<Icon>, current: &str, width: f32) -> Response {
    let t = theme(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(width, ROW), Sense::click());
    name(&r, Role::ComboBox, label);
    ui.painter().rect_filled(rect, 5.0, if r.hovered() { t.hover } else { t.field });
    let mut x = rect.left() + 7.0;
    if let Some(i) = icon {
        icon_text(ui, Pos2::new(rect.left() + 12.0, rect.center().y), i, 13.0, t.muted);
        x = rect.left() + 24.0;
    }
    let clip = Rect::from_min_max(Pos2::new(x, rect.top()), rect.max - vec2(16.0, 0.0));
    ui.painter().with_clip_rect(clip.intersect(ui.clip_rect())).text(clip.left_center(), Align2::LEFT_CENTER, current, body(12.0), t.text);
    icon_text(ui, Pos2::new(rect.right() - 10.0, rect.center().y), Icon::ChevronDown, 11.0, t.muted);
    r.on_hover_text(label)
}

/// A row of a menu that opens another menu. Looks like the other rows.
pub fn sub_menu(ui: &mut Ui, label: &str, content: impl FnOnce(&mut Ui)) {
    use egui::containers::menu::{MenuState, SubMenu};
    let t = theme(ui);
    let back = ui.painter().add(egui::Shape::Noop);
    let g = ui.painter().layout_no_wrap(label.to_owned(), body(12.0), t.text);
    let w = (8.0 + g.size().x + 32.0).max(ui.available_width());
    let (rect, r) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click());
    name(&r, Role::Button, label);
    let id = SubMenu::id_from_widget_id(r.id);
    let on = r.hovered() || MenuState::from_ui(ui, |s, _| s.open_item == Some(id));
    if on {
        ui.painter().set(back, egui::Shape::rect_filled(rect, 5.0, t.accent));
    }
    let color = if on { Color32::WHITE } else { t.text };
    ui.painter().text(Pos2::new(rect.left() + 8.0, rect.center().y - g.size().y / 2.0), Align2::LEFT_TOP, label, body(12.0), color);
    icon_text(ui, Pos2::new(rect.right() - 13.0, rect.center().y), Icon::ChevronRight, 12.0, if on { color } else { t.muted });
    SubMenu::new().show(ui, &r, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        // Rows take all the width there is.
        ui.set_max_width(200.0);
        content(ui);
    });
}

pub fn menu_item(ui: &mut Ui, label: &str, keys: &str, checked: Option<bool>, enabled: bool) -> Response {
    let t = theme(ui);
    let g = ui.painter().layout_no_wrap(label.to_owned(), body(12.0), t.text);
    let k = ui.painter().layout_no_wrap(keys.to_owned(), body(11.0), t.muted);
    let pad = if checked.is_some() { 24.0 } else { 8.0 };
    let want = pad + g.size().x + if keys.is_empty() { 8.0 } else { 32.0 + k.size().x };
    let w = want.max(ui.available_width());
    let (rect, r) = ui.allocate_exact_size(vec2(w, 24.0), if enabled { Sense::click() } else { Sense::hover() });
    let (text, on) = (label.to_owned(), enabled);
    r.widget_info(move || WidgetInfo::labeled(Role::Button, on, &text));
    let hot = r.hovered() && enabled;
    if hot {
        ui.painter().rect_filled(rect, 5.0, t.accent);
    }
    let color = |c: Color32| if !enabled { t.faint } else if hot { Color32::WHITE } else { c };
    if checked == Some(true) {
        icon_text(ui, Pos2::new(rect.left() + 12.0, rect.center().y), Icon::Check, 12.0, color(t.text));
    }
    let y = |h: f32| rect.center().y - h / 2.0;
    ui.painter().text(Pos2::new(rect.left() + pad, y(g.size().y)), Align2::LEFT_TOP, label, body(12.0), color(t.text));
    ui.painter().text(Pos2::new(rect.right() - 8.0 - k.size().x, y(k.size().y)), Align2::LEFT_TOP, keys, body(11.0), color(t.muted));
    r
}

/// Buttons of which one is on.
pub fn segments(ui: &mut Ui, current: Option<usize>, items: &[(Icon, &str)], width: f32) -> Option<usize> {
    let t = theme(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(width, ROW), Sense::hover());
    ui.painter().rect_filled(rect, 5.0, t.field);
    let w = width / items.len() as f32;
    let mut out = None;
    for (i, (icon, tip)) in items.iter().enumerate() {
        let r = Rect::from_min_size(rect.min + vec2(w * i as f32, 0.0), vec2(w, ROW));
        let resp = ui.interact(r, ui.scope_id().with(("segment", *tip, rect.min.y as i32, i)), Sense::click());
        name(&resp, Role::Button, tip);
        if current == Some(i) {
            ui.painter().rect(r.shrink(1.0), CornerRadius::same(4), t.panel, Stroke::new(1.0, t.border), StrokeKind::Inside);
        }
        icon_text(ui, r.center(), *icon, 13.0, if current == Some(i) || resp.hovered() { t.text } else { t.muted });
        if resp.on_hover_text(*tip).clicked() {
            out = Some(i);
        }
    }
    out
}

pub fn checkbox(ui: &mut Ui, on: bool, label: &str) -> bool {
    let t = theme(ui);
    let g = ui.painter().layout_no_wrap(label.to_owned(), body(12.0), t.text);
    let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + 22.0, 20.0), Sense::click());
    name(&r, Role::CheckBox, label);
    let b = Rect::from_center_size(Pos2::new(rect.left() + 7.0, rect.center().y), Vec2::splat(14.0));
    if on {
        ui.painter().rect_filled(b, 3.0, t.accent);
        icon_text(ui, b.center(), Icon::Check, 10.0, Color32::WHITE);
    } else {
        ui.painter().rect_stroke(b, 3.0, Stroke::new(1.0, t.faint), StrokeKind::Inside);
    }
    ui.painter().galley(Pos2::new(rect.left() + 21.0, rect.center().y - g.size().y / 2.0), g, t.text);
    r.clicked()
}

pub fn checker(ui: &Ui, rect: Rect, cell: f32) {
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    p.rect_filled(rect, 0.0, Color32::WHITE);
    let (nx, ny) = ((rect.width() / cell).ceil() as i32, (rect.height() / cell).ceil() as i32);
    for y in 0..ny {
        for x in (y % 2..nx).step_by(2) {
            p.rect_filled(Rect::from_min_size(rect.min + vec2(x as f32, y as f32) * cell, Vec2::splat(cell)), 0.0, Color32::from_gray(210));
        }
    }
}

pub fn swatch(ui: &Ui, rect: Rect, c: Color) {
    if c.a < 1.0 {
        checker(ui, rect, 4.0);
    }
    ui.painter().rect_filled(rect, 3.0, color32(c));
    ui.painter().rect_stroke(rect, 3.0, Stroke::new(1.0, Color32::from_black_alpha(35)), StrokeKind::Inside);
}

pub fn paint_swatch(ui: &Ui, rect: Rect, p: &Paint) {
    match &p.kind {
        PaintKind::Solid(c) => swatch(ui, rect, c.alpha(c.a * p.opacity)),
        PaintKind::Gradient(g) => {
            checker(ui, rect, 4.0);
            gradient_strip(ui, rect, g);
            ui.painter().rect_stroke(rect, 3.0, Stroke::new(1.0, Color32::from_black_alpha(35)), StrokeKind::Inside);
        }
        PaintKind::Image { .. } => {
            ui.painter().rect_filled(rect, 3.0, Color32::from_gray(225));
            icon_text(ui, rect.center(), Icon::Image, 11.0, Color32::from_gray(90));
        }
    }
}

pub fn gradient_strip(ui: &Ui, rect: Rect, g: &crate::model::Gradient) {
    let mut m = egui::Mesh::default();
    let n = 24;
    for i in 0..=n {
        let k = i as f32 / n as f32;
        let c = color32(g.color_at(k));
        let x = rect.left() + rect.width() * k;
        m.colored_vertex(Pos2::new(x, rect.top()), c);
        m.colored_vertex(Pos2::new(x, rect.bottom()), c);
        if i > 0 {
            let b = i as u32 * 2;
            m.add_triangle(b - 2, b - 1, b);
            m.add_triangle(b - 1, b, b + 1);
        }
    }
    ui.painter().add(m);
}

#[cfg(test)]
mod tests {
    use super::{eval, trim};

    #[test]
    fn sums() {
        assert_eq!(eval("100/4 + 2*3", None), Some(31.0));
        assert_eq!(eval("-(2+3)", None), Some(-5.0));
        assert_eq!(eval("*2", Some(8.0)), Some(16.0));
        assert_eq!(eval("+10", Some(8.0)), Some(18.0));
        assert_eq!(eval("-10", Some(8.0)), Some(-10.0));
        assert_eq!(eval("12,5 px", None), Some(12.5));
        assert_eq!(eval("50%", None), Some(50.0));
        assert_eq!((eval("a", None), eval("1/0", None), eval("", None)), (None, None, None));
        assert_eq!((trim(10.0), trim(0.333), trim(-0.001)), ("10".into(), "0.33".into(), "0".into()));
    }
}
