//! Installing fonts: the loading in the background, the question after a transfer from Figma, the part of the settings.

use std::sync::mpsc;

use egui::{Ui, vec2};
use kurbo::Point;
use lucide_icons::Icon;

use super::theme::{bold, theme};
use super::widgets::*;
use crate::model::Id;

/// What came from Figma without its fonts, to bring it in anew once they are here.
pub struct Again {
    pub uid: u64,
    /// The document right after the transfer. If it is another one now, it stays as it is.
    pub rev: u64,
    pub bytes: Vec<u8>,
    /// Where a paste went and the middle of it. `None` for a whole file.
    pub place: Option<(Id, Point)>,
}

pub struct Ask {
    pub fonts: Vec<String>,
    pub again: Again,
    /// The answer was yes.
    pub yes: bool,
}

pub struct Fonts {
    channel: (mpsc::Sender<Result<String, String>>, mpsc::Receiver<Result<String, String>>),
    /// How many are still loading.
    left: usize,
    good: Vec<String>,
    bad: Vec<String>,
    pub ask: Option<Ask>,
    field: String,
    installed: Option<Vec<String>>,
}

impl Default for Fonts {
    fn default() -> Self {
        Fonts { channel: mpsc::channel(), left: 0, good: vec![], bad: vec![], ask: None, field: String::new(), installed: None }
    }
}

impl Fonts {
    pub fn busy(&self) -> bool {
        self.left > 0
    }

    pub fn install(&mut self, families: Vec<String>, ctx: &egui::Context) {
        self.left += families.len();
        let (tx, ctx) = (self.channel.0.clone(), ctx.clone());
        std::thread::spawn(move || {
            for f in families {
                // The window waits for an answer to each one, whatever happens.
                let r = std::panic::catch_unwind(|| crate::fonts::install(&f)).unwrap_or_else(|_| Err(format!("Cannot install {f}")));
                let _ = tx.send(r);
                ctx.request_repaint();
            }
        });
    }

    /// Once everything is loaded: the families that are new and what went wrong.
    pub fn done(&mut self) -> Option<(Vec<String>, Vec<String>)> {
        let before = self.left;
        while let Ok(r) = self.channel.1.try_recv() {
            self.left -= 1;
            match r {
                Ok(f) => self.good.push(f),
                Err(e) => self.bad.push(e),
            }
        }
        if before == 0 || self.left > 0 {
            return None;
        }
        self.installed = None;
        self.bad.dedup();
        if !self.good.is_empty() {
            crate::text::reload();
        }
        Some((std::mem::take(&mut self.good), std::mem::take(&mut self.bad)))
    }

    /// The question at the bottom of the window.
    pub fn question(&mut self, ctx: &egui::Context) {
        let Some(ask) = &self.ask else { return };
        let (yes, n) = (ask.yes, ask.fonts.len());
        let names = ask.fonts.join(", ");
        let (mut install, mut close) = (false, false);
        egui::Area::new(egui::Id::unique("missing fonts")).order(egui::Order::Foreground).anchor(egui::Align2::CENTER_BOTTOM, vec2(0.0, -80.0)).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).inner_margin(16.0).show(ui, |ui| {
                ui.set_width(380.0);
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.label(egui::RichText::new(if n == 1 { "A font is missing".into() } else { format!("{n} fonts are missing") }).font(bold(13.0)));
                ui.label(names);
                small(ui, if n == 1 { "Text in it came in as shapes. With the font it becomes text." } else { "Text in them came in as shapes. With the fonts it becomes text." });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if yes {
                        ui.add(egui::Spinner::new().size(16.0));
                        ui.label("Installing from Google Fonts…");
                    } else {
                        install = text_button(ui, if n == 1 { "Install font" } else { "Install fonts" }, true, None).clicked();
                        close = text_button(ui, "Keep shapes", false, None).clicked();
                    }
                });
            });
        });
        if close {
            self.ask = None;
        } else if install && let Some(a) = &mut self.ask {
            a.yes = true;
            let fonts = a.fonts.clone();
            self.install(fonts, ctx);
        }
    }

    /// In the settings. Returns what went wrong.
    pub fn settings(&mut self, ui: &mut Ui, height: f32) -> Option<String> {
        let t = theme(ui);
        let mut wrong = None;
        ui.label(egui::RichText::new("Fonts").font(bold(13.0)));
        ui.add_space(2.0);
        small(ui, "Any family from Google Fonts, by its name. Fonts of the system are there anyway.");
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut self.field).hint_text("Name of the font").desired_width(260.0).margin(egui::Margin::symmetric(8, 6)));
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Name of the font"));
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if self.busy() {
                ui.add(egui::Spinner::new().size(16.0));
            } else if (text_button(ui, "Install", true, None).clicked() || enter) && !self.field.trim().is_empty() {
                let f = std::mem::take(&mut self.field);
                self.install(vec![f.trim().to_owned()], ui.ctx());
            }
        });
        ui.add_space(8.0);
        let all = self.installed.get_or_insert_with(crate::fonts::installed).clone();
        egui::ScrollArea::vertical().max_height(height).show(ui, |ui| {
            ui.set_width(340.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            for f in all {
                ui.horizontal(|ui| {
                    ui.set_height(28.0);
                    ui.label(egui::RichText::new(&f).color(t.text));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon_button(ui, Icon::Trash2, &format!("Remove {f}"), false).clicked() {
                            wrong = crate::fonts::remove(&f).err();
                            self.installed = None;
                            crate::text::reload();
                        }
                    });
                });
            }
        });
        wrong
    }
}
