//! Text layout on top of parley. Fonts are the ones of the system and the ones installed in Sigma.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use kurbo::{Affine, BezPath, Point, Rect};
use parley::{Alignment, AlignmentOptions, FontContext, FontStyle, FontWeight, LayoutContext, PositionedLayoutItem, StyleProperty};
use skrifa::MetadataProvider;

use crate::model::*;

/// The color of a run, if it differs from the one of the node.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ink(pub Option<[u8; 4]>);

pub type Layout = parley::Layout<Ink>;

pub struct TextLayout {
    pub layout: Layout,
    /// Where the first line starts in the box, from the vertical alignment.
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

struct Engine {
    fonts: FontContext,
    layouts: LayoutContext<Ink>,
    cache: HashMap<Id, (TextData, f64, f64, Rc<TextLayout>)>,
    families: Option<Rc<Vec<String>>>,
}

thread_local! {
    static ENGINE: RefCell<Engine> = RefCell::new(Engine {
        fonts: all_fonts(),
        layouts: LayoutContext::new(),
        cache: HashMap::new(),
        families: None,
    });
}

fn all_fonts() -> FontContext {
    let mut c = FontContext::new();
    for (family, bytes) in crate::fonts::files() {
        let name = parley::fontique::FontInfoOverride { family_name: Some(&family), ..Default::default() };
        c.collection.register_fonts(bytes.into(), Some(name));
    }
    c
}

/// After fonts were installed or removed.
pub fn reload() {
    ENGINE.with_borrow_mut(|e| {
        e.fonts = all_fonts();
        e.cache.clear();
        e.families = None;
    });
}

/// Inter if it is installed, or else a font that comes with the system.
pub fn default_family() -> &'static str {
    use std::sync::OnceLock;
    static NAME: OnceLock<&'static str> = OnceLock::new();
    NAME.get_or_init(|| {
        let fallback = if cfg!(target_os = "macos") { "Helvetica Neue" } else { "Segoe UI" };
        let all = families();
        ["Inter", fallback, "Arial"].into_iter().find(|n| all.iter().any(|f| f == n)).unwrap_or(fallback)
    })
}

pub fn families() -> Rc<Vec<String>> {
    ENGINE.with_borrow_mut(|e| {
        if e.families.is_none() {
            let mut all: Vec<String> = e.fonts.collection.family_names().filter(|n| !n.starts_with('.')).map(str::to_owned).collect();
            all.sort_by_key(|n| n.to_lowercase());
            all.dedup();
            e.families = Some(Rc::new(all));
        }
        e.families.clone().expect("just set")
    })
}

/// The weights and slants a family has, as (weight, italic).
pub fn styles(family: &str) -> Vec<(u16, bool)> {
    ENGINE.with_borrow_mut(|e| {
        let Some(f) = e.fonts.collection.family_by_name(family) else { return vec![(400, false)] };
        let mut out: Vec<(u16, bool)> = vec![];
        for font in f.fonts() {
            let italic = font.style() != FontStyle::Normal;
            if font.has_weight_axis() {
                out.extend((1..=9).map(|w| (w * 100, italic)));
            } else {
                out.push((font.weight().value().round() as u16, italic));
            }
            if font.has_slant_axis() || font.has_italic_axis() {
                out.extend((1..=9).map(|w| (w * 100, true)));
            }
        }
        out.sort_by_key(|s| (s.1, s.0));
        out.dedup();
        out
    })
}

pub fn style_name(weight: u16, italic: bool) -> String {
    let w = match weight {
        0..=149 => "Thin",
        150..=249 => "Extra Light",
        250..=349 => "Light",
        350..=449 => "Regular",
        450..=549 => "Medium",
        550..=649 => "Semi Bold",
        650..=749 => "Bold",
        750..=849 => "Extra Bold",
        _ => "Black",
    };
    match (w, italic) {
        ("Regular", true) => "Italic".into(),
        (w, true) => format!("{w} Italic"),
        (w, false) => w.into(),
    }
}

/// Changes the case but never the number of bytes, so that positions in the text stay valid.
fn shown_text(t: &TextData) -> String {
    if t.runs.iter().all(|r| r.style.case == Case::AsTyped) {
        return t.text.clone();
    }
    let mut out = String::with_capacity(t.text.len());
    let mut start = true;
    for (i, c) in t.text.char_indices() {
        let one = |mut it: Box<dyn Iterator<Item = char>>| match (it.next(), it.next()) {
            (Some(x), None) if x.len_utf8() == c.len_utf8() => x,
            _ => c,
        };
        out.push(match t.style_at(i).case {
            Case::Upper => one(Box::new(c.to_uppercase())),
            Case::Title if start => one(Box::new(c.to_uppercase())),
            Case::Lower => one(Box::new(c.to_lowercase())),
            _ => c,
        });
        start = !c.is_alphanumeric() && c != '\'' && c != '’';
    }
    out
}

