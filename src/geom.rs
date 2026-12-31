//! Outlines of objects and the operations on them. Everything is in the object's own space.

use kurbo::{Affine, Arc as KArc, BezPath, ParamCurve, PathEl, PathSeg, Point, Rect, Shape, Vec2};

use crate::model::*;

pub const TOL: f64 = 0.05;

/// The outline that fills and strokes follow. Groups and pages have none; booleans take it from their children.
pub fn outline(doc: &Doc, n: &Node) -> BezPath {
    let r = n.local_rect();
    match &n.kind {
        Kind::Page | Kind::Group => BezPath::new(),
        Kind::Boolean(op) => boolean_outline(doc, n, *op),
        Kind::Rect | Kind::Frame => rounded_rect(r, n.radii),
        Kind::Ellipse { start, sweep, inner } => ellipse(r, *start, *sweep, *inner),
        Kind::Polygon { sides } => {
            let pts = ring((*sides).max(3), |_| 1.0);
            polygon(&pts, r, n.radii[0])
        }
        Kind::Star { points, inner } => {
            let pts = ring((*points).max(3) * 2, |i| if i % 2 == 0 { 1.0 } else { *inner });
            polygon(&pts, r, n.radii[0])
        }
        Kind::Vector { paths, .. } => {
            let mut p = BezPath::new();
            for s in paths {
                if n.radii[0] > 0.0 {
                    p.extend(round_corners(s, n.radii[0]).elements().iter().copied());
                } else {
                    p.extend(subpath(s).elements().iter().copied());
                }
            }
            p
        }
        Kind::Text(_) => crate::text::outline(n),
    }
}

pub fn is_even_odd(n: &Node) -> bool {
    matches!(n.kind, Kind::Vector { even_odd: true, .. })
}

pub fn fill_rule(n: &Node) -> vello::peniko::Fill {
    if is_even_odd(n) { vello::peniko::Fill::EvenOdd } else { vello::peniko::Fill::NonZero }
}

fn ring(count: u32, radius: impl Fn(u32) -> f64) -> Vec<Point> {
    (0..count)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / count as f64 - std::f64::consts::FRAC_PI_2;
            Point::new(0.5 + a.cos() * 0.5 * radius(i), 0.5 + a.sin() * 0.5 * radius(i))
        })
        .collect()
}

fn polygon(unit: &[Point], r: Rect, radius: f64) -> BezPath {
    let pts = unit.iter().map(|p| Anchor::corner(Point::new(p.x * r.width(), p.y * r.height()))).collect();
    round_corners(&SubPath { pts, closed: true }, radius)
}

pub fn clamp_radii(r: Rect, radii: [f64; 4]) -> [f64; 4] {
    let [a, b, c, d] = radii.map(|v| v.max(0.0));
    let k = [(a + b, r.width()), (c + d, r.width()), (b + c, r.height()), (a + d, r.height())]
        .into_iter()
        .filter(|(sum, _)| *sum > 0.0)
        .map(|(sum, side)| side.max(0.0) / sum)
        .fold(1.0, f64::min);
    [a * k, b * k, c * k, d * k]
}

pub fn rounded_rect(r: Rect, radii: [f64; 4]) -> BezPath {
    let [a, b, c, d] = clamp_radii(r, radii);
    if a + b + c + d <= 0.0 {
        return r.to_path(TOL);
    }
    kurbo::RoundedRect::from_rect(r, (a, b, c, d)).to_path(1e-3)
}

fn ellipse(r: Rect, start: f64, sweep: f64, inner: f64) -> BezPath {
    let full = sweep.abs() >= 359.999;
    let map = Affine::scale_non_uniform(r.width() / 2.0, r.height() / 2.0) * Affine::translate((1.0, 1.0));
    let arc = |radius: f64, from: f64, by: f64| KArc::new(Point::ZERO, (radius, radius), from.to_radians(), by.to_radians(), 0.0);
    let mut p = BezPath::new();
    if full {
        for (radius, by) in [(1.0, 360.0), (inner, -360.0)] {
            if radius > 0.0 {
                p.extend(arc(radius, 0.0, by).to_path(1e-4));
                p.close_path();
            }
        }
    } else {
        p.extend(arc(1.0, start, sweep).to_path(1e-4));
        if inner > 0.0 {
            let back = arc(inner, start + sweep, -sweep).to_path(1e-4);
            let mut els = back.elements().iter().copied();
            if let Some(PathEl::MoveTo(q)) = els.next() {
                p.line_to(q);
            }
            p.extend(els);
        } else {
            p.line_to(Point::ZERO);
        }
        p.close_path();
    }
    p.apply_affine(map);
    p
}

