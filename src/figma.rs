//! Objects from Figma: what its Copy leaves on the clipboard, and whole `.fig` files.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::rc::Rc;
use std::sync::Arc;

use base64::Engine;
use kurbo::{Affine, BezPath, Point, Rect, Shape, Vec2};

use crate::geom;
use crate::kiwi::{self, Map, Value};
use crate::model::*;

/// Pictures by the SHA-1 of the file, the name that Figma gives them.
pub type Pictures = HashMap<String, Arc<Vec<u8>>>;

type Guid = (u64, u64);

/// What could not be brought over, to tell the user.
#[derive(Default, Debug)]
pub struct Notes {
    /// Fonts that this computer does not have.
    pub fonts: Vec<String>,
    /// Pictures that the clipboard only names.
    pub pictures: usize,
}

pub fn is_fig(bytes: &[u8]) -> bool {
    bytes.starts_with(b"fig-") || (bytes.starts_with(b"PK") && zip::ZipArchive::new(Cursor::new(bytes)).is_ok_and(|z| z.index_for_name("canvas.fig").is_some()))
}

/// The data that Figma hides in the HTML of the clipboard.
pub fn in_html(html: &str) -> Option<Vec<u8>> {
    let from = html.find("(figma)")? + 7;
    let len = html[from..].find("(/figma)")?;
    let b: String = html[from..from + len].chars().filter(|c| c.is_ascii_alphanumeric() || "+/=".contains(*c)).collect();
    base64::engine::general_purpose::STANDARD.decode(b).ok()
}

/// A `.fig` file as a new document, with its pictures.
pub fn open(bytes: &[u8]) -> Result<(Doc, Pictures, Notes), String> {
    let mut pictures = Pictures::new();
    let mut canvas = vec![];
    if bytes.starts_with(b"PK") {
        let bad = |e: zip::result::ZipError| format!("The file is damaged: {e}");
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(bad)?;
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).map_err(bad)?;
            let name = f.name().map_err(|e| e.to_string())?.into_owned();
            let mut b = vec![];
            if name == "canvas.fig" {
                f.read_to_end(&mut canvas).map_err(|e| e.to_string())?;
            } else if let Some(key) = name.strip_prefix("images/").filter(|k| !k.is_empty()) {
                f.read_to_end(&mut b).map_err(|e| e.to_string())?;
                pictures.insert(key.to_owned(), Arc::new(b));
            }
        }
    } else {
        canvas = bytes.to_vec();
    }
    let msg = kiwi::read(&canvas)?;
    let mut doc = Doc::default();
    let first = doc.pages[0];
    let mut r = Reader::new(&msg, &pictures);
    for page in r.pages() {
        let nc = r.nodes[&page].clone();
        let id = doc.add_page(nc.text("name").unwrap_or("Page"));
        if let Some(c) = nc.map("backgroundColor") {
            doc.node_mut(id).fills = vec![Paint::solid(color(c))];
        }
        for c in r.children(page) {
            r.build(&mut doc, c, id, &[], 0);
        }
        keep_sizes(&mut doc, id, &[id]);
    }
    if doc.pages.len() > 1 {
        doc.pages.retain(|p| *p != first);
        doc.nodes.remove(&first);
    }
    let notes = r.notes();
    Ok((doc, pictures, notes))
}

/// Copied objects go into `parent`. They keep their places among themselves.
pub fn paste(doc: &mut Doc, bytes: &[u8], parent: Id, pictures: &Pictures) -> Result<(Vec<Id>, Notes), String> {
    let msg = kiwi::read(bytes)?;
    let mut r = Reader::new(&msg, pictures);
    let mut out = vec![];
    for page in r.pages() {
        for c in r.children(page) {
            out.extend(r.build(doc, c, parent, &[], 0));
        }
    }
    if out.is_empty() {
        return Err("There is nothing in this copy that Sigma can read".into());
    }
    let page = doc.page_of(parent);
    keep_sizes(doc, page, &out);
    Ok((out, r.notes()))
}

/// Figma knows things that Sigma does not, such as the smallest and the largest size of an object.
/// Where a layout would come out different here, the size is fixed to what it was in Figma.
fn keep_sizes(doc: &mut Doc, page: Id, new: &[Id]) {
    let all: Vec<Id> = new.iter().flat_map(|id| doc.subtree(*id)).collect();
    for _ in 0..8 {
        let mut now = doc.clone();
        crate::layout::settle(&mut now, page);
        let off = |id: Id| {
            let (a, b) = (doc.node(id), now.node(id));
            [(a.w - b.w).abs() > 1.0, (a.h - b.h).abs() > 1.0]
        };
        let mut fix = vec![];
        for id in &all {
            let n = doc.node(*id);
            if n.parent == 0 {
                continue;
            }
            let (differs, above) = (off(*id), off(n.parent));
            for (axis, how) in [n.sizing.0, n.sizing.1].into_iter().enumerate() {
                // Only where the difference begins: the rest follows from it.
                let begins = match how {
                    Sizing::Fixed => false,
                    Sizing::Fill => !above[axis],
                    Sizing::Hug => !doc.children(*id).iter().any(|c| off(*c)[axis] && [doc.node(*c).sizing.0, doc.node(*c).sizing.1][axis] != Sizing::Fill),
                };
                if differs[axis] && begins && n.text().is_none() {
                    fix.push((*id, axis));
                }
            }
        }
        if fix.is_empty() {
            return;
        }
        for (id, axis) in fix {
            let n = doc.node_mut(id);
            *if axis == 0 { &mut n.sizing.0 } else { &mut n.sizing.1 } = Sizing::Fixed;
        }
    }
}

/// The key of a picture, or of a part of it: the box in the unit square of the picture.
fn part_key(name: &str, part: Rect) -> String {
    let near = |a: f64, b: f64| (a - b).abs() < 1e-3;
    if near(part.x0, 0.0) && near(part.y0, 0.0) && near(part.x1, 1.0) && near(part.y1, 1.0) {
        return name.to_owned();
    }
    let n = |v: f64| (v * 1e5).round() as i64;
    format!("{name}_{}_{}_{}_{}", n(part.x0), n(part.y0), n(part.x1), n(part.y1))
}

