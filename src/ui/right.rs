//! The right panel: the properties of what is selected.

use egui::{Rect, Sense, Ui, vec2};
use kurbo::{Point, Vec2};
use lucide_icons::Icon;

use super::app::{Shared, Tab};
use super::canvas::Canvas;
use super::commands::{Cmd, entry, keys};
use super::picker::{Picker, Target};
use super::theme::{bold, theme};
use super::widgets::*;
use crate::editor::{Edge, Editor};
use crate::layout;
use crate::model::*;

/// Two fields and one button fill a row.
const HALF: f32 = 90.0;
const WIDE: f32 = 186.0;
const FULL: f32 = 216.0;

/// The value all selected nodes have, if it is the same.
fn same<T: PartialEq>(ed: &Editor, f: impl Fn(&Node) -> T) -> Option<T> {
    let mut all = ed.sel.iter().filter_map(|i| ed.doc.get(*i)).map(|n| f(n));
    let first = all.next()?;
    all.all(|v| v == first).then_some(first)
}

fn round(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// The byte range that text commands act on; `None` is the whole text.
fn text_range(c: &Canvas) -> Option<(Id, std::ops::Range<usize>)> {
    c.text.as_ref().map(|t| (t.id, t.range()))
}

pub fn text_styles(ed: &Editor, c: &Canvas) -> Vec<TextStyle> {
    if let Some((id, r)) = text_range(c) {
        if let Some(p) = c.text.as_ref().and_then(|t| t.pending.clone()) {
            return vec![p];
        }
        return ed.doc.get(id).and_then(|n| n.text()).map(|t| t.styles_in(r).into_iter().cloned().collect()).unwrap_or_default();
    }
    ed.sel.iter().filter_map(|i| ed.doc.get(*i)?.text()).flat_map(|t| t.runs.iter().map(|r| r.style.clone())).collect()
}

pub fn restyle(ed: &mut Editor, c: &mut Canvas, sh: &mut Shared, f: &mut dyn FnMut(&mut TextStyle)) {
    if let Some((id, r)) = text_range(c) {
        let Some(t) = ed.doc.get(id).and_then(|n| n.text()) else { return };
        if r.is_empty() && !t.text.is_empty() {
            let mut s = text_styles(ed, c).remove(0);
            f(&mut s);
            sh.text_style = TextStyle { color: None, ..s.clone() };
            if let Some(e) = &mut c.text {
                e.pending = Some(s);
            }
            return;
        }
        if let Some(t) = ed.doc.node_mut(id).text_mut() {
            if t.text.is_empty() {
                f(&mut t.runs[0].style);
            } else {
                t.restyle(r, f);
            }
        }
    } else {
        ed.each(|n| {
            if let Some(t) = n.text_mut() {
                if t.text.is_empty() {
                    f(&mut t.runs[0].style);
                } else {
                    let all = 0..t.text.len();
                    t.restyle(all, f);
                }
            }
        });
    }
    if let Some(s) = text_styles(ed, c).into_iter().next() {
        sh.text_style = TextStyle { color: None, ..s };
    }
    for id in ed.sel.clone() {
        if ed.doc.get(id).is_some_and(|n| n.text().is_some()) {
            crate::text::autosize(ed.doc.node_mut(id));
        }
    }
    if let Some(mut e) = c.text.take() {
        e.refresh(ed);
        c.text = Some(e);
    }
}

pub fn text_color(ed: &Editor, c: &Canvas) -> Color {
    let own = text_styles(ed, c).first().and_then(|s| s.color);
    own.or_else(|| ed.single()?.fills.last().map(Paint::color)).unwrap_or(Color::BLACK)
}

pub fn show(ui: &mut Ui, tab: &mut Tab, sh: &mut Shared, cmds: &mut Vec<Cmd>, jobs: &mut Vec<(Id, Export)>) {
    let t = theme(ui);
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.set_height(28.0);
        let title = match &tab.ed.sel[..] {
            [] => "Page".to_owned(),
            [one] => kind_name(tab.ed.doc.node(*one)).to_owned(),
            many => format!("{} selected", many.len()),
        };
        ui.label(egui::RichText::new(title).font(bold(13.0)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(8.0);
            zoom(ui, tab, sh, cmds);
        });
    });
    egui::ScrollArea::vertical().id_salt(("design", tab.ed.sel.first().copied())).auto_shrink([false, false]).show(ui, |ui| {
        ui.set_width(FULL);
        if tab.ed.sel.is_empty() {
            page(ui, tab, sh);
            exports(ui, tab, jobs);
        } else {
            position(ui, tab, cmds);
            size(ui, tab, cmds);
            appearance(ui, tab);
            if tab.ed.sel.iter().any(|i| tab.ed.doc.node(*i).text().is_some()) {
                text(ui, tab, sh);
            }
            paints(ui, tab, false);
            paints(ui, tab, true);
            effects(ui, tab);
            if same(&tab.ed, |n| n.is_frame()) == Some(true) {
                grids(ui, tab);
            }
            component(ui, tab, cmds);
            exports(ui, tab, jobs);
        }
        ui.painter().hline(ui.max_rect().x_range().expand(12.0), ui.cursor().top() + 8.0, egui::Stroke::new(1.0, t.border));
        ui.add_space(60.0);
    });
}

fn kind_name(n: &Node) -> &'static str {
    match (&n.role, &n.kind) {
        (Role::Component, _) => "Component",
        (Role::Instance(_), _) => "Instance",
        (_, Kind::Page) => "Page",
        (_, Kind::Frame) => "Frame",
        (_, Kind::Group) => "Group",
        (_, Kind::Boolean(_)) => "Boolean group",
        (_, Kind::Rect) => "Rectangle",
        (_, Kind::Ellipse { .. }) => "Ellipse",
        (_, Kind::Polygon { .. }) => "Polygon",
        (_, Kind::Star { .. }) => "Star",
        (_, Kind::Text(_)) => "Text",
        (_, Kind::Vector { .. }) if n.is_line() => "Line",
        _ => "Vector",
    }
}

fn zoom(ui: &mut Ui, tab: &mut Tab, sh: &mut Shared, cmds: &mut Vec<Cmd>) {
    let z = tab.canvas.view(&tab.ed).zoom;
    let r = select_button(ui, "Zoom", None, &format!("{:.0}%", z * 100.0), 66.0);
    egui::Popup::menu(&r).width(230.0).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for c in [Cmd::ZoomIn, Cmd::ZoomOut, Cmd::Zoom100, Cmd::ZoomFit, Cmd::ZoomSelection] {
            if menu_item(ui, entry(c).name, &keys(c), Some(false), true).clicked() {
                cmds.push(c);
                ui.close();
            }
        }
        ui.separator();
        let s = &sh.settings;
        for (c, on) in [(Cmd::PixelGrid, s.pixel_grid), (Cmd::LayoutGrids, s.layout_grids), (Cmd::Rulers, s.rulers), (Cmd::SnapObjects, s.snap_objects), (Cmd::SnapPixels, s.snap_pixels)] {
            if menu_item(ui, entry(c).name, &keys(c), Some(on), true).clicked() {
                cmds.push(c);
                ui.close();
            }
        }
    });
}

