//! The left panel: pages, layers and components.

use std::collections::{HashMap, HashSet};

use egui::{Align2, Color32, Id as Eid, Pos2, Rect, Sense, Stroke, Ui, vec2};
use kurbo::Point;
use lucide_icons::Icon;

use super::app::{Shared, Tab};
use super::commands::Cmd;
use super::theme::{body, bold, theme};
use super::widgets::*;
use crate::editor::Editor;
use crate::model::*;

const LAYER: f32 = 28.0;

#[derive(Default)]
pub struct Left {
    /// The layer or page whose name is being typed.
    pub rename: Option<Id>,
    /// A new name for the file, taken by the window once nothing is being written.
    pub file_name: Option<String>,
    assets: bool,
    open: HashSet<Id>,
    /// The selection the list has scrolled to.
    seen: Vec<Id>,
    /// Where a range started with shift begins.
    anchor: Option<Id>,
    offset: f32,
    scroll: Option<f32>,
    height: f32,
    query: String,
    thumbs: HashMap<Id, (u64, egui::TextureHandle)>,
}

#[derive(Clone, Copy)]
struct Row {
    id: Id,
    depth: usize,
}

enum Drop {
    Into(Id),
    /// The parent and the index in it.
    At(Id, usize),
}

pub fn show(ui: &mut Ui, tab: &mut Tab, sh: &mut Shared, cmds: &mut Vec<Cmd>) {
    let t = theme(ui);
    let mut left = std::mem::take(&mut tab.left);
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let r = icon_button_sized(ui, Icon::Menu, "Main menu", false, vec2(28.0, 28.0), 16.0);
        egui::Popup::menu(&r).width(150.0).show(|ui| super::menus::main_menu(ui, &sh.settings, cmds));
        let w = ui.available_width() - 34.0;
        let name = tab.name();
        let id = ui.scope_id().with("file name");
        let (rect, r) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
        if ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
            if let Some(done) = ui.push_id("file", |ui| rename(ui, rect.shrink2(vec2(0.0, 2.0)), &name)).inner {
                ui.data_mut(|d| d.remove::<bool>(id));
                left.file_name = done;
            }
        } else {
            label(ui, rect.shrink2(vec2(4.0, 0.0)), &name, bold(13.0), t.text);
            if r.on_hover_text("Double-click to rename the file").double_clicked() {
                ui.data_mut(|d| d.insert_temp(id, true));
            }
        }
        if icon_button_sized(ui, Icon::PanelLeft, "Hide the panels", false, vec2(28.0, 28.0), 15.0).clicked() {
            cmds.push(Cmd::HidePanels);
        }
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        for (assets, name) in [(false, "Layers"), (true, "Assets")] {
            let on = left.assets == assets;
            let g = ui.painter().layout_no_wrap(name.into(), if on { bold(12.0) } else { body(12.0) }, if on { t.text } else { t.muted });
            let (rect, r) = ui.allocate_exact_size(g.size() + vec2(16.0, 10.0), Sense::click());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
            if on || r.hovered() {
                ui.painter().rect_filled(rect, 5.0, t.field);
            }
            ui.painter().galley(rect.min + vec2(8.0, 5.0), g, t.text);
            if r.clicked() {
                left.assets = assets;
            }
        }
    });
    if left.assets {
        assets(ui, &mut left, tab, sh);
    } else {
        pages(ui, &mut left, &mut tab.ed);
        section(ui, "Layers", false, |_| {});
        layers(ui, &mut left, tab, cmds);
    }
    tab.left = left;
}

fn label(ui: &Ui, rect: Rect, text: &str, font: egui::FontId, color: Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.replace('\n', " "), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width().max(0.0));
    let g = ui.painter().layout_job(job);
    ui.painter().galley(Pos2::new(rect.left(), rect.center().y - g.size().y / 2.0), g, color);
}