/// Cuts a part out of a picture. What lies outside of the picture is empty.
pub fn crop(bytes: &[u8], part: Rect) -> Option<Vec<u8>> {
    let img = crate::render::decode(bytes)?;
    let (w, h) = (img.width() as f64, img.height() as f64);
    let (x, y) = ((part.x0 * w).round() as i64, (part.y0 * h).round() as i64);
    let (pw, ph) = ((part.width() * w).round().max(1.0), (part.height() * h).round().max(1.0));
    if pw * ph > 2e8 {
        return None;
    }
    let mut out = image::RgbaImage::new(pw as u32, ph as u32);
    image::imageops::overlay(&mut out, &img.to_rgba8(), -x, -y);
    let whole = x >= 0 && y >= 0 && x as f64 + pw <= w && y as f64 + ph <= h;
    let format = if whole && bytes.starts_with(&[0xff, 0xd8]) { Format::Jpg } else { Format::Png };
    crate::io::encode(&out, format).ok()
}

/// Gives a document the pictures it only has the names of. Says how many were found.
pub fn fill_in(doc: &mut Doc, pictures: &Pictures) -> usize {
    let mut found = 0;
    for key in missing(doc) {
        let mut parts = key.split('_');
        let Some(bytes) = parts.next().and_then(|n| pictures.get(n)) else { continue };
        let n: Vec<f64> = parts.filter_map(|p| p.parse::<f64>().ok()).map(|v| v / 1e5).collect();
        let bytes = if let [a, b, c, d] = n[..] { crop(bytes, Rect::new(a, b, c, d)).map(Arc::new) } else { Some(bytes.clone()) };
        if let Some(b) = bytes {
            doc.images.insert(key, b);
            doc.touch();
            found += 1;
        }
    }
    found
}

fn missing(doc: &Doc) -> Vec<String> {
    let mut out: Vec<String> = doc
        .nodes
        .values()
        .flat_map(|n| n.fills.iter().chain(&n.strokes))
        .filter_map(|p| if let PaintKind::Image { image, .. } = &p.kind { Some(image) } else { None })
        .filter(|k| !doc.images.contains_key(*k))
        .cloned()
        .collect();
    out.sort();
    out.dedup();
    out
}

fn color(m: &Map) -> Color {
    let v = |k| m.num(k).unwrap_or(0.0) as f32;
    Color { r: v("r"), g: v("g"), b: v("b"), a: m.num("a").unwrap_or(1.0) as f32 }
}

fn guid(m: &Map, k: &str) -> Option<Guid> {
    let g = m.map(k)?;
    Some((g.int("sessionID")? as u64, g.int("localID")? as u64))
}

/// The component that a copy shows.
fn symbol(nc: &Map) -> Option<Guid> {
    guid(nc, "overriddenSymbolID").or_else(|| guid(nc.map("symbolData")?, "symbolID"))
}

fn vector(m: &Map, k: &str) -> Option<Vec2> {
    let v = m.map(k)?;
    Some(Vec2::new(v.num("x")?, v.num("y")?))
}

fn matrix(m: &Map, k: &str) -> Option<Affine> {
    let t = m.map(k)?;
    let v = |k| t.num(k).unwrap_or(0.0);
    Some(Affine::new([v("m00"), v("m10"), v("m01"), v("m11"), v("m02"), v("m12")]))
}

fn blend(s: &str) -> Blend {
    match s {
        "NORMAL" => Blend::Normal,
        "DARKEN" => Blend::Darken,
        "MULTIPLY" => Blend::Multiply,
        "COLOR_BURN" | "LINEAR_BURN" => Blend::ColorBurn,
        "LIGHTEN" => Blend::Lighten,
        "SCREEN" => Blend::Screen,
        "COLOR_DODGE" | "LINEAR_DODGE" => Blend::ColorDodge,
        "OVERLAY" => Blend::Overlay,
        "SOFT_LIGHT" => Blend::SoftLight,
        "HARD_LIGHT" => Blend::HardLight,
        "DIFFERENCE" => Blend::Difference,
        "EXCLUSION" => Blend::Exclusion,
        "HUE" => Blend::Hue,
        "SATURATION" => Blend::Saturation,
        "COLOR" => Blend::Color,
        "LUMINOSITY" => Blend::Luminosity,
        _ => Blend::PassThrough,
    }
}

/// "SemiBold Italic" and the like. The weights go from the longest name to the shortest.
fn weight_of(style: &str) -> (u16, bool) {
    let s: String = style.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
    const NAMES: [(&str, u16); 16] = [
        ("extralight", 200),
        ("ultralight", 200),
        ("semibold", 600),
        ("demibold", 600),
        ("extrabold", 800),
        ("ultrabold", 800),
        ("hairline", 100),
        ("thin", 100),
        ("light", 300),
        ("medium", 500),
        ("black", 900),
        ("heavy", 900),
        ("demi", 600),
        ("bold", 700),
        ("regular", 400),
        ("book", 400),
    ];
    let w = NAMES.iter().find(|n| s.contains(n.0)).map_or(400, |n| n.1);
    (w, s.contains("italic") || s.contains("oblique"))
}

/// Commands with their points: close, move, line, quadratic and cubic curve.
fn outline(b: &[u8]) -> BezPath {
    let mut out = BezPath::new();
    let mut at = 0;
    let mut started = false;
    while let Some(c) = b.get(at) {
        at += 1;
        let n = match c {
            0 => {
                if started {
                    out.close_path();
                }
                started = false;
                continue;
            }
            1 | 2 => 1,
            3 => 2,
            4 => 3,
            _ => break,
        };
        let Some(raw) = b.get(at..at + n * 8) else { break };
        at += n * 8;
        let f = |i: usize| f32::from_le_bytes([raw[i], raw[i + 1], raw[i + 2], raw[i + 3]]) as f64;
        let p: Vec<Point> = (0..n).map(|i| Point::new(f(i * 8), f(i * 8 + 4))).collect();
        if p.iter().any(|p| !p.is_finite()) {
            break;
        }
        if n == 1 && *c == 1 || !started {
            out.move_to(p[n - 1]);
            started = true;
        } else {
            match p[..] {
                [p] => out.line_to(p),
                [a, p] => out.quad_to(a, p),
                [a, b, p] => out.curve_to(a, b, p),
                _ => {}
            }
        }
    }
    out
}