fn page(ui: &mut Ui, tab: &mut Tab, sh: &mut Shared) {
    section(ui, "Background", false, |_| {});
    let c = crate::io::background(&tab.ed.doc, tab.ed.page);
    if let Some(new) = color_row(ui, tab, Target::Page, c, FULL) {
        tab.ed.doc.node_mut(tab.ed.page).fills = vec![Paint::solid(new)];
    }
    section(ui, "Editor", false, |_| {});
    ui.horizontal(|ui| {
        ui.allocate_ui(vec2(120.0, ROW), |ui| ui.label("Big nudge (⇧ arrows)"));
        if let Some(v) = Num::new("Big nudge", Lead::None, Some(sh.settings.nudge), 60.0).range(1.0, 1000.0).show(ui) {
            sh.settings.nudge = v;
            sh.settings.save();
        }
    });
}

/// A swatch that opens the picker, and the color in letters.
fn color_row(ui: &mut Ui, tab: &mut Tab, target: Target, c: Color, width: f32) -> Option<Color> {
    let mut out = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        swatch_button(ui, tab, target, &Paint::solid(c));
        if let Some(s) = text_field(ui, "Hex color", &c.to_hex(), width - 84.0, None) {
            out = Color::parse(&s).map(|n| if s.trim().trim_start_matches('#').len() == 8 { n } else { n.alpha(c.a) });
        }
        if let Some(v) = Num::new("Color opacity", Lead::None, Some((c.a as f64 * 100.0).round()), 52.0).range(0.0, 100.0).unit("%").show(ui) {
            out = Some(c.alpha(v as f32 / 100.0));
        }
    });
    out
}

fn swatch_button(ui: &mut Ui, tab: &mut Tab, target: Target, p: &Paint) {
    let (rect, r) = ui.allocate_exact_size(vec2(24.0, ROW), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Open color of {target:?}")));
    paint_swatch(ui, rect.shrink(2.0), p);
    if r.clicked() {
        let open = tab.picker.as_ref().is_some_and(|p| p.target == target);
        tab.picker = (!open).then(|| Picker::new(target, rect.top() - 40.0, &tab.ed));
    }
}

fn position(ui: &mut Ui, tab: &mut Tab, cmds: &mut Vec<Cmd>) {
    section(ui, "Position", false, |_| {});
    let ed = &mut tab.ed;
    let parent = same(ed, |n| n.parent);
    let holder = parent.and_then(|p| ed.doc.get(p)).cloned();
    let in_frame = holder.as_ref().is_some_and(|h| h.is_frame());
    let many = ed.sel.len() > 1;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_enabled_ui(many || in_frame, |ui| {
            for (icon, e) in [
                (Icon::AlignStartVertical, Edge::Left),
                (Icon::AlignCenterVertical, Edge::CenterX),
                (Icon::AlignEndVertical, Edge::Right),
                (Icon::AlignStartHorizontal, Edge::Top),
                (Icon::AlignCenterHorizontal, Edge::CenterY),
                (Icon::AlignEndHorizontal, Edge::Bottom),
            ] {
                let c = Cmd::Align(e);
                if icon_button_sized(ui, icon, &format!("{} {}", entry(c).name, keys(c)), false, vec2(27.0, ROW), 14.0).clicked() {
                    cmds.push(c);
                }
            }
        });
        ui.add_enabled_ui(ed.sel.len() > 2, |ui| {
            for (icon, c) in [(Icon::AlignHorizontalDistributeCenter, Cmd::DistributeH), (Icon::AlignVerticalDistributeCenter, Cmd::DistributeV)] {
                if icon_button_sized(ui, icon, &format!("{} {}", entry(c).name, keys(c)), false, vec2(27.0, ROW), 14.0).clicked() {
                    cmds.push(c);
                }
            }
        });
    });

    let laid = holder.as_ref().is_some_and(|h| h.layout.is_some());
    let absolute = same(ed, |n| n.absolute);
    // Groups have no place of their own: the numbers are in the closest frame or in the page.
    let place = |ed: &Editor, id: Id| {
        let n = ed.doc.node(id);
        let f = ed.doc.ancestors(id).find(|a| !ed.doc.node(*a).is_group()).unwrap_or(ed.page);
        let to = ed.doc.world(f);
        (to, to.inverse() * ed.doc.world(n.parent) * Point::new(n.x, n.y))
    };
    let at: Vec<Point> = ed.sel.iter().map(|i| place(ed, *i).1).collect();
    let common = |f: fn(&Point) -> f64| at.iter().all(|p| (f(p) - f(&at[0])).abs() < 1e-6).then(|| round(f(&at[0])));
    ui.horizontal(|ui| {
        ui.add_enabled_ui(!laid || absolute == Some(true), |ui| {
            for (x, label, v) in [(true, "X", common(|p| p.x)), (false, "Y", common(|p| p.y))] {
                if let Some(v) = Num::new(label, Lead::Text(label), v, HALF).show(ui) {
                    for id in ed.roots() {
                        let (to, p) = place(ed, id);
                        let d = if x { Vec2::new(v - p.x, 0.0) } else { Vec2::new(0.0, v - p.y) };
                        ed.move_by(id, (to * d.to_point()) - (to * Point::ZERO));
                    }
                }
            }
        });
        if laid && icon_button(ui, Icon::Pin, "Ignore auto layout", absolute == Some(true)).clicked() {
            let on = absolute != Some(true);
            ed.each(|n| n.absolute = on);
        }
    });
    ui.horizontal(|ui| {
        let r = same(ed, |n| round(n.rotation));
        if let Some(v) = Num::new("Rotation", Lead::Icon(Icon::RotateCw), r, HALF).unit("°").show(ui) {
            // Always between -180 and 180.
            let v = (v + 180.0).rem_euclid(360.0) - 180.0;
            ed.each(|n| n.rotation = v);
        }
        for (icon, c) in [(Icon::RotateCwSquare, Cmd::Rotate90), (Icon::FlipVertical2, Cmd::FlipH), (Icon::FlipHorizontal2, Cmd::FlipV)] {
            if icon_button(ui, icon, &format!("{} {}", entry(c).name, keys(c)), false).clicked() {
                cmds.push(c);
            }
        }
    });
    if in_frame && (!laid || absolute == Some(true)) {
        let all = [Constraint::Min, Constraint::Max, Constraint::Both, Constraint::Center, Constraint::Scale];
        ui.horizontal(|ui| {
            for (h, label, icon, names) in [
                (true, "Horizontal constraint", Icon::MoveHorizontal, ["Left", "Right", "Left and right", "Center", "Scale"]),
                (false, "Vertical constraint", Icon::MoveVertical, ["Top", "Bottom", "Top and bottom", "Center", "Scale"]),
            ] {
                let now = same(ed, |n| if h { n.constraints.0 } else { n.constraints.1 });
                let shown = now.map_or("Mixed", |c| names[c as usize]);
                if let Some(i) = select(ui, label, Some(icon), shown, &names, 105.0) {
                    ed.each(|n| if h { n.constraints.0 = all[i] } else { n.constraints.1 = all[i] });
                }
            }
        });
    }
}

