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
    /// The folder that is open, or all files.
    pub folder: Option<String>,
    /// The page of settings is open instead of the files.
    pub settings: bool,
    rename: Option<String>,
    /// To be named from the next frame on: the click that made it would take the focus from the field.
    fresh: Option<String>,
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

/// A line of the list on the left. Files can be dropped on it.
fn row(ui: &mut Ui, icon: Icon, label: &str, name: &str, count: Option<usize>, active: bool) -> egui::Response {
    let t = theme(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let over = r.dnd_hover_payload::<PathBuf>().is_some() && count.is_some();
    if active || over || r.hovered() {
        ui.painter().rect_filled(rect, 6.0, if active || over { t.accent_soft } else { t.hover });
    }
    icon_text(ui, Pos2::new(rect.left() + 17.0, rect.center().y), icon, 15.0, if active { t.accent } else { t.muted });
    let mut job = egui::text::LayoutJob::simple_singleline(name.to_owned(), body(12.5), t.text);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 66.0);
    let g = ui.painter().layout_job(job);
    ui.painter().galley(Pos2::new(rect.left() + 34.0, rect.center().y - g.size().y / 2.0), g, t.text);
    if let Some(n) = count.filter(|n| *n > 0) {
        ui.painter().text(rect.right_center() - vec2(10.0, 0.0), egui::Align2::RIGHT_CENTER, n, body(11.0), t.muted);
    }
    r
}

fn new_folder(home: &mut Home, sh: &mut Shared) -> String {
    let name = sh.settings.add_folder("New folder");
    home.fresh = Some(name.clone());
    name
}

fn sidebar(ui: &mut Ui, home: &mut Home, sh: &mut Shared) {
    let t = theme(ui);
    ui.spacing_mut().item_spacing.y = 2.0;
    let bottom = 46.0;
    egui::ScrollArea::vertical().max_height(ui.available_height() - bottom).auto_shrink([false, false]).show(ui, |ui| {
        let r = row(ui, Icon::LayoutGrid, "All files", "All files", None, home.folder.is_none() && !home.settings);
        if r.clicked() {
            home.settings = false;
            home.folder = None;
        }
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            small(ui, "Folders");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, Icon::FolderPlus, "New folder", false).clicked() {
                    home.settings = false;
                    home.folder = Some(new_folder(home, sh));
                }
            });
        });
        let files = home.files.clone().unwrap_or_default();
        for f in sh.settings.folders.clone() {
            if home.rename.as_deref() == Some(&*f.name) {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
                if let Some(done) = ui.push_id("folder", |ui| rename(ui, rect.shrink2(vec2(0.0, 3.0)), &f.name)).inner {
                    home.rename = None;
                    if let Some(n) = done {
                        let new = sh.settings.rename_folder(&f.name, &n);
                        if home.folder.as_deref() == Some(&*f.name) {
                            home.folder = Some(new);
                        }
                    }
                }
                continue;
            }
            let count = files.iter().filter(|x| f.files.contains(&x.0)).count();
            let open = home.folder.as_deref() == Some(&*f.name);
            let r = row(ui, if open { Icon::FolderOpen } else { Icon::Folder }, &format!("Folder {}", f.name), &f.name, Some(count), open);
            if r.clicked() {
                home.settings = false;
                home.folder = Some(f.name.clone());
            }
            if r.double_clicked() {
                home.rename = Some(f.name.clone());
            }
            if let Some(p) = r.dnd_release_payload::<PathBuf>() {
                sh.settings.put_in(&p, Some(&f.name));
            }
            folder_menu(&r, &f.name, home, sh);
        }
    });
    let place = Rect::from_min_max(Pos2::new(ui.max_rect().left(), ui.max_rect().bottom() - 30.0), ui.max_rect().right_bottom());
    ui.painter().hline(ui.max_rect().x_range(), place.top() - 8.0, Stroke::new(1.0, t.border));
    let r = ui.scope_builder(egui::UiBuilder::new().max_rect(place), |ui| row(ui, Icon::Settings, "Settings", "Settings", None, home.settings)).inner;
    if r.clicked() {
        home.settings = true;
        home.folder = None;
    }
}