fn area(s: &SubPath) -> f64 {
    geom::subpath(s).area()
}

/// Whether a path makes a hole depends on its direction, and only the finished outline knows it.
fn turn_alike(paths: &mut [SubPath], filled: &[SubPath]) {
    let frame = |s: &SubPath| geom::subpath(s).bounding_box();
    let known: Vec<(Rect, f64)> = filled.iter().map(|s| (frame(s), area(s))).collect();
    for s in paths.iter_mut().filter(|s| s.closed) {
        let b = frame(s);
        let far = |r: &Rect| (r.x0 - b.x0).abs() + (r.y0 - b.y0).abs() + (r.x1 - b.x1).abs() + (r.y1 - b.y1).abs();
        let Some(near) = known.iter().min_by(|a, b| far(&a.0).total_cmp(&far(&b.0))) else { return };
        if near.1 * area(s) < 0.0 {
            s.pts.reverse();
            for a in &mut s.pts {
                std::mem::swap(&mut a.hin, &mut a.hout);
            }
        }
    }
}

struct Side {
    from: usize,
    to: usize,
    hout: Vec2,
    hin: Vec2,
}

/// The points and sides of a drawing. Any number of sides may meet in a point.
struct Network {
    /// With the number of a style.
    points: Vec<(usize, Point)>,
    sides: Vec<Side>,
}

fn network(b: &[u8]) -> Option<Network> {
    let u = |i: usize| b.get(i * 4..i * 4 + 4).map(|v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]) as usize);
    let f = |i: usize| b.get(i * 4..i * 4 + 4).map(|v| f32::from_le_bytes([v[0], v[1], v[2], v[3]]) as f64).filter(|v| v.is_finite());
    let (np, ns) = (u(0)?, u(1)?);
    if np.checked_mul(12)?.checked_add(ns.checked_mul(28)?)? > b.len() {
        return None;
    }
    let points = (0..np).map(|i| Some((u(3 + i * 3)?, Point::new(f(4 + i * 3)?, f(5 + i * 3)?)))).collect::<Option<Vec<_>>>()?;
    let at = 3 + np * 3;
    let sides = (0..ns)
        .map(|i| {
            let k = at + i * 7;
            let s = Side { from: u(k + 1)?, hout: Vec2::new(f(k + 2)?, f(k + 3)?), to: u(k + 4)?, hin: Vec2::new(f(k + 5)?, f(k + 6)?) };
            (s.from < np && s.to < np).then_some(s)
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Network { points, sides })
}

impl Network {
    fn degrees(&self) -> Vec<usize> {
        let mut d = vec![0; self.points.len()];
        for s in &self.sides {
            d[s.from] += 1;
            d[s.to] += 1;
        }
        d
    }

    /// Joins the sides to paths, from ends and crossings first, then the closed ones.
    fn paths(&self) -> Vec<(SubPath, [usize; 2])> {
        let degree = self.degrees();
        let mut at_point: Vec<Vec<usize>> = vec![vec![]; self.points.len()];
        for (i, s) in self.sides.iter().enumerate() {
            at_point[s.from].push(i);
            at_point[s.to].push(i);
        }
        let mut used = vec![false; self.sides.len()];
        let mut out = vec![];
        let ends = (0..self.points.len()).filter(|p| degree[*p] != 2);
        for start in ends.chain((0..self.points.len()).filter(|p| degree[*p] == 2)) {
            for first in at_point[start].clone() {
                if used[first] {
                    continue;
                }
                let mut path = SubPath { pts: vec![Anchor::corner(self.points[start].1)], closed: false };
                let (mut here, mut side) = (start, first);
                loop {
                    used[side] = true;
                    let s = &self.sides[side];
                    let (to, hout, hin) = if s.from == here { (s.to, s.hout, s.hin) } else { (s.from, s.hin, s.hout) };
                    path.pts.last_mut().expect("it has a start").hout = hout;
                    here = to;
                    if to == start {
                        path.closed = true;
                        path.pts[0].hin = hin;
                        break;
                    }
                    path.pts.push(Anchor { p: self.points[to].1, hin, hout: Vec2::ZERO });
                    match at_point[to].iter().find(|i| !used[**i]) {
                        Some(next) if degree[to] == 2 => side = *next,
                        _ => break,
                    }
                }
                if path.pts.len() > 1 {
                    out.push((path, [start, here]));
                }
            }
        }
        out
    }
}

/// A change in a copy of a component: the way to the object, and what is different there.
type Change = (Vec<Guid>, Rc<Map>);

struct Reader<'a> {
    nodes: HashMap<Guid, Rc<Map>>,
    kids: HashMap<Guid, Vec<(String, Guid)>>,
    blobs: Vec<Rc<Vec<u8>>>,
    pictures: &'a Pictures,
    families: Rc<Vec<String>>,
    fonts: Vec<String>,
    lost: std::collections::HashSet<String>,
}

impl<'a> Reader<'a> {
    fn new(msg: &Map, pictures: &'a Pictures) -> Self {
        let mut nodes = HashMap::new();
        let mut kids: HashMap<Guid, Vec<(String, Guid)>> = HashMap::new();
        for nc in msg.maps("nodeChanges") {
            let Some(id) = guid(nc, "guid") else { continue };
            if nc.name("phase") == "REMOVED" {
                continue;
            }
            if let Some(p) = nc.map("parentIndex")
                && let Some(parent) = guid(p, "guid")
            {
                kids.entry(parent).or_default().push((p.text("position").unwrap_or("").to_owned(), id));
            }
            nodes.insert(id, nc.clone());
        }
        for k in kids.values_mut() {
            k.sort();
        }
        let blobs = msg.maps("blobs").map(|b| b.bytes("bytes").cloned().unwrap_or_default()).collect();
        Reader { nodes, kids, blobs, pictures, families: crate::text::families(), fonts: vec![], lost: Default::default() }
    }

