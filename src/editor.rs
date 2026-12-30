//! An open document: what is selected, the history, and the commands that change it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

use kurbo::{Affine, Point, Rect, Vec2};

use crate::geom;
use crate::layout;
use crate::model::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The point of the page in the top left corner of the canvas.
    pub origin: Point,
    pub zoom: f64,
}

#[derive(Clone)]
struct Snapshot {
    doc: Doc,
    page: Id,
    sel: Vec<Id>,
}

pub struct Editor {
    pub doc: Doc,
    pub page: Id,
    pub sel: Vec<Id>,
    pub views: HashMap<Id, View>,
    pub path: Option<PathBuf>,
    /// The state of the document that is on the disk.
    pub saved_rev: u64,
    pub changed: Instant,
    pub uid: u64,
    base: Snapshot,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// The last state in which layouts and instances were in line.
    settled: Doc,
    /// Repeats the distance of the last copy.
    last_copy: Option<(Vec<Id>, Vec<Point>)>,
}

/// What was copied: a small document with the nodes on its only page.
#[derive(Clone)]
pub struct Clip {
    pub doc: Doc,
    pub roots: Vec<Id>,
    pub from: u64,
    pub parent: Id,
    /// What the system clipboard holds as long as this copy is the latest.
    pub text: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Edge {
    Left,
    CenterX,
    Right,
    Top,
    CenterY,
    Bottom,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Order {
    Front,
    Forward,
    Backward,
    Back,
}

impl Editor {
    pub fn new(doc: Doc, path: Option<PathBuf>) -> Self {
        static UID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let page = doc.pages[0];
        Editor {
            page,
            sel: vec![],
            views: HashMap::new(),
            path,
            saved_rev: doc.rev,
            changed: Instant::now(),
            uid: UID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            base: Snapshot { doc: doc.clone(), page, sel: vec![] },
            undo: vec![],
            redo: vec![],
            settled: doc.clone(),
            last_copy: None,
            doc,
        }
    }

    // ---- history ----

    /// Called after every frame. While something is being dragged or typed (`busy`) the changes add up to one step.
    pub fn settle(&mut self, busy: bool) {
        if self.doc.rev != self.settled.rev {
            if !self.doc.has(self.page) {
                self.page = self.doc.pages[0];
            }
            layout::settle(&mut self.doc, self.page);
            let rev = self.doc.rev;
            layout::sync_instances(&self.settled, &mut self.doc);
            if self.doc.rev != rev {
                for p in self.doc.pages.clone() {
                    layout::settle(&mut self.doc, p);
                }
            }
            self.settled = self.doc.clone();
            self.changed = Instant::now();
        }
        let doc = &self.doc;
        self.sel.retain(|i| doc.has(*i));
        if self.doc.rev == self.base.doc.rev {
            self.base.sel.clone_from(&self.sel);
            self.base.page = self.page;
        } else if !busy {
            self.commit();
        }
    }

    pub fn commit(&mut self) {
        if self.doc.rev == self.base.doc.rev {
            return;
        }
        let now = Snapshot { doc: self.doc.clone(), page: self.page, sel: self.sel.clone() };
        self.undo.push(std::mem::replace(&mut self.base, now));
        self.redo.clear();
        if self.undo.len() > 300 {
            self.undo.remove(0);
        }
    }

    pub fn undo(&mut self) {
        self.settle(false);
        if let Some(s) = self.undo.pop() {
            self.redo.push(self.base.clone());
            self.restore(s);
        }
    }
    pub fn redo(&mut self) {
        self.settle(false);
        if let Some(s) = self.redo.pop() {
            self.undo.push(self.base.clone());
            self.restore(s);
        }
    }
    fn restore(&mut self, s: Snapshot) {
        // Numbers of nodes are never used twice, not even after an undo.
        let next = self.doc.next.max(s.doc.next);
        self.doc = s.doc.clone();
        self.doc.next = next;
        self.page = s.page;
        self.sel.clone_from(&s.sel);
        self.settled = self.doc.clone();
        self.base = s;
        self.changed = Instant::now();
    }
    /// Goes back to the start of a drag, to apply the drag anew from there.
    pub fn rebase(&mut self, to: &Doc) {
        self.doc = to.clone();
        self.settled = to.clone();
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() || self.doc.rev != self.base.doc.rev
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn dirty(&self) -> bool {
        self.doc.rev != self.saved_rev
    }

    // ---- selection ----

    pub fn roots(&self) -> Vec<Id> {
        self.doc.sorted_roots(&self.sel)
    }
    /// The selected nodes that may be moved to another place in the tree or deleted.
    fn free_roots(&self) -> Vec<Id> {
        self.roots().into_iter().filter(|i| !self.doc.in_instance(*i)).collect()
    }
    pub fn single(&self) -> Option<&std::sync::Arc<Node>> {
        if self.sel.len() == 1 { self.doc.get(self.sel[0]) } else { None }
    }
    pub fn is_selected(&self, id: Id) -> bool {
        self.sel.contains(&id)
    }
    pub fn toggle(&mut self, id: Id) {
        if let Some(i) = self.sel.iter().position(|s| *s == id) {
            self.sel.remove(i);
        } else {
            // A node and something in it are never selected together.
            let doc = &self.doc;
            self.sel.retain(|s| !doc.is_inside(*s, id) && !doc.is_inside(id, *s));
            self.sel.push(id);
        }
    }
    pub fn set_page(&mut self, page: Id) {
        if self.doc.has(page) && self.page != page {
            self.page = page;
            self.sel.clear();
        }
    }
    pub fn select_all(&mut self) {
        let parent = self.sel.first().map_or(self.page, |s| self.doc.parent(*s));
        let doc = &self.doc;
        self.sel = doc.children(parent).iter().copied().filter(|c| doc.get(*c).is_some_and(|n| !n.locked && n.visible)).collect();
    }
    pub fn select_children(&mut self) {
        let inner: Vec<Id> = self.sel.iter().flat_map(|s| self.doc.children(*s).to_vec()).collect();
        if !inner.is_empty() {
            self.sel = inner;
        }
    }
    pub fn select_parents(&mut self) {
        let mut up: Vec<Id> = self.sel.iter().map(|s| self.doc.parent(*s)).filter(|p| *p != self.page && *p != 0).collect();
        up.dedup();
        if !up.is_empty() {
            self.sel = up;
        }
    }
    pub fn select_sibling(&mut self, step: i64) {
        let Some(s) = self.sel.first().copied() else {
            self.sel = self.doc.children(self.page).last().copied().into_iter().collect();
            return;
        };
        let all = self.doc.children(self.doc.parent(s));
        let i = (self.doc.index_in_parent(s) as i64 + step).rem_euclid(all.len().max(1) as i64);
        self.sel = all.get(i as usize).copied().into_iter().collect();
    }
    pub fn bounds(&self) -> Option<Rect> {
        self.doc.bounds_of(&self.sel)
    }

    pub fn each(&mut self, mut f: impl FnMut(&mut Node)) {
        for id in self.sel.clone() {
            if let Some(n) = self.doc.get_mut(id) {
                f(n);
            }
        }
    }

    // ---- moving ----

    /// Moves a node by a distance on the page.
    pub fn move_by(&mut self, id: Id, by: Vec2) {
        let inv = self.doc.world(self.doc.parent(id)).inverse();
        let d = (inv * by.to_point()) - (inv * Point::ZERO);
        if d.hypot() > 0.0
            && let Some(n) = self.doc.get_mut(id)
        {
            n.x += d.x;
            n.y += d.y;
        }
    }

    pub fn nudge(&mut self, by: Vec2) {
        for id in self.roots() {
            // In a layout the arrows change the order.
            let p = self.doc.parent(id);
            let dir = self.doc.get(p).and_then(|p| p.layout.as_ref()).map(|l| l.dir);
            if let (Some(dir), false) = (dir, self.doc.node(id).absolute) {
                let step = if dir == Dir::Horizontal { by.x } else { by.y };
                let at = self.doc.index_in_parent(id);
                if step > 0.0 && !self.doc.in_instance(id) {
                    self.doc.reparent(id, p, Some(at + 2));
                } else if step < 0.0 && at > 0 && !self.doc.in_instance(id) {
                    self.doc.reparent(id, p, Some(at - 1));
                }
                continue;
            }
            self.move_by(id, by);
        }
    }

    pub fn align(&mut self, edge: Edge) {
        let roots = self.roots();
        let to = match roots[..] {
            [] => return,
            [one] => {
                let p = self.doc.parent(one);
                if p == self.page {
                    return;
                }
                self.doc.bounds(p)
            }
            _ => self.doc.bounds_of(&roots).expect("there are nodes"),
        };
        for id in roots {
            let b = self.doc.bounds(id);
            let by = match edge {
                Edge::Left => Vec2::new(to.x0 - b.x0, 0.0),
                Edge::CenterX => Vec2::new(to.center().x - b.center().x, 0.0),
                Edge::Right => Vec2::new(to.x1 - b.x1, 0.0),
                Edge::Top => Vec2::new(0.0, to.y0 - b.y0),
                Edge::CenterY => Vec2::new(0.0, to.center().y - b.center().y),
                Edge::Bottom => Vec2::new(0.0, to.y1 - b.y1),
            };
            self.move_by(id, by);
        }
    }

    pub fn distribute(&mut self, horizontal: bool) {
        let roots = self.roots();
        if roots.len() < 3 {
            return;
        }
        let span = |r: Rect| if horizontal { (r.x0, r.x1) } else { (r.y0, r.y1) };
        let mut all: Vec<(Id, (f64, f64))> = roots.iter().map(|i| (*i, span(self.doc.bounds(*i)))).collect();
        all.sort_by(|a, b| a.1.0.total_cmp(&b.1.0));
        let (from, to) = (all[0].1.0, all.iter().map(|a| a.1.1).fold(f64::MIN, f64::max));
        let used: f64 = all.iter().map(|a| a.1.1 - a.1.0).sum();
        let gap = (to - from - used) / (all.len() - 1) as f64;
        let mut at = from;
        for (id, (a, b)) in all {
            let d = at - a;
            self.move_by(id, if horizontal { Vec2::new(d, 0.0) } else { Vec2::new(0.0, d) });
            at += b - a + gap;
        }
    }

    /// Rows and columns with even gaps, for objects that lie roughly in a grid.
    pub fn tidy_up(&mut self) {
        let mut all: Vec<(Id, Rect)> = self.roots().into_iter().map(|i| (i, self.doc.bounds(i))).collect();
        if all.len() < 2 {
            return;
        }
        all.sort_by(|a, b| a.1.y0.total_cmp(&b.1.y0));
        let mut rows: Vec<Vec<(Id, Rect)>> = vec![];
        for x in all {
            match rows.last_mut() {
                Some(r) if x.1.center().y < r[0].1.y1 => r.push(x),
                _ => rows.push(vec![x]),
            }
        }
        let mut gaps = vec![];
        for r in &mut rows {
            r.sort_by(|a, b| a.1.x0.total_cmp(&b.1.x0));
            gaps.extend(r.windows(2).map(|w| w[1].1.x0 - w[0].1.x1));
        }
        let height = |r: &Vec<(Id, Rect)>| r.iter().map(|x| x.1.height()).fold(0.0, f64::max);
        if gaps.is_empty() {
            gaps.extend(rows.windows(2).map(|w| w[1][0].1.y0 - w[0][0].1.y1));
        }
        let gap = (gaps.iter().sum::<f64>() / gaps.len().max(1) as f64).round().max(0.0);
        let (x0, mut y) = (rows.iter().map(|r| r[0].1.x0).fold(f64::MAX, f64::min), rows[0].iter().map(|x| x.1.y0).fold(f64::MAX, f64::min));
        for r in &rows {
            let mut x = x0;
            for (id, b) in r {
                self.move_by(*id, Vec2::new(x - b.x0, y - b.y0));
                x += b.width() + gap;
            }
            y += height(r) + gap;
        }
    }

    pub fn flip(&mut self, horizontal: bool) {
        let Some(b) = self.bounds() else { return };
        let c = b.center().to_vec2();
        let s = if horizontal { Affine::FLIP_X } else { Affine::FLIP_Y };
        self.transform(&self.roots(), Affine::translate(c) * s * Affine::translate(-c));
    }

    /// Applies a turn, a move or a mirror on the page.
    pub fn transform(&mut self, ids: &[Id], t: Affine) {
        for id in ids {
            let parent = self.doc.world(self.doc.parent(*id));
            let world = self.doc.world(*id);
            if let Some(n) = self.doc.get_mut(*id) {
                n.set_transform(parent.inverse() * t * world);
            }
        }
    }

    pub fn order(&mut self, to: Order) {
        let mut ids = self.free_roots();
        if matches!(to, Order::Forward | Order::Back) {
            ids.reverse();
        }
        for id in ids {
            let p = self.doc.parent(id);
            let (at, len) = (self.doc.index_in_parent(id), self.doc.children(p).len());
            let index = match to {
                Order::Front => len,
                Order::Forward => (at + 2).min(len),
                Order::Backward => at.saturating_sub(1),
                Order::Back => 0,
            };
            self.doc.reparent(id, p, Some(index));
        }
    }

    // ---- making and removing ----

    pub fn delete(&mut self) {
        for id in self.roots() {
            if self.doc.in_instance(id) {
                self.doc.node_mut(id).visible = false;
                continue;
            }
            // Empty groups go with their last child.
            let mut top = id;
            loop {
                let p = self.doc.parent(top);
                let last = self.doc.get(p).is_some_and(|n| n.is_group() && n.children.len() == 1);
                if !last || self.doc.in_instance(p) {
                    break;
                }
                top = p;
            }
            self.doc.remove(top);
        }
        self.sel.clear();
    }

    pub fn unique_name(&self, base: &str) -> String {
        let max = self
            .doc
            .subtree(self.page)
            .iter()
            .filter_map(|i| self.doc.node(*i).name.strip_prefix(base)?.trim().parse::<u32>().ok())
            .max()
            .unwrap_or(0);
        format!("{base} {}", max + 1)
    }

    fn fresh_name(&mut self, id: Id) {
        let n = self.doc.node(id);
        let base = match n.kind {
            Kind::Frame if n.role == Role::None => "Frame",
            Kind::Group => "Group",
            _ => return,
        };
        if n.name.strip_prefix(base).is_some_and(|r| r.trim().parse::<u32>().is_ok()) {
            let name = self.unique_name(base);
            self.doc.node_mut(id).name = name;
        }
    }

    /// Puts the nodes into a new parent that takes the place of the topmost of them.
    pub fn wrap(&mut self, mut holder: Node, name: Option<&str>) -> Option<Id> {
        let ids = self.free_roots();
        let top = *ids.last()?;
        let parent = self.doc.parent(top);
        let inv = self.doc.world(parent).inverse();
        let b = ids.iter().map(|i| (inv * self.doc.world(*i)).transform_rect_bbox(self.doc.node(*i).local_rect())).reduce(|a, b| a.union(b))?;
        holder.set_rect(b);
        if let Some(l) = &holder.layout {
            holder.x -= l.pad[3];
            holder.y -= l.pad[0];
        }
        if let Some(n) = name {
            holder.name = self.unique_name(n);
        }
        if ids.iter().all(|i| self.doc.parent(*i) == parent) {
            let t = self.doc.node(top);
            holder.constraints = t.constraints;
        }
        let at = self.doc.index_in_parent(top) + 1;
        let g = self.doc.insert(holder, parent, Some(at));
        for id in ids {
            self.doc.reparent(id, g, None);
        }
        self.sel = vec![g];
        Some(g)
    }

    pub fn group(&mut self) {
        self.wrap(Node::new(Kind::Group, "Group", Rect::ZERO), Some("Group"));
    }
    pub fn frame_selection(&mut self) {
        self.wrap(Node { clip: true, ..Node::new(Kind::Frame, "Frame", Rect::ZERO) }, Some("Frame"));
    }

    pub fn boolean(&mut self, op: BoolOp) {
        if let [one] = self.sel[..]
            && let Some(Kind::Boolean(_)) = self.doc.get(one).map(|n| n.kind.clone())
        {
            self.doc.node_mut(one).kind = Kind::Boolean(op);
            return;
        }
        let ids = self.free_roots();
        if ids.is_empty() {
            return;
        }
        let like = self.doc.node(if op == BoolOp::Subtract { ids[0] } else { ids[ids.len() - 1] }).clone();
        let name = match op {
            BoolOp::Union => "Union",
            BoolOp::Subtract => "Subtract",
            BoolOp::Intersect => "Intersect",
            BoolOp::Exclude => "Exclude",
        };
        let mut h = Node::new(Kind::Boolean(op), name, Rect::ZERO);
        // An outline that is subtracted from becomes the fill of the result.
        h.fills = if like.fills.is_empty() { like.strokes.clone() } else { like.fills.clone() };
        if !like.is_open_path() && !like.fills.is_empty() {
            (h.strokes, h.stroke) = (like.strokes.clone(), like.stroke.clone());
        }
        h.effects = like.effects.clone();
        self.wrap(h, None);
    }

    pub fn ungroup(&mut self) {
        let mut sel = vec![];
        for id in self.free_roots() {
            let n = self.doc.node(id).clone();
            if !n.is_container() || n.is_instance() || n.children.is_empty() {
                sel.push(id);
                continue;
            }
            let at = self.doc.index_in_parent(id);
            for (i, c) in n.children.iter().enumerate() {
                self.doc.reparent(*c, n.parent, Some(at + 1 + i));
                sel.push(*c);
            }
            self.doc.remove(id);
        }
        self.sel = sel;
    }

    /// Makes one path with points out of the selection.
    pub fn flatten(&mut self) {
        let ids = self.free_roots();
        if let [one] = ids[..]
            && !self.doc.node(one).is_group()
            && !self.doc.node(one).is_frame()
        {
            self.to_vector(one);
            return;
        }
        let Some(g) = self.wrap(Node::new(Kind::Group, "Vector", Rect::ZERO), None) else { return };
        let n = self.doc.node(g).clone();
        let mut path = kurbo::BezPath::new();
        for c in &n.children {
            let c = self.doc.node(*c).clone();
            let p = c.transform() * geom::silhouette(&self.doc, &c);
            path = if path.is_empty() { p } else { geom::combine(&path, &p, BoolOp::Union, false) };
        }
        let like = n.children.last().map(|c| {
            let c = self.doc.node(*c);
            let inner = c.children.first().filter(|_| c.fills.is_empty()).map(|i| self.doc.node(*i).clone());
            inner.unwrap_or_else(|| c.clone())
        });
        let mut v = geom::vector_node(geom::to_subpaths(&(n.transform() * path)), false, "Vector");
        if let Some(l) = like {
            v.fills = if l.fills.is_empty() { l.strokes.clone() } else { l.fills.clone() };
            v.effects = l.effects.clone();
        }
        let at = self.doc.index_in_parent(g);
        let id = self.doc.insert(v, n.parent, Some(at));
        self.doc.remove(g);
        self.sel = vec![id];
    }

    /// Turns a shape into a path in place.
    pub fn to_vector(&mut self, id: Id) {
        let n = self.doc.node(id).clone();
        if matches!(n.kind, Kind::Vector { .. }) && n.radii[0] == 0.0 {
            return;
        }
        let even_odd = geom::is_even_odd(&n);
        let paths = geom::to_subpaths(&geom::outline(&self.doc, &n));
        if paths.is_empty() {
            return;
        }
        let m = self.doc.node_mut(id);
        m.kind = Kind::Vector { paths, even_odd };
        m.radii = [0.0; 4];
        geom::refit_vector(m);
    }

    pub fn outline_stroke(&mut self) {
        let mut sel = vec![];
        for id in self.free_roots() {
            let n = self.doc.node(id).clone();
            if n.is_group() && !matches!(n.kind, Kind::Boolean(_)) || n.stroke_width() <= 0.0 {
                sel.push(id);
                continue;
            }
            let area = n.transform() * geom::stroke_area(&self.doc, &n);
            let mut v = geom::vector_node(geom::to_subpaths(&area), false, &n.name);
            v.fills = n.strokes.clone();
            let at = self.doc.index_in_parent(id);
            sel.push(self.doc.insert(v, n.parent, Some(at + 1)));
            if n.fills.iter().any(|f| f.visible) || n.is_frame() {
                self.doc.node_mut(id).strokes.clear();
            } else {
                self.doc.remove(id);
            }
        }
        self.sel = sel;
    }

    pub fn toggle_auto_layout(&mut self) {
        if let Some(n) = self.single().cloned()
            && n.is_frame()
        {
            if n.layout.is_some() {
                if !n.is_instance() {
                    self.doc.node_mut(n.id).layout = None;
                    self.doc.node_mut(n.id).sizing = Default::default();
                }
                return;
            }
            self.add_auto_layout(n.id);
            return;
        }
        let l = AutoLayout::default();
        let h = Node { layout: Some(l), clip: false, ..Node::new(Kind::Frame, "Frame", Rect::ZERO) };
        if let Some(f) = self.wrap(h, Some("Frame")) {
            self.add_auto_layout(f);
        }
    }

    /// Finds the direction, the gap and the padding that keep the children about where they are.
    pub fn add_auto_layout(&mut self, id: Id) {
        let n = self.doc.node(id).clone();
        let mut kids: Vec<(Id, Rect)> =
            n.children.iter().map(|c| self.doc.node(*c)).map(|c| (c.id, c.transform().transform_rect_bbox(c.local_rect()))).collect();
        let mut l = AutoLayout { gap: 10.0, line_gap: 10.0, ..Default::default() };
        if let Some(b) = kids.iter().map(|k| k.1).reduce(|a, b| a.union(b)) {
            let overlap = |kids: &[(Id, Rect)], by_x: bool| {
                let mut s: Vec<(f64, f64)> = kids.iter().map(|k| if by_x { (k.1.x0, k.1.x1) } else { (k.1.y0, k.1.y1) }).collect();
                s.sort_by(|a, b| a.0.total_cmp(&b.0));
                s.windows(2).map(|w| w[1].0 - w[0].1).sum::<f64>()
            };
            l.dir = if kids.len() > 1 && overlap(&kids, false) > overlap(&kids, true) { Dir::Vertical } else { Dir::Horizontal };
            let h = l.dir == Dir::Horizontal;
            kids.sort_by(|a, b| if h { a.1.x0.total_cmp(&b.1.x0) } else { a.1.y0.total_cmp(&b.1.y0) });
            if kids.len() > 1 {
                l.gap = (overlap(&kids, h) / (kids.len() - 1) as f64).round().max(0.0);
            }
            l.pad = [b.y0, n.w - b.x1, n.h - b.y1, b.x0].map(|v| v.round().max(0.0));
            let centered = kids.iter().all(|k| {
                let (c, m) = if h { (k.1.center().y, b.center().y) } else { (k.1.center().x, b.center().x) };
                (c - m).abs() < 1.0
            });
            if centered && kids.len() > 1 {
                l.cross = Align::Center;
            }
        }
        // Much room after the children is free room, not a padding.
        let mut axis = |near: usize, far: usize| {
            if l.pad[far] > l.pad[near] + 1.0 {
                l.pad[far] = l.pad[near];
                return Sizing::Fixed;
            }
            Sizing::Hug
        };
        let sizing = (axis(3, 1), axis(0, 2));
        let m = self.doc.node_mut(id);
        m.layout = Some(l);
        m.sizing = if kids.is_empty() { Default::default() } else { sizing };
        m.children = kids.iter().map(|k| k.0).collect();
    }

    // ---- components ----

    pub fn create_component(&mut self) {
        let ids = self.free_roots();
        let one = match ids[..] {
            [] => return,
            [one] if self.doc.node(one).is_frame() && self.doc.node(one).role == Role::None => one,
            _ => {
                let name = self.doc.node(ids[ids.len() - 1]).name.clone();
                let Some(f) = self.wrap(Node::new(Kind::Frame, &name, Rect::ZERO), None) else { return };
                f
            }
        };
        self.doc.node_mut(one).role = Role::Component;
        self.sel = vec![one];
    }

    pub fn components(&self) -> Vec<Id> {
        let mut all: Vec<_> = self.doc.nodes.values().filter(|n| n.role == Role::Component).map(|n| (n.name.to_lowercase(), n.id)).collect();
        all.sort();
        all.into_iter().map(|x| x.1).collect()
    }

    pub fn insert_instance(&mut self, comp: Id, center: Point) -> Id {
        let src = self.doc.clone();
        let id = self.doc.copy_from(&src, comp, self.page, None, true);
        let n = self.doc.node_mut(id);
        (n.x, n.y) = ((center.x - n.w / 2.0).round(), (center.y - n.h / 2.0).round());
        self.sel = vec![id];
        id
    }

    pub fn detach(&mut self) {
        for id in self.sel.clone() {
            let Some(root) = self.doc.instance_root(id) else { continue };
            self.doc.node_mut(root).role = Role::None;
            self.clean_sources(root);
        }
    }

    /// Outside of an instance nothing follows a component.
    fn clean_sources(&mut self, id: Id) {
        let n = self.doc.node(id).clone();
        if n.is_instance() {
            return;
        }
        if n.source != 0 {
            self.doc.node_mut(id).source = 0;
        }
        for c in &n.children {
            self.clean_sources(*c);
        }
    }

    pub fn reset_instance(&mut self) {
        for id in self.sel.clone() {
            let Some(Role::Instance(c)) = self.doc.get(id).map(|n| n.role) else { continue };
            if !self.doc.has(c) || self.doc.in_instance(id) {
                continue;
            }
            let (old, at) = (self.doc.node(id).clone(), self.doc.index_in_parent(id));
            let src = self.doc.clone();
            let new = self.doc.copy_from(&src, c, old.parent, Some(at), true);
            let n = self.doc.node_mut(new);
            (n.x, n.y, n.rotation, n.constraints) = (old.x, old.y, old.rotation, old.constraints);
            self.doc.remove(id);
            self.sel.iter_mut().filter(|s| **s == id).for_each(|s| *s = new);
        }
    }

    // ---- copies ----

    pub fn copy(&self) -> Option<Clip> {
        let roots = self.roots();
        let first = *roots.first()?;
        let mut doc = Doc::default();
        doc.next = self.doc.next;
        // The numbers stay, so that a component is recognized when it comes back.
        let page = doc.pages[0];
        let mut kids = vec![];
        for r in &roots {
            for id in self.doc.subtree(*r) {
                let n = self.doc.node(id);
                for p in n.fills.iter().chain(&n.strokes) {
                    if let PaintKind::Image { image, .. } = &p.kind
                        && let Some(b) = self.doc.images.get(image)
                    {
                        doc.images.insert(image.clone(), b.clone());
                    }
                }
                doc.nodes.insert(id, n.clone());
            }
            let world = self.doc.world(*r);
            let n = doc.node_mut(*r);
            n.set_transform(world);
            n.parent = u64::MAX;
            kids.push(*r);
        }
        let mut p = (**doc.node(page)).clone();
        p.id = u64::MAX;
        p.children = kids;
        doc.nodes.remove(&page);
        doc.nodes.insert(u64::MAX, std::sync::Arc::new(p));
        doc.pages = vec![u64::MAX];
        let text = roots
            .iter()
            .map(|r| self.doc.node(*r))
            .map(|n| n.text().map_or(n.name.as_str(), |t| t.text.as_str()))
            .collect::<Vec<_>>()
            .join("\n");
        Some(Clip { doc, roots, from: self.uid, parent: self.doc.parent(first), text: if text.is_empty() { "Sigma".into() } else { text } })
    }

    /// Where new and pasted things go: the selected frame, or the parent of what is selected.
    pub fn paste_target(&self) -> Id {
        let Some(s) = self.sel.first().copied() else { return self.page };
        let n = self.doc.node(s);
        let p = if self.sel.len() == 1 && n.is_frame() { s } else { n.parent };
        std::iter::once(p).chain(self.doc.ancestors(p)).find(|p| self.doc.instance_root(*p).is_none()).unwrap_or(self.page)
    }

    /// `at` puts the middle there; else the copies go to their old place if that is in `view`.
    pub fn paste(&mut self, clip: &Clip, view: Rect, at: Option<Point>, in_place: bool) {
        // Pasting right after copying a frame puts the copy next to it and not into it.
        let own = clip.from == self.uid && self.sel == clip.roots;
        let target = if own || (in_place && self.doc.has(clip.parent)) {
            if self.doc.has(clip.parent) && self.doc.page_of(clip.parent) == self.page && !self.doc.in_instance(clip.parent) { clip.parent } else { self.page }
        } else {
            self.paste_target()
        };
        let Some(b) = clip.doc.bounds_of(&clip.roots) else { return };
        let seen = b.overlaps(view);
        let by = match at {
            Some(p) => p - b.center(),
            None if in_place || (seen && (target == clip.parent || target == self.page)) => Vec2::ZERO,
            None if target != self.page => self.doc.bounds(target).center() - b.center(),
            None => view.center() - b.center(),
        };
        let by = Vec2::new(by.x.round(), by.y.round());
        let to = self.doc.world(target).inverse() * Affine::translate(by);
        let mut sel = vec![];
        for r in &clip.roots {
            let n = clip.doc.node(*r).clone();
            let linked = clip.from == self.uid && n.role == Role::Component && self.doc.has(*r);
            let id = self.doc.copy_from(&clip.doc, *r, target, None, linked);
            self.doc.node_mut(id).set_transform(to * n.transform());
            if clip.from != self.uid {
                self.drop_foreign_links(id);
            }
            self.clean_sources(id);
            self.fresh_name(id);
            sel.push(id);
        }
        self.sel = sel;
    }

    /// Components of another document cannot be followed from here.
    fn drop_foreign_links(&mut self, root: Id) {
        let ids = self.doc.subtree(root);
        for id in &ids {
            if let Role::Instance(c) = self.doc.node(*id).role
                && !ids.contains(&c)
            {
                self.doc.node_mut(*id).role = Role::None;
            }
        }
    }

    /// Copies in the same place, right above the originals.
    pub fn duplicate(&mut self) -> Vec<Id> {
        let ids = self.free_roots();
        let mut out = vec![];
        for id in &ids {
            let linked = self.doc.node(*id).role == Role::Component;
            let src = self.doc.clone();
            let at = self.doc.index_in_parent(*id);
            let new = self.doc.copy_from(&src, *id, self.doc.parent(*id), Some(at + 1), linked);
            self.clean_sources(new);
            self.fresh_name(new);
            out.push(new);
        }
        self.sel.clone_from(&out);
        out
    }

    /// Duplicates, and repeats the move made with the copy before this one.
    pub fn duplicate_step(&mut self) {
        let ids = self.free_roots();
        let place = |d: &Doc, ids: &[Id]| ids.iter().map(|i| d.bounds(*i).origin()).collect::<Vec<_>>();
        let step = match &self.last_copy {
            Some((last, from)) if *last == ids => Some(place(&self.doc, &ids)[0] - from[0]),
            _ => None,
        };
        let from = place(&self.doc, &ids);
        let out = self.duplicate();
        if let Some(s) = step {
            for id in &out {
                self.move_by(*id, s);
            }
        } else if let [one] = out[..]
            && self.doc.node(one).is_frame()
            && self.doc.parent(one) == self.page
        {
            // A copy of a screen goes to its right.
            let w = self.doc.bounds(one).width();
            self.move_by(one, Vec2::new(w + 100.0, 0.0));
        }
        self.last_copy = (!out.is_empty()).then_some((out, from));
    }

    /// Remembers copies made by dragging, for `duplicate_step`.
    pub fn remember_copy(&mut self, copies: Vec<Id>, from: Vec<Point>) {
        self.last_copy = Some((copies, from));
    }

    pub fn paste_properties(&mut self, clip: &Clip) {
        let Some(s) = clip.roots.first().and_then(|r| clip.doc.get(*r)).cloned() else { return };
        for p in s.fills.iter().chain(&s.strokes) {
            if let PaintKind::Image { image, .. } = &p.kind
                && let Some(b) = clip.doc.images.get(image)
            {
                self.doc.images.insert(image.clone(), b.clone());
            }
        }
        self.each(|n| {
            n.fills.clone_from(&s.fills);
            n.strokes.clone_from(&s.strokes);
            n.stroke.clone_from(&s.stroke);
            n.effects.clone_from(&s.effects);
            (n.opacity, n.blend, n.radii) = (s.opacity, s.blend, s.radii);
            if let (Kind::Text(t), Kind::Text(o)) = (&mut n.kind, &s.kind) {
                let style = o.runs[0].style.clone();
                t.restyle(0..t.text.len(), &mut |x| *x = style.clone());
                (t.align, t.valign) = (o.align, o.valign);
            }
        });
    }

    pub fn swap_fill_and_stroke(&mut self) {
        self.each(|n| std::mem::swap(&mut n.fills, &mut n.strokes));
    }

    // ---- pages ----

    pub fn duplicate_page(&mut self, page: Id) {
        let name = format!("{} copy", self.doc.node(page).name);
        let new = self.doc.add_page(&name);
        let src = self.doc.clone();
        for c in src.children(page) {
            let linked = src.node(*c).role == Role::Component;
            self.doc.copy_from(&src, *c, new, None, linked);
        }
        let p = src.node(page).clone();
        let n = self.doc.node_mut(new);
        n.fills.clone_from(&p.fills);
        n.guides.clone_from(&p.guides);
        self.set_page(new);
    }

    pub fn delete_page(&mut self, page: Id) {
        if self.doc.pages.len() < 2 {
            return;
        }
        let at = self.doc.pages.iter().position(|p| *p == page).unwrap_or(0);
        for id in self.doc.subtree(page) {
            self.doc.nodes.remove(&id);
        }
        self.doc.pages.retain(|p| *p != page);
        self.doc.touch();
        if self.page == page {
            self.page = self.doc.pages[at.min(self.doc.pages.len() - 1)];
            self.sel.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor() -> (Editor, Id, Id) {
        let mut e = Editor::new(Doc::default(), None);
        let p = e.page;
        let a = e.doc.insert(Node { fills: vec![Paint::solid(Color::BLACK)], ..Node::new(Kind::Rect, "a", Rect::new(0.0, 0.0, 100.0, 100.0)) }, p, None);
        let b = e.doc.insert(Node { fills: vec![Paint::solid(Color::WHITE)], ..Node::new(Kind::Rect, "b", Rect::new(50.0, 50.0, 150.0, 150.0)) }, p, None);
        e.settle(false);
        (e, a, b)
    }

    #[test]
    fn undo_and_redo() {
        let (mut e, a, _) = editor();
        e.sel = vec![a];
        e.settle(false);
        e.nudge(Vec2::new(5.0, 0.0));
        e.settle(true);
        e.nudge(Vec2::new(5.0, 0.0));
        e.settle(false);
        assert_eq!(e.doc.node(a).x, 10.0);
        e.undo();
        assert_eq!((e.doc.node(a).x, e.sel.clone()), (0.0, vec![a]));
        e.redo();
        assert_eq!(e.doc.node(a).x, 10.0);
        e.delete();
        e.settle(false);
        e.undo();
        assert!(e.doc.has(a) && e.is_selected(a));
    }

    #[test]
    fn group_and_ungroup_keep_places() {
        let (mut e, a, b) = editor();
        e.sel = vec![a, b];
        e.group();
        e.settle(false);
        let g = e.sel[0];
        assert_eq!(e.doc.bounds(g), Rect::new(0.0, 0.0, 150.0, 150.0));
        e.doc.node_mut(g).rotation = 90.0;
        e.settle(false);
        let before = e.doc.bounds(b);
        e.ungroup();
        e.settle(false);
        let after = e.doc.bounds(b);
        assert!((before.x0 - after.x0).abs() < 1e-6 && (before.y0 - after.y0).abs() < 1e-6);
        assert!(!e.doc.has(g));
    }

    #[test]
    fn booleans_cover_the_right_area() {
        use kurbo::Shape;
        for (op, area) in [(BoolOp::Union, 17500.0), (BoolOp::Subtract, 7500.0), (BoolOp::Intersect, 2500.0), (BoolOp::Exclude, 15000.0)] {
            let (mut e, a, b) = editor();
            e.sel = vec![a, b];
            e.boolean(op);
            e.settle(false);
            let n = e.single().unwrap().clone();
            let got = geom::outline(&e.doc, &n).area().abs();
            assert!((got - area).abs() < 1.0, "{op:?}: {got}");
            e.flatten();
            assert!(matches!(e.single().unwrap().kind, Kind::Vector { .. }), "{op:?}");
        }
    }

    #[test]
    fn copies_of_components_are_instances() {
        let (mut e, a, _) = editor();
        e.sel = vec![a];
        e.create_component();
        e.settle(false);
        let c = e.sel[0];
        let clip = e.copy().unwrap();
        e.paste(&clip, Rect::new(0.0, 0.0, 500.0, 500.0), None, false);
        e.settle(false);
        let i = e.sel[0];
        assert_eq!(e.doc.node(i).role, Role::Instance(c));
        let mut other = Editor::new(Doc::default(), None);
        e.sel = vec![i];
        other.paste(&e.copy().unwrap(), Rect::new(0.0, 0.0, 500.0, 500.0), None, false);
        assert_eq!(other.single().unwrap().role, Role::None);
        e.detach();
        assert_eq!(e.doc.node(i).role, Role::None);
    }

    #[test]
    fn auto_layout_is_inferred() {
        let (mut e, a, b) = editor();
        e.doc.node_mut(b).x = 120.0;
        e.doc.node_mut(b).y = 0.0;
        e.sel = vec![a, b];
        e.toggle_auto_layout();
        e.settle(false);
        let f = e.single().unwrap();
        let l = f.layout.as_ref().unwrap();
        assert_eq!((l.dir, l.gap, f.w, f.h), (Dir::Horizontal, 20.0, 220.0, 100.0));
    }

    #[test]
    fn text_runs() {
        let mut t = TextData::new("Hello world", TextStyle::default());
        t.restyle(6..11, &mut |s| s.weight = 700);
        assert_eq!(t.runs.len(), 2);
        t.replace(5..6, ", dear ", None);
        assert_eq!((t.text.as_str(), t.runs[0].len), ("Hello, dear world", 12));
        t.replace(0..17, "", None);
        assert_eq!((t.runs.len(), t.runs[0].len), (1, 0));
    }
}