fn set_size(ed: &mut Editor, w: Option<f64>, h: Option<f64>) {
    for id in ed.sel.clone() {
        let n = ed.doc.node(id).clone();
        let (mut nw, mut nh) = (w.unwrap_or(n.w), h.unwrap_or(n.h));
        if n.keep_ratio && n.w > 0.0 && n.h > 0.0 {
            match w {
                Some(w) => nh = w * n.h / n.w,
                None => nw = nh * n.w / n.h,
            }
        }
        if let Some(t) = ed.doc.node_mut(id).text_mut() {
            t.auto = if h.is_some() { AutoSize::Fixed } else if t.auto == AutoSize::Width { AutoSize::Height } else { t.auto };
        }
        let m = ed.doc.node_mut(id);
        if nw != n.w {
            m.sizing.0 = Sizing::Fixed;
        }
        if nh != n.h {
            m.sizing.1 = Sizing::Fixed;
        }
        layout::resize_keeping_corner(&mut ed.doc, id, nw, nh);
    }
}

fn size(ui: &mut Ui, tab: &mut Tab, cmds: &mut Vec<Cmd>) {
    let ed = &mut tab.ed;
    let frames = same(ed, |n| n.is_frame()) == Some(true);
    let auto = same(ed, |n| n.layout.clone()).flatten();
    let has_layout = ed.sel.iter().any(|i| ed.doc.node(*i).layout.is_some());
    section(ui, if has_layout { "Auto layout" } else { "Layout" }, false, |ui| {
        let tip = if has_layout { "Remove auto layout".to_owned() } else { format!("Add auto layout {}", keys(Cmd::AutoLayout)) };
        if icon_button(ui, if has_layout { Icon::Minus } else { Icon::LayoutList }, &tip, false).clicked() {
            cmds.push(Cmd::AutoLayout);
        }
    });
    ui.horizontal(|ui| {
        for (w, label) in [(true, "W"), (false, "H")] {
            let v = same(ed, |n| round(if w { n.w } else { n.h }));
            if let Some(v) = Num::new(label, Lead::Text(label), v, HALF).at_least(0.0).show(ui) {
                if w { set_size(ed, Some(v), None) } else { set_size(ed, None, Some(v)) }
            }
        }
        let keep = same(ed, |n| n.keep_ratio) == Some(true);
        if icon_button(ui, if keep { Icon::Link2 } else { Icon::Unlink2 }, "Keep the proportions", keep).clicked() {
            ed.each(|n| n.keep_ratio = !keep);
        }
    });
    let in_layout = same(ed, |n| n.parent).and_then(|p| ed.doc.get(p)).is_some_and(|p| p.layout.is_some()) && same(ed, |n| n.absolute) == Some(false);
    if in_layout || auto.is_some() {
        let mut options = vec![("Fixed", Sizing::Fixed)];
        if auto.is_some() {
            options.push(("Hug", Sizing::Hug));
        }
        if in_layout {
            options.push(("Fill", Sizing::Fill));
        }
        let names: Vec<&str> = options.iter().map(|o| o.0).collect();
        ui.horizontal(|ui| {
            for (w, label) in [(true, "Width"), (false, "Height")] {
                let now = same(ed, |n| if w { n.sizing.0 } else { n.sizing.1 });
                let shown = now.map_or("Mixed", |s| options.iter().find(|o| o.1 == s).map_or("Fixed", |o| o.0));
                if let Some(i) = select(ui, label, None, shown, &names, HALF) {
                    let s = options[i].1;
                    ed.each(|n| {
                        if w { n.sizing.0 = s } else { n.sizing.1 = s }
                        if let Some(t) = n.text_mut().filter(|_| s == Sizing::Fill) {
                            t.auto = if w && t.auto != AutoSize::Fixed { AutoSize::Height } else if w { t.auto } else { AutoSize::Fixed };
                        }
                    });
                }
            }
        });
    }
    if let Some(l) = auto {
        let mut new = l.clone();
        auto_layout(ui, &mut new);
        if new != l {
            ed.each(|n| n.layout = Some(new.clone()));
        }
    }
    if frames {
        let on = same(ed, |n| n.clip) == Some(true);
        if checkbox(ui, on, "Clip content") {
            ed.each(|n| n.clip = !on);
        }
    }
    shape(ui, ed);
}