    fn notes(self) -> Notes {
        Notes { fonts: self.fonts, pictures: self.lost.len() }
    }

    fn children(&self, of: Guid) -> Vec<Guid> {
        self.kids.get(&of).map_or(vec![], |k| k.iter().map(|c| c.1).collect())
    }

    /// Figma keeps components from elsewhere on a page that it does not show.
    fn pages(&self) -> Vec<Guid> {
        let mut out: Vec<(String, Guid)> = self
            .nodes
            .iter()
            .filter(|(_, n)| n.name("type") == "CANVAS" && n.bool("internalOnly") != Some(true))
            .map(|(g, n)| (n.map("parentIndex").and_then(|p| p.text("position")).unwrap_or("").to_owned(), *g))
            .collect();
        out.sort();
        out.into_iter().map(|p| p.1).collect()
    }

    fn blob(&self, m: &Map, k: &str) -> Option<&Rc<Vec<u8>>> {
        self.blobs.get(m.int(k)?)
    }

    fn build(&mut self, doc: &mut Doc, id: Guid, parent: Id, changes: &[Change], depth: u32) -> Option<Id> {
        let mut nc = (**self.nodes.get(&id)?).clone();
        if depth > 60 {
            return None;
        }
        let key = guid(&nc, "overrideKey").unwrap_or(id);
        let mine = |way: &[Guid]| way.first().is_some_and(|g| *g == key || *g == id);
        let here: Vec<&Rc<Map>> = changes.iter().filter(|(way, _)| way.len() == 1 && mine(way)).map(|c| &c.1).collect();
        if let Some(new) = here.iter().rev().find_map(|c| symbol(c)) {
            self.forget(&mut nc, new);
        }
        // The finished letters of this very copy, if Figma sent them.
        let fresh = here.iter().rev().find(|c| c.has("textData") || c.has("derivedTextData")).is_some_and(|c| c.has("derivedTextData"));
        for c in here {
            change(&mut nc, c);
        }
        let mut inside = id;
        let mut inner: Vec<Change> = changes.to_vec();
        if nc.name("type") == "INSTANCE" {
            // Its parts are those of the component, with the changes of this copy.
            let data = nc.map("symbolData").cloned().unwrap_or_default();
            let of = symbol(&nc);
            inner = vec![];
            let lists = data.maps("symbolOverrides").chain(nc.maps("derivedSymbolData"));
            for c in lists {
                let way: Vec<Guid> = c.map("guidPath").map_or(vec![], |p| p.maps("guids").filter_map(|g| Some((g.int("sessionID")? as u64, g.int("localID")? as u64))).collect());
                inner.push((way, c.clone()));
            }
            // Changes from further out win, so they come last.
            inner.extend(changes.iter().filter(|(way, _)| way.len() > 1 && mine(way)).map(|(way, c)| (way[1..].to_vec(), c.clone())));
            if let Some(of) = of
                && let Some(s) = self.nodes.get(&of)
            {
                let mut whole = (**s).clone();
                let own = guid(s, "overrideKey").unwrap_or(of);
                for (_, c) in inner.iter().filter(|(way, _)| way.len() == 1 && (way[0] == of || way[0] == own)) {
                    change(&mut whole, c);
                }
                whole.merge(&nc);
                nc = whole;
                inside = of;
            }
            for a in nc.maps("componentPropAssignments") {
                if let (Some(def), Some(v)) = (guid(a, "defID"), a.map("value")) {
                    inner.push((vec![def], Rc::new(prop(v))));
                }
            }
        }
        for r in nc.maps("componentPropRefs").cloned().collect::<Vec<_>>() {
            let Some(def) = guid(&r, "defID") else { continue };
            for (_, c) in inner.iter().chain(changes).filter(|(way, c)| way.len() == 1 && way[0] == def && c.has("sigmaProp")) {
                match r.name("componentPropNodeField") {
                    "VISIBLE" => copy(&mut nc, "visible", c, "boolValue"),
                    "TEXT_DATA" => {
                        if !fresh {
                            nc.0.remove("derivedTextData");
                        }
                        copy(&mut nc, "textData", c, "textValue");
                    }
                    _ => {}
                }
            }
        }
        let mut n = self.node(doc, &nc)?;
        if let Some(l) = &n.layout {
            let hug = |k| if nc.name(k).starts_with("RESIZE_TO_FIT") { Sizing::Hug } else { Sizing::Fixed };
            let (main, cross) = (hug("stackPrimarySizing"), hug("stackCounterSizing"));
            n.sizing = if l.dir == Dir::Horizontal { (main, cross) } else { (cross, main) };
        }
        if let Some(l) = &doc.node(parent).layout {
            let (grows, stretches) = (nc.num("stackChildPrimaryGrow").unwrap_or(0.0) > 0.0, nc.name("stackChildAlignSelf") == "STRETCH");
            let (x, y) = if l.dir == Dir::Horizontal { (grows, stretches) } else { (stretches, grows) };
            if x {
                n.sizing.0 = Sizing::Fill;
            }
            if y {
                n.sizing.1 = Sizing::Fill;
            }
        }
        let letters = self.lettering(&nc, &n);
        if letters.is_some() {
            n.kind = Kind::Frame;
            n.clip = false;
            (n.fills, n.strokes) = (vec![], vec![]);
        }
        let holds = n.is_container() && letters.is_none();
        let made = doc.insert(n, parent, None);
        for v in letters.into_iter().flatten() {
            doc.insert(v, made, None);
        }
        if holds {
            for c in self.children(inside) {
                self.build(doc, c, made, &inner, depth + 1);
            }
            let n = doc.node(made);
            if n.is_group() && n.children.is_empty() {
                doc.remove(made);
                return None;
            }
        }
        Some(made)
    }