pub fn segment(a: &Anchor, b: &Anchor) -> PathSeg {
    if a.hout == Vec2::ZERO && b.hin == Vec2::ZERO {
        PathSeg::Line(kurbo::Line::new(a.p, b.p))
    } else {
        PathSeg::Cubic(kurbo::CubicBez::new(a.p, a.p + a.hout, b.p + b.hin, b.p))
    }
}

/// Pairs of point indices, one for each side of the path.
pub fn sides(s: &SubPath) -> Vec<(usize, usize)> {
    let n = s.pts.len();
    let mut out: Vec<_> = (1..n).map(|i| (i - 1, i)).collect();
    if s.closed && n > 1 {
        out.push((n - 1, 0));
    }
    out
}

pub fn subpath(s: &SubPath) -> BezPath {
    let mut p = BezPath::new();
    let Some(first) = s.pts.first() else { return p };
    p.move_to(first.p);
    for (a, b) in sides(s) {
        p.push(segment(&s.pts[a], &s.pts[b]).as_path_el());
    }
    if s.closed {
        p.close_path();
    }
    p
}

/// Rounds the corners between straight sides.
fn round_corners(s: &SubPath, radius: f64) -> BezPath {
    let n = s.pts.len();
    if radius <= 0.0 || n < 3 {
        return subpath(s);
    }
    // Where the path arrives before each corner and leaves after it.
    let cut = |i: usize| -> Option<(Point, Point)> {
        if !s.closed && (i == 0 || i == n - 1) {
            return None;
        }
        let (a, b, c) = (&s.pts[(i + n - 1) % n], &s.pts[i], &s.pts[(i + 1) % n]);
        let straight = [a.hout, b.hin, b.hout, c.hin].iter().all(|h| *h == Vec2::ZERO);
        let (u, v) = (a.p - b.p, c.p - b.p);
        if !straight || u.hypot() < 1e-6 || v.hypot() < 1e-6 {
            return None;
        }
        let angle = (u.dot(v) / (u.hypot() * v.hypot())).clamp(-1.0, 1.0).acos();
        if angle < 1e-3 || angle > std::f64::consts::PI - 1e-3 {
            return None;
        }
        let d = (radius / (angle / 2.0).tan()).min(u.hypot() / 2.0).min(v.hypot() / 2.0);
        Some((b.p + u.normalize() * d, b.p + v.normalize() * d))
    };
    let mut p = BezPath::new();
    let corner = |p: &mut BezPath, i: usize, a: Point, b: Point| {
        let c = s.pts[i].p;
        // The cubic closest to the arc that touches both sides.
        let (u, v) = (a - c, b - c);
        let half = (u.dot(v) / (u.hypot() * v.hypot())).clamp(-1.0, 1.0).acos() / 2.0;
        let turn = std::f64::consts::PI - 2.0 * half;
        let r = u.hypot() * half.tan();
        let k = 4.0 / 3.0 * (turn / 4.0).tan() * r / u.hypot();
        p.curve_to(a - u * k, b - v * k, b);
    };
    match cut(0) {
        Some((_, b)) => p.move_to(b),
        None => p.move_to(s.pts[0].p),
    }
    for (a, b) in sides(s) {
        match cut(b) {
            Some((x, y)) => {
                p.line_to(x);
                corner(&mut p, b, x, y);
            }
            None => p.push(segment(&s.pts[a], &s.pts[b]).as_path_el()),
        }
    }
    if s.closed {
        p.close_path();
    }
    p
}

