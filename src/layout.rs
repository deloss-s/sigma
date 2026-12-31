//! Sizes that follow from other sizes: constraints, auto layout, groups that wrap their children,
//! and instances that follow their component.

use kurbo::{Affine, Rect, Vec2};

use crate::model::*;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

/// Sets the size of a node and everything in it that depends on that. The corner of the box stays.
pub fn resize(doc: &mut Doc, id: Id, w: f64, h: f64) {
    let n = doc.node(id).clone();
    let (w, h) = (w.max(0.0), h.max(0.0));
    if close(n.w, w) && close(n.h, h) {
        return;
    }
    let ratio = |new: f64, old: f64| if old > 1e-9 { new / old } else { 1.0 };
    let (kx, ky) = (ratio(w, n.w), ratio(h, n.h));
    {
        let m = doc.node_mut(id);
        (m.w, m.h) = (w, h);
        if let Kind::Vector { paths, .. } = &mut m.kind {
            crate::geom::map_paths(paths, Affine::scale_non_uniform(kx, ky));
        }
    }
    if n.is_group() {
        for c in &n.children {
            let c = doc.node(*c).clone();
            let r = Rect::new(c.x * kx, c.y * ky, (c.x + c.w) * kx, (c.y + c.h) * ky);
            place(doc, c.id, r);
        }
    } else if n.is_frame() {
        for c in &n.children {
            let c = doc.node(*c).clone();
            if n.layout.is_some() && !c.absolute {
                continue;
            }
            let axis = |k: Constraint, at: f64, size: f64, old: f64, new: f64| match k {
                Constraint::Min => (at, size),
                Constraint::Max => (at + new - old, size),
                Constraint::Both => (at, (size + new - old).max(1.0)),
                Constraint::Center => (at + (new - old) / 2.0, size),
                Constraint::Scale => (at * ratio(new, old), size * ratio(new, old)),
            };
            let (x, cw) = axis(c.constraints.0, c.x, c.w, n.w, w);
            let (y, ch) = axis(c.constraints.1, c.y, c.h, n.h, h);
            place(doc, c.id, Rect::new(x, y, x + cw, y + ch));
        }
    }
}

/// Moves and resizes, and writes only what has changed.
pub fn place(doc: &mut Doc, id: Id, r: Rect) {
    let n = doc.node(id).clone();
    if n.text().is_some_and(|t| t.auto != AutoSize::Fixed) && (!close(n.w, r.width()) || !close(n.h, r.height())) {
        let wider = !close(n.w, r.width());
        if let Some(t) = doc.node_mut(id).text_mut() {
            t.auto = if wider && close(n.h, r.height()) { AutoSize::Height } else { AutoSize::Fixed };
        }
    }
    resize(doc, id, r.width(), r.height());
    if !close(n.x, r.x0) || !close(n.y, r.y0) {
        let m = doc.node_mut(id);
        (m.x, m.y) = (r.x0, r.y0);
    }
}

/// Scales a node with its strokes, corners, text and effects: what the scale tool does.
pub fn scale(doc: &mut Doc, id: Id, k: f64) {
    for (i, id) in doc.subtree(id).into_iter().enumerate() {
        let n = doc.node_mut(id);
        if i > 0 {
            n.x *= k;
            n.y *= k;
        }
        n.w *= k;
        n.h *= k;
        n.stroke.weight *= k;
        n.stroke.dash *= k;
        n.stroke.gap *= k;
        if let Some(s) = &mut n.stroke.sides {
            s.iter_mut().for_each(|v| *v *= k);
        }
        n.radii.iter_mut().for_each(|v| *v *= k);
        for e in &mut n.effects {
            for v in [&mut e.x, &mut e.y, &mut e.blur, &mut e.spread] {
                *v *= k;
            }
        }
        if let Some(l) = &mut n.layout {
            l.gap *= k;
            l.line_gap *= k;
            l.pad.iter_mut().for_each(|v| *v *= k);
        }
        match &mut n.kind {
            Kind::Vector { paths, .. } => crate::geom::map_paths(paths, Affine::scale(k)),
            Kind::Text(t) => {
                for r in &mut t.runs {
                    r.style.size *= k;
                    if let LineHeight::Px(v) = &mut r.style.line_height {
                        *v *= k;
                    }
                }
            }
            _ => {}
        }
    }
}