    /// A copy also stores what it takes from its component. If it is switched to another component,
    /// what it only took over must not hide the new one.
    fn forget(&self, nc: &mut Map, new: Guid) {
        let Some(old) = symbol(nc).filter(|o| *o != new).and_then(|o| self.nodes.get(&o)) else { return };
        nc.0.retain(|k, v| matches!(&**k, "guid" | "type" | "name" | "parentIndex" | "transform" | "visible" | "symbolData" | "overrideKey") || old.0.get(k) != Some(v));
    }

    fn node(&mut self, doc: &mut Doc, nc: &Map) -> Option<Node> {
        let size = vector(nc, "size").unwrap_or_default();
        let (w, h) = (size.x.abs(), size.y.abs());
        let mut t = matrix(nc, "transform").unwrap_or(Affine::IDENTITY);
        let name = nc.text("name").unwrap_or("Object").to_owned();
        let count = nc.int("count").unwrap_or(3) as u32;
        let ty = nc.name("type").to_owned();
        let kind = match &*ty {
            "FRAME" | "GROUP" if ty == "GROUP" || nc.bool("resizeToFit") == Some(true) => Kind::Group,
            "BOOLEAN_OPERATION" => Kind::Boolean(match nc.name("booleanOperation") {
                "SUBTRACT" => BoolOp::Subtract,
                "INTERSECT" => BoolOp::Intersect,
                "XOR" => BoolOp::Exclude,
                _ => BoolOp::Union,
            }),
            "RECTANGLE" | "ROUNDED_RECTANGLE" | "MEDIA" => Kind::Rect,
            "ELLIPSE" => {
                let a = nc.map("arcData").cloned().unwrap_or_default();
                let (from, to) = (a.num("startingAngle").unwrap_or(0.0), a.num("endingAngle").unwrap_or(std::f64::consts::TAU));
                Kind::Ellipse { start: from.to_degrees(), sweep: (to - from).to_degrees(), inner: a.num("innerRadius").unwrap_or(0.0).clamp(0.0, 1.0) }
            }
            "REGULAR_POLYGON" => Kind::Polygon { sides: count.clamp(3, 60) },
            "STAR" => Kind::Star { points: count.clamp(3, 60), inner: nc.num("starInnerScale").unwrap_or(0.382).clamp(0.0, 1.0) },
            "LINE" => Kind::Vector { paths: vec![SubPath { pts: vec![Anchor::corner(Point::ZERO), Anchor::corner(Point::new(w, 0.0))], closed: false }], even_odd: false },
            "VECTOR" | "HIGHLIGHT" | "WASHI_TAPE" | "TEXT_PATH" => Kind::Vector { paths: vec![], even_odd: false },
            "TEXT" => Kind::Text(self.text(doc, nc)),
            "NONE" | "" | "SLICE" | "CANVAS" | "DOCUMENT" | "VARIABLE" | "VARIABLE_SET" | "VARIABLE_OVERRIDE" | "BRUSH" => return None,
            _ => Kind::Frame,
        };
        let mut n = Node { name, ..Node::new(kind, "", Rect::new(0.0, 0.0, w, h)) };
        self.stroke(nc, &mut n);
        if matches!(n.kind, Kind::Vector { .. }) && ty != "LINE" {
            let (paths, even_odd) = self.paths(nc, size, &mut n.stroke)?;
            let v = geom::vector_node(paths, even_odd, "");
            t *= Affine::translate((v.x, v.y));
            (n.w, n.h, n.kind) = (v.w, v.h, v.kind);
        }
        n.set_transform(t);
        n.visible = nc.bool("visible").unwrap_or(true);
        n.locked = nc.bool("locked").unwrap_or(false);
        n.mask = nc.bool("mask").unwrap_or(false);
        n.opacity = nc.num("opacity").unwrap_or(1.0) as f32;
        n.blend = blend(nc.name("blendMode"));
        n.keep_ratio = nc.bool("proportionsConstrained").unwrap_or(false);
        if n.kind != Kind::Group {
            n.fills = self.paints(doc, nc, "fillPaints");
            n.strokes = self.paints(doc, nc, "strokePaints");
        }
        if n.has_corners() {
            let all = nc.num("cornerRadius").unwrap_or(0.0);
            let k = |side: &str| nc.num(&format!("rectangle{side}CornerRadius")).unwrap_or(all).max(0.0);
            n.radii = [k("TopLeft"), k("TopRight"), k("BottomRight"), k("BottomLeft")];
        }
        n.effects = nc.maps("effects").filter_map(|e| effect(e)).collect();
        n.constraints = (constraint(nc.name("horizontalConstraint")), constraint(nc.name("verticalConstraint")));
        n.exports = nc.maps("exportSettings").map(|e| export(e, &n)).collect();
        n.absolute = nc.name("stackPositioning") == "ABSOLUTE";
        if n.is_frame() {
            n.clip = nc.bool("frameMaskDisabled") != Some(true) && ty != "SECTION";
            n.layout = auto_layout(nc);
            n.grids = nc.maps("layoutGrids").filter_map(|g| grid(g)).collect();
            if ty == "SYMBOL" {
                n.role = Role::Component;
            }
        }
        Some(n)
    }