fn build(e: &mut Engine, t: &TextData, w: f64, h: f64) -> TextLayout {
    let shown = shown_text(t);
    let mut b = e.layouts.ranged_builder(&mut e.fonts, &shown, 1.0, false);
    let first = &t.runs[0].style;
    let mut at = 0;
    for (i, r) in std::iter::once(&Run { len: t.text.len(), style: first.clone() }).chain(&t.runs).enumerate() {
        let s = &r.style;
        let family = parley::FontFamily::named(&s.family);
        let props: [StyleProperty<Ink>; 9] = [
            StyleProperty::FontFamily(family),
            StyleProperty::FontSize(s.size as f32),
            StyleProperty::FontWeight(FontWeight::new(s.weight as f32)),
            StyleProperty::FontStyle(if s.italic { FontStyle::Italic } else { FontStyle::Normal }),
            StyleProperty::LetterSpacing((s.spacing / 100.0 * s.size) as f32),
            StyleProperty::Underline(s.underline),
            StyleProperty::Strikethrough(s.strike),
            StyleProperty::Brush(Ink(s.color.map(Color::bytes))),
            StyleProperty::LineHeight(match s.line_height {
                LineHeight::Auto => parley::LineHeight::MetricsRelative(1.0),
                LineHeight::Px(v) => parley::LineHeight::Absolute(v as f32),
                LineHeight::Percent(v) => parley::LineHeight::FontSizeRelative((v / 100.0) as f32),
            }),
        ];
        for p in props {
            // The first round sets what an empty text and its last line use.
            if i == 0 { b.push_default(p) } else { b.push(p, at..at + r.len) }
        }
        if i > 0 {
            at += r.len;
        }
    }
    b.push_default(StyleProperty::OverflowWrap(parley::OverflowWrap::Anywhere));
    let mut layout = b.build(&shown);
    layout.break_all_lines((t.auto != AutoSize::Width).then_some(w as f32));
    let align = match t.align {
        TextAlign::Left => Alignment::Left,
        TextAlign::Center => Alignment::Center,
        TextAlign::Right => Alignment::Right,
        TextAlign::Justify => Alignment::Justify,
    };
    layout.set_alignment(align, AlignmentOptions::default());
    let (width, height) = (layout.full_width().ceil() as f64, layout.height() as f64);
    let free = if t.auto == AutoSize::Fixed { h - height } else { 0.0 };
    let top = match t.valign {
        Align::Start => 0.0,
        Align::Center => free / 2.0,
        Align::End => free,
    };
    TextLayout { layout, top, width, height }
}

pub fn layout_data(id: Id, t: &TextData, w: f64, h: f64) -> Rc<TextLayout> {
    ENGINE.with_borrow_mut(|e| {
        // The size of the box changes nothing in a text that sets its own size.
        let w = if t.auto == AutoSize::Width { 0.0 } else { w };
        let h = if t.auto == AutoSize::Fixed { h } else { 0.0 };
        if let Some((ot, ow, oh, l)) = e.cache.get(&id)
            && *ow == w
            && *oh == h
            && ot == t
        {
            return l.clone();
        }
        let l = Rc::new(build(e, t, w, h));
        if e.cache.len() > 5000 {
            e.cache.clear();
        }
        e.cache.insert(id, (t.clone(), w, h, l.clone()));
        l
    })
}

/// A text that is shown once and not kept.
pub fn once(t: &TextData) -> TextLayout {
    ENGINE.with_borrow_mut(|e| build(e, t, 0.0, 0.0))
}

pub fn layout(n: &Node) -> Option<Rc<TextLayout>> {
    n.text().map(|t| layout_data(n.id, t, n.w, n.h))
}

/// Gives a text the size its mode asks for. The edge it is aligned to stays in place.
pub fn autosize(n: &mut Node) {
    let Some(l) = layout(n) else { return };
    let Some(t) = n.text() else { return };
    let (auto, align) = (t.auto, t.align);
    let (w, h) = match auto {
        AutoSize::Width => (l.width.max(1.0), l.height.ceil()),
        AutoSize::Height => (n.w, l.height.ceil()),
        AutoSize::Fixed => return,
    };
    if (w - n.w).abs() < 1e-6 && (h - n.h).abs() < 1e-6 {
        return;
    }
    let ax = match align {
        TextAlign::Center => 0.5,
        TextAlign::Right => 1.0,
        _ => 0.0,
    };
    let old = n.transform();
    let (ow, oh) = (n.w, n.h);
    (n.w, n.h) = (w, h);
    if n.rotation == 0.0 && !n.flip_x && !n.flip_y {
        n.x += (ow - w) * ax;
    } else {
        let _ = oh;
        n.set_transform(old * Affine::translate(((ow - w) * ax, 0.0)));
    }
}