fn auto_layout(ui: &mut Ui, l: &mut AutoLayout) {
    let t = theme(ui);
    ui.add_space(2.0);
    let h = l.dir == Dir::Horizontal;
    ui.horizontal_top(|ui| {
        // The nine places where the children can gather.
        let (rect, _) = ui.allocate_exact_size(vec2(HALF, 78.0), Sense::hover());
        ui.painter().rect_filled(rect, 5.0, t.field);
        let all = [Align::Start, Align::Center, Align::End];
        for (j, v) in all.iter().enumerate() {
            for (i, x) in all.iter().enumerate() {
                let c = Rect::from_min_size(rect.min + vec2(i as f32 * 30.0, j as f32 * 26.0), vec2(30.0, 26.0));
                let r = ui.interact(c, ui.scope_id().with(("place", i, j)), Sense::click());
                let names = [["Top left", "Top center", "Top right"], ["Left", "Center", "Right"], ["Bottom left", "Bottom center", "Bottom right"]];
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Align {}", names[j][i])));
                let (main, cross) = if h { (*x, *v) } else { (*v, *x) };
                if (l.spread || l.main == main) && l.cross == cross {
                    let s = if h { vec2(3.0, 12.0) } else { vec2(12.0, 3.0) };
                    for k in [-1.0, 0.0, 1.0] {
                        let d = if h { vec2(k * 5.0, 0.0) } else { vec2(0.0, k * 5.0) };
                        ui.painter().rect_filled(Rect::from_center_size(c.center() + d, s), 1.0, t.accent);
                    }
                } else {
                    ui.painter().circle_filled(c.center(), if r.hovered() { 2.5 } else { 1.5 }, t.muted);
                }
                if r.clicked() {
                    (l.main, l.cross) = (main, cross);
                }
            }
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            let now = if h { usize::from(l.wrap) * 2 } else { 1 };
            if let Some(i) = segments(ui, Some(now), &[(Icon::ArrowRight, "Horizontal"), (Icon::ArrowDown, "Vertical"), (Icon::WrapText, "Wrap")], 120.0) {
                l.dir = if i == 1 { Dir::Vertical } else { Dir::Horizontal };
                l.wrap = i == 2;
            }
            ui.horizontal(|ui| {
                let icon = if h { Icon::BetweenVerticalStart } else { Icon::BetweenHorizontalStart };
                ui.add_enabled_ui(!l.spread, |ui| {
                    if let Some(v) = Num::new("Gap", Lead::Icon(icon), Some(round(l.gap)), HALF).show(ui) {
                        l.gap = v;
                    }
                });
                if icon_button(ui, Icon::StretchHorizontal, "Space between: the gap takes the free room", l.spread).clicked() {
                    l.spread = !l.spread;
                }
            });
            if l.wrap
                && let Some(v) = Num::new("Gap between lines", Lead::Icon(Icon::BetweenHorizontalStart), Some(round(l.line_gap)), HALF).show(ui)
            {
                l.line_gap = v;
            }
        });
    });
    let key = ui.scope_id().with("four paddings");
    let equal = l.pad[0] == l.pad[2] && l.pad[1] == l.pad[3];
    let four = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(!equal);
    let mut toggle = false;
    let mut field = |ui: &mut Ui, label: &str, icon: Icon, sides: &[usize]| {
        let v = sides.iter().all(|s| l.pad[*s] == l.pad[sides[0]]).then(|| round(l.pad[sides[0]]));
        if let Some(v) = Num::new(label, Lead::Icon(icon), v, HALF).at_least(0.0).show(ui) {
            sides.iter().for_each(|s| l.pad[*s] = v);
        }
    };
    ui.horizontal(|ui| {
        if four {
            field(ui, "Left padding", Icon::PanelLeftDashed, &[3]);
            field(ui, "Right padding", Icon::PanelRightDashed, &[1]);
        } else {
            field(ui, "Horizontal padding", Icon::AlignHorizontalSpaceAround, &[1, 3]);
            field(ui, "Vertical padding", Icon::AlignVerticalSpaceAround, &[0, 2]);
        }
        toggle = icon_button(ui, Icon::Maximize, "Padding of every side", four).clicked();
    });
    if four {
        ui.horizontal(|ui| {
            field(ui, "Top padding", Icon::PanelTopDashed, &[0]);
            field(ui, "Bottom padding", Icon::PanelBottomDashed, &[2]);
        });
    }
    if toggle {
        ui.data_mut(|d| d.insert_temp(key, !four));
    }
}

/// What only polygons, stars and ellipses have.
fn shape(ui: &mut Ui, ed: &mut Editor) {
    match same(ed, |n| n.kind.clone()) {
        Some(Kind::Polygon { sides }) => {
            if let Some(v) = Num::new("Corners", Lead::Icon(Icon::Triangle), Some(sides as f64), HALF).range(3.0, 60.0).show(ui) {
                ed.each(|n| n.kind = Kind::Polygon { sides: v.round() as u32 });
            }
        }
        Some(Kind::Star { points, inner }) => {
            ui.horizontal(|ui| {
                if let Some(v) = Num::new("Points", Lead::Icon(Icon::Star), Some(points as f64), HALF).range(3.0, 60.0).show(ui) {
                    ed.each(|n| n.kind = Kind::Star { points: v.round() as u32, inner });
                }
                if let Some(v) = Num::new("Inner radius", Lead::Icon(Icon::CircleDot), Some(round(inner * 100.0)), HALF).range(1.0, 100.0).unit("%").show(ui) {
                    ed.each(|n| n.kind = Kind::Star { points, inner: v / 100.0 });
                }
            });
        }
        Some(Kind::Ellipse { start, sweep, inner }) => {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let w = (FULL - 8.0) / 3.0;
                if let Some(v) = Num::new("Arc start", Lead::Text("S"), Some(round(start)), w).range(-360.0, 360.0).unit("°").show(ui) {
                    ed.each(|n| n.kind = Kind::Ellipse { start: v, sweep, inner });
                }
                if let Some(v) = Num::new("Arc sweep", Lead::Text("A"), Some(round(sweep)), w).range(-360.0, 360.0).unit("°").show(ui) {
                    ed.each(|n| n.kind = Kind::Ellipse { start, sweep: v, inner });
                }
                if let Some(v) = Num::new("Hole", Lead::Text("H"), Some(round(inner * 100.0)), w).range(0.0, 99.0).unit("%").show(ui) {
                    ed.each(|n| n.kind = Kind::Ellipse { start, sweep, inner: v / 100.0 });
                }
            });
        }
        _ => {}
    }
}

fn appearance(ui: &mut Ui, tab: &mut Tab) {
    let ed = &mut tab.ed;
    let shown = same(ed, |n| n.visible) != Some(false);
    section(ui, "Appearance", false, |ui| {
        if icon_button(ui, if shown { Icon::Eye } else { Icon::EyeClosed }, "Show or hide", false).clicked() {
            ed.each(|n| n.visible = !shown);
        }
    });
    let corners = same(ed, |n| n.has_corners()) == Some(true);
    let rounds = same(ed, |n| n.has_corners() || matches!(n.kind, Kind::Polygon { .. } | Kind::Star { .. })) == Some(true);
    let key = ui.scope_id().with("four corners");
    let equal = ed.sel.iter().all(|i| ed.doc.node(*i).radii.windows(2).all(|w| w[0] == w[1]));
    let four = corners && ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(!equal);
    ui.horizontal(|ui| {
        let v = same(ed, |n| (n.opacity * 100.0).round() as f64);
        if let Some(v) = Num::new("Opacity", Lead::Icon(Icon::Blend), v, HALF).range(0.0, 100.0).unit("%").show(ui) {
            ed.each(|n| n.opacity = v as f32 / 100.0);
        }
        if rounds {
            let v = if equal { same(ed, |n| round(n.radii[0])) } else { None };
            if let Some(v) = Num::new("Corner radius", Lead::Icon(Icon::SquareRoundCorner), v, HALF).at_least(0.0).show(ui) {
                ed.each(|n| n.radii = [v; 4]);
            }
        }
        if corners && icon_button(ui, Icon::Maximize, "Radius of every corner", four).clicked() {
            ui.data_mut(|d| d.insert_temp(key, !four));
        }
    });
    if four {
        for pair in [[(0, "Top left", "⌜"), (1, "Top right", "⌝")], [(3, "Bottom left", "⌞"), (2, "Bottom right", "⌟")]] {
            ui.horizontal(|ui| {
                for (i, label, sign) in pair {
                    let v = same(ed, |n| round(n.radii[i]));
                    if let Some(v) = Num::new(label, Lead::Text(sign), v, HALF).at_least(0.0).show(ui) {
                        ed.each(|n| n.radii[i] = v);
                    }
                }
            });
        }
    }
    let now = same(ed, |n| n.blend).map_or("Mixed", |b| Blend::ALL[b as usize].1);
    let names = Blend::ALL.map(|b| b.1);
    if let Some(i) = select(ui, "Blend mode", Some(Icon::Droplet), now, &names, WIDE) {
        ed.each(|n| n.blend = Blend::ALL[i].0);
    }
}