/// Turns any outline into editable points.
pub fn to_subpaths(path: &BezPath) -> Vec<SubPath> {
    let mut out: Vec<SubPath> = vec![];
    let mut cur = SubPath::default();
    let flush = |cur: &mut SubPath, out: &mut Vec<SubPath>| {
        let mut s = std::mem::take(cur);
        if s.closed && s.pts.len() > 1 {
            let (first, last) = (s.pts[0], s.pts[s.pts.len() - 1]);
            if first.p.distance(last.p) < 1e-4 {
                s.pts[0].hin = last.hin;
                s.pts.pop();
            }
        }
        if s.pts.len() > 1 {
            out.push(s);
        }
    };
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                flush(&mut cur, &mut out);
                cur.pts.push(Anchor::corner(p));
            }
            PathEl::ClosePath => {
                let start = cur.pts.first().map(|a| a.p);
                cur.closed = true;
                flush(&mut cur, &mut out);
                cur.pts.extend(start.map(Anchor::corner));
            }
            el => {
                let (c1, c2, p) = match el {
                    PathEl::LineTo(p) => (None, None, p),
                    PathEl::QuadTo(c, p) => {
                        let from = cur.pts.last().map_or(p, |a| a.p);
                        (Some(from + (c - from) * (2.0 / 3.0)), Some(p + (c - p) * (2.0 / 3.0)), p)
                    }
                    PathEl::CurveTo(a, b, p) => (Some(a), Some(b), p),
                    _ => unreachable!(),
                };
                if let (Some(a), Some(l)) = (c1, cur.pts.last_mut()) {
                    l.hout = a - l.p;
                }
                cur.pts.push(Anchor { p, hin: c2.map_or(Vec2::ZERO, |c| c - p), hout: Vec2::ZERO });
            }
        }
    }
    flush(&mut cur, &mut out);
    out
}

pub fn paths_bounds(paths: &[SubPath]) -> Rect {
    paths.iter().filter(|s| !s.pts.is_empty()).map(|s| subpath(s).bounding_box()).reduce(|a, b| a.union(b)).unwrap_or(Rect::ZERO)
}

pub fn map_paths(paths: &mut [SubPath], t: Affine) {
    let c = t.as_coeffs();
    let linear = Affine::new([c[0], c[1], c[2], c[3], 0.0, 0.0]);
    for a in paths.iter_mut().flat_map(|s| &mut s.pts) {
        a.p = t * a.p;
        a.hin = (linear * a.hin.to_point()).to_vec2();
        a.hout = (linear * a.hout.to_point()).to_vec2();
    }
}

/// After its points have moved, fits the box of a vector around them without moving it on the page.
pub fn refit_vector(n: &mut Node) {
    let old = n.transform();
    let Kind::Vector { paths, .. } = &mut n.kind else { return };
    let b = paths_bounds(paths);
    map_paths(paths, Affine::translate(-b.origin().to_vec2()));
    (n.w, n.h) = (b.width(), b.height());
    n.set_transform(old * Affine::translate(b.origin().to_vec2()));
}

/// Makes a vector out of a path in the space of the parent.
pub fn vector_node(mut paths: Vec<SubPath>, even_odd: bool, name: &str) -> Node {
    let b = paths_bounds(&paths);
    map_paths(&mut paths, Affine::translate(-b.origin().to_vec2()));
    Node::new(Kind::Vector { paths, even_odd }, name, b)
}

pub fn kurbo_stroke(s: &Stroke, width: f64) -> kurbo::Stroke {
    let cap = match s.cap {
        Cap::Butt => kurbo::Cap::Butt,
        Cap::Round => kurbo::Cap::Round,
        Cap::Square => kurbo::Cap::Square,
    };
    let join = match s.join {
        Join::Miter => kurbo::Join::Miter,
        Join::Round => kurbo::Join::Round,
        Join::Bevel => kurbo::Join::Bevel,
    };
    let k = kurbo::Stroke::new(width).with_caps(cap).with_join(join).with_miter_limit(8.0);
    if s.dash > 0.0 { k.with_dashes(0.0, [s.dash, if s.gap > 0.0 { s.gap } else { s.dash }]) } else { k }
}

