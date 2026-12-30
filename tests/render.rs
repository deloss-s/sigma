//! Draws one page with every kind of paint and effect and checks pixels of it.
//! `SIGMA_SHOTS=<folder>` keeps the picture.

use kurbo::{Point, Rect, Vec2};
use sigma::model::*;
use sigma::render::Gpu;

fn cell(i: usize) -> Rect {
    Rect::from_origin_size((20.0 + (i % 6) as f64 * 120.0, 20.0 + (i / 6) as f64 * 120.0), (80.0, 80.0))
}

fn filled(kind: Kind, i: usize, c: u32) -> Node {
    Node { fills: vec![Paint::solid(Color::hex(c))], ..Node::new(kind, "n", cell(i)) }
}

fn effect(kind: EffectKind, blur: f64, x: f64, spread: f64) -> Effect {
    Effect { x, y: x, blur, spread, color: Color::BLACK, ..Effect::new(kind) }
}

#[test]
fn paints_and_effects() {
    let mut d = Doc::default();
    let p = d.pages[0];
    let ell = Kind::Ellipse { start: 0.0, sweep: 360.0, inner: 0.0 };
    let grad = |ty| Paint {
        kind: PaintKind::Gradient(Gradient {
            ty,
            from: if ty == GradientType::Linear { Point::new(0.0, 0.5) } else { Point::new(0.5, 0.5) },
            to: Point::new(1.0, 0.5),
            stops: vec![Stop { at: 0.0, color: Color::hex(0xff0000) }, Stop { at: 1.0, color: Color::hex(0x0000ff) }],
        }),
        ..Paint::solid(Color::BLACK)
    };
    let mut add = |n: Node| d.insert(n, p, None);
    // 0-2: gradients
    for (i, ty) in [GradientType::Linear, GradientType::Radial, GradientType::Angular].into_iter().enumerate() {
        add(Node { fills: vec![grad(ty)], ..Node::new(Kind::Rect, "g", cell(i)) });
    }
    // 3, 4: shadows of a box and of a star
    add(Node { effects: vec![effect(EffectKind::DropShadow, 10.0, 10.0, 0.0)], radii: [10.0; 4], ..filled(Kind::Rect, 3, 0xffffff) });
    add(Node { effects: vec![effect(EffectKind::DropShadow, 10.0, 10.0, 0.0)], ..filled(Kind::Star { points: 5, inner: 0.4 }, 4, 0xffcc00) });
    // 5: inner shadow
    add(Node { effects: vec![effect(EffectKind::InnerShadow, 10.0, 0.0, 0.0)], ..filled(ell.clone(), 5, 0xffffff) });
    // 6: layer blur
    add(Node { effects: vec![effect(EffectKind::LayerBlur, 20.0, 0.0, 0.0)], ..filled(Kind::Rect, 6, 0xff0000) });
    // 7: background blur over a hard edge
    add(filled(Kind::Rect, 7, 0x000000));
    let mut glass = Node { effects: vec![effect(EffectKind::BackgroundBlur, 20.0, 0.0, 0.0)], ..filled(Kind::Rect, 7, 0xffffff) };
    glass.fills[0].opacity = 0.01;
    glass.x += 40.0;
    add(glass);
    // 8-10: strokes inside, centered, outside
    for (i, align) in [StrokeAlign::Inside, StrokeAlign::Center, StrokeAlign::Outside].into_iter().enumerate() {
        let stroke = Stroke { weight: 10.0, align, ..Default::default() };
        add(Node { strokes: vec![Paint::solid(Color::hex(0x00aa00))], stroke, ..filled(Kind::Rect, 8 + i, 0xffffff) });
    }
    // 11: multiply
    add(filled(Kind::Rect, 11, 0xffff00));
    add(Node { blend: Blend::Multiply, ..filled(ell.clone(), 11, 0x00ffff) });
    // 12: a circle masks a square
    let g = add(Node::new(Kind::Group, "masked", cell(12)));
    // 13: text
    let mut t = TextData::new("Ag Жё", TextStyle { size: 30.0, ..Default::default() });
    t.restyle(0..2, &mut |s| (s.color, s.underline) = (Some(Color::hex(0xff0000)), true));
    add(Node { fills: vec![Paint::solid(Color::BLACK)], ..Node::new(Kind::Text(t), "t", cell(13)) });
    // 14: a frame that clips a turned child
    let f = add(Node { clip: true, ..filled(Kind::Frame, 14, 0xffffff) });
    // 15: hole by subtraction
    let b = add(Node { fills: vec![Paint::solid(Color::hex(0x8800ff))], ..Node::new(Kind::Boolean(BoolOp::Subtract), "b", cell(15)) });
    // 16: an arrow
    let line = vec![SubPath { pts: vec![Anchor::corner(Point::ZERO), Anchor::corner(Point::new(80.0, 0.0))], closed: false }];
    let stroke = Stroke { weight: 4.0, align: StrokeAlign::Center, end: Tip::Triangle, start: Tip::Arrow, ..Default::default() };
    let mut a = Node { strokes: vec![Paint::solid(Color::BLACK)], stroke, ..Node::new(Kind::Vector { paths: line, even_odd: false }, "a", cell(16)) };
    a.h = 0.0;
    a.y += 40.0;
    add(a);
    // 17: a tiled picture
    let img = image::RgbaImage::from_fn(20, 20, |x, _| image::Rgba(if x < 10 { [255, 0, 0, 255] } else { [0, 0, 255, 255] }));
    let key = d.add_image(sigma::io::encode(&img, Format::Png).unwrap());
    let mut pic = Paint::image(key);
    pic.kind = if let PaintKind::Image { image, .. } = pic.kind { PaintKind::Image { image, mode: ImageMode::Tile, scale: 1.0 } } else { unreachable!() };
    d.insert(Node { fills: vec![pic], ..Node::new(Kind::Rect, "i", cell(17)) }, p, None);

    let at0 = |n: Node| Node { x: 0.0, y: 0.0, ..n };
    d.insert(Node { mask: true, ..at0(filled(ell.clone(), 0, 0)) }, g, None);
    d.insert(at0(filled(Kind::Rect, 0, 0xff00ff)), g, None);
    d.insert(Node { rotation: 45.0, x: 40.0, y: 0.0, ..filled(Kind::Rect, 0, 0xff8800) }, f, None);
    d.insert(at0(filled(Kind::Rect, 0, 0)), b, None);
    d.insert(Node { x: 20.0, y: 20.0, w: 40.0, h: 40.0, ..filled(ell, 0, 0) }, b, None);
    sigma::layout::settle(&mut d, p);

    let mut gpu = Gpu::standalone().unwrap();
    let area = Rect::new(0.0, 0.0, 720.0, 380.0);
    let ids = d.children(p).to_vec();
    let img = gpu.picture(&d, &ids, area, 2.0, Some(Color::WHITE)).unwrap();
    if let Some(dir) = std::env::var_os("SIGMA_SHOTS") {
        img.save(std::path::Path::new(&dir).join("render.png")).unwrap();
    }
    let px = |i: usize, dx: f64, dy: f64| {
        let p = cell(i).origin() + Vec2::new(dx, dy);
        img.get_pixel((p.x * 2.0) as u32, (p.y * 2.0) as u32).0
    };
    let near = |i: usize, dx: f64, dy: f64, want: [i32; 3], off: i32| {
        let c = px(i, dx, dy);
        assert!((0..3).all(|k| (c[k] as i32 - want[k]).abs() <= off), "cell {i} at {dx},{dy}: {c:?}, wanted {want:?}");
    };
    near(0, 2.0, 40.0, [250, 0, 5], 10);
    near(0, 78.0, 40.0, [5, 0, 250], 10);
    near(1, 40.0, 40.0, [255, 0, 0], 10);
    near(3, 40.0, 40.0, [255, 255, 255], 0);
    near(3, 84.0, 50.0, [0, 0, 0], 60);
    near(4, 50.0, 55.0, [255, 204, 0], 2);
    near(5, 40.0, 40.0, [255, 255, 255], 12);
    assert!(px(5, 40.0, 1.5)[0] < 170, "inner shadow is missing");
    near(6, 40.0, 40.0, [255, 0, 0], 3);
    near(6, 0.5, 40.0, [255, 128, 128], 30);
    near(7, 79.0, 40.0, [128, 128, 128], 40);
    near(8, 5.0, 40.0, [0, 170, 0], 2);
    near(8, 12.0, 40.0, [255, 255, 255], 2);
    near(9, -3.0, 40.0, [0, 170, 0], 2);
    near(10, -8.0, 40.0, [0, 170, 0], 2);
    near(10, 2.0, 40.0, [255, 255, 255], 2);
    near(11, 40.0, 40.0, [0, 255, 0], 2);
    near(12, 40.0, 40.0, [255, 0, 255], 2);
    near(12, 3.0, 3.0, [255, 255, 255], 2);
    near(14, 70.0, 40.0, [255, 136, 0], 2);
    near(14, 90.0, 40.0, [255, 255, 255], 0);
    near(15, 40.0, 40.0, [255, 255, 255], 0);
    near(15, 5.0, 5.0, [136, 0, 255], 2);
    near(16, 40.0, 40.0, [0, 0, 0], 2);
    near(17, 65.0, 5.0, [255, 0, 0], 2);
    near(17, 75.0, 5.0, [0, 0, 255], 2);
    let red = (0..60).flat_map(|x| (0..40).map(move |y| (x, y))).filter(|(x, y)| px(13, *x as f64, *y as f64)[1] < 80 && px(13, *x as f64, *y as f64)[0] > 200).count();
    assert!(red > 30, "the red letters are missing");
}