fn text(ui: &mut Ui, tab: &mut Tab, sh: &mut Shared) {
    section(ui, "Typography", false, |_| {});
    let styles = text_styles(&tab.ed, &tab.canvas);
    if styles.is_empty() {
        return;
    }
    fn one<T: PartialEq>(s: &[TextStyle], f: impl Fn(&TextStyle) -> T) -> Option<T> {
        let first = f(&s[0]);
        s.iter().all(|x| f(x) == first).then_some(first)
    }
    let (ed, c) = (&mut tab.ed, &mut tab.canvas);

    let family = one(&styles, |s| s.family.clone());
    if let Some(f) = fonts(ui, sh, family.as_deref().unwrap_or("Mixed")) {
        let has = crate::text::styles(&f);
        restyle(ed, c, sh, &mut |s| {
            s.family.clone_from(&f);
            // The closest style that the new family has.
            if let Some(best) = has.iter().min_by_key(|h| (h.1 != s.italic, h.0.abs_diff(s.weight))) {
                (s.weight, s.italic) = *best;
            }
        });
    }
    ui.horizontal(|ui| {
        let now = one(&styles, |s| (s.weight, s.italic));
        let has = family.as_deref().map(crate::text::styles).unwrap_or_default();
        let names: Vec<String> = has.iter().map(|s| crate::text::style_name(s.0, s.1)).collect();
        let list: Vec<&str> = names.iter().map(String::as_str).collect();
        let shown = now.map_or("Mixed".to_owned(), |s| crate::text::style_name(s.0, s.1));
        if let Some(i) = select(ui, "Font style", None, &shown, &list, 114.0) {
            restyle(ed, c, sh, &mut |s| (s.weight, s.italic) = has[i]);
        }
        if let Some(v) = Num::new("Font size", Lead::Text("A"), one(&styles, |s| round(s.size)), 96.0).range(1.0, 2000.0).show(ui) {
            restyle(ed, c, sh, &mut |s| s.size = v);
        }
    });
    ui.horizontal(|ui| {
        // "Auto", pixels, or percent of the font size.
        let shown = one(&styles, |s| s.line_height).map_or("Mixed".to_owned(), |l| match l {
            LineHeight::Auto => "Auto".into(),
            LineHeight::Px(v) => trim(v),
            LineHeight::Percent(v) => format!("{}%", trim(v)),
        });
        let (r, _) = ui.allocate_exact_size(vec2(20.0, ROW), Sense::hover());
        icon_text(ui, r.center(), Icon::Baseline, 13.0, theme(ui).muted);
        if let Some(s) = text_field(ui, "Line height", &shown, 82.0, None) {
            let s = s.trim().to_lowercase();
            let new = if s.is_empty() || s == "auto" { Some(LineHeight::Auto) } else { eval(&s, None).filter(|v| *v > 0.0).map(|v| if s.ends_with('%') { LineHeight::Percent(v) } else { LineHeight::Px(v) }) };
            if let Some(l) = new {
                restyle(ed, c, sh, &mut |s| s.line_height = l);
            }
        }
        if let Some(v) = Num::new("Letter spacing", Lead::Icon(Icon::MoveHorizontal), one(&styles, |s| round(s.spacing)), 96.0).range(-100.0, 1000.0).unit("%").show(ui) {
            restyle(ed, c, sh, &mut |s| s.spacing = v);
        }
    });
    let set = |ed: &mut Editor, f: &dyn Fn(&mut TextData)| {
        ed.each(|n| {
            if let Some(t) = n.text_mut() {
                f(t);
                crate::text::autosize(n);
            }
        });
    };
    ui.horizontal(|ui| {
        let all = [TextAlign::Left, TextAlign::Center, TextAlign::Right, TextAlign::Justify];
        let now = same(ed, |n| n.text().map(|t| t.align)).flatten().map(|a| a as usize);
        if let Some(i) = segments(ui, now, &[(Icon::TextAlignStart, "Align left"), (Icon::TextAlignCenter, "Align center"), (Icon::TextAlignEnd, "Align right"), (Icon::TextAlignJustify, "Justify")], 114.0) {
            set(ed, &|t| t.align = all[i]);
        }
        let all = [Align::Start, Align::Center, Align::End];
        let now = same(ed, |n| n.text().map(|t| t.valign)).flatten().map(|a| a as usize);
        if let Some(i) = segments(ui, now, &[(Icon::ArrowUpToLine, "Align top"), (Icon::FoldVertical, "Align middle"), (Icon::ArrowDownToLine, "Align bottom")], 96.0) {
            set(ed, &|t| t.valign = all[i]);
        }
    });
    ui.horizontal(|ui| {
        let all = [AutoSize::Width, AutoSize::Height, AutoSize::Fixed];
        let now = same(ed, |n| n.text().map(|t| t.auto)).flatten().map(|a| a as usize);
        if let Some(i) = segments(ui, now, &[(Icon::MoveHorizontal, "Auto width"), (Icon::MoveVertical, "Auto height"), (Icon::Square, "Fixed size")], 114.0) {
            set(ed, &|t| t.auto = all[i]);
        }
        ui.spacing_mut().item_spacing.x = 0.0;
        let (under, strike) = (one(&styles, |s| s.underline) == Some(true), one(&styles, |s| s.strike) == Some(true));
        if icon_button(ui, Icon::Underline, "Underline", under).clicked() {
            restyle(ed, c, sh, &mut |s| s.underline = !under);
        }
        if icon_button(ui, Icon::Strikethrough, "Strikethrough", strike).clicked() {
            restyle(ed, c, sh, &mut |s| s.strike = !strike);
        }
        let r = icon_button(ui, Icon::CaseSensitive, "Letter case", one(&styles, |s| s.case) != Some(Case::AsTyped));
        egui::Popup::menu(&r).width(140.0).show(|ui| {
            for (name, case) in [("As typed", Case::AsTyped), ("UPPERCASE", Case::Upper), ("lowercase", Case::Lower), ("Title Case", Case::Title)] {
                if menu_item(ui, name, "", Some(one(&styles, |s| s.case) == Some(case)), true).clicked() {
                    restyle(ed, c, sh, &mut |s| s.case = case);
                    ui.close();
                }
            }
        });
    });
}

