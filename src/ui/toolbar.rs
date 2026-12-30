//! The tools, at the bottom of the canvas.

use egui::{Align2, Stroke, Ui, vec2};
use lucide_icons::Icon;

use super::app::Tab;
use super::canvas::Tool;
use super::commands::{Cmd, entry, keys};
use super::theme::theme;
use super::widgets::*;

const GROUPS: &[&[(Tool, Icon)]] = &[
    &[(Tool::Move, Icon::MousePointer2), (Tool::Hand, Icon::Hand), (Tool::Scale, Icon::Scaling)],
    &[(Tool::Frame, Icon::Frame)],
    &[(Tool::Rect, Icon::Square), (Tool::Line, Icon::Slash), (Tool::Arrow, Icon::MoveUpRight), (Tool::Ellipse, Icon::Circle), (Tool::Polygon, Icon::Triangle), (Tool::Star, Icon::Star)],
    &[(Tool::Pen, Icon::PenTool), (Tool::Pencil, Icon::Pencil)],
    &[(Tool::Text, Icon::Type)],
];

pub fn show(ui: &mut Ui, tab: &mut Tab, cmds: &mut Vec<Cmd>) {
    let t = theme(ui);
    let rect = tab.canvas.rect;
    let area = egui::Area::new(ui.scope_id().with("toolbar")).order(egui::Order::Middle).pivot(Align2::CENTER_BOTTOM).fixed_pos(rect.center_bottom() - vec2(0.0, 14.0));
    area.show(ui.ctx(), |ui| {
        let shadow = egui::epaint::Shadow { offset: [0, 2], blur: 14, spread: 0, color: egui::Color32::from_black_alpha(45) };
        egui::Frame::NONE.fill(t.panel).stroke(Stroke::new(1.0, t.border)).corner_radius(13.0).shadow(shadow).inner_margin(6.0).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                if tab.canvas.vec.is_some() {
                    for (tool, icon, tip) in [(Tool::Move, Icon::MousePointer2, "Move points"), (Tool::Pen, Icon::PenTool, "Add points")] {
                        if tool_button(ui, icon, tip, tab.canvas.tool == tool) {
                            cmds.push(Cmd::Tool(tool));
                        }
                    }
                    if text_button(ui, "Done", true, None).clicked() {
                        tab.canvas.tool = Tool::Move;
                        tab.canvas.end_vec(&mut tab.ed);
                    }
                    return;
                }
                for (i, g) in GROUPS.iter().enumerate() {
                    // The button of a group shows the tool that was used last.
                    let slot = ui.scope_id().with(("last tool", i));
                    if let Some(k) = g.iter().position(|x| x.0 == tab.canvas.tool) {
                        ui.data_mut(|d| d.insert_temp(slot, k));
                    }
                    let k = ui.data(|d| d.get_temp::<usize>(slot)).unwrap_or(0);
                    let (tool, icon) = g[k];
                    let e = entry(Cmd::Tool(tool));
                    if tool_button(ui, icon, &format!("{} {}", e.name, keys(e.cmd)), tab.canvas.tool == tool) {
                        cmds.push(e.cmd);
                    }
                    let first = entry(Cmd::Tool(g[0].0)).name;
                    if g.len() > 1 {
                        let r = icon_button_sized(ui, Icon::ChevronDown, &format!("More: {first}"), false, vec2(14.0, 32.0), 10.0);
                        egui::Popup::menu(&r).align(egui::RectAlign::TOP_START).width(190.0).show(|ui| {
                            for (tool, _) in *g {
                                let e = entry(Cmd::Tool(*tool));
                                if menu_item(ui, e.name, &keys(e.cmd), Some(*tool == tab.canvas.tool), true).clicked() {
                                    cmds.push(e.cmd);
                                    ui.close();
                                }
                            }
                            if i == 2 && menu_item(ui, "Image…", &keys(Cmd::PlaceImage), Some(false), true).clicked() {
                                cmds.push(Cmd::PlaceImage);
                                ui.close();
                            }
                        });
                    }
                }
                ui.add_space(2.0);
                let (r, _) = ui.allocate_exact_size(vec2(1.0, 32.0), egui::Sense::hover());
                ui.painter().vline(r.center().x, r.y_range().shrink(4.0), Stroke::new(1.0, t.border));
                ui.add_space(2.0);
                if tool_button(ui, Icon::Command, &format!("Search actions {}", keys(Cmd::QuickActions)), false) {
                    cmds.push(Cmd::QuickActions);
                }
            });
        });
    });
}

fn tool_button(ui: &mut Ui, icon: Icon, tip: &str, on: bool) -> bool {
    let t = theme(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(32.0, 32.0), egui::Sense::click());
    let label = tip.to_owned();
    r.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    if on || r.hovered() {
        ui.painter().rect_filled(rect, 8.0, if on { t.accent } else { t.hover });
    }
    icon_text(ui, rect.center(), icon, 17.0, if on { egui::Color32::WHITE } else { t.text });
    r.on_hover_text(tip).clicked()
}
