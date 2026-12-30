//! The main menu, the menu of the right mouse button and the list of shortcuts.

use egui::{Ui, containers::menu::SubMenuButton};

use super::commands::{ALL, Cmd, entry, keys};
use super::theme::theme;
use super::widgets::*;
use crate::editor::{Editor, Order};
use crate::io::Settings;
use crate::model::*;

fn item(ui: &mut Ui, cmd: Cmd, on: bool, checked: Option<bool>, cmds: &mut Vec<Cmd>) {
    if menu_item(ui, entry(cmd).name, &keys(cmd), checked, on).clicked() {
        cmds.push(cmd);
        ui.close();
    }
}

fn line(ui: &mut Ui) {
    let t = theme(ui);
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 7.0), egui::Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, egui::Stroke::new(1.0, t.border));
}

pub fn main_menu(ui: &mut Ui, s: &Settings, cmds: &mut Vec<Cmd>) {
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.spacing_mut().button_padding = egui::vec2(8.0, 4.0);
    for group in ["File", "Edit", "Select", "View", "Object", "Arrange", "Text", "Help"] {
        SubMenuButton::new(group).ui(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
    ui.spacing_mut().button_padding = egui::vec2(8.0, 4.0);
            ui.set_min_width(230.0);
            ui.set_max_width(260.0);
            egui::ScrollArea::vertical().max_height(620.0).show(ui, |ui| {
                for e in ALL.iter().filter(|e| e.group == group) {
                    let checked = match e.cmd {
                        Cmd::PixelGrid => Some(s.pixel_grid),
                        Cmd::LayoutGrids => Some(s.layout_grids),
                        Cmd::Rulers => Some(s.rulers),
                        Cmd::SnapObjects => Some(s.snap_objects),
                        Cmd::SnapPixels => Some(s.snap_pixels),
                        _ if group == "View" => Some(false),
                        _ => None,
                    };
                    item(ui, e.cmd, true, checked, cmds);
                }
            });
        });
    }
}

pub fn context(ui: &mut Ui, ed: &mut Editor, under: &[Id], cmds: &mut Vec<Cmd>) {
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.spacing_mut().button_padding = egui::vec2(8.0, 4.0);
    if ed.sel.is_empty() {
        for c in [Cmd::Paste, Cmd::SelectAll] {
            item(ui, c, true, None, cmds);
        }
        line(ui);
        for c in [Cmd::ZoomFit, Cmd::Rulers, Cmd::HidePanels, Cmd::QuickActions] {
            item(ui, c, true, None, cmds);
        }
        return;
    }
    let n = ed.doc.node(ed.sel[0]).clone();
    let one = ed.sel.len() == 1;
    let inner = ed.sel.iter().any(|s| ed.doc.in_instance(*s));
    for c in [Cmd::Copy, Cmd::Paste, Cmd::PasteHere] {
        item(ui, c, true, None, cmds);
    }
    SubMenuButton::new("Copy/paste as").ui(ui, |ui| {
        for c in [Cmd::CopySvg, Cmd::CopyPng, Cmd::CopyProps, Cmd::PasteProps] {
            item(ui, c, true, None, cmds);
        }
    });
    if under.len() > 1 {
        SubMenuButton::new("Select layer").ui(ui, |ui| {
            for id in under.iter().filter(|i| ed.doc.has(**i)) {
                if menu_item(ui, &ed.doc.node(*id).name.clone(), "", Some(ed.is_selected(*id)), true).clicked() {
                    ed.sel = vec![*id];
                    ui.close();
                }
            }
        });
    }
    line(ui);
    item(ui, Cmd::Order(Order::Front), !inner, None, cmds);
    item(ui, Cmd::Order(Order::Back), !inner, None, cmds);
    line(ui);
    item(ui, Cmd::Group, !inner, None, cmds);
    item(ui, Cmd::FrameSelection, !inner, None, cmds);
    item(ui, Cmd::Ungroup, !inner && n.is_container(), None, cmds);
    item(ui, Cmd::AutoLayout, !inner, None, cmds);
    line(ui);
    if ed.doc.instance_root(n.id).is_some() {
        for c in [Cmd::MainComponent, Cmd::ResetInstance, Cmd::Detach] {
            item(ui, c, true, None, cmds);
        }
    } else {
        item(ui, Cmd::Component, n.role == Role::None || !one, None, cmds);
    }
    item(ui, Cmd::Mask, true, None, cmds);
    SubMenuButton::new("Boolean").ui(ui, |ui| {
        for op in [BoolOp::Union, BoolOp::Subtract, BoolOp::Intersect, BoolOp::Exclude] {
            item(ui, Cmd::Bool(op), !inner && (!one || matches!(n.kind, Kind::Boolean(_))), None, cmds);
        }
    });
    item(ui, Cmd::Flatten, !inner, None, cmds);
    item(ui, Cmd::OutlineStroke, !inner && n.stroke_width() > 0.0, None, cmds);
    line(ui);
    for c in [Cmd::ShowHide, Cmd::LockUnlock, Cmd::FlipH, Cmd::FlipV] {
        item(ui, c, true, None, cmds);
    }
    line(ui);
    item(ui, Cmd::ExportSelection, true, None, cmds);
    item(ui, Cmd::Delete, true, None, cmds);
}

pub fn shortcuts(ctx: &egui::Context, open: &mut bool) {
    egui::Window::new("Keyboard shortcuts").open(open).collapsible(false).resizable(false).default_pos(egui::pos2(300.0, 100.0)).show(ctx, |ui| {
        ui.set_width(640.0);
        ui.spacing_mut().item_spacing.y = 1.0;
        egui::ScrollArea::vertical().max_height(520.0).show(ui, |ui| {
            ui.columns(2, |cols| {
                for (i, groups) in [["Tools", "Edit", "Select", "View"], ["File", "Object", "Arrange", "Text"]].iter().enumerate() {
                    for g in groups {
                        let ui = &mut cols[i];
                        ui.label(egui::RichText::new(*g).font(super::theme::bold(12.0)));
                        for e in ALL.iter().filter(|e| e.group == *g && !e.keys.is_empty()) {
                            ui.horizontal(|ui| {
                                ui.label(e.name);
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.add_space(12.0);
                                    small(ui, &keys(e.cmd));
                                });
                            });
                        }
                        ui.add_space(10.0);
                    }
                }
            });
        });
    });
}