fn fonts(ui: &mut Ui, sh: &mut Shared, current: &str) -> Option<String> {
    let r = select_button(ui, "Font", None, current, FULL);
    let key = ui.scope_id().with("font search");
    let mut out = None;
    egui::Popup::menu(&r).width(FULL).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let fresh = ui.data(|d| d.get_temp::<String>(key)).is_none();
        let mut q = ui.data(|d| d.get_temp::<String>(key)).unwrap_or_default();
        let e = ui.add(egui::TextEdit::singleline(&mut q).hint_text("Search fonts").desired_width(f32::INFINITY).margin(egui::Margin::symmetric(7, 5)));
        if fresh {
            e.request_focus();
        }
        ui.data_mut(|d| d.insert_temp(key, q.clone()));
        ui.add_space(4.0);
        let typed = q.trim().to_owned();
        let q = q.to_lowercase();
        let all = crate::text::families();
        let hits: Vec<&String> = all.iter().filter(|f| f.to_lowercase().contains(&q)).collect();
        if e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            out = hits.first().map(|s| s.to_string());
            ui.close();
        }
        if hits.is_empty() && !typed.is_empty() {
            if sh.fonts.busy() {
                small(ui, "Installing…");
            } else if menu_item(ui, "Install from Google Fonts", "", None, true).clicked() {
                sh.fonts.install(vec![typed], ui.ctx());
            }
        }
        let mut area = egui::ScrollArea::vertical().max_height(360.0);
        if fresh && let Some(i) = hits.iter().position(|f| *f == current) {
            area = area.vertical_scroll_offset((i as f32 * 24.0 - 120.0).max(0.0));
        }
        area.show_rows(ui, 24.0, hits.len(), |ui, range| {
            for f in &hits[range] {
                if menu_item(ui, f, "", Some(*f == current), true).clicked() {
                    out = Some(f.to_string());
                    ui.close();
                }
            }
        });
    });
    if !egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&r)) {
        ui.data_mut(|d| d.remove::<String>(key));
    }
    out
}

fn paints(ui: &mut Ui, tab: &mut Tab, stroke: bool) {
    let list = same(&tab.ed, |n| if stroke { n.strokes.clone() } else { n.fills.clone() });
    fn of(n: &mut Node, stroke: bool) -> &mut Vec<Paint> {
        if stroke { &mut n.strokes } else { &mut n.fills }
    }
    let title = if stroke { "Stroke" } else { "Fill" };
    let mut add = false;
    section(ui, title, list.as_ref().is_some_and(Vec::is_empty), |ui| add = icon_button(ui, Icon::Plus, &format!("Add {}", title.to_lowercase()), false).clicked());
    if add {
        let mixed = list.is_none();
        tab.ed.each(|n| {
            let c = if stroke || n.text().is_some() { Color::BLACK } else { Color::hex(0xd9d9d9) };
            let l = of(n, stroke);
            if mixed {
                l.clear();
            }
            let mut p = Paint::solid(c);
            if !l.is_empty() {
                p.opacity = 0.2;
            }
            l.push(p);
        });
        return;
    }
    // A part of a text has a color of its own.
    if !stroke && let Some(e) = &tab.canvas.text && !e.range().is_empty() {
        let c = text_color(&tab.ed, &tab.canvas);
        ui.push_id("text color", |ui| {
            if let Some(new) = color_row(ui, tab, Target::Text, c, FULL) {
                let (ed, canvas) = (&mut tab.ed, &mut tab.canvas);
                if let Some((id, r)) = text_range(canvas)
                    && let Some(t) = ed.doc.node_mut(id).text_mut()
                {
                    t.restyle(r, &mut |s| s.color = Some(new));
                }
            }
        });
        return;
    }
    let Some(list) = list else {
        small(ui, "Click + to replace the mixed content");
        return;
    };
    if !stroke && tab.ed.sel.iter().any(|i| tab.ed.doc.node(*i).text().is_some_and(|t| t.runs.iter().any(|r| r.style.color.is_some()))) && text_button(ui, "Remove colors of single letters", false, Some(FULL)).clicked() {
        tab.ed.each(|n| {
            if let Some(t) = n.text_mut() {
                let all = 0..t.text.len();
                t.restyle(all, &mut |s| s.color = None);
            }
        });
    }
    let mut remove = None;
    let mut swap = None;
    for (i, p) in list.iter().enumerate().rev() {
        ui.push_id((title, i), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let target = if stroke { Target::Stroke(i) } else { Target::Fill(i) };
                swatch_button(ui, tab, target, p);
                let ed = &mut tab.ed;
                let mut set = |f: &dyn Fn(&mut Paint)| {
                    ed.each(|n| {
                        if let Some(p) = of(n, stroke).get_mut(i) {
                            f(p);
                        }
                    })
                };
                match &p.kind {
                    PaintKind::Solid(c) => {
                        if let Some(s) = text_field(ui, "Hex color", &c.to_hex(), 76.0, None)
                            && let Some(new) = Color::parse(&s)
                        {
                            set(&|p| p.kind = PaintKind::Solid(new));
                        }
                    }
                    k => {
                        let name = match k {
                            PaintKind::Gradient(g) => ["Linear", "Radial", "Angular"][g.ty as usize],
                            _ => "Image",
                        };
                        let (r, _) = ui.allocate_exact_size(vec2(76.0, ROW), Sense::hover());
                        ui.painter().text(r.left_center() + vec2(7.0, 0.0), egui::Align2::LEFT_CENTER, name, super::theme::body(12.0), theme(ui).text);
                    }
                }
                if let Some(v) = Num::new("Paint opacity", Lead::None, Some((p.opacity as f64 * 100.0).round()), 52.0).range(0.0, 100.0).unit("%").show(ui) {
                    set(&|p| p.opacity = v as f32 / 100.0);
                }
                let r = icon_button(ui, if p.visible { Icon::Eye } else { Icon::EyeClosed }, "Show or hide. Right-click for blending and order", false);
                if r.clicked() {
                    set(&|q| q.visible = !p.visible);
                }
                egui::Popup::context_menu(&r).width(170.0).show(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if list.len() > 1 {
                        if menu_item(ui, "Move up", "", Some(false), i + 1 < list.len()).clicked() && i + 1 < list.len() {
                            swap = Some((i, i + 1));
                            ui.close();
                        }
                        if menu_item(ui, "Move down", "", Some(false), i > 0).clicked() && i > 0 {
                            swap = Some((i, i - 1));
                            ui.close();
                        }
                        ui.separator();
                    }
                    for (b, name) in &Blend::ALL[1..] {
                        if menu_item(ui, name, "", Some(p.blend == *b), true).clicked() {
                            set(&|p| p.blend = *b);
                            ui.close();
                        }
                    }
                });
                if icon_button(ui, Icon::Minus, &format!("Remove {}", title.to_lowercase()), false).clicked() {
                    remove = Some(i);
                }
            });
        });
    }
    if let Some(i) = remove {
        tab.picker = None;
        tab.ed.each(|n| {
            of(n, stroke).remove(i);
        });
    }
    if let Some((a, b)) = swap {
        tab.picker = None;
        tab.ed.each(|n| of(n, stroke).swap(a, b));
    }
    if stroke && !list.is_empty() {
        stroke_style(ui, &mut tab.ed);
    }
}

