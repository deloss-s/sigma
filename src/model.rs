//! The document: a tree of nodes in a persistent map, so that a copy of a whole document is cheap.
//! Undo, drags and component sync all rely on that.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use kurbo::{Affine, Point, Rect, Vec2};
use serde::{Deserialize, Serialize};

pub type Id = u64;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const BLACK: Color = Color::rgb(0.0, 0.0, 0.0);
    pub const WHITE: Color = Color::rgb(1.0, 1.0, 1.0);
    pub const fn rgb(r: f32, g: f32, b: f32) -> Self {
        Color { r, g, b, a: 1.0 }
    }
    pub fn hex(v: u32) -> Self {
        let c = |s: u32| ((v >> s) & 255) as f32 / 255.0;
        Color::rgb(c(16), c(8), c(0))
    }
    pub fn alpha(self, a: f32) -> Self {
        Color { a, ..self }
    }
    pub fn to_hex(self) -> String {
        let b = self.bytes();
        format!("{:02X}{:02X}{:02X}", b[0], b[1], b[2])
    }
    pub fn bytes(self) -> [u8; 4] {
        [self.r, self.g, self.b, self.a].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
    }
    pub fn from_bytes(b: [u8; 4]) -> Self {
        let f = |v: u8| v as f32 / 255.0;
        Color { r: f(b[0]), g: f(b[1]), b: f(b[2]), a: f(b[3]) }
    }
    /// Accepts "f00", "ff0000", "ff000080", with or without "#", and one or two digits as grey.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().trim_start_matches('#');
        if s.is_empty() || !s.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let full: String = match s.len() {
            1 => s.repeat(6),
            2 => s.repeat(3),
            3 | 4 => s.chars().flat_map(|c| [c, c]).collect(),
            6 | 8 => s.to_owned(),
            _ => return None,
        };
        let b = |i: usize| u8::from_str_radix(&full[i..i + 2], 16).ok();
        let a = if full.len() == 8 { b(6)? } else { 255 };
        Some(Color::from_bytes([b(0)?, b(2)?, b(4)?, a]))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Blend {
    #[default]
    PassThrough,
    Normal,
    Darken,
    Multiply,
    ColorBurn,
    Lighten,
    Screen,
    ColorDodge,
    Overlay,
    SoftLight,
    HardLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

impl Blend {
    pub const ALL: [(Blend, &'static str); 17] = [
        (Blend::PassThrough, "Pass through"),
        (Blend::Normal, "Normal"),
        (Blend::Darken, "Darken"),
        (Blend::Multiply, "Multiply"),
        (Blend::ColorBurn, "Color burn"),
        (Blend::Lighten, "Lighten"),
        (Blend::Screen, "Screen"),
        (Blend::ColorDodge, "Color dodge"),
        (Blend::Overlay, "Overlay"),
        (Blend::SoftLight, "Soft light"),
        (Blend::HardLight, "Hard light"),
        (Blend::Difference, "Difference"),
        (Blend::Exclusion, "Exclusion"),
        (Blend::Hue, "Hue"),
        (Blend::Saturation, "Saturation"),
        (Blend::Color, "Color"),
        (Blend::Luminosity, "Luminosity"),
    ];
    pub fn css(self) -> &'static str {
        match self {
            Blend::PassThrough | Blend::Normal => "normal",
            Blend::Darken => "darken",
            Blend::Multiply => "multiply",
            Blend::ColorBurn => "color-burn",
            Blend::Lighten => "lighten",
            Blend::Screen => "screen",
            Blend::ColorDodge => "color-dodge",
            Blend::Overlay => "overlay",
            Blend::SoftLight => "soft-light",
            Blend::HardLight => "hard-light",
            Blend::Difference => "difference",
            Blend::Exclusion => "exclusion",
            Blend::Hue => "hue",
            Blend::Saturation => "saturation",
            Blend::Color => "color",
            Blend::Luminosity => "luminosity",
        }
    }
    pub fn is_plain(self) -> bool {
        matches!(self, Blend::PassThrough | Blend::Normal)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stop {
    pub at: f32,
    pub color: Color,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GradientType {
    Linear,
    Radial,
    Angular,
}

/// `from` and `to` are in the unit square of the object's box.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gradient {
    pub ty: GradientType,
    pub from: Point,
    pub to: Point,
    pub stops: Vec<Stop>,
}

impl Gradient {
    pub fn color_at(&self, t: f32) -> Color {
        let Some(first) = self.stops.first() else { return Color::BLACK };
        let mut prev = first;
        for s in &self.stops {
            if s.at >= t {
                let span = s.at - prev.at;
                let k = if span <= 0.0 { 1.0 } else { ((t - prev.at) / span).clamp(0.0, 1.0) };
                let m = |a: f32, b: f32| a + (b - a) * k;
                let (a, b) = (prev.color, s.color);
                return Color { r: m(a.r, b.r), g: m(a.g, b.g), b: m(a.b, b.b), a: m(a.a, b.a) };
            }
            prev = s;
        }
        prev.color
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageMode {
    Fill,
    Fit,
    Stretch,
    Tile,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PaintKind {
    Solid(Color),
    Gradient(Gradient),
    /// `image` is a key of `Doc::images`; `scale` is for tiles only.
    Image { image: String, mode: ImageMode, scale: f64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Paint {
    pub kind: PaintKind,
    pub visible: bool,
    pub opacity: f32,
    pub blend: Blend,
}

impl Paint {
    pub fn solid(c: Color) -> Self {
        Paint { kind: PaintKind::Solid(c), visible: true, opacity: 1.0, blend: Blend::Normal }
    }
    pub fn image(key: String) -> Self {
        let kind = PaintKind::Image { image: key, mode: ImageMode::Fill, scale: 1.0 };
        Paint { kind, visible: true, opacity: 1.0, blend: Blend::Normal }
    }
    /// The color to show or keep when the type of the paint changes.
    pub fn color(&self) -> Color {
        match &self.kind {
            PaintKind::Solid(c) => *c,
            PaintKind::Gradient(g) => g.stops.first().map_or(Color::BLACK, |s| s.color),
            PaintKind::Image { .. } => Color::hex(0xd9d9d9),
        }
    }
    pub fn is_opaque(&self) -> bool {
        self.visible
            && self.opacity >= 1.0
            && self.blend.is_plain()
            && match &self.kind {
                PaintKind::Solid(c) => c.a >= 1.0,
                PaintKind::Gradient(g) => g.stops.iter().all(|s| s.color.a >= 1.0),
                PaintKind::Image { .. } => false,
            }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StrokeAlign {
    Inside,
    Center,
    Outside,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cap {
    Butt,
    Round,
    Square,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Join {
    Miter,
    Round,
    Bevel,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tip {
    None,
    Arrow,
    Triangle,
    Circle,
    Square,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stroke {
    pub weight: f64,
    /// Top, right, bottom, left. Only for rectangles and frames.
    pub sides: Option<[f64; 4]>,
    pub align: StrokeAlign,
    pub cap: Cap,
    pub join: Join,
    /// Zero is a solid line.
    pub dash: f64,
    pub gap: f64,
    pub start: Tip,
    pub end: Tip,
}

impl Default for Stroke {
    fn default() -> Self {
        Stroke {
            weight: 1.0,
            sides: None,
            align: StrokeAlign::Inside,
            cap: Cap::Butt,
            join: Join::Miter,
            dash: 0.0,
            gap: 0.0,
            start: Tip::None,
            end: Tip::None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffectKind {
    DropShadow,
    InnerShadow,
    LayerBlur,
    BackgroundBlur,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    pub kind: EffectKind,
    pub visible: bool,
    pub x: f64,
    pub y: f64,
    pub blur: f64,
    pub spread: f64,
    pub color: Color,
}

impl Effect {
    pub fn new(kind: EffectKind) -> Self {
        let color = Color::BLACK.alpha(0.25);
        Effect { kind, visible: true, x: 0.0, y: 4.0, blur: 4.0, spread: 0.0, color }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Constraint {
    #[default]
    Min,
    Max,
    Both,
    Center,
    Scale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Sizing {
    #[default]
    Fixed,
    Hug,
    Fill,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Dir {
    #[default]
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AutoLayout {
    pub dir: Dir,
    pub wrap: bool,
    pub gap: f64,
    /// Between the lines of a wrapping layout.
    pub line_gap: f64,
    /// Space between: the gap takes all the free room.
    pub spread: bool,
    /// Top, right, bottom, left.
    pub pad: [f64; 4],
    pub main: Align,
    pub cross: Align,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GridKind {
    Grid,
    Columns,
    Rows,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayoutGrid {
    pub kind: GridKind,
    pub visible: bool,
    /// The cell of a grid.
    pub size: f64,
    pub count: u32,
    pub gutter: f64,
    pub margin: f64,
    pub color: Color,
}

impl LayoutGrid {
    pub fn new(kind: GridKind) -> Self {
        let color = Color::rgb(1.0, 0.0, 0.0).alpha(0.1);
        LayoutGrid { kind, visible: true, size: 10.0, count: 5, gutter: 20.0, margin: 0.0, color }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    Png,
    Jpg,
    Svg,
    Pdf,
}

impl Format {
    pub fn ext(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpg => "jpg",
            Format::Svg => "svg",
            Format::Pdf => "pdf",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Export {
    pub scale: f64,
    pub suffix: String,
    pub format: Format,
}

/// A point of a path. The handles are relative to it; zero means a straight side.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    pub p: Point,
    pub hin: Vec2,
    pub hout: Vec2,
}

impl Anchor {
    pub fn corner(p: Point) -> Self {
        Anchor { p, hin: Vec2::ZERO, hout: Vec2::ZERO }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct SubPath {
    pub pts: Vec<Anchor>,
    pub closed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum LineHeight {
    Auto,
    Px(f64),
    Percent(f64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Case {
    AsTyped,
    Upper,
    Lower,
    Title,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextStyle {
    pub family: String,
    pub weight: u16,
    pub italic: bool,
    pub size: f64,
    pub line_height: LineHeight,
    /// Percent of the font size.
    pub spacing: f64,
    pub underline: bool,
    pub strike: bool,
    pub case: Case,
    /// Instead of the fills of the node.
    pub color: Option<Color>,
}

impl Default for TextStyle {
    fn default() -> Self {
        TextStyle {
            family: crate::text::default_family().to_owned(),
            weight: 400,
            italic: false,
            size: 16.0,
            line_height: LineHeight::Auto,
            spacing: 0.0,
            underline: false,
            strike: false,
            case: Case::AsTyped,
            color: None,
        }
    }
}

/// `len` is in bytes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub len: usize,
    pub style: TextStyle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AutoSize {
    Width,
    Height,
    Fixed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextAlign {
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextData {
    pub text: String,
    /// Never empty; the lengths add up to the length of the text.
    pub runs: Vec<Run>,
    pub align: TextAlign,
    pub valign: Align,
    pub auto: AutoSize,
}

impl TextData {
    pub fn new(text: &str, style: TextStyle) -> Self {
        TextData {
            text: text.to_owned(),
            runs: vec![Run { len: text.len(), style }],
            align: TextAlign::Left,
            valign: Align::Start,
            auto: AutoSize::Width,
        }
    }

    pub fn style_at(&self, byte: usize) -> &TextStyle {
        let mut end = 0;
        for r in &self.runs {
            end += r.len;
            if byte < end {
                return &r.style;
            }
        }
        &self.runs.last().expect("a text has a run").style
    }

    /// Styles of the range; of the character before a caret when the range is empty.
    pub fn styles_in(&self, range: std::ops::Range<usize>) -> Vec<&TextStyle> {
        if range.is_empty() {
            return vec![self.style_at(range.start.saturating_sub(1))];
        }
        let mut at = 0;
        let mut out = vec![];
        for r in &self.runs {
            if at < range.end && at + r.len > range.start {
                out.push(&r.style);
            }
            at += r.len;
        }
        out
    }

    pub fn restyle(&mut self, range: std::ops::Range<usize>, f: &mut dyn FnMut(&mut TextStyle)) {
        let mut out = vec![];
        let mut at = 0;
        for r in self.runs.drain(..) {
            let (a, b) = (at, at + r.len);
            at = b;
            let (s, e) = (range.start.clamp(a, b), range.end.clamp(a, b));
            if s >= e {
                out.push(r);
                continue;
            }
            let mut changed = r.style.clone();
            f(&mut changed);
            out.push(Run { len: s - a, style: r.style.clone() });
            out.push(Run { len: e - s, style: changed });
            out.push(Run { len: b - e, style: r.style });
        }
        self.runs = out;
        self.normalize();
    }

    pub fn replace(&mut self, range: std::ops::Range<usize>, with: &str, style: Option<TextStyle>) {
        let style = style.unwrap_or_else(|| {
            let at = if range.is_empty() { range.start.saturating_sub(1) } else { range.start };
            self.style_at(at).clone()
        });
        let mut before = vec![];
        let mut after = vec![];
        let mut at = 0;
        for r in self.runs.drain(..) {
            let (a, b) = (at, at + r.len);
            at = b;
            before.push(Run { len: range.start.clamp(a, b) - a, style: r.style.clone() });
            after.push(Run { len: b - range.end.clamp(a, b), style: r.style });
        }
        before.push(Run { len: with.len(), style });
        before.extend(after);
        self.runs = before;
        self.text.replace_range(range, with);
        self.normalize();
    }

    fn normalize(&mut self) {
        let mut out: Vec<Run> = vec![];
        let keep = self.runs.first().cloned();
        for r in self.runs.drain(..).filter(|r| r.len > 0) {
            match out.last_mut() {
                Some(l) if l.style == r.style => l.len += r.len,
                _ => out.push(r),
            }
        }
        if out.is_empty() {
            out.extend(keep.map(|r| Run { len: 0, ..r }));
        }
        self.runs = out;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BoolOp {
    Union,
    Subtract,
    Intersect,
    Exclude,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    Page,
    Frame,
    Group,
    Boolean(BoolOp),
    Rect,
    /// Angles in degrees. `inner` is the hole, from 0 to 1.
    Ellipse { start: f64, sweep: f64, inner: f64 },
    Polygon { sides: u32 },
    Star { points: u32, inner: f64 },
    Vector { paths: Vec<SubPath>, even_odd: bool },
    Text(TextData),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Role {
    #[default]
    None,
    Component,
    Instance(Id),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Node {
    pub id: Id,
    pub name: String,
    pub parent: Id,
    pub children: Vec<Id>,
    pub kind: Kind,
    pub role: Role,
    /// In an instance: the node of the component this one repeats.
    pub source: Id,

    /// The box before rotation, in the parent. It rotates around its center.
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Degrees, clockwise.
    pub rotation: f64,
    pub flip_x: bool,
    pub flip_y: bool,

    pub visible: bool,
    pub locked: bool,
    pub mask: bool,
    pub opacity: f32,
    pub blend: Blend,
    pub fills: Vec<Paint>,
    pub strokes: Vec<Paint>,
    pub stroke: Stroke,
    /// Top left, top right, bottom right, bottom left.
    pub radii: [f64; 4],
    pub effects: Vec<Effect>,
    pub clip: bool,
    pub keep_ratio: bool,

    pub constraints: (Constraint, Constraint),
    pub layout: Option<AutoLayout>,
    pub sizing: (Sizing, Sizing),
    pub absolute: bool,
    pub grids: Vec<LayoutGrid>,
    pub exports: Vec<Export>,
    /// Ruler guides of a page: vertical is true, then the position.
    pub guides: Vec<(bool, f64)>,
}

impl Default for Node {
    fn default() -> Self {
        Node {
            id: 0,
            name: String::new(),
            parent: 0,
            children: vec![],
            kind: Kind::Rect,
            role: Role::None,
            source: 0,
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 100.0,
            rotation: 0.0,
            flip_x: false,
            flip_y: false,
            visible: true,
            locked: false,
            mask: false,
            opacity: 1.0,
            blend: Blend::PassThrough,
            fills: vec![],
            strokes: vec![],
            stroke: Stroke::default(),
            radii: [0.0; 4],
            effects: vec![],
            clip: false,
            keep_ratio: false,
            constraints: Default::default(),
            layout: None,
            sizing: Default::default(),
            absolute: false,
            grids: vec![],
            exports: vec![],
            guides: vec![],
        }
    }
}

impl Node {
    pub fn new(kind: Kind, name: &str, rect: Rect) -> Self {
        let mut n = Node { kind, name: name.to_owned(), ..Default::default() };
        n.set_rect(rect);
        n
    }
    pub fn rect(&self) -> Rect {
        Rect::new(self.x, self.y, self.x + self.w, self.y + self.h)
    }
    pub fn local_rect(&self) -> Rect {
        Rect::new(0.0, 0.0, self.w, self.h)
    }
    pub fn set_rect(&mut self, r: Rect) {
        (self.x, self.y, self.w, self.h) = (r.x0, r.y0, r.width(), r.height());
    }
    /// From the node's own space, with the origin in the corner of its box, to the parent's.
    pub fn transform(&self) -> Affine {
        let c = Vec2::new(self.w / 2.0, self.h / 2.0);
        let mut t = Affine::translate(Vec2::new(self.x, self.y) + c);
        if self.rotation != 0.0 {
            t *= Affine::rotate(self.rotation.to_radians());
        }
        if self.flip_x || self.flip_y {
            let s = |f: bool| if f { -1.0 } else { 1.0 };
            t *= Affine::scale_non_uniform(s(self.flip_x), s(self.flip_y));
        }
        t * Affine::translate(-c)
    }
    /// Places the node so that `transform()` becomes `t`, ignoring any scale or skew in it.
    pub fn set_transform(&mut self, t: Affine) {
        let c = t.as_coeffs();
        let flipped = c[0] * c[3] - c[1] * c[2] < 0.0;
        // One flip and a rotation describe any mirrored placement, so keep the axis that was in use.
        if (self.flip_x != self.flip_y) != flipped {
            if self.flip_x && self.flip_y {
                self.flip_x = false;
            } else if self.flip_x || self.flip_y {
                (self.flip_x, self.flip_y) = (false, false);
            } else {
                self.flip_x = true;
            }
        }
        let sx = if self.flip_x { -1.0 } else { 1.0 };
        let mut a = (c[1] * sx).atan2(c[0] * sx).to_degrees();
        if a.abs() < 1e-9 {
            a = 0.0;
        }
        self.rotation = a;
        let center = t * Point::new(self.w / 2.0, self.h / 2.0);
        self.x = center.x - self.w / 2.0;
        self.y = center.y - self.h / 2.0;
    }
    pub fn is_page(&self) -> bool {
        matches!(self.kind, Kind::Page)
    }
    pub fn is_frame(&self) -> bool {
        matches!(self.kind, Kind::Frame)
    }
    /// A box that is only as big as what is in it.
    pub fn is_group(&self) -> bool {
        matches!(self.kind, Kind::Group | Kind::Boolean(_))
    }
    pub fn is_container(&self) -> bool {
        self.is_page() || self.is_frame() || self.is_group()
    }
    pub fn is_instance(&self) -> bool {
        matches!(self.role, Role::Instance(_))
    }
    pub fn has_corners(&self) -> bool {
        matches!(self.kind, Kind::Rect | Kind::Frame)
    }
    pub fn text(&self) -> Option<&TextData> {
        if let Kind::Text(t) = &self.kind { Some(t) } else { None }
    }
    pub fn text_mut(&mut self) -> Option<&mut TextData> {
        if let Kind::Text(t) = &mut self.kind { Some(t) } else { None }
    }
    /// A straight line or an open path: it has no inside.
    pub fn is_open_path(&self) -> bool {
        matches!(&self.kind, Kind::Vector { paths, .. } if !paths.is_empty() && paths.iter().all(|p| !p.closed))
    }
    pub fn is_line(&self) -> bool {
        matches!(&self.kind, Kind::Vector { paths, .. } if paths.len() == 1 && !paths[0].closed && paths[0].pts.len() == 2
            && paths[0].pts.iter().all(|a| a.hin == Vec2::ZERO && a.hout == Vec2::ZERO))
    }
    pub fn stroke_width(&self) -> f64 {
        if !self.strokes.iter().any(|p| p.visible) {
            return 0.0;
        }
        self.stroke.sides.map_or(self.stroke.weight, |s| s.into_iter().fold(0.0, f64::max))
    }
    /// How far ink can go outside of the box.
    pub fn overflow(&self) -> f64 {
        let w = self.stroke_width();
        let mut out = match self.stroke.align {
            _ if self.is_open_path() => w * 4.0,
            StrokeAlign::Inside => 0.0,
            StrokeAlign::Center => w * 2.0,
            StrokeAlign::Outside => w * 4.0,
        };
        for e in self.effects.iter().filter(|e| e.visible) {
            out = out.max(match e.kind {
                EffectKind::DropShadow => e.x.abs().max(e.y.abs()) + e.blur * 1.5 + e.spread.max(0.0),
                EffectKind::LayerBlur => e.blur * 1.5,
                _ => 0.0,
            });
        }
        out
    }
}

#[derive(Clone, Debug)]
pub struct Doc {
    pub pages: Vec<Id>,
    pub nodes: imbl::HashMap<Id, Arc<Node>>,
    /// Encoded files, by the hash of their bytes.
    pub images: imbl::HashMap<String, Arc<Vec<u8>>>,
    pub next: Id,
    /// Different for every state of every document, so equal numbers mean equal documents.
    pub rev: u64,
}

fn new_rev() -> u64 {
    static REV: AtomicU64 = AtomicU64::new(1);
    REV.fetch_add(1, Ordering::Relaxed)
}

pub const DEFAULT_BACKGROUND: u32 = 0xf5f5f5;

impl Default for Doc {
    fn default() -> Self {
        let mut d = Doc { pages: vec![], nodes: Default::default(), images: Default::default(), next: 1, rev: new_rev() };
        d.add_page("Page 1");
        d
    }
}

impl Doc {
    pub fn touch(&mut self) {
        self.rev = new_rev();
    }
    pub fn add_page(&mut self, name: &str) -> Id {
        let id = self.new_id();
        let mut n = Node::new(Kind::Page, name, Rect::ZERO);
        n.id = id;
        n.fills = vec![Paint::solid(Color::hex(DEFAULT_BACKGROUND))];
        self.nodes.insert(id, Arc::new(n));
        self.pages.push(id);
        id
    }
    pub fn new_id(&mut self) -> Id {
        self.touch();
        let id = self.next;
        self.next += 1;
        id
    }
    pub fn get(&self, id: Id) -> Option<&Arc<Node>> {
        self.nodes.get(&id)
    }
    pub fn node(&self, id: Id) -> &Arc<Node> {
        self.nodes.get(&id).expect("the node exists")
    }
    pub fn has(&self, id: Id) -> bool {
        self.nodes.contains_key(&id)
    }
    pub fn get_mut(&mut self, id: Id) -> Option<&mut Node> {
        self.touch();
        self.nodes.get_mut(&id).map(Arc::make_mut)
    }
    pub fn node_mut(&mut self, id: Id) -> &mut Node {
        self.get_mut(id).expect("the node exists")
    }
    pub fn children(&self, id: Id) -> &[Id] {
        self.nodes.get(&id).map_or(&[], |n| &n.children)
    }
    pub fn parent(&self, id: Id) -> Id {
        self.nodes.get(&id).map_or(0, |n| n.parent)
    }
    /// From the parent up to the page.
    pub fn ancestors(&self, id: Id) -> impl Iterator<Item = Id> + '_ {
        std::iter::successors(Some(self.parent(id)), |p| Some(self.parent(*p))).take_while(|p| *p != 0)
    }
    pub fn page_of(&self, id: Id) -> Id {
        self.ancestors(id).last().unwrap_or(id)
    }
    pub fn is_inside(&self, id: Id, of: Id) -> bool {
        self.ancestors(id).any(|a| a == of)
    }
    pub fn index_in_parent(&self, id: Id) -> usize {
        self.children(self.parent(id)).iter().position(|c| *c == id).unwrap_or(0)
    }
    /// The node itself first, then everything in it.
    pub fn subtree(&self, id: Id) -> Vec<Id> {
        let mut out = vec![id];
        let mut i = 0;
        while i < out.len() {
            out.extend_from_slice(self.children(out[i]));
            i += 1;
        }
        out
    }

    /// Puts a new node at `index` of the parent, or on top of everything there.
    pub fn insert(&mut self, mut node: Node, parent: Id, index: Option<usize>) -> Id {
        let id = self.new_id();
        node.id = id;
        node.parent = parent;
        self.nodes.insert(id, Arc::new(node));
        self.link(id, parent, index);
        id
    }
    fn link(&mut self, id: Id, parent: Id, index: Option<usize>) {
        if let Some(p) = self.get_mut(parent) {
            let at = index.unwrap_or(p.children.len()).min(p.children.len());
            p.children.insert(at, id);
        }
    }
    pub fn unlink(&mut self, id: Id) {
        let parent = self.parent(id);
        if let Some(p) = self.get_mut(parent) {
            p.children.retain(|c| *c != id);
        }
    }
    pub fn remove(&mut self, id: Id) {
        self.unlink(id);
        for n in self.subtree(id) {
            self.nodes.remove(&n);
        }
        self.touch();
    }
    /// Moves a node to another parent and keeps its place on the page.
    pub fn reparent(&mut self, id: Id, parent: Id, index: Option<usize>) {
        if id == parent || self.is_inside(parent, id) || !self.has(id) || !self.has(parent) {
            return;
        }
        let same = self.parent(id) == parent;
        let world = self.world(id);
        let to = self.world(parent);
        let old = self.index_in_parent(id);
        self.unlink(id);
        // The index is counted with the node still in its old place.
        let index = index.map(|i| if same && old < i { i - 1 } else { i });
        self.link(id, parent, index);
        let n = self.node_mut(id);
        n.parent = parent;
        if !same {
            n.set_transform(to.inverse() * world);
            n.absolute = false;
        }
    }

    pub fn world(&self, id: Id) -> Affine {
        let mut t = Affine::IDENTITY;
        let mut at = id;
        while let Some(n) = self.get(at) {
            if n.is_page() {
                break;
            }
            t = n.transform() * t;
            at = n.parent;
        }
        t
    }
    /// The upright box around a node on the page.
    pub fn bounds(&self, id: Id) -> Rect {
        self.get(id).map_or(Rect::ZERO, |n| self.world(id).transform_rect_bbox(n.local_rect()))
    }
    pub fn bounds_of(&self, ids: &[Id]) -> Option<Rect> {
        ids.iter().filter(|i| self.has(**i)).map(|i| self.bounds(*i)).reduce(|a, b| a.union(b))
    }
    pub fn page_bounds(&self, page: Id) -> Option<Rect> {
        self.bounds_of(self.children(page))
    }
    /// The outermost instance this node belongs to, or is.
    pub fn instance_root(&self, id: Id) -> Option<Id> {
        std::iter::once(id).chain(self.ancestors(id)).filter(|a| self.get(*a).is_some_and(|n| n.is_instance())).last()
    }
    /// The parts of an instance follow the component: they cannot be moved, added or removed.
    pub fn in_instance(&self, id: Id) -> bool {
        self.instance_root(id).is_some_and(|r| r != id)
    }
    /// Without the nodes that are in other nodes of the list, in the order of the layers.
    pub fn sorted_roots(&self, ids: &[Id]) -> Vec<Id> {
        let set: std::collections::HashSet<Id> = ids.iter().copied().collect();
        let mut out: Vec<(Vec<usize>, Id)> = ids
            .iter()
            .filter(|i| self.has(**i) && !self.ancestors(**i).any(|a| set.contains(&a)))
            .map(|i| {
                let mut path: Vec<usize> = std::iter::once(*i).chain(self.ancestors(*i)).map(|n| self.index_in_parent(n)).collect();
                path.reverse();
                (path, *i)
            })
            .collect();
        out.sort();
        out.dedup();
        out.into_iter().map(|x| x.1).collect()
    }

    pub fn add_image(&mut self, bytes: Vec<u8>) -> String {
        use std::hash::{Hash, Hasher};
        // Two different seeds make 128 bits: enough to tell pictures of one document apart.
        let part = |seed: u8| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            seed.hash(&mut h);
            bytes.hash(&mut h);
            h.finish()
        };
        let key = format!("{:016x}{:016x}", part(1), part(2));
        if !self.images.contains_key(&key) {
            self.images.insert(key.clone(), Arc::new(bytes));
            self.touch();
        }
        key
    }

    /// Copies a subtree from another document (or from this one) and returns the new root.
    /// With `as_instance` every copy remembers the node it comes from.
    pub fn copy_from(&mut self, src: &Doc, root: Id, parent: Id, index: Option<usize>, as_instance: bool) -> Id {
        let ids = src.subtree(root);
        let map: std::collections::HashMap<Id, Id> = ids.iter().map(|i| (*i, self.new_id())).collect();
        for id in &ids {
            let mut n = (**src.node(*id)).clone();
            n.id = map[id];
            n.parent = if *id == root { parent } else { map[&n.parent] };
            n.children = n.children.iter().map(|c| map[c]).collect();
            if as_instance {
                n.source = *id;
                if n.role == Role::Component {
                    n.role = Role::Instance(*id);
                }
            } else if let Role::Instance(c) = n.role
                && let Some(new) = map.get(&c)
            {
                n.role = Role::Instance(*new);
            }
            if !as_instance && let Some(new) = map.get(&n.source) {
                n.source = *new;
            }
            for p in n.fills.iter().chain(&n.strokes) {
                if let PaintKind::Image { image, .. } = &p.kind
                    && !self.images.contains_key(image)
                    && let Some(bytes) = src.images.get(image)
                {
                    self.images.insert(image.clone(), bytes.clone());
                }
            }
            self.nodes.insert(n.id, Arc::new(n));
        }
        self.link(map[&root], parent, index);
        map[&root]
    }

    /// Colors in use on a page, the most frequent first.
    pub fn colors(&self, page: Id) -> Vec<Color> {
        let mut count: Vec<(Color, usize)> = vec![];
        for id in self.subtree(page).into_iter().skip(1) {
            let n = self.node(id);
            for p in n.fills.iter().chain(&n.strokes) {
                if let PaintKind::Solid(c) = p.kind {
                    if let Some(x) = count.iter_mut().find(|x| x.0 == c) {
                        x.1 += 1;
                    } else if count.len() < 200 {
                        count.push((c, 1));
                    }
                }
            }
        }
        count.sort_by_key(|x| std::cmp::Reverse(x.1));
        count.into_iter().map(|x| x.0).collect()
    }
}