fn settings_page(ui: &mut Ui, sh: &mut Shared) {
    let t = theme(ui);
    let page = ui.max_rect();
    ui.label(egui::RichText::new("Settings").font(bold(22.0)));
    ui.add_space(22.0);
    ui.label(egui::RichText::new("Theme").font(bold(13.0)));
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        for (icon, label, about, dark) in [(Icon::Monitor, "Auto", "Like the system", None), (Icon::Sun, "Light", "Always light", Some(false)), (Icon::Moon, "Dark", "Always dark", Some(true))] {
            let (rect, r) = ui.allocate_exact_size(vec2(170.0, 60.0), Sense::click());
            let on = sh.settings.dark == dark;
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, format!("Theme {label}")));
            ui.painter().rect_filled(rect, 8.0, if on { t.accent_soft } else if r.hovered() { t.hover } else { t.field });
            if on {
                ui.painter().rect_stroke(rect, 8.0, Stroke::new(1.5, t.accent), StrokeKind::Inside);
            }
            icon_text(ui, Pos2::new(rect.left() + 26.0, rect.center().y), icon, 18.0, if on { t.accent } else { t.muted });
            ui.painter().text(rect.left_top() + vec2(48.0, 14.0), egui::Align2::LEFT_TOP, label, bold(12.5), t.text);
            ui.painter().text(rect.left_top() + vec2(48.0, 32.0), egui::Align2::LEFT_TOP, about, body(11.0), t.muted);
            if r.clicked() {
                sh.settings.dark = dark;
                sh.settings.save();
                super::app::apply_theme(ui.ctx(), &sh.settings);
            }
        }
    });
    ui.add_space(26.0);
    let height = (page.bottom() - 40.0 - ui.cursor().top() - 90.0).max(60.0);
    if let Some(e) = sh.fonts.settings(ui, height) {
        sh.fail(e);
    }
    let version = Rect::from_min_max(Pos2::new(page.left(), page.bottom() - 18.0), page.right_bottom());
    ui.scope_builder(egui::UiBuilder::new().max_rect(version), |ui| small(ui, concat!("Sigma ", env!("CARGO_PKG_VERSION"))));
}

fn folder_menu(r: &egui::Response, name: &str, home: &mut Home, sh: &mut Shared) {
    egui::Popup::context_menu(r).width(170.0).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if menu_item(ui, "Rename folder", "", None, true).clicked() {
            home.rename = Some(name.to_owned());
            ui.close();
        }
        if menu_item(ui, "Delete folder", "", None, true).clicked() {
            sh.settings.folders.retain(|f| f.name != name);
            sh.settings.save();
            sh.say(format!("The folder {name} is gone. Its files are still in All files."));
            if home.folder.as_deref() == Some(name) {
                home.folder = None;
            }
            ui.close();
        }
    });
}

/// Folders above the files, to open and to drop files on.
fn tiles(ui: &mut Ui, home: &mut Home, sh: &mut Shared, files: &[(PathBuf, SystemTime)]) {
    let t = theme(ui);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, 12.0);
        for f in sh.settings.folders.clone() {
            let (rect, r) = ui.allocate_exact_size(vec2(200.0, 52.0), Sense::click());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Open folder {}", f.name)));
            let hot = r.hovered() || r.dnd_hover_payload::<PathBuf>().is_some();
            ui.painter().rect_filled(rect, 8.0, if hot { t.hover } else { t.field });
            icon_text(ui, Pos2::new(rect.left() + 24.0, rect.center().y), Icon::Folder, 18.0, t.accent);
            let mut job = egui::text::LayoutJob::simple_singleline(f.name.clone(), bold(12.5), t.text);
            job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 56.0);
            ui.painter().galley(rect.left_top() + vec2(44.0, 10.0), ui.painter().layout_job(job), t.text);
            let n = files.iter().filter(|x| f.files.contains(&x.0)).count();
            let count = if n == 1 { "1 file".into() } else { format!("{n} files") };
            ui.painter().text(rect.left_top() + vec2(44.0, 28.0), egui::Align2::LEFT_TOP, count, body(11.0), t.muted);
            if r.clicked() {
                home.folder = Some(f.name.clone());
            }
            if let Some(p) = r.dnd_release_payload::<PathBuf>() {
                sh.settings.put_in(&p, Some(&f.name));
            }
            folder_menu(&r, &f.name, home, sh);
        }
    });
    ui.add_space(20.0);
}