fn pages(ui: &mut Ui, left: &mut Left, ed: &mut Editor) {
    let mut add = false;
    section(ui, "Pages", false, |ui| add = icon_button(ui, Icon::Plus, "Add page", false).clicked());
    if add {
        let name = format!("Page {}", ed.doc.pages.len() + 1);
        let id = ed.doc.add_page(&name);
        ed.set_page(id);
        left.rename = Some(id);
    }
    let t = theme(ui);
    egui::ScrollArea::vertical().id_salt("pages").max_height(154.0).auto_shrink([false, true]).show(ui, |ui| {
        let (mut go, mut copy, mut delete, mut shift) = (None, None, None, None);
        for (i, id) in ed.doc.pages.clone().into_iter().enumerate() {
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
            let name = ed.doc.node(id).name.clone();
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Page {name}")));
            if ed.page == id || r.hovered() {
                ui.painter().rect_filled(rect.expand2(vec2(6.0, 0.0)), 5.0, if ed.page == id { t.field } else { t.hover });
            }
            if left.rename == Some(id) {
                if let Some(done) = ui.push_id(id, |ui| rename(ui, rect.shrink2(vec2(0.0, 2.0)), &name)).inner {
                    left.rename = None;
                    if let Some(s) = done {
                        ed.doc.node_mut(id).name = s;
                    }
                }
                continue;
            }
            label(ui, rect.shrink2(vec2(2.0, 0.0)), &name, body(12.0), t.text);
            if r.double_clicked() {
                left.rename = Some(id);
            } else if r.clicked() {
                go = Some(id);
            }
            egui::Popup::context_menu(&r).width(150.0).show(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if menu_item(ui, "Rename", "", None, true).clicked() {
                    left.rename = Some(id);
                    ui.close();
                }
                if menu_item(ui, "Duplicate", "", None, true).clicked() {
                    copy = Some(id);
                    ui.close();
                }
                if menu_item(ui, "Move up", "", None, i > 0).clicked() && i > 0 {
                    shift = Some((i, i - 1));
                    ui.close();
                }
                let last = ed.doc.pages.len() - 1;
                if menu_item(ui, "Move down", "", None, i < last).clicked() && i < last {
                    shift = Some((i, i + 1));
                    ui.close();
                }
                if menu_item(ui, "Delete", "", None, last > 0).clicked() && last > 0 {
                    delete = Some(id);
                    ui.close();
                }
            });
        }
        if let Some(p) = go {
            ed.set_page(p);
        }
        if let Some(p) = copy {
            ed.duplicate_page(p);
        }
        if let Some(p) = delete {
            ed.delete_page(p);
        }
        if let Some((a, b)) = shift {
            ed.doc.pages.swap(a, b);
            ed.doc.touch();
        }
    });
}

fn rows(doc: &Doc, parent: Id, depth: usize, open: &HashSet<Id>, out: &mut Vec<Row>) {
    for id in doc.children(parent).iter().rev() {
        out.push(Row { id: *id, depth });
        if open.contains(id) {
            rows(doc, *id, depth + 1, open, out);
        }
    }
}

pub fn layer_icon(n: &Node) -> Icon {
    match (&n.role, &n.kind) {
        (Role::Component, _) => Icon::Component,
        (Role::Instance(_), _) => Icon::Diamond,
        (_, Kind::Frame) => match &n.layout {
            None => Icon::Frame,
            Some(l) if l.dir == Dir::Horizontal => Icon::StretchVertical,
            Some(_) => Icon::StretchHorizontal,
        },
        (_, Kind::Group) => Icon::Group,
        (_, Kind::Boolean(op)) => match op {
            BoolOp::Union => Icon::SquaresUnite,
            BoolOp::Subtract => Icon::SquaresSubtract,
            BoolOp::Intersect => Icon::SquaresIntersect,
            BoolOp::Exclude => Icon::SquaresExclude,
        },
        (_, Kind::Rect) if n.fills.iter().any(|f| matches!(f.kind, PaintKind::Image { .. })) => Icon::Image,
        (_, Kind::Rect) => Icon::Square,
        (_, Kind::Ellipse { .. }) => Icon::Circle,
        (_, Kind::Polygon { .. }) => Icon::Triangle,
        (_, Kind::Star { .. }) => Icon::Star,
        (_, Kind::Text(_)) => Icon::Type,
        (_, Kind::Vector { .. }) if n.is_line() => Icon::Slash,
        _ => Icon::Spline,
    }
}