    fn stroke(&self, nc: &Map, n: &mut Node) {
        let s = &mut n.stroke;
        s.weight = nc.num("strokeWeight").unwrap_or(1.0);
        s.align = match nc.name("strokeAlign") {
            "INSIDE" => StrokeAlign::Inside,
            "OUTSIDE" => StrokeAlign::Outside,
            _ => StrokeAlign::Center,
        };
        s.join = match nc.name("strokeJoin") {
            "BEVEL" => Join::Bevel,
            "ROUND" => Join::Round,
            _ => Join::Miter,
        };
        match nc.name("strokeCap") {
            "ROUND" => s.cap = Cap::Round,
            "SQUARE" => s.cap = Cap::Square,
            other => (s.start, s.end) = (tip(other), tip(other)),
        }
        let dash: Vec<f64> = nc.list("dashPattern").iter().filter_map(|v| if let Value::Float(f) = v { Some(*f) } else { None }).collect();
        s.dash = dash.first().copied().unwrap_or(0.0).max(0.0);
        s.gap = dash.get(1).copied().unwrap_or(s.dash).max(0.0);
        if nc.bool("borderStrokeWeightsIndependent") == Some(true) && matches!(n.kind, Kind::Rect | Kind::Frame) {
            s.sides = Some(["borderTopWeight", "borderRightWeight", "borderBottomWeight", "borderLeftWeight"].map(|k| nc.num(k).unwrap_or(0.0)));
        }
    }

    /// The points of a drawing, or its finished outline if there are none or if sides cross in a point.
    fn paths(&self, nc: &Map, size: Vec2, stroke: &mut Stroke) -> Option<(Vec<SubPath>, bool)> {
        let shape = |k: &str| {
            let mut p = BezPath::new();
            let mut odd = false;
            for g in nc.maps(k) {
                odd |= g.name("windingRule") == "ODD";
                if let Some(b) = self.blob(g, "commandsBlob") {
                    p.extend(outline(b));
                }
            }
            (geom::to_subpaths(&p), odd)
        };
        let (filled, odd) = shape("fillGeometry");
        let data = nc.map("vectorData").cloned().unwrap_or_default();
        if let Some(net) = self.blob(&data, "vectorNetworkBlob").and_then(|b| network(b)) {
            let crossed = net.degrees().iter().any(|d| *d > 2);
            if !crossed || filled.is_empty() {
                let joined = net.paths();
                if let Some((_, ends)) = joined.first().filter(|p| !p.0.closed && joined.len() == 1) {
                    let cap = |p: usize| {
                        let style = net.points[p].0;
                        let own = data.maps("styleOverrideTable").find(|s| style != 0 && s.int("styleID") == Some(style));
                        own.filter(|s| s.has("strokeCap")).map(|s| s.name("strokeCap").to_owned())
                    };
                    if let Some(c) = cap(ends[0]) {
                        stroke.start = tip(&c);
                    }
                    if let Some(c) = cap(ends[1]) {
                        stroke.end = tip(&c);
                    }
                }
                let mut paths: Vec<SubPath> = joined.into_iter().map(|p| p.0).collect();
                // The points are kept as they were drawn, before the object was resized.
                if let Some(s) = vector(&data, "normalizedSize") {
                    let k = |a: f64, b: f64| if b.abs() > 1e-6 && a.abs() > 1e-6 { a / b } else { 1.0 };
                    geom::map_paths(&mut paths, Affine::scale_non_uniform(k(size.x, s.x), k(size.y, s.y)));
                }
                turn_alike(&mut paths, &filled);
                if !paths.is_empty() {
                    return Some((paths, odd));
                }
            }
        }
        if !filled.is_empty() {
            return Some((filled, odd));
        }
        let (line, odd) = shape("strokeGeometry");
        (!line.is_empty()).then_some((line, odd))
    }

    fn known(&self, family: &str) -> bool {
        self.families.iter().any(|f| f.eq_ignore_ascii_case(family))
    }

    /// A text in a font that is not here keeps its look as outlines, one for every color.
    /// They go into a frame of the size of the text, so that a layout around it stays as it was.
    fn lettering(&mut self, nc: &Map, n: &Node) -> Option<Vec<Node>> {
        let t = n.text()?;
        let mut gone: Vec<&str> = t.runs.iter().map(|r| &*r.style.family).filter(|f| !self.known(f)).collect();
        gone.dedup();
        if gone.is_empty() || t.text.trim().is_empty() {
            return None;
        }
        let made = nc.map("derivedTextData").filter(|d| !d.list("glyphs").is_empty()).or_else(|| nc.map("textData"))?;
        // The color of every character, counted in units of UTF-16.
        let mut colors = vec![];
        let mut at = 0;
        for r in &t.runs {
            let part = t.text.get(at..at + r.len).unwrap_or("");
            colors.extend(part.encode_utf16().map(|_| r.style.color));
            at += r.len;
        }
        let mut parts: Vec<(Option<Color>, BezPath)> = vec![];
        for g in made.maps("glyphs") {
            let (Some(b), Some(at), Some(size)) = (self.blob(g, "commandsBlob"), vector(g, "position"), g.num("fontSize")) else { continue };
            let turn = Affine::rotate(g.num("rotation").unwrap_or(0.0));
            let shape = Affine::translate(at) * turn * Affine::scale_non_uniform(size, -size) * outline(b);
            let color = colors.get(g.int("firstCharacter").unwrap_or(0)).copied().flatten();
            match parts.iter_mut().find(|p| p.0 == color) {
                Some(p) => p.1.extend(shape),
                None => parts.push((color, shape)),
            }
        }
        let mut out = vec![];
        for (color, shape) in parts {
            let paths = geom::to_subpaths(&shape);
            if paths.is_empty() {
                continue;
            }
            let mut v = geom::vector_node(paths, false, "Letters");
            v.fills = color.map_or_else(|| n.fills.clone(), |c| vec![Paint::solid(c)]);
            v.strokes = n.strokes.clone();
            v.stroke = n.stroke.clone();
            v.constraints = (Constraint::Scale, Constraint::Scale);
            out.push(v);
        }
        if out.is_empty() {
            return None;
        }
        for f in gone {
            if !self.fonts.iter().any(|k| k == f) {
                self.fonts.push(f.to_owned());
            }
        }
        Some(out)
    }