/// Brings everything on a page in line after a change.
pub fn settle(doc: &mut Doc, page: Id) {
    for c in doc.children(page).to_vec() {
        settle_node(doc, c, true);
    }
}

fn settle_node(doc: &mut Doc, id: Id, deep: bool) {
    let Some(n) = doc.get(id).cloned() else { return };
    if deep {
        for c in &n.children {
            settle_node(doc, *c, true);
        }
    }
    if n.text().is_some() {
        // Measured on a copy, so that a text that fits keeps its identity.
        let mut m = (*n).clone();
        crate::text::autosize(&mut m);
        if m != *n {
            *doc.node_mut(id) = m;
        }
    } else if n.is_group() {
        refit_group(doc, id);
    } else if let (true, Some(l)) = (n.is_frame(), n.layout.clone()) {
        auto_layout(doc, id, &l);
    }
}

/// Fits the box of a group around its children, which stay where they are on the page.
fn refit_group(doc: &mut Doc, id: Id) {
    let n = doc.node(id).clone();
    let boxes = n.children.iter().filter_map(|c| doc.get(*c)).map(|c| c.transform().transform_rect_bbox(c.local_rect()));
    let Some(b) = boxes.reduce(|a, b| a.union(b)) else { return };
    if close(b.x0, 0.0) && close(b.y0, 0.0) && close(b.width(), n.w) && close(b.height(), n.h) {
        return;
    }
    let by = b.origin().to_vec2();
    for c in &n.children {
        let m = doc.node_mut(*c);
        m.x -= by.x;
        m.y -= by.y;
    }
    let old = n.transform();
    let m = doc.node_mut(id);
    (m.w, m.h) = (b.width(), b.height());
    m.set_transform(old * Affine::translate(by));
}

/// The size a node takes in a layout: of the box around it when it is rotated.
fn footprint(n: &Node) -> (f64, f64) {
    if n.rotation == 0.0 {
        return (n.w, n.h);
    }
    let r = n.transform().transform_rect_bbox(n.local_rect());
    (r.width(), r.height())
}

/// The size that a frame with a layout would have if it hugged what it holds.
fn content(doc: &Doc, id: Id) -> Option<(f64, f64)> {
    let n = doc.node(id);
    let l = n.layout.as_ref().filter(|l| !l.wrap)?;
    let [pt, pr, pb, pl] = l.pad;
    let across = l.dir == Dir::Horizontal;
    let (mut w, mut h, mut count) = (0.0f64, 0.0f64, 0);
    for c in n.children.iter().filter_map(|c| doc.get(*c)).filter(|c| c.visible && !c.absolute) {
        let own = footprint(c);
        let held = content(doc, c.id).unwrap_or(own);
        let cw = if c.sizing.0 == Sizing::Fill { held.0 } else { own.0 };
        let ch = if c.sizing.1 == Sizing::Fill { held.1 } else { own.1 };
        (w, h) = if across { (w + cw, h.max(ch)) } else { (w.max(cw), h + ch) };
        count += 1;
    }
    let gaps = l.gap * (count - 1).max(0) as f64;
    let (w, h) = if across { (w + gaps, h) } else { (w, h + gaps) };
    (count > 0).then_some((w + pl + pr, h + pt + pb))
}

