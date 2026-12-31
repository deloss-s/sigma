//! SVG out (also the way to PDF) and in.

use std::fmt::Write;
use std::sync::Arc;

use base64::Engine;
use kurbo::{Affine, BezPath, Point, Rect, Vec2};

use crate::geom;
use crate::model::*;

struct Writer<'a> {
    doc: &'a Doc,
    defs: String,
    out: String,
    ids: usize,
}

fn num(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" { "0".into() } else { s.into() }
}
fn matrix(t: Affine) -> String {
    format!("matrix({})", t.as_coeffs().map(|c| format!("{c:.6}")).join(" "))
}
fn data_of(p: &BezPath) -> String {
    let mut s = String::new();
    let q = |p: Point| format!("{} {}", num(p.x), num(p.y));
    for e in p.elements() {
        use kurbo::PathEl::*;
        let _ = match *e {
            MoveTo(p) => write!(s, "M{}", q(p)),
            LineTo(p) => write!(s, "L{}", q(p)),
            QuadTo(a, p) => write!(s, "Q{} {}", q(a), q(p)),
            CurveTo(a, b, p) => write!(s, "C{} {} {}", q(a), q(b), q(p)),
            ClosePath => write!(s, "Z"),
        };
    }
    s
}

/// `area` is the part of the page to show.
pub fn export(doc: &Doc, ids: &[Id], area: Rect, scale: f64, background: Option<Color>) -> String {
    let mut w = Writer { doc, defs: String::new(), out: String::new(), ids: 0 };
    if let Some(c) = background {
        let _ = write!(w.out, r##"<rect x="{}" y="{}" width="{}" height="{}" fill="#{}" fill-opacity="{}"/>"##, num(area.x0), num(area.y0), num(area.width()), num(area.height()), c.to_hex(), c.a);
    }
    for id in ids {
        let parent = doc.world(doc.parent(*id));
        let _ = write!(w.out, r#"<g transform="{}">"#, matrix(parent));
        w.node(*id);
        w.out.push_str("</g>");
    }
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{}" height="{}" viewBox="{} {} {} {}"><defs>{}</defs>{}</svg>"#,
        num(area.width() * scale),
        num(area.height() * scale),
        num(area.x0),
        num(area.y0),
        num(area.width()),
        num(area.height()),
        w.defs,
        w.out
    )
}

impl Writer<'_> {
    fn id(&mut self, what: &str) -> String {
        self.ids += 1;
        format!("{what}{}", self.ids)
    }

    fn list(&mut self, ids: &[Id]) {
        let mut open = false;
        for id in ids {
            let Some(n) = self.doc.get(*id) else { continue };
            if n.mask && n.visible {
                if open {
                    self.out.push_str("</g>");
                }
                let m = self.id("mask");
                let main = std::mem::take(&mut self.out);
                self.node(*id);
                let inner = std::mem::replace(&mut self.out, main);
                let _ = write!(self.defs, r#"<mask id="{m}" style="mask-type:alpha" maskUnits="userSpaceOnUse" x="-100000" y="-100000" width="200000" height="200000">{inner}</mask>"#);
                let _ = write!(self.out, r#"<g mask="url(#{m})">"#);
                open = true;
                continue;
            }
            self.node(*id);
        }
        if open {
            self.out.push_str("</g>");
        }
    }

    fn node(&mut self, id: Id) {
        let Some(n) = self.doc.get(id).cloned() else { return };
        if !n.visible {
            return;
        }
        let mut attrs = format!(r#" transform="{}""#, matrix(n.transform()));
        if n.opacity < 1.0 {
            let _ = write!(attrs, r#" opacity="{}""#, n.opacity);
        }
        if !n.blend.is_plain() {
            let _ = write!(attrs, r#" style="mix-blend-mode:{}""#, n.blend.css());
        }
        if let Some(f) = self.filter(&n) {
            let _ = write!(attrs, r#" filter="url(#{f})""#);
        }
        let _ = write!(self.out, "<g{attrs}>");
        let shape = geom::outline(self.doc, &n);
        let rule = if geom::is_even_odd(&n) { r#" fill-rule="evenodd""# } else { "" };
        if let (Some(t), Some(l)) = (n.text(), crate::text::layout(&n)) {
            let _ = t;
            for (p, ink) in crate::text::outlines(&l) {
                match ink {
                    Some(c) => {
                        let _ = write!(self.out, r##"<path d="{}" fill="#{}" fill-opacity="{}"/>"##, data_of(&p), c.to_hex(), c.a);
                    }
                    None => self.paint(&n, &n.fills, &p, ""),
                }
            }
        } else if !n.is_line() {
            self.paint(&n, &n.fills, &shape, rule);
        }
        if n.is_frame() || matches!(n.kind, Kind::Group) {
            let clip = n.is_frame() && n.clip;
            if clip {
                let c = self.id("clip");
                let _ = write!(self.defs, r#"<clipPath id="{c}"><path d="{}"/></clipPath>"#, data_of(&shape));
                let _ = write!(self.out, r#"<g clip-path="url(#{c})">"#);
            }
            self.list(&n.children);
            if clip {
                self.out.push_str("</g>");
            }
        }
        if n.stroke_width() > 0.0 {
            // As an area, because SVG strokes are always centered.
            let area = geom::stroke_area(self.doc, &n);
            self.paint(&n, &n.strokes, &area, "");
        }
        self.out.push_str("</g>");
    }

    fn paint(&mut self, n: &Node, paints: &[Paint], shape: &BezPath, rule: &str) {
        if shape.is_empty() {
            return;
        }
        let d = data_of(shape);
        for p in paints.iter().filter(|p| p.visible) {
            let blend = if p.blend.is_plain() { String::new() } else { format!(r#" style="mix-blend-mode:{}""#, p.blend.css()) };
            match &p.kind {
                PaintKind::Solid(c) => {
                    let a = c.a * p.opacity;
                    let a = if a < 1.0 { format!(r#" fill-opacity="{a:.3}""#) } else { String::new() };
                    let _ = write!(self.out, r##"<path d="{d}" fill="#{}"{a}{rule}{blend}/>"##, c.to_hex());
                }
                PaintKind::Gradient(g) => {
                    let id = self.id("grad");
                    let (a, b) = (Point::new(g.from.x * n.w, g.from.y * n.h), Point::new(g.to.x * n.w, g.to.y * n.h));
                    let stops: String = g
                        .stops
                        .iter()
                        .map(|s| format!(r##"<stop offset="{}" stop-color="#{}" stop-opacity="{}"/>"##, s.at, s.color.to_hex(), s.color.a))
                        .collect();
                    // SVG has no angular gradient, a linear one is the closest.
                    let _ = if g.ty == GradientType::Radial {
                        write!(self.defs, r#"<radialGradient id="{id}" gradientUnits="userSpaceOnUse" cx="{}" cy="{}" r="{}">{stops}</radialGradient>"#, num(a.x), num(a.y), num(a.distance(b)))
                    } else {
                        write!(self.defs, r#"<linearGradient id="{id}" gradientUnits="userSpaceOnUse" x1="{}" y1="{}" x2="{}" y2="{}">{stops}</linearGradient>"#, num(a.x), num(a.y), num(b.x), num(b.y))
                    };
                    let _ = write!(self.out, r#"<path d="{d}" fill="url(#{id})" fill-opacity="{}"{rule}{blend}/>"#, p.opacity);
                }
                PaintKind::Image { image, mode, scale } => {
                    let Some(bytes) = self.doc.images.get(image) else { continue };
                    let Some(img) = crate::render::decode(bytes) else { continue };
                    let (iw, ih) = (img.width() as f64, img.height() as f64);
                    let mime = match image::guess_format(bytes) {
                        Ok(image::ImageFormat::Jpeg) => "image/jpeg",
                        Ok(image::ImageFormat::Gif) => "image/gif",
                        Ok(image::ImageFormat::Png) => "image/png",
                        _ => "",
                    };
                    let encoded = if mime.is_empty() {
                        let mut v = std::io::Cursor::new(vec![]);
                        let _ = img.write_to(&mut v, image::ImageFormat::Png);
                        base64::engine::general_purpose::STANDARD.encode(v.into_inner())
                    } else {
                        base64::engine::general_purpose::STANDARD.encode(&**bytes)
                    };
                    let mime = if mime.is_empty() { "image/png" } else { mime };
                    let k = match mode {
                        ImageMode::Fill => (n.w / iw).max(n.h / ih),
                        ImageMode::Fit => (n.w / iw).min(n.h / ih),
                        ImageMode::Tile => *scale,
                        ImageMode::Stretch => 1.0,
                    };
                    let (kx, ky) = if *mode == ImageMode::Stretch { (n.w / iw, n.h / ih) } else { (k, k) };
                    let tag = |x: f64, y: f64| {
                        format!(
                            r#"<image x="{}" y="{}" width="{}" height="{}" preserveAspectRatio="none" xlink:href="data:{mime};base64,{encoded}"/>"#,
                            num(x),
                            num(y),
                            num(iw * kx),
                            num(ih * ky)
                        )
                    };
                    if *mode == ImageMode::Tile {
                        let id = self.id("tile");
                        let _ = write!(self.defs, r#"<pattern id="{id}" patternUnits="userSpaceOnUse" width="{}" height="{}">{}</pattern>"#, num(iw * kx), num(ih * ky), tag(0.0, 0.0));
                        let _ = write!(self.out, r#"<path d="{d}" fill="url(#{id})" fill-opacity="{}"{rule}{blend}/>"#, p.opacity);
                    } else {
                        let id = self.id("clip");
                        let rule = rule.replace("fill-rule", "clip-rule");
                        let _ = write!(self.defs, r#"<clipPath id="{id}"><path d="{d}"{rule}/></clipPath>"#);
                        let _ = write!(self.out, r#"<g clip-path="url(#{id})" opacity="{}"{blend}>{}</g>"#, p.opacity, tag((n.w - iw * kx) / 2.0, (n.h - ih * ky) / 2.0));
                    }
                }
            }
        }
    }

    fn filter(&mut self, n: &Node) -> Option<String> {
        let list: Vec<&Effect> = n.effects.iter().filter(|e| e.visible && e.kind != EffectKind::BackgroundBlur).collect();
        if list.is_empty() {
            return None;
        }
        let id = self.id("fx");
        let m = n.overflow() + n.effects.iter().map(|e| e.blur * 2.0 + e.spread.abs()).sum::<f64>() + 10.0;
        let mut f = format!(
            r#"<filter id="{id}" filterUnits="userSpaceOnUse" x="{}" y="{}" width="{}" height="{}" color-interpolation-filters="sRGB">"#,
            num(-m),
            num(-m),
            num(n.w + 2.0 * m),
            num(n.h + 2.0 * m)
        );
        let (mut under, mut over) = (vec![], vec![]);
        let mut blur = 0.0;
        for (i, e) in list.iter().enumerate() {
            let c = e.color.bytes();
            let flood = format!(r#"<feFlood flood-color="rgb({},{},{})" flood-opacity="{}"/>"#, c[0], c[1], c[2], e.color.a);
            match e.kind {
                EffectKind::DropShadow => {
                    let grow = match e.spread {
                        s if s > 0.0 => format!(r#"<feMorphology in="SourceAlpha" operator="dilate" radius="{}"/>"#, num(s)),
                        s if s < 0.0 => format!(r#"<feMorphology in="SourceAlpha" operator="erode" radius="{}"/>"#, num(-s)),
                        _ => r#"<feOffset in="SourceAlpha"/>"#.into(),
                    };
                    let _ = write!(
                        f,
                        r#"{grow}<feOffset dx="{}" dy="{}"/><feGaussianBlur stdDeviation="{}" result="b{i}"/>{flood}<feComposite in2="b{i}" operator="in" result="s{i}"/>"#,
                        num(e.x),
                        num(e.y),
                        num(e.blur / 2.0)
                    );
                    under.push(format!("s{i}"));
                }
                EffectKind::InnerShadow => {
                    let _ = write!(
                        f,
                        r#"<feOffset in="SourceAlpha" dx="{}" dy="{}"/><feGaussianBlur stdDeviation="{}" result="b{i}"/>{flood}<feComposite in2="b{i}" operator="out"/><feComposite in2="SourceAlpha" operator="in" result="s{i}"/>"#,
                        num(e.x),
                        num(e.y),
                        num(e.blur / 2.0)
                    );
                    over.push(format!("s{i}"));
                }
                _ => blur = e.blur / 2.0,
            }
        }
        f.push_str("<feMerge result=\"all\">");
        for s in under.iter().map(String::as_str).chain(["SourceGraphic"]).chain(over.iter().map(String::as_str)) {
            let _ = write!(f, r#"<feMergeNode in="{s}"/>"#);
        }
        f.push_str("</feMerge>");
        if blur > 0.0 {
            let _ = write!(f, r#"<feGaussianBlur in="all" stdDeviation="{}"/>"#, num(blur));
        }
        f.push_str("</filter>");
        self.defs.push_str(&f);
        Some(id)
    }
}

pub fn pdf(svg: &str) -> Result<Vec<u8>, String> {
    let tree = svg2pdf::usvg::Tree::from_str(svg, &Default::default()).map_err(|e| e.to_string())?;
    let page = svg2pdf::PageOptions { dpi: 72.0 };
    svg2pdf::to_pdf(&tree, svg2pdf::ConversionOptions::default(), page).map_err(|e| e.to_string())
}

/// Reads an SVG into a frame. Text becomes paths.
pub fn import(doc: &mut Doc, svg: &[u8], name: &str, parent: Id) -> Result<Id, String> {
    let fonts = usvg::FontdbResolver::system();
    let resolvers = usvg::Resolvers { font: &fonts, ..Default::default() };
    let tree = usvg::Tree::from_data(svg, &Default::default(), &resolvers).map_err(|e| e.to_string())?;
    let (w, h) = (tree.size().width() as f64, tree.size().height() as f64);
    let root = doc.insert(Node { clip: true, ..Node::new(Kind::Frame, name, Rect::new(0.0, 0.0, w, h)) }, parent, None);
    children(doc, tree.root(), root, affine(tree.root().transform()));
    Ok(root)
}

fn affine(t: usvg::Transform) -> Affine {
    Affine::new([t.sx, t.ky, t.kx, t.sy, t.tx, t.ty].map(f64::from))
}

/// `t` maps the SVG group to the node `parent`. Every matrix goes into the points, so nothing is left to lose.
fn children(doc: &mut Doc, g: &usvg::Group, parent: Id, t: Affine) {
    for c in g.children() {
        match c {
            usvg::Node::Group(g) => {
                let t = t * affine(g.transform());
                let plain = g.opacity().get() >= 1.0 && g.clip_path().is_none() && g.mask().is_none() && g.filters().is_empty();
                if plain && (g.children().len() == 1 || g.id().is_empty()) {
                    children(doc, g, parent, t);
                    continue;
                }
                let name = if g.id().is_empty() { "Group" } else { g.id() };
                let id = doc.insert(Node::new(Kind::Group, name, Rect::ZERO), parent, None);
                doc.node_mut(id).opacity = g.opacity().get();
                if let Some(clip) = g.clip_path() {
                    let mut p = BezPath::new();
                    collect(clip.root(), t * affine(clip.transform()), &mut p);
                    let paths = geom::to_subpaths(&p);
                    if !paths.is_empty() {
                        let mut m = geom::vector_node(paths, false, "Clip path");
                        m.mask = true;
                        m.fills = vec![Paint::solid(Color::BLACK)];
                        doc.insert(m, id, None);
                    }
                }
                children(doc, g, id, t);
                if doc.children(id).is_empty() {
                    doc.remove(id);
                }
            }
            usvg::Node::Path(p) if p.is_visible() => path(doc, p, parent, t),
            usvg::Node::Path(_) => {}
            usvg::Node::Text(x) => children(doc, x.flattened(), parent, t),
            usvg::Node::Image(i) => {
                let b = i.size();
                let r = t.transform_rect_bbox(Rect::new(0.0, 0.0, b.width() as f64, b.height() as f64));
                let bytes: Arc<Vec<u8>> = match i.kind() {
                    usvg::ImageKind::JPEG(b) | usvg::ImageKind::PNG(b) | usvg::ImageKind::GIF(b) | usvg::ImageKind::WEBP(b) => b.clone(),
                    usvg::ImageKind::SVG(tree) => {
                        children(doc, tree.root(), parent, t);
                        continue;
                    }
                };
                let key = doc.add_image(bytes.to_vec());
                let mut n = Node::new(Kind::Rect, "Image", r);
                let mut p = Paint::image(key);
                if let PaintKind::Image { mode, .. } = &mut p.kind {
                    *mode = ImageMode::Stretch;
                }
                n.fills = vec![p];
                doc.insert(n, parent, None);
            }
        }
    }
}

fn collect(g: &usvg::Group, t: Affine, out: &mut BezPath) {
    for c in g.children() {
        match c {
            usvg::Node::Group(g) => collect(g, t * affine(g.transform()), out),
            usvg::Node::Path(p) => out.extend(t * bez(p.data())),
            usvg::Node::Text(x) => collect(x.flattened(), t, out),
            usvg::Node::Image(_) => {}
        }
    }
}

fn bez(p: &usvg::tiny_skia_path::Path) -> BezPath {
    use usvg::tiny_skia_path::PathSegment::*;
    let q = |p: usvg::tiny_skia_path::Point| Point::new(p.x as f64, p.y as f64);
    let mut out = BezPath::new();
    for s in p.segments() {
        match s {
            MoveTo(p) => out.move_to(q(p)),
            LineTo(p) => out.line_to(q(p)),
            QuadTo(a, p) => out.quad_to(q(a), q(p)),
            CubicTo(a, b, p) => out.curve_to(q(a), q(b), q(p)),
            Close => out.close_path(),
        }
    }
    out
}

fn path(doc: &mut Doc, p: &usvg::Path, parent: Id, t: Affine) {
    let paths = geom::to_subpaths(&(t * bez(p.data())));
    if paths.is_empty() {
        return;
    }
    let even_odd = p.fill().is_some_and(|f| f.rule() == usvg::FillRule::EvenOdd);
    let name = if p.id().is_empty() { "Vector" } else { p.id() };
    let mut n = geom::vector_node(paths, even_odd, name);
    // From the space of the path to the unit square of the new node.
    let size = Vec2::new(n.w.max(1e-6), n.h.max(1e-6));
    let unit = Affine::scale_non_uniform(1.0 / size.x, 1.0 / size.y) * Affine::translate((-n.x, -n.y)) * t;
    n.fills = p.fill().and_then(|f| paint(doc, f.paint(), f.opacity().get(), unit)).into_iter().collect();
    if let Some(s) = p.stroke() {
        n.strokes = paint(doc, s.paint(), s.opacity().get(), unit).into_iter().collect();
        let k = t.determinant().abs().sqrt();
        n.stroke = Stroke {
            weight: s.width().get() as f64 * k,
            align: StrokeAlign::Center,
            cap: match s.linecap() {
                usvg::LineCap::Butt => Cap::Butt,
                usvg::LineCap::Round => Cap::Round,
                usvg::LineCap::Square => Cap::Square,
            },
            join: match s.linejoin() {
                usvg::LineJoin::Round => Join::Round,
                usvg::LineJoin::Bevel => Join::Bevel,
                _ => Join::Miter,
            },
            dash: s.dasharray().and_then(|d| d.first()).map_or(0.0, |v| *v as f64 * k),
            gap: s.dasharray().and_then(|d| d.get(1)).map_or(0.0, |v| *v as f64 * k),
            ..Default::default()
        };
    }
    doc.insert(n, parent, None);
}

fn paint(doc: &mut Doc, p: &usvg::Paint, opacity: f32, unit: Affine) -> Option<Paint> {
    let color = |c: usvg::Color, a: f32| Color::from_bytes([c.red, c.green, c.blue, 255]).alpha(a);
    let stops = |g: &usvg::BaseGradient| g.stops().iter().map(|s| Stop { at: s.offset().get(), color: color(s.color(), s.opacity().get()) }).collect::<Vec<_>>();
    let gradient = |ty, from: Point, to: Point, stops| {
        let mut p = Paint::solid(Color::BLACK);
        p.kind = PaintKind::Gradient(Gradient { ty, from, to, stops });
        p.opacity = opacity;
        p
    };
    Some(match p {
        usvg::Paint::Color(c) => Paint::solid(color(*c, opacity)),
        usvg::Paint::LinearGradient(g) => {
            let t = unit * affine(g.transform());
            let q = |x: f32, y: f32| t * Point::new(x as f64, y as f64);
            gradient(GradientType::Linear, q(g.x1(), g.y1()), q(g.x2(), g.y2()), stops(g))
        }
        usvg::Paint::RadialGradient(g) => {
            let t = unit * affine(g.transform());
            let c = Point::new(g.cx() as f64, g.cy() as f64);
            gradient(GradientType::Radial, t * c, t * (c + Vec2::new(g.r().get() as f64, 0.0)), stops(g))
        }
        usvg::Paint::Pattern(p) => {
            let mut out = photo(doc, p.root(), unit * affine(p.transform()) * affine(p.root().transform()))?;
            out.opacity = opacity;
            out
        }
    })
}

/// Design programs write a picture in a shape as a pattern with one image. `t` leads to the unit square of the shape.
fn photo(doc: &mut Doc, g: &usvg::Group, t: Affine) -> Option<Paint> {
    g.children().iter().find_map(|c| match c {
        usvg::Node::Group(g) => photo(doc, g, t * affine(g.transform())),
        usvg::Node::Image(i) => {
            let bytes = match i.kind() {
                usvg::ImageKind::JPEG(b) | usvg::ImageKind::PNG(b) | usvg::ImageKind::GIF(b) | usvg::ImageKind::WEBP(b) => b,
                usvg::ImageKind::SVG(_) => return None,
            };
            let place = t * Affine::scale_non_uniform(i.size().width() as f64, i.size().height() as f64);
            if place.determinant().abs() < 1e-12 {
                return None;
            }
            // The part of the picture that the shape shows.
            let part = place.inverse().transform_rect_bbox(Rect::new(0.0, 0.0, 1.0, 1.0));
            let whole = [part.x0, part.y0, 1.0 - part.x1, 1.0 - part.y1].iter().all(|v| v.abs() < 2e-3);
            let bytes = if whole { bytes.to_vec() } else { crate::figma::crop(bytes, part)? };
            let mut p = Paint::image(doc.add_image(bytes));
            if let PaintKind::Image { mode, .. } = &mut p.kind {
                *mode = ImageMode::Stretch;
            }
            Some(p)
        }
        _ => None,
    })
}

/// Bounds with everything that sticks out, for exports.
pub fn ink_bounds(doc: &Doc, id: Id) -> Rect {
    let Some(n) = doc.get(id) else { return Rect::ZERO };
    if n.is_frame() && n.clip {
        return doc.bounds(id);
    }
    let over = n.overflow().min(if n.is_open_path() { n.stroke_width() * 2.0 } else { f64::MAX });
    let own = doc.world(id).transform_rect_bbox(n.local_rect().inflate(over, over));
    n.children.iter().filter(|c| doc.get(**c).is_some_and(|c| c.visible)).map(|c| ink_bounds(doc, *c)).fold(own, |a, b| a.union(b))
}

