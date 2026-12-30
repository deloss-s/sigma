//! The list of files.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use egui::{Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, vec2};
use lucide_icons::Icon;

use super::app::Shared;
use super::commands::Cmd;
use super::theme::{body, bold, theme};
use super::widgets::*;
use crate::io;

#[derive(Default)]
pub struct Home {
    files: Option<Vec<(PathBuf, SystemTime)>>,
    pictures: HashMap<PathBuf, (SystemTime, Option<egui::TextureHandle>)>,
}

impl Home {
    pub fn refresh(&mut self) {
        self.files = None;
    }
}

fn find(recent: &[PathBuf]) -> Vec<(PathBuf, SystemTime)> {
    let drafts = std::fs::read_dir(io::data_dir().join("Drafts")).into_iter().flatten().flatten().map(|e| e.path());
    let mut all: Vec<PathBuf> = drafts.filter(|p| p.extension().is_some_and(|e| e == io::EXT)).collect();
    all.extend(recent.iter().filter(|p| !all.contains(p)).cloned().collect::<Vec<_>>());
    let mut out: Vec<_> = all.into_iter().filter_map(|p| Some((p.clone(), std::fs::metadata(&p).ok()?.modified().ok()?))).collect();
    out.sort_by_key(|f| std::cmp::Reverse(f.1));
    out
}

fn ago(t: SystemTime) -> String {
    let s = t.elapsed().map_or(0, |d| d.as_secs());
    let (n, unit) = match s {
        0..60 => return "Edited just now".into(),
        60..3600 => (s / 60, "minute"),
        3600..86400 => (s / 3600, "hour"),
        86400..2592000 => (s / 86400, "day"),
        _ => (s / 2592000, "month"),
    };
    format!("Edited {n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

fn reveal(p: &Path) {
    let mut c = if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("open");
        c.arg("-R").arg(p);
        c
    } else {
        let mut c = std::process::Command::new("explorer");
        c.arg(format!("/select,{}", p.display()));
        c
    };
    let _ = c.spawn();
}

pub fn show(ui: &mut Ui, home: &mut Home, sh: &mut Shared, open: &mut Option<PathBuf>, cmds: &mut Vec<Cmd>) {
    let t = theme(ui);
    let files = home.files.get_or_insert_with(|| find(&sh.settings.recent)).clone();
    let mut refresh = false;
    let mut loaded = false;
    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(40, 28)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Files").font(bold(22.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if text_button(ui, "New design file", true, None).clicked() {
                    cmds.push(Cmd::New);
                }
                if text_button(ui, "Open…", false, None).clicked() {
                    cmds.push(Cmd::Open);
                }
                if icon_button(ui, if ui.visuals().dark_mode { Icon::Sun } else { Icon::Moon }, "Light or dark theme", false).clicked() {
                    cmds.push(Cmd::Theme);
                }
            });
        });
        ui.add_space(18.0);
        if files.is_empty() {
            ui.add_space(120.0);
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new("No files yet").font(bold(15.0)));
                small(ui, "Make a new one, or drop a Sigma file, an SVG or a picture here.");
            });
            return;
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let gap = 20.0;
            let cols = ((ui.available_width() + gap) / (240.0 + gap)).floor().max(1.0);
            let w = ((ui.available_width() + gap) / cols - gap).floor().min(340.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(gap, gap);
                for (path, time) in &files {
                    let (rect, r) = ui.allocate_exact_size(vec2(w, w * 0.62 + 50.0), Sense::click());
                    let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("File {name}")));
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    let pic = Rect::from_min_size(rect.min, vec2(w, w * 0.62));
                    ui.painter().rect_filled(rect, 8.0, t.panel);
                    ui.painter().rect_filled(pic, egui::CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 }, t.field);
                    let fresh = home.pictures.get(path).is_some_and(|p| p.0 == *time);
                    // One in a frame, so that the window opens at once.
                    if !fresh && !loaded {
                        loaded = true;
                        let tex = io::read_preview(path).map(|img| {
                            let img = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], &img);
                            ui.ctx().load_texture("preview", img, egui::TextureOptions::LINEAR)
                        });
                        home.pictures.insert(path.clone(), (*time, tex));
                        ui.ctx().request_repaint();
                    }
                    if let Some((_, Some(tex))) = home.pictures.get(path) {
                        // All of it, with room around.
                        let s = tex.resolution_vec2();
                        let k = (pic.width() / s.x).min(pic.height() / s.y);
                        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                        ui.painter().image(tex.id(), Rect::from_center_size(pic.center(), s * k), uv, Color32::WHITE);
                    } else if fresh {
                        icon_text(ui, pic.center(), Icon::File, 28.0, t.faint);
                    }
                    ui.painter().rect_stroke(rect, 8.0, Stroke::new(if r.hovered() { 2.0 } else { 1.0 }, if r.hovered() { t.accent } else { t.border }), StrokeKind::Inside);
                    let mut job = egui::text::LayoutJob::simple_singleline(name.clone(), bold(12.5), t.text);
                    job.wrap = egui::text::TextWrapping::truncate_at_width(w - 24.0);
                    ui.painter().galley(pic.left_bottom() + vec2(12.0, 9.0), ui.painter().layout_job(job), t.text);
                    ui.painter().text(pic.left_bottom() + vec2(12.0, 28.0), egui::Align2::LEFT_TOP, ago(*time), body(11.0), t.muted);
                    if r.clicked() {
                        *open = Some(path.clone());
                    }
                    egui::Popup::context_menu(&r).width(180.0).show(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        if menu_item(ui, "Open", "", None, true).clicked() {
                            *open = Some(path.clone());
                            ui.close();
                        }
                        if menu_item(ui, "Duplicate", "", None, true).clicked() {
                            let to = io::free_path(path.parent().unwrap_or(Path::new(".")), &format!("{name} copy"), io::EXT);
                            match std::fs::copy(path, &to) {
                                Ok(_) => sh.settings.remember(&to),
                                Err(e) => sh.fail(format!("Cannot copy the file: {e}")),
                            }
                            refresh = true;
                            ui.close();
                        }
                        if menu_item(ui, if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in Explorer" }, "", None, true).clicked() {
                            reveal(path);
                            ui.close();
                        }
                        if menu_item(ui, "Move to Trash", "", None, true).clicked() {
                            match trash::delete(path) {
                                Ok(()) => {
                                    sh.settings.recent.retain(|p| p != path);
                                    sh.settings.save();
                                    sh.say(format!("{name} is in the Trash"));
                                }
                                Err(e) => sh.fail(format!("Cannot move the file to the Trash: {e}")),
                            }
                            refresh = true;
                            ui.close();
                        }
                    });
                }
            });
        });
    });
    if refresh {
        home.refresh();
    }
}
