//! Colors, fonts and the small style changes that make egui look like a design tool.

use std::sync::Arc;

use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke, Vec2};

#[derive(Clone, Copy)]
pub struct Theme {
    pub panel: Color32,
    pub bar: Color32,
    pub field: Color32,
    pub hover: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub component: Color32,
    pub danger: Color32,
}

const fn c(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub const LIGHT: Theme = Theme {
    panel: c(0xffffff),
    bar: c(0xf0f0f0),
    field: c(0xf4f4f4),
    hover: c(0xebebeb),
    border: c(0xe3e3e3),
    text: c(0x1e1e1e),
    muted: c(0x757575),
    faint: c(0xb3b3b3),
    accent: c(0x0d99ff),
    accent_soft: c(0xe0f1ff),
    component: c(0x9747ff),
    danger: c(0xf24822),
};

pub const DARK: Theme = Theme {
    panel: c(0x2c2c2c),
    bar: c(0x1f1f1f),
    field: c(0x383838),
    hover: c(0x424242),
    border: c(0x444444),
    text: c(0xf2f2f2),
    muted: c(0xa8a8a8),
    faint: c(0x6e6e6e),
    accent: c(0x0c8ce9),
    accent_soft: c(0x394a63),
    component: c(0xb38cff),
    danger: c(0xf2583c),
};

pub fn of(ctx: &egui::Context) -> &'static Theme {
    if ctx.theme() == egui::Theme::Dark { &DARK } else { &LIGHT }
}
pub fn theme(ui: &egui::Ui) -> &'static Theme {
    of(ui.ctx())
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
pub fn icons(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}
pub fn body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// Other alphabets and rare signs come from the fonts of the system, once they are needed.
fn fallback(r: &egui::epaint::text::FallbackRequest<'_>) -> Option<egui::epaint::text::FontInsert> {
    use skrifa::MetadataProvider;
    const PLACES: &[&str] = &[
        "/System/Library/Fonts/Apple Symbols.ttf",
        "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/System/Library/Fonts/AppleSDGothicNeo.ttc",
        "C:/Windows/Fonts/seguisym.ttf",
        "C:/Windows/Fonts/msyh.ttc",
        "C:/Windows/Fonts/malgun.ttf",
        "C:/Windows/Fonts/arial.ttf",
    ];
    let c = r.cluster.chars().next()?;
    PLACES.iter().find_map(|p| {
        let bytes = std::fs::read(p).ok()?;
        skrifa::FontRef::from_index(&bytes, 0).ok()?.charmap().map(c)?;
        Some(egui::epaint::text::FontInsert { name: (*p).into(), data: FontData::from_owned(bytes), families: vec![] })
    })
}

pub fn setup(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut system = |name: &str, paths: &[&str], weight: f32| {
        let Some(bytes) = paths.iter().find_map(|p| std::fs::read(p).ok()) else { return };
        let mut data = FontData::from_owned(bytes);
        data.tweak.coords.push(b"wght", weight);
        data.tweak.coords.push(b"opsz", 17.0);
        fonts.font_data.insert(name.into(), Arc::new(data));
    };
    system("ui", &["/System/Library/Fonts/SFNS.ttf", "C:/Windows/Fonts/segoeui.ttf"], 430.0);
    system("ui-bold", &["/System/Library/Fonts/SFNS.ttf", "C:/Windows/Fonts/seguisb.ttf"], 590.0);
    fonts.font_data.insert("lucide".into(), Arc::new(FontData::from_static(lucide_icons::LUCIDE_FONT_BYTES)));
    let base = fonts.families[&FontFamily::Proportional].clone();
    let with = |first: &str| -> Vec<String> {
        let first = fonts.font_data.contains_key(first).then(|| first.to_owned());
        first.into_iter().chain(base.iter().cloned()).collect()
    };
    let (regular, heavy) = (with("ui"), with("ui-bold"));
    fonts.families.insert(FontFamily::Proportional, regular);
    fonts.families.insert(FontFamily::Name("bold".into()), heavy);
    fonts.families.insert(FontFamily::Name("icons".into()), vec!["lucide".into()]);
    ctx.set_fonts(fonts);
    ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
    ctx.add_font_provider(Arc::new(fallback));

    for (theme, t) in [(egui::Theme::Light, &LIGHT), (egui::Theme::Dark, &DARK)] {
        ctx.style_mut_of(theme, |s| {
            use egui::TextStyle::*;
            s.text_styles = [(Small, body(10.5)), (Body, body(12.0)), (Button, body(12.0)), (Heading, bold(14.0)), (Monospace, FontId::monospace(12.0))].into();
            s.spacing.item_spacing = Vec2::new(6.0, 6.0);
            s.spacing.button_padding = Vec2::new(8.0, 4.0);
            s.spacing.interact_size = Vec2::new(24.0, 24.0);
            s.spacing.menu_margin = Margin::same(6);
            s.spacing.window_margin = Margin::same(16);
            s.spacing.scroll.bar_width = 6.0;
            s.spacing.scroll.floating = true;
            s.interaction.tooltip_delay = 0.5;
            s.animation_time = 0.0;
            let v = &mut s.visuals;
            v.panel_fill = t.panel;
            v.window_fill = t.panel;
            v.window_stroke = Stroke::new(1.0, t.border);
            v.window_corner_radius = CornerRadius::same(10);
            v.menu_corner_radius = CornerRadius::same(10);
            v.extreme_bg_color = t.field;
            v.faint_bg_color = t.field;
            v.override_text_color = None;
            v.hyperlink_color = t.accent;
            v.selection.bg_fill = if v.dark_mode { c(0x2a5a86) } else { c(0xb5dcff) };
            v.selection.stroke = Stroke::new(1.0, t.text);
            v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, t.text);
            v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, t.border);
            for (w, fill) in [(&mut v.widgets.inactive, t.field), (&mut v.widgets.hovered, t.hover), (&mut v.widgets.active, t.hover), (&mut v.widgets.open, t.hover)] {
                w.bg_fill = fill;
                w.weak_bg_fill = fill;
                w.bg_stroke = Stroke::NONE;
                w.fg_stroke = Stroke::new(1.0, t.text);
                w.corner_radius = CornerRadius::same(5);
                w.expansion = 0.0;
            }
        });
    }
}

pub fn color32(c: crate::model::Color) -> Color32 {
    let [r, g, b, a] = c.bytes();
    Color32::from_rgba_unmultiplied(r, g, b, a)
}