fn auto_layout(doc: &mut Doc, id: Id, l: &AutoLayout) {
    let n = doc.node(id).clone();
    let horizontal = l.dir == Dir::Horizontal;
    // From here on "main" is along the layout and "cross" is across it.
    let split = |p: (f64, f64)| if horizontal { p } else { (p.1, p.0) };
    let sizing = |n: &Node| if horizontal { n.sizing } else { (n.sizing.1, n.sizing.0) };
    let [pt, pr, pb, pl] = l.pad;
    let (before, after) = if horizontal { ((pl, pt), (pr, pb)) } else { ((pt, pl), (pb, pr)) };
    let flow: Vec<Id> = n.children.iter().copied().filter(|c| doc.get(*c).is_some_and(|c| c.visible && !c.absolute)).collect();
    let (hug_main, hug_cross) = (sizing(&n).0 == Sizing::Hug, sizing(&n).1 == Sizing::Hug);
    let (own_main, own_cross) = split((n.w, n.h));
    let room = own_main - before.0 - after.0;

    let size = |doc: &Doc, c: Id| split(footprint(doc.node(c)));
    let set = |doc: &mut Doc, c: Id, main: Option<f64>, cross: Option<f64>| {
        let old = doc.node(c).clone();
        if old.rotation != 0.0 {
            return;
        }
        let (m, x) = split((old.w, old.h));
        let (w, h) = split((main.unwrap_or(m).max(1.0), cross.unwrap_or(x).max(1.0)));
        if close(w, old.w) && close(h, old.h) {
            return;
        }
        if let Some(t) = old.text() {
            // A text that gets its width from outside wraps, and grows down.
            let auto = if close(h, old.h) || t.auto != AutoSize::Fixed { AutoSize::Height } else { AutoSize::Fixed };
            let m = doc.node_mut(c);
            m.w = w;
            if auto == AutoSize::Fixed {
                m.h = h;
            }
            if let Some(t) = m.text_mut() {
                t.auto = auto;
            }
        } else {
            resize(doc, c, w, h);
        }
        settle_node(doc, c, false);
    };

    // Lines: one, unless the layout wraps.
    let mut lines: Vec<Vec<Id>> = vec![vec![]];
    if l.wrap && !hug_main {
        let mut used = 0.0;
        for c in &flow {
            let s = size(doc, *c).0;
            let line = lines.last_mut().expect("there is a line");
            if !line.is_empty() && used + l.gap + s > room + 0.01 {
                lines.push(vec![*c]);
                used = s;
            } else {
                used += s + if line.is_empty() { 0.0 } else { l.gap };
                line.push(*c);
            }
        }
    } else {
        lines[0] = flow.clone();
    }

    // Children that fill share what is left along the line.
    if !hug_main {
        for line in &lines {
            let fill: Vec<Id> = line.iter().copied().filter(|c| sizing(doc.node(*c)).0 == Sizing::Fill).collect();
            if !fill.is_empty() {
                let fixed: f64 = line.iter().filter(|c| !fill.contains(c)).map(|c| size(doc, *c).0).sum();
                let gaps = l.gap * (line.len() - 1) as f64;
                let each = (room - fixed - gaps) / fill.len() as f64;
                for c in fill {
                    set(doc, c, Some(each), None);
                }
            }
        }
    }

    let line_cross = |doc: &Doc, line: &[Id]| line.iter().map(|c| size(doc, *c).1).fold(0.0, f64::max);
    let main_len = |doc: &Doc, line: &[Id]| line.iter().map(|c| size(doc, *c).0).sum::<f64>() + l.gap * line.len().saturating_sub(1) as f64;
    let line_gaps = if l.wrap { l.line_gap * (lines.len() - 1) as f64 } else { 0.0 };
    // Children that fill across a hugging frame follow the widest of the others, or what one of them holds.
    let content_cross = |doc: &Doc, line: &[Id]| {
        let firm: Vec<Id> = line.iter().copied().filter(|c| sizing(doc.node(*c)).1 != Sizing::Fill).collect();
        let held = line.iter().filter(|c| sizing(doc.node(**c)).1 == Sizing::Fill).filter_map(|c| content(doc, *c)).map(|s| split(s).1).fold(0.0, f64::max);
        line_cross(doc, if firm.is_empty() { line } else { &firm }).max(held)
    };
    let mut crosses: Vec<f64> = lines.iter().map(|x| content_cross(doc, x)).collect();
    if lines.len() == 1 && !hug_cross {
        crosses[0] = own_cross - before.1 - after.1;
    }
    for (line, cross) in lines.iter().zip(&mut crosses) {
        for c in line {
            if sizing(doc.node(*c)).1 == Sizing::Fill {
                set(doc, *c, None, Some(*cross));
            }
        }
        // A text that filled the width may have become taller.
        if lines.len() > 1 || hug_cross {
            *cross = cross.max(content_cross(doc, line));
        }
    }

    let total_cross = crosses.iter().sum::<f64>() + line_gaps;
    let new_main = if hug_main { lines.iter().map(|x| main_len(doc, x)).fold(0.0, f64::max) + before.0 + after.0 } else { own_main };
    let new_cross = if hug_cross { total_cross + before.1 + after.1 } else { own_cross };
    if !flow.is_empty() {
        let (w, h) = split((new_main, new_cross));
        resize_keeping_corner(doc, id, w, h);
    }

    let inner = (new_main - before.0 - after.0, new_cross - before.1 - after.1);
    let start = |a: Align, free: f64| match a {
        Align::Start => 0.0,
        Align::Center => free / 2.0,
        Align::End => free,
    };
    let mut across = before.1 + if lines.len() > 1 { start(l.cross, inner.1 - total_cross) } else { 0.0 };
    for (line, cross) in lines.iter().zip(&crosses) {
        let used = main_len(doc, line);
        let spread = l.spread && !hug_main && line.len() > 1;
        let gap = if spread { l.gap + ((inner.0 - used) / (line.len() - 1) as f64).max(-l.gap) } else { l.gap };
        let mut along = before.0 + if spread { 0.0 } else { start(l.main, inner.0 - used) };
        for c in line {
            let (m, x) = size(doc, *c);
            let (cx, cy) = split((along, across + start(l.cross, cross - x)));
            let n = doc.node(*c);
            // The place is that of the box around a rotated child.
            let b = n.transform().transform_rect_bbox(n.local_rect());
            let by = if n.rotation == 0.0 { Vec2::new(cx - n.x, cy - n.y) } else { Vec2::new(cx - b.x0, cy - b.y0) };
            if by.hypot() > 1e-6 {
                let n = doc.node_mut(*c);
                n.x += by.x;
                n.y += by.y;
            }
            along += m + gap;
        }
        across += cross + if l.wrap { l.line_gap } else { 0.0 };
    }
}