fn stroke_style(ui: &mut Ui, ed: &mut Editor) {
    let open = same(ed, |n| n.is_open_path()) == Some(true);
    let corners = same(ed, |n| n.has_corners()) == Some(true);
    let sides = same(ed, |n| n.stroke.sides).flatten();
    ui.horizontal(|ui| {
        if !open {
            let names = ["Inside", "Center", "Outside"];
            let now = same(ed, |n| n.stroke.align).map_or("Mixed", |a| names[a as usize]);
            if let Some(i) = select(ui, "Stroke position", None, now, &names, HALF) {
                ed.each(|n| n.stroke.align = [StrokeAlign::Inside, StrokeAlign::Center, StrokeAlign::Outside][i]);
            }
        }
        let v = if sides.is_some() { None } else { same(ed, |n| round(n.stroke.weight)) };
        if let Some(v) = Num::new("Stroke weight", Lead::Icon(Icon::Equal), v, HALF).at_least(0.0).show(ui) {
            ed.each(|n| (n.stroke.weight, n.stroke.sides) = (v, None));
        }
        if corners && icon_button(ui, Icon::Maximize, "Weight of every side", sides.is_some()).clicked() {
            let on = sides.is_none();
            ed.each(|n| n.stroke.sides = on.then_some([n.stroke.weight; 4]));
        }
    });
    if let Some(s) = sides.filter(|_| corners) {
        for pair in [[(3, "Left weight", "L"), (1, "Right weight", "R")], [(0, "Top weight", "T"), (2, "Bottom weight", "B")]] {
            ui.horizontal(|ui| {
                for (i, label, sign) in pair {
                    if let Some(v) = Num::new(label, Lead::Text(sign), Some(round(s[i])), HALF).at_least(0.0).show(ui) {
                        ed.each(|n| {
                            if let Some(s) = &mut n.stroke.sides {
                                s[i] = v;
                            }
                        });
                    }
                }
            });
        }
    }
    ui.horizontal(|ui| {
        let now = same(ed, |n| n.stroke.join).map(|j| j as usize);
        if let Some(i) = segments(ui, now, &[(Icon::Square, "Miter join"), (Icon::SquareRoundCorner, "Round join"), (Icon::Octagon, "Bevel join")], HALF) {
            ed.each(|n| n.stroke.join = [Join::Miter, Join::Round, Join::Bevel][i]);
        }
        let names = ["Butt cap", "Round cap", "Square cap"];
        let now = same(ed, |n| n.stroke.cap).map_or("Mixed", |c| names[c as usize]);
        if let Some(i) = select(ui, "Ends of lines and dashes", None, now, &names, HALF) {
            ed.each(|n| n.stroke.cap = [Cap::Butt, Cap::Round, Cap::Square][i]);
        }
    });
    ui.horizontal(|ui| {
        if let Some(v) = Num::new("Dash", Lead::Icon(Icon::Ellipsis), same(ed, |n| round(n.stroke.dash)), HALF).at_least(0.0).show(ui) {
            ed.each(|n| {
                n.stroke.dash = v;
                if n.stroke.gap == 0.0 {
                    n.stroke.gap = v;
                }
            });
        }
        if let Some(v) = Num::new("Dash gap", Lead::Icon(Icon::Space), same(ed, |n| round(n.stroke.gap)), HALF).at_least(0.0).show(ui) {
            ed.each(|n| n.stroke.gap = v);
        }
    });
    if open {
        let names = ["None", "Line arrow", "Triangle arrow", "Circle", "Square"];
        let all = [Tip::None, Tip::Arrow, Tip::Triangle, Tip::Circle, Tip::Square];
        ui.horizontal(|ui| {
            for (start, label, icon) in [(true, "Start point", Icon::ArrowLeft), (false, "End point", Icon::ArrowRight)] {
                let now = same(ed, |n| if start { n.stroke.start } else { n.stroke.end }).map_or("Mixed", |t| names[t as usize]);
                if let Some(i) = select(ui, label, Some(icon), now, &names, 105.0) {
                    ed.each(|n| if start { n.stroke.start = all[i] } else { n.stroke.end = all[i] });
                }
            }
        });
    }
}

fn effects(ui: &mut Ui, tab: &mut Tab) {
    let list = same(&tab.ed, |n| n.effects.clone());
    let mut add = false;
    section(ui, "Effects", list.as_ref().is_some_and(Vec::is_empty), |ui| add = icon_button(ui, Icon::Plus, "Add effect", false).clicked());
    if add {
        let mixed = list.is_none();
        tab.ed.each(|n| {
            if mixed {
                n.effects.clear();
            }
            n.effects.push(Effect::new(EffectKind::DropShadow));
        });
        return;
    }
    let Some(list) = list else {
        small(ui, "Click + to replace the mixed content");
        return;
    };
    let kinds = [EffectKind::DropShadow, EffectKind::InnerShadow, EffectKind::LayerBlur, EffectKind::BackgroundBlur];
    let names = ["Drop shadow", "Inner shadow", "Layer blur", "Background blur"];
    let mut remove = None;
    for (i, e) in list.iter().enumerate() {
        ui.push_id(("effect", i), |ui| {
            let mut new = *e;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if let Some(k) = select(ui, "Effect", None, names[e.kind as usize], &names, 160.0) {
                    new.kind = kinds[k];
                }
                if icon_button(ui, if e.visible { Icon::Eye } else { Icon::EyeClosed }, "Show or hide", false).clicked() {
                    new.visible = !e.visible;
                }
                if icon_button(ui, Icon::Minus, "Remove effect", false).clicked() {
                    remove = Some(i);
                }
            });
            let shadow = matches!(e.kind, EffectKind::DropShadow | EffectKind::InnerShadow);
            if shadow {
                ui.horizontal(|ui| {
                    if let Some(v) = Num::new("Shadow X", Lead::Text("X"), Some(round(e.x)), HALF).show(ui) {
                        new.x = v;
                    }
                    if let Some(v) = Num::new("Shadow Y", Lead::Text("Y"), Some(round(e.y)), HALF).show(ui) {
                        new.y = v;
                    }
                });
            }
            ui.horizontal(|ui| {
                if let Some(v) = Num::new("Blur", Lead::Icon(Icon::Droplets), Some(round(e.blur)), HALF).at_least(0.0).show(ui) {
                    new.blur = v;
                }
                if shadow && let Some(v) = Num::new("Spread", Lead::Icon(Icon::Expand), Some(round(e.spread)), HALF).show(ui) {
                    new.spread = v;
                }
            });
            if shadow && let Some(c) = color_row(ui, tab, Target::Effect(i), e.color, FULL) {
                new.color = c;
            }
            if new != *e {
                tab.ed.each(|n| n.effects[i] = new);
            }
        });
        ui.add_space(4.0);
    }
    if let Some(i) = remove {
        tab.picker = None;
        tab.ed.each(|n| {
            n.effects.remove(i);
        });
    }
}