pub fn show(ui: &mut Ui, home: &mut Home, sh: &mut Shared, open: &mut Option<PathBuf>, cmds: &mut Vec<Cmd>) {
    let t = theme(ui);
    if home.fresh.is_some() {
        home.rename = home.fresh.take();
    }
    let all = home.files.get_or_insert_with(|| find(&sh.settings.recent)).clone();
    let side = egui::Frame::NONE.fill(t.panel).inner_margin(egui::Margin::symmetric(10, 14));
    egui::Panel::left("folders").exact_size(220.0).resizable(false).frame(side).show(ui, |ui| sidebar(ui, home, sh));
    if home.settings {
        egui::Frame::NONE.inner_margin(egui::Margin::symmetric(40, 28)).show(ui, |ui| settings_page(ui, sh));
        return;
    }
    let folder = home.folder.clone();
    let files: Vec<_> = all.iter().filter(|f| folder.is_none() || sh.settings.folder_of(&f.0) == folder.as_deref()).cloned().collect();
    let mut refresh = false;
    let mut loaded = false;
    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(40, 28)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(folder.as_deref().unwrap_or("All files")).font(bold(22.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if text_button(ui, "New design file", true, None).clicked() {
                    cmds.push(Cmd::New);
                }
                if text_button(ui, "Open…", false, None).clicked() {
                    cmds.push(Cmd::Open);
                }
            });
        });
        ui.add_space(18.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if folder.is_none() && !sh.settings.folders.is_empty() {
                tiles(ui, home, sh, &all);
            }
            if files.is_empty() {
                ui.add_space(120.0);
                ui.vertical_centered(|ui| {
                    ui.label(egui::RichText::new(if folder.is_some() { "This folder is empty" } else { "No files yet" }).font(bold(15.0)));
                    let hint = if folder.is_some() { "Drag files here from All files, or make a new one." } else { "Make a new one, or drop a Sigma or Figma file, an SVG or a picture here." };
                    small(ui, hint);
                });
                return;
            }
            let gap = 20.0;
            let cols = ((ui.available_width() + gap) / (240.0 + gap)).floor().max(1.0);
            let w = ((ui.available_width() + gap) / cols - gap).floor().min(340.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(gap, gap);
                for (path, time) in &files {
                    let (rect, r) = ui.allocate_exact_size(vec2(w, w * 0.62 + 50.0), Sense::click_and_drag());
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
                    if folder.is_none()
                        && let Some(f) = sh.settings.folder_of(path)
                    {
                        let mut job = egui::text::LayoutJob::simple_singleline(f.to_owned(), body(11.0), t.muted);
                        job.wrap = egui::text::TextWrapping::truncate_at_width(w * 0.4);
                        let g = ui.painter().layout_job(job);
                        ui.painter().galley(rect.right_bottom() - g.size() - vec2(12.0, 8.0), g, t.muted);
                    }
                    if r.clicked() {
                        *open = Some(path.clone());
                    }
                    r.dnd_set_drag_payload(path.clone());
                    if r.dragged()
                        && let Some(at) = ui.ctx().pointer_interact_pos()
                    {
                        let top = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, r.id));
                        let g = top.layout_no_wrap(name.clone(), body(12.0), Color32::WHITE);
                        let tag = Rect::from_min_size(at + vec2(12.0, 8.0), g.size() + vec2(16.0, 10.0));
                        top.rect_filled(tag, 6.0, t.accent);
                        top.galley(tag.min + vec2(8.0, 5.0), g, Color32::WHITE);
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
                                Ok(_) => {
                                    sh.settings.remember(&to);
                                    let f = sh.settings.folder_of(path).map(str::to_owned);
                                    sh.settings.put_in(&to, f.as_deref());
                                }
                                Err(e) => sh.fail(format!("Cannot copy the file: {e}")),
                            }
                            refresh = true;
                            ui.close();
                        }
                        let own = sh.settings.folder_of(path).map(str::to_owned);
                        sub_menu(ui, "Move to folder", |ui| {
                            ui.set_min_width(170.0);
                            for f in sh.settings.folders.iter().map(|f| f.name.clone()).collect::<Vec<_>>() {
                                let here = own.as_deref() == Some(&*f);
                                if menu_item(ui, &f, "", Some(here), true).clicked() {
                                    sh.settings.put_in(path, Some(&f));
                                    ui.close();
                                }
                            }
                            if menu_item(ui, "New folder", "", (!sh.settings.folders.is_empty()).then_some(false), true).clicked() {
                                let f = new_folder(home, sh);
                                sh.settings.put_in(path, Some(&f));
                                ui.close();
                            }
                            if own.is_some() && menu_item(ui, "Out of the folder", "", Some(false), true).clicked() {
                                sh.settings.put_in(path, None);
                                ui.close();
                            }
                        });
                        if menu_item(ui, if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in Explorer" }, "", None, true).clicked() {
                            reveal(path);
                            ui.close();
                        }
                        if menu_item(ui, "Move to Trash", "", None, true).clicked() {
                            match trash::delete(path) {
                                Ok(()) => {
                                    sh.settings.recent.retain(|p| p != path);
                                    sh.settings.put_in(path, None);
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
    if home.fresh.is_some() {
        ui.ctx().request_repaint();
    }
    if refresh {
        home.refresh();
    }
}
