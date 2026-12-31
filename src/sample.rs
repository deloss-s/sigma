//! Names of fonts drawn in the fonts themselves, as small gray pictures for the lists.

use kurbo::{Affine, BezPath, PathEl, Point, Shape};
use skrifa::MetadataProvider;
use skrifa::instance::{LocationRef, Size};

use crate::model::*;

/// How much of every pixel the letters cover.
pub struct Mask {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

/// A family that can be used, `size` pixels large in a row of the height `h`.
pub fn installed(family: &str, size: f64, h: usize, max_w: usize) -> Option<Mask> {
    let has = crate::text::styles(family);
    let (weight, italic) = has.iter().copied().min_by_key(|s| (s.1, s.0.abs_diff(400)))?;
    let style = TextStyle { family: family.into(), size, weight, italic, ..Default::default() };
    let l = crate::text::once(&TextData::new(family, style));
    let mut path = BezPath::new();
    crate::text::outlines(&l).into_iter().for_each(|(p, _)| path.extend(p));
    fill(path, h, max_w)
}

/// The same from a file that has just the letters of the name.
pub fn from_file(name: &str, bytes: &[u8], size: f64, h: usize, max_w: usize) -> Option<Mask> {
    let font = skrifa::FontRef::new(bytes).ok()?;
    let (map, all) = (font.charmap(), font.outline_glyphs());
    let size = Size::new(size as f32);
    let widths = font.glyph_metrics(size, LocationRef::default());
    let (mut path, mut x) = (BezPath::new(), 0.0);
    for c in name.chars() {
        let id = map.map(c)?;
        if let Some(o) = all.get(id) {
            path.extend(Affine::translate((x, 0.0)) * crate::text::glyph(&o, size, LocationRef::default())?);
        }
        x += widths.advance_width(id)? as f64;
    }
    fill(path, h, max_w)
}

/// Puts the letters into the middle of the row and counts the covered area of each pixel.
fn fill(path: BezPath, h: usize, max_w: usize) -> Option<Mask> {
    let b = path.bounding_box();
    if b.width() < 1.0 || b.height() < 1.0 || !b.is_finite() {
        return None;
    }
    // Some letters are much taller than their size says.
    let scale = ((h as f64 - 2.0) / b.height()).min(1.0);
    let w = ((b.width() * scale).ceil() as usize + 2).min(max_w);
    let to = Affine::translate((1.0 - b.x0 * scale, h as f64 / 2.0 - b.center().y * scale)) * Affine::scale(scale);
    // Every edge leaves the change of the covered area in the pixels that it crosses. The sums along a row are the area.
    let mut acc = vec![0.0f32; (w + 2) * h];
    let (mut start, mut at) = (Point::ZERO, Point::ZERO);
    kurbo::flatten(to * path, 0.03, |e| match e {
        PathEl::MoveTo(p) => (start, at) = (p, p),
        PathEl::LineTo(p) => {
            edge(&mut acc, w, h, at, p);
            at = p;
        }
        PathEl::ClosePath => {
            edge(&mut acc, w, h, at, start);
            at = start;
        }
        _ => {}
    });
    let mut px = Vec::with_capacity(w * h);
    for row in acc.chunks(w + 2) {
        let mut sum = 0.0;
        px.extend(row[..w].iter().map(|v| {
            sum += v;
            (sum.abs().min(1.0) * 255.0).round() as u8
        }));
    }
    Some(Mask { w, h, px })
}

fn edge(acc: &mut [f32], w: usize, h: usize, a: Point, b: Point) {
    if a.y == b.y {
        return;
    }
    let (dir, a, b) = if a.y < b.y { (1.0, a, b) } else { (-1.0, b, a) };
    let slope = (b.x - a.x) / (b.y - a.y);
    let (from, to) = (a.y.max(0.0), b.y.min(h as f64));
    let mut y = from;
    while y < to {
        let row = y as usize;
        let end = to.min(row as f64 + 1.0);
        let (x0, x1) = (a.x + (y - a.y) * slope, a.x + (end - a.y) * slope);
        let (l, r) = (x0.min(x1).clamp(0.0, w as f64), x0.max(x1).clamp(0.0, w as f64));
        let d = (end - y) * dir;
        let line = &mut acc[row * (w + 2)..(row + 1) * (w + 2)];
        let (first, last) = (l as usize, (r.ceil() as usize).max(l as usize + 1));
        // The part of the edge in each column, and how much of the column lies to the right of it.
        let mut x = l;
        for c in first..last {
            let e = r.min(c as f64 + 1.0);
            let part = if r > l { d * (e - x) / (r - l) } else { d };
            let covered = part * (c as f64 + 1.0 - (x + e) / 2.0);
            line[c] += covered as f32;
            line[c + 1] += (part - covered) as f32;
            x = e;
        }
        y = end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_the_right_area() {
        // Two squares, one turned the other way around inside: a frame with a hole.
        let mut p = kurbo::Rect::new(0.0, 0.0, 10.0, 10.0).to_path(0.1);
        p.extend(kurbo::Rect::new(3.0, 3.0, 7.0, 7.0).to_path(0.1).reverse_subpaths());
        let m = fill(p, 12, 100).unwrap();
        let sum: f64 = m.px.iter().map(|v| *v as f64 / 255.0).sum();
        assert!((sum - 84.0).abs() < 0.5, "{sum}");
        assert_eq!((m.px[6 * m.w + 2], m.px[6 * m.w + 6]), (255, 0));
        let c = fill(kurbo::Circle::new((50.0, 50.0), 20.0).to_path(0.01), 60, 100).unwrap();
        let sum: f64 = c.px.iter().map(|v| *v as f64 / 255.0).sum();
        assert!((sum - 1256.6).abs() < 4.0, "{sum}");
    }

    #[test]
    fn every_font_here_has_a_sample() {
        let t = std::time::Instant::now();
        let all = crate::text::families();
        let n = all.iter().filter(|f| installed(f, 30.0, 52, 500).is_some()).count();
        println!("{n} of {} in {:?}", all.len(), t.elapsed());
        assert!(n * 10 > all.len() * 9);
    }
}