/// Arrow heads: the part to fill and the part to stroke.
pub fn tips(n: &Node) -> (BezPath, BezPath) {
    let (mut fill, mut line) = (BezPath::new(), BezPath::new());
    let Kind::Vector { paths, .. } = &n.kind else { return (fill, line) };
    let w = n.stroke.weight;
    for s in paths.iter().filter(|s| !s.closed && s.pts.len() > 1) {
        let last = s.pts.len() - 1;
        let first = segment(&s.pts[0], &s.pts[1]);
        let end = segment(&s.pts[last - 1], &s.pts[last]);
        for (tip, at, inside) in [(n.stroke.start, first.eval(0.0), first.eval(0.02)), (n.stroke.end, end.eval(1.0), end.eval(0.98))] {
            let dir = at - inside;
            if tip == Tip::None || dir.hypot() < 1e-9 {
                continue;
            }
            let t = Affine::translate(at.to_vec2()) * Affine::rotate(dir.atan2());
            let size = w * 2.0 + 4.0;
            match tip {
                Tip::Arrow => {
                    let mut p = BezPath::new();
                    p.move_to((-size * 1.2, -size));
                    p.line_to((0.0, 0.0));
                    p.line_to((-size * 1.2, size));
                    line.extend(t * p);
                }
                Tip::Triangle => {
                    let mut p = BezPath::new();
                    p.move_to((-size, -size * 0.8));
                    p.line_to((size * 0.4, 0.0));
                    p.line_to((-size, size * 0.8));
                    p.close_path();
                    fill.extend(t * p);
                }
                Tip::Circle => fill.extend(t * kurbo::Circle::new((0.0, 0.0), size * 0.6).to_path(1e-3)),
                Tip::Square => fill.extend(t * Rect::from_center_size((0.0, 0.0), (size, size)).to_path(1e-3)),
                Tip::None => {}
            }
        }
    }
    (fill, line)
}

/// The area between a box and the box moved in by the width of each side.
pub fn sides_path(n: &Node, w: [f64; 4]) -> BezPath {
    let r = n.local_rect();
    let k = match n.stroke.align {
        StrokeAlign::Inside => 0.0,
        StrokeAlign::Center => 0.5,
        StrokeAlign::Outside => 1.0,
    };
    let grow = |r: Rect, k: f64| Rect::new(r.x0 - w[3] * k, r.y0 - w[0] * k, r.x1 + w[1] * k, r.y1 + w[2] * k);
    let round = |by: f64| n.radii.map(|v| if v > 0.0 { (v + by).max(0.0) } else { 0.0 });
    let most = w.into_iter().fold(0.0, f64::max);
    let mut p = rounded_rect(grow(r, k), round(most * k));
    let inner = grow(r, k - 1.0);
    if inner.width() > 0.0 && inner.height() > 0.0 {
        p.extend(rounded_rect(inner, round(most * (k - 1.0))).reverse_subpaths());
    }
    p
}

/// The stroke as an area to fill.
pub fn stroke_area(doc: &Doc, n: &Node) -> BezPath {
    if let (Some(w), true) = (n.stroke.sides, n.has_corners()) {
        return sides_path(n, w);
    }
    let shape = outline(doc, n);
    let open = n.is_open_path();
    let align = if open || n.text().is_some() { StrokeAlign::Center } else { n.stroke.align };
    let k = if align == StrokeAlign::Center { 1.0 } else { 2.0 };
    let opts = kurbo::StrokeOpts::default();
    let wide = kurbo::stroke(shape.elements().iter().copied(), &kurbo_stroke(&n.stroke, n.stroke.weight * k), &opts, 0.02);
    let mut area = match align {
        StrokeAlign::Center => wide,
        StrokeAlign::Inside => combine(&wide, &shape, BoolOp::Intersect, false),
        StrokeAlign::Outside => combine(&wide, &shape, BoolOp::Subtract, false),
    };
    let (fill, line) = tips(n);
    area.extend(fill);
    if !line.is_empty() {
        let plain = kurbo_stroke(&Stroke { dash: 0.0, ..n.stroke.clone() }, n.stroke.weight);
        area.extend(kurbo::stroke(line, &plain, &opts, 0.02));
    }
    area
}

fn close_all(p: &BezPath) -> BezPath {
    let mut out = BezPath::new();
    let mut open = false;
    for el in p.elements() {
        if matches!(el, PathEl::MoveTo(_)) && open {
            out.close_path();
        }
        open = !matches!(el, PathEl::ClosePath);
        out.push(*el);
    }
    if open && !out.is_empty() {
        out.close_path();
    }
    out
}

pub fn combine(a: &BezPath, b: &BezPath, op: BoolOp, even_odd: bool) -> BezPath {
    use linesweeper::{BinaryOp, FillRule};
    let (a, b) = (close_all(a), close_all(b));
    let op = match op {
        BoolOp::Union => BinaryOp::Union,
        BoolOp::Subtract => BinaryOp::Difference,
        BoolOp::Intersect => BinaryOp::Intersection,
        BoolOp::Exclude => BinaryOp::Xor,
    };
    let rule = if even_odd { FillRule::EvenOdd } else { FillRule::NonZero };
    let size = a.bounding_box().union(b.bounding_box());
    let eps = (size.width().max(size.height()) * 1e-5).max(1e-4);
    let run = || {
        let c = linesweeper::binary_op_with_eps(&a, &b, rule, op, eps).ok()?;
        let mut out = BezPath::new();
        for c in c.contours() {
            out.extend(c.path.elements().iter().copied());
        }
        Some(out)
    };
    // The library is young: a strange path must not take the program down.
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
        Ok(Some(p)) => tidy(&p),
        _ => a,
    }
}