/// Like `resize`, but the top left corner stays in place on the page also when the node is rotated.
pub fn resize_keeping_corner(doc: &mut Doc, id: Id, w: f64, h: f64) {
    let n = doc.node(id).clone();
    if close(n.w, w) && close(n.h, h) {
        return;
    }
    resize(doc, id, w, h);
    if n.rotation != 0.0 || n.flip_x || n.flip_y {
        doc.node_mut(id).set_transform(n.transform());
    }
}

/// Carries the changes made to components since `old` over to their instances.
/// What an instance has of its own is what differs from the old component, and stays.
pub fn sync_instances(old: &Doc, new: &mut Doc) {
    // A component can hold instances of another one, so a change may travel in several steps.
    let mut old = old.clone();
    for _ in 0..8 {
        let before = new.clone();
        let roots: Vec<(Id, Id)> = new
            .nodes
            .values()
            .filter_map(|n| match n.role {
                Role::Instance(c) => Some((n.id, c)),
                _ => None,
            })
            .filter(|(i, c)| new.has(*c) && old.has(*c) && !new.in_instance(*i) && !same_tree(&old, &before, *c))
            .collect();
        if roots.is_empty() {
            return;
        }
        for (inst, comp) in roots {
            merge(&old, new, inst, comp, true);
        }
        old = before;
    }
}

fn same_tree(a: &Doc, b: &Doc, id: Id) -> bool {
    match (a.get(id), b.get(id)) {
        (Some(x), Some(y)) => std::sync::Arc::ptr_eq(x, y) && x.children.iter().all(|c| same_tree(a, b, *c)),
        (None, None) => true,
        _ => false,
    }
}