fn grids(ui: &mut Ui, tab: &mut Tab) {
    let list = same(&tab.ed, |n| n.grids.clone());
    let mut add = false;
    section(ui, "Layout guides", list.as_ref().is_some_and(Vec::is_empty), |ui| add = icon_button(ui, Icon::Plus, "Add layout guide", false).clicked());
    if add {
        tab.ed.each(|n| n.grids.push(LayoutGrid::new(if n.grids.is_empty() { GridKind::Columns } else { GridKind::Grid })));
        return;
    }
    let mut remove = None;
    for (i, g) in list.unwrap_or_default().iter().enumerate() {
        ui.push_id(("guide", i), |ui| {
            let mut new = *g;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let names = ["Grid", "Columns", "Rows"];
                if let Some(k) = select(ui, "Kind of guide", None, names[g.kind as usize], &names, 160.0) {
                    new.kind = [GridKind::Grid, GridKind::Columns, GridKind::Rows][k];
                }
                if icon_button(ui, if g.visible { Icon::Eye } else { Icon::EyeClosed }, "Show or hide", false).clicked() {
                    new.visible = !g.visible;
                }
                if icon_button(ui, Icon::Minus, "Remove layout guide", false).clicked() {
                    remove = Some(i);
                }
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if g.kind == GridKind::Grid {
                    if let Some(v) = Num::new("Cell size", Lead::Text("S"), Some(g.size), HALF).at_least(1.0).show(ui) {
                        new.size = v;
                    }
                    return;
                }
                let w = (FULL - 8.0) / 3.0;
                if let Some(v) = Num::new("Count", Lead::Text("N"), Some(g.count as f64), w).range(1.0, 200.0).show(ui) {
                    new.count = v.round() as u32;
                }
                if let Some(v) = Num::new("Gutter", Lead::Text("G"), Some(g.gutter), w).at_least(0.0).show(ui) {
                    new.gutter = v;
                }
                if let Some(v) = Num::new("Margin", Lead::Text("M"), Some(g.margin), w).at_least(0.0).show(ui) {
                    new.margin = v;
                }
            });
            if let Some(c) = color_row(ui, tab, Target::Grid(i), g.color, FULL) {
                new.color = c;
            }
            if new != *g {
                tab.ed.each(|n| n.grids[i] = new);
            }
        });
        ui.add_space(4.0);
    }
    if let Some(i) = remove {
        tab.picker = None;
        tab.ed.each(|n| {
            n.grids.remove(i);
        });
    }
}

fn component(ui: &mut Ui, tab: &mut Tab, cmds: &mut Vec<Cmd>) {
    let Some(root) = tab.ed.single().and_then(|n| tab.ed.doc.instance_root(n.id)) else { return };
    let Role::Instance(main) = tab.ed.doc.node(root).role else { return };
    section(ui, "Instance", false, |_| {});
    let name = tab.ed.doc.get(main).map(|n| n.name.clone());
    small(ui, &name.map_or("The main component was deleted".into(), |n| format!("Main component: {n}")));
    for c in [Cmd::MainComponent, Cmd::ResetInstance, Cmd::Detach] {
        if text_button(ui, entry(c).name, false, Some(FULL)).clicked() {
            cmds.push(c);
        }
    }
}

fn exports(ui: &mut Ui, tab: &mut Tab, jobs: &mut Vec<(Id, Export)>) {
    let ed = &mut tab.ed;
    let on_page = ed.sel.is_empty();
    let ids = if on_page { vec![ed.page] } else { ed.sel.clone() };
    let first = ed.doc.node(ids[0]).exports.clone();
    let list = ids.iter().all(|i| ed.doc.node(*i).exports == first).then_some(first);
    let mut new = list.clone().unwrap_or_default();
    let mut add = false;
    section(ui, "Export", list.as_ref().is_some_and(Vec::is_empty), |ui| add = icon_button(ui, Icon::Plus, "Add export", false).clicked());
    if add {
        let scale = new.last().map_or(1.0, |e| e.scale + 1.0);
        new.push(Export { scale, suffix: if scale == 1.0 { String::new() } else { format!("@{}x", trim(scale)) }, format: Format::Png });
    } else if list.is_none() {
        small(ui, "Click + to replace the mixed content");
    }
    let mut remove = None;
    for (i, e) in new.iter_mut().enumerate() {
        ui.push_id(("export", i), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let vector = matches!(e.format, Format::Svg | Format::Pdf);
                ui.add_enabled_ui(!vector, |ui| {
                    if let Some(v) = Num::new("Export scale", Lead::None, Some(if vector { 1.0 } else { e.scale }), 48.0).range(0.01, 20.0).unit("x").show(ui) {
                        e.scale = v;
                    }
                });
                if let Some(s) = text_field(ui, "Suffix", &e.suffix, 66.0, Some("Suffix")) {
                    e.suffix = s;
                }
                let names = ["PNG", "JPG", "SVG", "PDF"];
                if let Some(k) = select(ui, "Format", None, names[e.format as usize], &names, 66.0) {
                    e.format = [Format::Png, Format::Jpg, Format::Svg, Format::Pdf][k];
                }
                if icon_button(ui, Icon::Minus, "Remove export", false).clicked() {
                    remove = Some(i);
                }
            });
        });
    }
    if let Some(i) = remove {
        new.remove(i);
    }
    if add || list.is_some_and(|l| l != new) {
        for id in &ids {
            ed.doc.node_mut(*id).exports.clone_from(&new);
        }
    }
    if !new.is_empty() {
        let label = if ids.len() == 1 { format!("Export {}", ed.doc.node(ids[0]).name) } else { format!("Export {} layers", ids.len()) };
        let label: String = if label.chars().count() > 32 { label.chars().take(31).chain(['…']).collect() } else { label };
        if text_button(ui, &label, false, Some(FULL)).clicked() {
            jobs.extend(ids.iter().flat_map(|i| new.iter().map(|e| (*i, e.clone()))));
        }
    }

}