/// Drops the tiny sides that intersections leave behind.
fn tidy(p: &BezPath) -> BezPath {
    let mut out = BezPath::new();
    let mut at = Point::ZERO;
    for el in p.elements() {
        if let Some(end) = el.end_point() {
            if !matches!(el, PathEl::MoveTo(_)) && end.distance(at) < 1e-4 {
                continue;
            }
            at = end;
        }
        out.push(*el);
    }
    out
}

type BoolKey = Vec<std::sync::Arc<Node>>;
thread_local! {
    static BOOLS: std::cell::RefCell<std::collections::HashMap<Id, (BoolKey, BezPath)>> = Default::default();
}

fn boolean_outline(doc: &Doc, n: &Node, op: BoolOp) -> BezPath {
    let key: BoolKey = doc.subtree(n.id).iter().skip(1).filter_map(|i| doc.get(*i).cloned()).collect();
    let same = |k: &BoolKey| k.len() == key.len() && k.iter().zip(&key).all(|(a, b)| std::sync::Arc::ptr_eq(a, b));
    // The operation is part of the slot, so a change of it misses the cache.
    let slot = n.id * 4 + op as u64;
    if let Some(p) = BOOLS.with_borrow(|b| b.get(&slot).filter(|(k, _)| same(k)).map(|x| x.1.clone())) {
        return p;
    }
    let mut acc: Option<BezPath> = None;
    for c in n.children.iter().filter_map(|c| doc.get(*c)).filter(|c| c.visible) {
        let p = c.transform() * silhouette(doc, c);
        acc = Some(match acc {
            None => p,
            Some(a) => combine(&a, &p, op, false),
        });
    }
    let out = acc.unwrap_or_default();
    BOOLS.with_borrow_mut(|b| {
        if b.len() > 2000 {
            b.clear();
        }
        b.insert(slot, (key, out.clone()));
    });
    out
}

/// The area an object covers, as one path: what boolean operations work with.
pub fn silhouette(doc: &Doc, n: &Node) -> BezPath {
    if matches!(n.kind, Kind::Group) || (n.is_frame() && !n.fills.iter().any(|f| f.visible)) {
        let mut acc = BezPath::new();
        for c in n.children.iter().filter_map(|c| doc.get(*c)).filter(|c| c.visible) {
            let p = c.transform() * silhouette(doc, c);
            acc = if acc.is_empty() { p } else { combine(&acc, &p, BoolOp::Union, false) };
        }
        return acc;
    }
    // Something that is only a line counts with the area of the line.
    if (n.is_open_path() || !n.fills.iter().any(|f| f.visible) && n.strokes.iter().any(|s| s.visible)) && n.stroke_width() > 0.0 {
        return stroke_area(doc, n);
    }
    let p = outline(doc, n);
    if is_even_odd(n) { combine(&p, &BezPath::new(), BoolOp::Union, true) } else { p }
}

/// Is the point on the ink of this one object? `slack` is how far off it may be.
pub fn hit(doc: &Doc, n: &Node, p: Point, slack: f64) -> bool {
    if !n.local_rect().inflate(slack + n.stroke_width() * 2.0, slack + n.stroke_width() * 2.0).contains(p) {
        return false;
    }
    if n.text().is_some() {
        return n.local_rect().contains(p);
    }
    let path = outline(doc, n);
    let filled = n.fills.iter().any(|f| f.visible) || (n.is_frame() && n.clip);
    if filled && !n.is_open_path() {
        let w = path.winding(p);
        if if is_even_odd(n) { w % 2 != 0 } else { w != 0 } {
            return true;
        }
    }
    let reach = (n.stroke_width() * if n.stroke.align == StrokeAlign::Center || n.is_open_path() { 0.5 } else { 1.0 }).max(0.0) + slack;
    if !filled || n.stroke_width() > 0.0 {
        return path.segments().any(|s| {
            use kurbo::ParamCurveNearest;
            s.nearest(p, 0.1).distance_sq <= reach * reach
        });
    }
    false
}