fn merge(old: &Doc, new: &mut Doc, inst: Id, main: Id, root: bool) {
    let (Some(was), Some(now), Some(have)) = (old.get(main).cloned(), new.get(main).cloned(), new.get(inst).cloned()) else { return };
    let mut n = (*have).clone();
    macro_rules! follow {
        ($($f:ident),*) => { $( if n.$f == was.$f { n.$f = now.$f.clone(); } )* };
    }
    follow!(name, visible, mask, opacity, blend, fills, strokes, stroke, radii, effects, clip, w, h, layout, grids, keep_ratio, sizing);
    if !root {
        follow!(x, y, rotation, flip_x, flip_y, constraints, absolute, locked);
        if let (Role::Instance(_), true) = (now.role, have.role == was.role) {
            n.role = now.role;
        }
    }
    match (&mut n.kind, &was.kind, &now.kind) {
        (Kind::Text(t), Kind::Text(a), Kind::Text(b)) => {
            if t.text == a.text && t.runs == a.runs {
                (t.text, t.runs) = (b.text.clone(), b.runs.clone());
            } else if a.runs.len() == 1 && b.runs.len() == 1 && t.runs.len() == 1 && t.runs[0].style == a.runs[0].style {
                // Other words in the same style: only the style follows.
                t.runs[0].style = b.runs[0].style.clone();
            }
            if t.align == a.align {
                t.align = b.align;
            }
            if t.valign == a.valign {
                t.valign = b.valign;
            }
            if t.auto == a.auto {
                t.auto = b.auto;
            }
        }
        (k, a, b) => {
            if *k == *a || std::mem::discriminant(&*k) != std::mem::discriminant(b) {
                *k = b.clone();
            }
        }
    }
    // Children in the order of the component: known ones are merged, new ones copied, others dropped.
    let mut children = vec![];
    for c in &now.children {
        let mine = have.children.iter().copied().find(|i| new.get(*i).is_some_and(|n| n.source == *c));
        children.push(match mine {
            Some(m) => {
                merge(old, new, m, *c, false);
                m
            }
            None => {
                let src = new.clone();
                let id = new.copy_from(&src, *c, 0, None, true);
                new.node_mut(id).parent = inst;
                id
            }
        });
    }
    for c in have.children.iter().filter(|c| !children.contains(c)) {
        for i in new.subtree(*c) {
            new.nodes.remove(&i);
        }
    }
    n.children = children;
    if n != *have {
        *new.node_mut(inst) = n;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(doc: &mut Doc, parent: Id, r: Rect) -> Id {
        doc.insert(Node::new(Kind::Rect, "r", r), parent, None)
    }

    #[test]
    fn hug_fill_and_space_between() {
        let mut d = Doc::default();
        let p = d.pages[0];
        let mut f = Node::new(Kind::Frame, "f", Rect::new(10.0, 10.0, 210.0, 110.0));
        f.layout = Some(AutoLayout { gap: 10.0, pad: [5.0; 4], ..Default::default() });
        f.sizing = (Sizing::Hug, Sizing::Hug);
        let f = d.insert(f, p, None);
        let a = rect(&mut d, f, Rect::new(0.0, 0.0, 30.0, 20.0));
        let b = rect(&mut d, f, Rect::new(0.0, 0.0, 40.0, 50.0));
        settle(&mut d, p);
        assert_eq!(d.node(f).rect(), Rect::new(10.0, 10.0, 100.0, 70.0));
        assert_eq!(d.node(b).rect(), Rect::new(45.0, 5.0, 85.0, 55.0));

        d.node_mut(f).sizing.0 = Sizing::Fixed;
        d.node_mut(f).w = 200.0;
        d.node_mut(a).sizing = (Sizing::Fill, Sizing::Fill);
        settle(&mut d, p);
        assert_eq!(d.node(a).rect(), Rect::new(5.0, 5.0, 145.0, 55.0));

        d.node_mut(a).sizing = Default::default();
        d.node_mut(a).w = 30.0;
        d.node_mut(f).layout.as_mut().unwrap().spread = true;
        settle(&mut d, p);
        assert_eq!(d.node(b).x, 155.0);
        let before = d.rev;
        settle(&mut d, p);
        assert_eq!(before, d.rev, "a settled page must not change");
    }

    #[test]
    fn constraints_follow_the_frame() {
        let mut d = Doc::default();
        let p = d.pages[0];
        let f = d.insert(Node::new(Kind::Frame, "f", Rect::new(0.0, 0.0, 100.0, 100.0)), p, None);
        let a = rect(&mut d, f, Rect::new(10.0, 10.0, 30.0, 30.0));
        d.node_mut(a).constraints = (Constraint::Both, Constraint::Max);
        resize(&mut d, f, 200.0, 150.0);
        assert_eq!(d.node(a).rect(), Rect::new(10.0, 60.0, 130.0, 80.0));
    }

    #[test]
    fn groups_wrap_and_scale() {
        let mut d = Doc::default();
        let p = d.pages[0];
        let g = d.insert(Node::new(Kind::Group, "g", Rect::new(0.0, 0.0, 1.0, 1.0)), p, None);
        let a = rect(&mut d, g, Rect::new(10.0, 10.0, 20.0, 20.0));
        rect(&mut d, g, Rect::new(30.0, 30.0, 40.0, 40.0));
        settle(&mut d, p);
        let r = d.bounds(g);
        assert!((r.x0 - 10.0).abs() < 1e-6 && (r.width() - 30.0).abs() < 1e-6, "{r:?}");
        resize(&mut d, g, 60.0, 30.0);
        assert!((d.node(a).w - 20.0).abs() < 1e-6);
    }

    #[test]
    fn instances_keep_their_own_changes() {
        let mut d = Doc::default();
        let p = d.pages[0];
        let mut c = Node::new(Kind::Frame, "Button", Rect::new(0.0, 0.0, 100.0, 40.0));
        c.role = Role::Component;
        let c = d.insert(c, p, None);
        let t = d.insert(Node::new(Kind::Text(TextData::new("OK", TextStyle::default())), "t", Rect::new(0.0, 0.0, 20.0, 20.0)), c, None);
        let src = d.clone();
        let i = d.copy_from(&src, c, p, None, true);
        assert_eq!(d.node(i).role, Role::Instance(c));
        let it = d.node(i).children[0];
        *d.node_mut(it).text_mut().unwrap() = TextData::new("Cancel", TextStyle::default());

        let old = d.clone();
        d.node_mut(c).fills = vec![Paint::solid(Color::BLACK)];
        d.node_mut(t).text_mut().unwrap().runs[0].style.size = 30.0;
        let extra = rect(&mut d, c, Rect::new(1.0, 1.0, 2.0, 2.0));
        sync_instances(&old, &mut d);
        assert_eq!(d.node(i).fills, d.node(c).fills);
        let mine = d.node(it).text().unwrap();
        assert_eq!((mine.text.as_str(), mine.runs[0].style.size), ("Cancel", 30.0));
        assert_eq!(d.node(i).children.len(), 2);

        let old = d.clone();
        d.remove(extra);
        sync_instances(&old, &mut d);
        assert_eq!(d.node(i).children.len(), 1);
    }

    #[test]
    fn transforms_survive_a_round_trip() {
        for (fx, fy) in [(false, false), (true, false), (false, true), (true, true)] {
            let n = Node { x: 5.0, y: 7.0, w: 30.0, h: 10.0, rotation: 33.0, flip_x: fx, flip_y: fy, ..Default::default() };
            let mut m = Node { rotation: 0.0, x: 0.0, ..n.clone() };
            m.set_transform(n.transform());
            let (a, b) = (n.transform().as_coeffs(), m.transform().as_coeffs());
            assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9), "{fx} {fy}");
        }
    }
}