fn layers(ui: &mut Ui, left: &mut Left, tab: &mut Tab, cmds: &mut Vec<Cmd>) {
    let t = theme(ui);
    let ed = &mut tab.ed;
    let news = left.seen != ed.sel;
    if news {
        for s in &ed.sel {
            left.open.extend(ed.doc.ancestors(*s));
        }
        left.seen.clone_from(&ed.sel);
    }
    let mut list = vec![];
    rows(&ed.doc, ed.page, 0, &left.open, &mut list);
    let mut area = egui::ScrollArea::vertical().id_salt(("layers", ed.page)).auto_shrink([false, false]);
    if let Some(y) = left.scroll.take() {
        area = area.vertical_scroll_offset(y);
    }
    // Shows a layer that was selected on the canvas.
    if news
        && let Some(i) = list.iter().position(|r| ed.is_selected(r.id))
    {
        let y = i as f32 * LAYER;
        if y < left.offset || y + LAYER > left.offset + left.height {
            area = area.vertical_scroll_offset((y - left.height / 2.0).max(0.0));
        }
    }
    let mut drop = None;
    let (alt, cmd, shift) = ui.input(|i| (i.modifiers.alt, i.modifiers.command, i.modifiers.shift));
    let drag_id = Eid::unique("layer drag");
    let out = area.show_rows(ui, LAYER, list.len(), |ui, range| {
        for i in range {
            let Row { id, depth } = list[i];
            // A layer can disappear while the list is drawn.
            let Some(n) = ed.doc.get(id).cloned() else { continue };
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), LAYER), Sense::click_and_drag());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Layer {}", n.name)));
            let wide = rect.expand2(vec2(6.0, 0.0));
            let on = ed.is_selected(id);
            let inside = !on && ed.doc.ancestors(id).any(|a| ed.is_selected(a));
            if on || inside {
                ui.painter().rect_filled(wide, if on { 5.0 } else { 0.0 }, if on { t.accent_soft } else { t.accent_soft.gamma_multiply(0.45) });
            } else if r.contains_pointer() {
                ui.painter().rect_filled(wide, 5.0, t.hover);
            }
            let purple = n.role != Role::None || ed.doc.in_instance(id);
            let strong = if purple { t.component } else { t.text };
            let shown = n.visible && ed.doc.ancestors(id).all(|a| ed.doc.node(a).visible);
            let color = if shown { strong } else { t.faint };
            let x = rect.left() + depth as f32 * 14.0;
            if !n.children.is_empty() {
                let c = Rect::from_center_size(Pos2::new(x + 5.0, rect.center().y), vec2(16.0, LAYER));
                let cr = ui.interact(c, Eid::unique(("fold", id)), Sense::click());
                icon_text(ui, c.center(), if left.open.contains(&id) { Icon::ChevronDown } else { Icon::ChevronRight }, 10.0, t.muted);
                if cr.clicked() {
                    let inner = if alt { ed.doc.subtree(id) } else { vec![id] };
                    if !left.open.remove(&id) {
                        left.open.extend(inner);
                    } else if alt {
                        inner.iter().for_each(|i| {
                            left.open.remove(i);
                        });
                    }
                }
            }
            let ic = Rect::from_center_size(Pos2::new(x + 21.0, rect.center().y), vec2(18.0, LAYER));
            icon_text(ui, ic.center(), layer_icon(&n), 12.0, if purple && shown { t.component } else if shown { t.muted } else { t.faint });
            let mut right = rect.right();
            // The eye and the lock are there when used, or under the pointer.
            for (set, icons, tip, eye) in [(!n.visible, [Icon::Eye, Icon::EyeClosed], "Show or hide", true), (n.locked, [Icon::LockOpen, Icon::Lock], "Lock or unlock", false)] {
                if !(set || r.contains_pointer()) || left.rename == Some(id) {
                    continue;
                }
                let b = Rect::from_center_size(Pos2::new(right - 10.0, rect.center().y), vec2(20.0, 22.0));
                right -= 20.0;
                let br = ui.interact(b, Eid::unique((tip, id)), Sense::click()).on_hover_text(tip);
                icon_text(ui, b.center(), icons[set as usize], 12.0, if br.hovered() { t.text } else { t.muted });
                if br.clicked() {
                    let m = ed.doc.node_mut(id);
                    if eye { m.visible = !m.visible } else { m.locked = !m.locked }
                }
            }
            let text = Rect::from_min_max(Pos2::new(x + 35.0, rect.top()), Pos2::new(right - 4.0, rect.bottom()));
            if left.rename == Some(id) {
                if let Some(done) = ui.push_id(id, |ui| rename(ui, text.shrink2(vec2(0.0, 3.0)).translate(vec2(-4.0, 0.0)), &n.name)).inner {
                    left.rename = None;
                    if let Some(s) = done {
                        ed.doc.node_mut(id).name = s;
                    }
                }
                continue;
            }
            let font = if depth == 0 && n.is_frame() { bold(12.0) } else { body(12.0) };
            label(ui, text, &n.name, font, color);

            if r.drag_started_by(egui::PointerButton::Primary) {
                if !on {
                    ed.sel = vec![id];
                    left.seen = ed.sel.clone();
                }
                ui.data_mut(|d| d.insert_temp(drag_id, true));
            }
            if r.double_clicked() {
                if ui.input(|i| i.pointer.interact_pos()).is_some_and(|p| ic.contains(p)) {
                    cmds.push(Cmd::ZoomSelection);
                } else {
                    left.rename = Some(id);
                }
            } else if r.clicked() {
                let from = left.anchor.and_then(|a| list.iter().position(|r| r.id == a));
                match from {
                    Some(a) if shift => ed.sel = list[a.min(i)..=a.max(i)].iter().map(|r| r.id).collect(),
                    _ if cmd => ed.toggle(id),
                    _ => ed.sel = vec![id],
                }
                if !shift {
                    left.anchor = Some(id);
                }
                left.seen = ed.sel.clone();
            }
            if r.secondary_clicked() && !on {
                ed.sel = vec![id];
                left.seen = ed.sel.clone();
            }
            egui::Popup::context_menu(&r).width(230.0).show(|ui| super::menus::context(ui, ed, &[], cmds));

            let dragging = ui.data(|d| d.get_temp::<bool>(drag_id)).unwrap_or(false);
            if dragging
                && let Some(p) = ui.input(|i| i.pointer.latest_pos()).filter(|p| p.y >= rect.top() && p.y < rect.bottom())
            {
                let k = (p.y - rect.top()) / LAYER;
                let into = n.is_container() && ed.doc.instance_root(id).is_none();
                let edge = if into { 0.25 } else { 0.5 };
                let line = |y: f32| ui.painter().hline((x + 14.0)..=wide.right(), y, Stroke::new(2.0, t.accent));
                let (parent, at) = (n.parent, ed.doc.index_in_parent(id));
                drop = Some(if k < edge {
                    line(rect.top());
                    Drop::At(parent, at + 1)
                } else if into && (k < 0.75 || (left.open.contains(&id) && !n.children.is_empty())) {
                    ui.painter().rect_stroke(wide, 5.0, Stroke::new(1.5, t.accent), egui::StrokeKind::Inside);
                    Drop::Into(id)
                } else {
                    line(rect.bottom());
                    Drop::At(parent, at)
                });
            }
        }
    });
    left.offset = out.state.clamped_offset().y;
    left.height = out.inner_rect.height();
    let below = Rect::from_min_max(Pos2::new(out.inner_rect.left(), out.inner_rect.top() + list.len() as f32 * LAYER - left.offset), out.inner_rect.max);
    let dragging = ui.data(|d| d.get_temp::<bool>(drag_id)).unwrap_or(false);
    if below.is_positive() {
        let r = ui.interact(below, ui.scope_id().with("no layer"), Sense::click());
        if r.clicked() {
            ed.sel.clear();
        }
        if dragging && ui.input(|i| i.pointer.latest_pos()).is_some_and(|p| below.contains(p)) {
            ui.painter().hline(below.x_range(), below.top(), Stroke::new(2.0, t.accent));
            drop = Some(Drop::At(ed.page, 0));
        }
    }
    if dragging {
        // The list moves when the pointer is near its ends.
        let y = ui.input(|i| i.pointer.latest_pos()).map_or(0.0, |p| p.y);
        let speed = (out.inner_rect.top() + 24.0 - y).clamp(0.0, 24.0) - (y - out.inner_rect.bottom() + 24.0).clamp(0.0, 24.0);
        if speed != 0.0 && out.inner_rect.expand(40.0).y_range().contains(y) {
            left.scroll = Some((left.offset - speed * 0.4).max(0.0));
            ui.ctx().request_repaint();
        }
        if ui.input(|i| i.pointer.any_released() || i.key_pressed(egui::Key::Escape)) {
            ui.data_mut(|d| d.remove::<bool>(drag_id));
            if let Some(d) = drop.filter(|_| ui.input(|i| i.pointer.any_released())) {
                move_layers(ed, d);
                left.seen.clear();
            }
        }
    }
}