/// One stretch of glyphs with one font and one color, as the renderers want it.
pub struct Glyphs<'a> {
    pub font: &'a parley::FontData,
    pub size: f32,
    pub coords: Vec<i16>,
    pub skew: Option<Affine>,
    pub embolden: bool,
    pub ink: Option<Color>,
    pub glyphs: Vec<(u32, f32, f32)>,
}

/// Calls `glyphs` and `line` (underlines and strikes) for everything there is to draw.
pub fn each_run(l: &TextLayout, glyphs: &mut dyn FnMut(Glyphs), rule: &mut dyn FnMut(Rect, Option<Color>)) {
    for line in l.layout.lines() {
        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(g) = item else { continue };
            let run = g.run();
            let ink = g.style().brush.0.map(Color::from_bytes);
            let syn = run.synthesis();
            glyphs(Glyphs {
                font: run.font(),
                size: run.font_size(),
                coords: run.normalized_coords().iter().map(|c| c.to_bits()).collect(),
                skew: syn.skew().map(|a| Affine::skew((a as f64).to_radians().tan(), 0.0)),
                embolden: syn.embolden(),
                ink,
                glyphs: g.positioned_glyphs().map(|p| (p.id, p.x, p.y + l.top as f32)).collect(),
            });
            let m = run.font_metrics();
            for (on, offset, size) in [
                (g.style().underline.is_some(), m.underline_offset, m.underline_size),
                (g.style().strikethrough.is_some(), m.strikethrough_offset, m.strikethrough_size),
            ] {
                if on {
                    let y = (g.baseline() - offset) as f64 + l.top;
                    let x = g.offset() as f64;
                    rule(Rect::new(x, y, x + g.advance() as f64, y + size.max(0.5) as f64), ink);
                }
            }
        }
    }
}

struct Pen(BezPath);
impl skrifa::outline::OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((x as f64, -y as f64));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((x as f64, -y as f64));
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.0.quad_to((a as f64, -b as f64), (x as f64, -y as f64));
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.0.curve_to((a as f64, -b as f64), (c as f64, -d as f64), (x as f64, -y as f64));
    }
    fn close(&mut self) {
        self.0.close_path();
    }
}

pub fn glyph(o: &skrifa::outline::OutlineGlyph, size: skrifa::instance::Size, at: skrifa::instance::LocationRef) -> Option<BezPath> {
    let mut pen = Pen(BezPath::new());
    o.draw((size, at), &mut pen).ok()?;
    Some(pen.0)
}

/// The letters as paths, with the color of each stretch.
pub fn outlines(l: &TextLayout) -> Vec<(BezPath, Option<Color>)> {
    let out = RefCell::new(vec![]);
    each_run(
        l,
        &mut |g| {
            let Ok(font) = skrifa::FontRef::from_index(g.font.data.as_ref(), g.font.index) else { return };
            let all = font.outline_glyphs();
            let coords: Vec<skrifa::instance::NormalizedCoord> = g.coords.iter().map(|c| skrifa::instance::NormalizedCoord::from_bits(*c)).collect();
            let mut path = BezPath::new();
            for (id, x, y) in &g.glyphs {
                let Some(o) = all.get(skrifa::GlyphId::new(*id)) else { continue };
                if let Some(p) = glyph(&o, skrifa::instance::Size::new(g.size), skrifa::instance::LocationRef::new(&coords)) {
                    let t = Affine::translate((*x as f64, *y as f64)) * g.skew.unwrap_or(Affine::IDENTITY);
                    path.extend(t * p);
                }
            }
            out.borrow_mut().push((path, g.ink));
        },
        &mut |r, ink| {
            use kurbo::Shape;
            out.borrow_mut().push((r.to_path(0.1), ink));
        },
    );
    out.into_inner()
}

pub fn outline(n: &Node) -> BezPath {
    let mut p = BezPath::new();
    if let Some(l) = layout(n) {
        for (o, _) in outlines(&l) {
            p.extend(o);
        }
    }
    p
}

/// A point of the node in the space of the text layout.
pub fn to_layout(l: &TextLayout, p: Point) -> (f32, f32) {
    (p.x as f32, (p.y - l.top) as f32)
}