    fn style(&mut self, doc: &mut Doc, nc: &Map, base: &TextStyle, part: bool) -> TextStyle {
        let mut s = base.clone();
        if let Some(f) = nc.map("fontName") {
            s.family = f.text("family").unwrap_or("Inter").to_owned();
            (s.weight, s.italic) = weight_of(f.text("style").unwrap_or(""));
        }
        s.size = nc.num("fontSize").unwrap_or(s.size).max(0.1);
        if let Some(l) = nc.map("lineHeight") {
            let v = l.num("value").unwrap_or(0.0);
            s.line_height = match l.name("units") {
                "PIXELS" => LineHeight::Px(v),
                "RAW" if v > 0.0 => LineHeight::Percent(v * 100.0),
                "PERCENT" if (v - 100.0).abs() > 0.01 && v > 0.0 => LineHeight::Percent(v),
                _ => LineHeight::Auto,
            };
        }
        if let Some(l) = nc.map("letterSpacing") {
            let v = l.num("value").unwrap_or(0.0);
            s.spacing = match l.name("units") {
                "PIXELS" => v / s.size * 100.0,
                "RAW" => v * 100.0,
                _ => v,
            };
        }
        if nc.has("textDecoration") {
            s.underline = nc.name("textDecoration") == "UNDERLINE";
            s.strike = nc.name("textDecoration") == "STRIKETHROUGH";
        }
        if nc.has("textCase") {
            s.case = match nc.name("textCase") {
                "UPPER" => Case::Upper,
                "LOWER" => Case::Lower,
                "TITLE" => Case::Title,
                _ => Case::AsTyped,
            };
        }
        if part && nc.has("fillPaints") {
            s.color = self.paints(doc, nc, "fillPaints").iter().rfind(|p| p.visible).map(|p| {
                let c = p.color();
                c.alpha(c.a * p.opacity)
            });
        }
        s
    }

    fn text(&mut self, doc: &mut Doc, nc: &Map) -> TextData {
        let data = nc.map("textData").cloned().unwrap_or_default();
        let base = self.style(doc, nc, &TextStyle { size: 12.0, ..Default::default() }, false);
        let text = data.text("characters").unwrap_or("").replace(['\u{2028}', '\u{2029}'], "\n");
        let mut t = TextData::new(&text, base.clone());
        let mut styles: HashMap<usize, TextStyle> = HashMap::new();
        for s in data.maps("styleOverrideTable") {
            if let Some(id) = s.int("styleID") {
                let made = self.style(doc, s, &base, true);
                styles.insert(id, made);
            }
        }
        let ids: Vec<usize> = data.list("characterStyleIDs").iter().map(|v| if let Value::Int(i) = v { *i as usize } else { 0 }).collect();
        if !styles.is_empty() && !ids.is_empty() {
            // The styles are counted in units of UTF-16.
            t.runs.clear();
            let mut unit = 0;
            for c in text.chars() {
                let style = ids.get(unit).and_then(|i| styles.get(i)).unwrap_or(&base);
                match t.runs.last_mut() {
                    Some(r) if r.style == *style => r.len += c.len_utf8(),
                    _ => t.runs.push(Run { len: c.len_utf8(), style: style.clone() }),
                }
                unit += c.len_utf16();
            }
            if t.runs.is_empty() {
                t.runs.push(Run { len: 0, style: base });
            }
        }
        t.align = match nc.name("textAlignHorizontal") {
            "CENTER" => TextAlign::Center,
            "RIGHT" => TextAlign::Right,
            "JUSTIFIED" => TextAlign::Justify,
            _ => TextAlign::Left,
        };
        t.valign = align(nc.name("textAlignVertical"));
        t.auto = match nc.name("textAutoResize") {
            "WIDTH_AND_HEIGHT" => AutoSize::Width,
            "HEIGHT" => AutoSize::Height,
            _ => AutoSize::Fixed,
        };
        t
    }

    fn paints(&mut self, doc: &mut Doc, nc: &Map, k: &str) -> Vec<Paint> {
        let all: Vec<Rc<Map>> = nc.maps(k).cloned().collect();
        all.iter().filter_map(|p| self.paint(doc, p)).collect()
    }

    fn paint(&mut self, doc: &mut Doc, p: &Map) -> Option<Paint> {
        // From the unit square of the object to that of the paint.
        let to = matrix(p, "transform").unwrap_or(Affine::IDENTITY);
        let gradient = |ty, from: Point, end: Point| {
            let back = if to.determinant().abs() > 1e-12 { to.inverse() } else { Affine::IDENTITY };
            let stops = p.maps("stops").map(|s| Stop { at: s.num("position").unwrap_or(0.0) as f32, color: s.map("color").map_or(Color::BLACK, |c| color(c)) }).collect();
            PaintKind::Gradient(Gradient { ty, from: back * from, to: back * end, stops })
        };
        let middle = Point::new(0.5, 0.5);
        let side = Point::new(1.0, 0.5);
        let kind = match p.name("type") {
            "SOLID" => PaintKind::Solid(p.map("color").map_or(Color::BLACK, |c| color(c))),
            "GRADIENT_LINEAR" => gradient(GradientType::Linear, Point::new(0.0, 0.5), side),
            "GRADIENT_RADIAL" | "GRADIENT_DIAMOND" => gradient(GradientType::Radial, middle, side),
            "GRADIENT_ANGULAR" => gradient(GradientType::Angular, middle, side),
            "IMAGE" | "VIDEO" => {
                let image = p.map("image").or_else(|| p.map("imageThumbnail"))?;
                let hash = image.bytes("hash").filter(|h| !h.is_empty());
                let name: String = hash?.iter().map(|b| format!("{b:02x}")).collect();
                let mode = match p.name("imageScaleMode") {
                    "STRETCH" => ImageMode::Stretch,
                    "FIT" => ImageMode::Fit,
                    "TILE" => ImageMode::Tile,
                    _ => ImageMode::Fill,
                };
                let part = if mode == ImageMode::Stretch { to.transform_rect_bbox(Rect::new(0.0, 0.0, 1.0, 1.0)) } else { Rect::new(0.0, 0.0, 1.0, 1.0) };
                let key = part_key(&name, part);
                if !doc.images.contains_key(&key) {
                    let raw = self.pictures.get(&name).cloned().or_else(|| self.blob(image, "dataBlob").map(|b| Arc::new(b.to_vec())));
                    let bytes = raw.and_then(|b| if key == name { Some(b) } else { crop(&b, part).map(Arc::new) });
                    match bytes {
                        Some(b) => {
                            doc.images.insert(key.clone(), b);
                        }
                        None => {
                            self.lost.insert(name);
                        }
                    }
                }
                PaintKind::Image { image: key, mode, scale: p.num("scale").unwrap_or(1.0) }
            }
            _ => return None,
        };
        let mode = blend(p.name("blendMode"));
        Some(Paint {
            kind,
            visible: p.bool("visible").unwrap_or(true),
            opacity: p.num("opacity").unwrap_or(1.0) as f32,
            blend: if mode == Blend::PassThrough { Blend::Normal } else { mode },
        })
    }
}