fn move_layers(ed: &mut Editor, to: Drop) {
    let (parent, mut index) = match to {
        Drop::Into(p) => (p, None),
        Drop::At(p, i) => (p, Some(i)),
    };
    if ed.doc.instance_root(parent).is_some() {
        return;
    }
    for id in ed.roots() {
        // What is in an instance stays as in its component.
        let fixed = ed.doc.parent(id) != 0 && ed.doc.instance_root(ed.doc.parent(id)).is_some();
        if fixed || id == parent || ed.doc.is_inside(parent, id) {
            continue;
        }
        ed.doc.reparent(id, parent, index);
        index = Some(ed.doc.index_in_parent(id) + 1);
    }
}

fn assets(ui: &mut Ui, left: &mut Left, tab: &mut Tab, sh: &mut Shared) {
    let t = theme(ui);
    ui.add_space(8.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    ui.painter().rect_filled(rect, 5.0, t.field);
    ui.put(rect.shrink2(vec2(7.0, 0.0)), egui::TextEdit::singleline(&mut left.query).frame(egui::Frame::NONE).margin(egui::Margin::ZERO).hint_text("Search components").align(egui::Align2::LEFT_CENTER));
    ui.add_space(8.0);
    let q = left.query.to_lowercase();
    let all: Vec<Id> = tab.ed.components().into_iter().filter(|c| tab.ed.doc.node(*c).name.to_lowercase().contains(&q)).collect();
    if all.is_empty() {
        ui.add_space(20.0);
        ui.vertical_centered(|ui| small(ui, if q.is_empty() { "Components of this file are shown here.\nSelect something and press ⌥⌘K to make one." } else { "Nothing found" }));
        return;
    }
    let (canvas, busy) = (tab.canvas.rect, ui.input(|i| i.pointer.any_down()));
    let mut stale = None;
    let mut place = None;
    egui::ScrollArea::vertical().id_salt("assets").auto_shrink([false, false]).show(ui, |ui| {
        let w = (ui.available_width() - 8.0) / 2.0;
        egui::Grid::new("components").spacing(vec2(8.0, 8.0)).show(ui, |ui| {
            for (i, id) in all.iter().enumerate() {
                let (rect, r) = ui.allocate_exact_size(vec2(w, w * 0.8 + 20.0), Sense::click_and_drag());
                let n = tab.ed.doc.node(*id).clone();
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Component {}", n.name)));
                let pic = Rect::from_min_size(rect.min, vec2(w, w * 0.8));
                ui.painter().rect_filled(pic, 6.0, if r.hovered() { t.hover } else { t.field });
                let old = left.thumbs.get(id);
                if ui.is_rect_visible(rect) && old.is_none_or(|x| x.0 != tab.ed.doc.rev) {
                    stale = Some(*id);
                }
                if let Some((_, tex)) = old {
                    let s = tex.resolution_vec2();
                    let k = ((pic.width() - 12.0) / s.x).min((pic.height() - 12.0) / s.y).min(0.5);
                    let at = Rect::from_center_size(pic.center(), s * k);
                    ui.painter().image(tex.id(), at, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                }
                label(ui, Rect::from_min_max(pic.left_bottom() + vec2(2.0, 2.0), rect.max), &n.name, body(11.0), t.text);
                let r = r.on_hover_text(format!("{}\nClick or drag to the canvas", n.name));
                let at = ui.input(|i| i.pointer.latest_pos());
                if r.dragged()
                    && let Some(p) = at
                {
                    let v = tab.canvas.view(&tab.ed);
                    let ghost = Rect::from_center_size(p, vec2((n.w * v.zoom) as f32, (n.h * v.zoom) as f32));
                    let top = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, r.id));
                    top.rect_stroke(ghost, 0.0, Stroke::new(1.0, t.component), egui::StrokeKind::Outside);
                    top.text(ghost.center_bottom() + vec2(0.0, 6.0), Align2::CENTER_TOP, &n.name, body(11.0), t.component);
                }
                if r.clicked() {
                    place = Some((*id, None));
                } else if r.drag_stopped() {
                    place = at.filter(|p| canvas.contains(*p)).map(|p| (*id, Some(p)));
                }
                if i % 2 == 1 {
                    ui.end_row();
                }
            }
        });
    });
    if let Some((id, at)) = place {
        let v = tab.canvas.view(&tab.ed);
        let c: Point = at.map_or(tab.canvas.visible(v).center(), |p| tab.canvas.to_page(v, p));
        tab.ed.insert_instance(id, c);
    }
    if let (Some(id), false, Some(gpu)) = (stale, busy, &mut sh.gpu) {
        let doc = &tab.ed.doc;
        let b = crate::svg::ink_bounds(doc, id);
        let k = (240.0 / b.width().max(b.height()).max(1.0)).min(2.0);
        if let Ok(img) = gpu.picture(doc, &[id], b, k, None) {
            let size = [img.width() as usize, img.height() as usize];
            let img = egui::ColorImage::from_rgba_unmultiplied(size, &img);
            let tex = ui.ctx().load_texture("component", img, egui::TextureOptions::LINEAR);
            left.thumbs.insert(id, (doc.rev, tex));
        }
        ui.ctx().request_repaint();
    }
}