fn copy(to: &mut Map, name: &str, from: &Map, k: &str) {
    if let Some(v) = from.0.get(k) {
        to.0.insert(name.into(), v.clone());
    }
}

/// The value of a component property, marked so that it is not taken for a change of an object.
fn prop(v: &Map) -> Map {
    let mut out = v.clone();
    out.0.insert("sigmaProp".into(), Value::Bool(true));
    out
}

fn change(nc: &mut Map, c: &Map) {
    if c.has("sigmaProp") {
        return;
    }
    // New words make the finished letters of the component wrong.
    if c.has("textData") && !c.has("derivedTextData") {
        nc.0.remove("derivedTextData");
    }
    for (k, v) in &c.0 {
        if !matches!(&**k, "guidPath" | "guid" | "parentIndex" | "type" | "overrideKey") {
            nc.0.insert(k.clone(), v.clone());
        }
    }
}

fn tip(s: &str) -> Tip {
    match s {
        "ARROW_LINES" => Tip::Arrow,
        "ARROW_EQUILATERAL" | "TRIANGLE_FILLED" => Tip::Triangle,
        "CIRCLE_FILLED" => Tip::Circle,
        "DIAMOND_FILLED" => Tip::Square,
        _ => Tip::None,
    }
}

fn align(s: &str) -> Align {
    match s {
        "CENTER" => Align::Center,
        "MAX" | "BOTTOM" => Align::End,
        _ => Align::Start,
    }
}

fn constraint(s: &str) -> Constraint {
    match s {
        "MAX" | "FIXED_MAX" => Constraint::Max,
        "CENTER" => Constraint::Center,
        "STRETCH" => Constraint::Both,
        "SCALE" => Constraint::Scale,
        _ => Constraint::Min,
    }
}

fn effect(e: &Map) -> Option<Effect> {
    let kind = match e.name("type") {
        "DROP_SHADOW" => EffectKind::DropShadow,
        "INNER_SHADOW" => EffectKind::InnerShadow,
        "FOREGROUND_BLUR" => EffectKind::LayerBlur,
        "BACKGROUND_BLUR" => EffectKind::BackgroundBlur,
        _ => return None,
    };
    let at = vector(e, "offset").unwrap_or_default();
    Some(Effect {
        kind,
        visible: e.bool("visible").unwrap_or(true),
        x: at.x,
        y: at.y,
        blur: e.num("radius").unwrap_or(0.0).max(0.0),
        spread: e.num("spread").unwrap_or(0.0),
        color: e.map("color").map_or(Color::BLACK.alpha(0.25), |c| color(c)),
    })
}

fn auto_layout(nc: &Map) -> Option<AutoLayout> {
    let dir = match nc.name("stackMode") {
        "HORIZONTAL" => Dir::Horizontal,
        "VERTICAL" => Dir::Vertical,
        _ => return None,
    };
    let v = |k| nc.num(k).unwrap_or(0.0);
    let gap = v("stackSpacing");
    Some(AutoLayout {
        dir,
        wrap: nc.name("stackWrap") == "WRAP",
        gap,
        line_gap: nc.num("stackCounterSpacing").unwrap_or(gap),
        spread: matches!(nc.name("stackPrimaryAlignItems"), "SPACE_BETWEEN" | "SPACE_EVENLY"),
        pad: [v("stackVerticalPadding"), v("stackPaddingRight"), v("stackPaddingBottom"), v("stackHorizontalPadding")],
        main: align(nc.name("stackPrimaryAlignItems")),
        cross: align(nc.name("stackCounterAlignItems")),
    })
}

fn grid(g: &Map) -> Option<LayoutGrid> {
    let kind = match (g.name("pattern"), g.name("axis")) {
        ("GRID", _) => GridKind::Grid,
        (_, "Y") => GridKind::Rows,
        _ => GridKind::Columns,
    };
    let size = g.num("sectionSize").unwrap_or(10.0);
    // Columns of a set width have no counterpart here.
    if kind != GridKind::Grid && g.name("type") != "STRETCH" {
        return None;
    }
    let mut out = LayoutGrid::new(kind);
    out.visible = g.bool("visible").unwrap_or(true);
    out.size = size.max(1.0);
    out.count = g.int("numSections").unwrap_or(5).clamp(1, 1000) as u32;
    out.gutter = g.num("gutterSize").unwrap_or(0.0);
    out.margin = g.num("offset").unwrap_or(0.0);
    out.color = g.map("color").map_or(out.color, |c| color(c));
    Some(out)
}

fn export(e: &Map, n: &Node) -> Export {
    let c = e.map("constraint").cloned().unwrap_or_default();
    let v = c.num("value").unwrap_or(1.0);
    let scale = match c.name("type") {
        "CONTENT_WIDTH" => v / n.w.max(1.0),
        "CONTENT_HEIGHT" => v / n.h.max(1.0),
        _ => v,
    };
    let format = match e.name("imageType") {
        "JPEG" => Format::Jpg,
        "SVG" => Format::Svg,
        "PDF" => Format::Pdf,
        _ => Format::Png,
    };
    Export { scale: scale.clamp(0.01, 100.0), suffix: e.text("suffix").unwrap_or("").to_owned(), format }
}
