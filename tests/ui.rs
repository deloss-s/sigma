//! Drives the whole window with a mouse and a keyboard, without a screen.
//! `SIGMA_SHOTS=<folder>` keeps pictures of every step.

use egui::{Event, Key, Modifiers, PointerButton, Pos2, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use sigma::model::*;
use sigma::ui::app::{App, Tab};

mod pack;

type H = Harness<'static, App>;

const CMD: Modifiers = Modifiers { alt: false, ctrl: false, shift: false, mac_cmd: true, command: true };

/// Tests that close files take turns: two new files at the same moment would get the same name.
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

fn start(name: &str) -> H {
    // Every test runs in a process of its own thread, but the settings are one folder for all.
    static DIR: std::sync::Once = std::sync::Once::new();
    DIR.call_once(|| {
        let dir = std::env::temp_dir().join(format!("sigma-test-{}", std::process::id()));
        // SAFETY: called once, before any test reads the environment.
        unsafe {
            std::env::set_var("SIGMA_FONTS", dir.join("collection"));
            std::env::set_var("SIGMA_DATA", dir);
        }
    });
    let _ = name;
    let mut setup = egui_kittest::wgpu::default_wgpu_setup();
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(s) = &mut setup {
        sigma::gpu_setup::with_limits(s);
    }
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .with_pixels_per_point(2.0)
        .with_step_dt(1.0 / 60.0)
        .with_theme(egui::Theme::Light)
        .wgpu_setup(setup)
        .build_eframe(|cc| App::new(cc));
    h.run_steps(2);
    h.key_press_modifiers(CMD, Key::N);
    h.run_steps(3);
    assert!(h.state().active.is_some());
    h
}

fn tab(h: &mut H) -> &mut Tab {
    h.state_mut().tab().expect("a file is open")
}
fn one(h: &mut H) -> Node {
    let t = tab(h);
    assert_eq!(t.ed.sel.len(), 1, "one object is selected");
    t.ed.doc.node(t.ed.sel[0]).as_ref().clone()
}
/// Page coordinates to the window.
fn at(h: &mut H, x: f64, y: f64) -> Pos2 {
    let t = tab(h);
    t.canvas.to_screen(t.canvas.view(&t.ed), kurbo::Point::new(x, y))
}
fn moved(h: &mut H, p: Pos2) {
    h.event(Event::PointerMoved(p));
    h.step();
}
fn button(h: &mut H, p: Pos2, pressed: bool, modifiers: Modifiers) {
    h.event(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers });
    h.step();
}
fn drag_px(h: &mut H, a: Pos2, b: Pos2, m: Modifiers) {
    h.event(Event::ModifiersChanged(m));
    h.event(Event::PointerMoved(a));
    h.step();
    button(h, a, true, m);
    for i in 1..=4 {
        moved(h, a + (b - a) * (i as f32 / 4.0));
    }
    button(h, b, false, m);
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(2);
}
fn drag(h: &mut H, a: (f64, f64), b: (f64, f64)) {
    let (a, b) = (at(h, a.0, a.1), at(h, b.0, b.1));
    drag_px(h, a, b, Modifiers::NONE);
}
fn click(h: &mut H, x: f64, y: f64) {
    let p = at(h, x, y);
    click_px(h, p);
}
fn click_px(h: &mut H, p: Pos2) {
    moved(h, p);
    button(h, p, true, Modifiers::NONE);
    button(h, p, false, Modifiers::NONE);
    h.run_steps(2);
    // So that the next click is not the second half of a double click.
    for _ in 0..25 {
        h.step();
    }
}
fn double(h: &mut H, x: f64, y: f64) {
    let p = at(h, x, y);
    moved(h, p);
    for _ in 0..2 {
        button(h, p, true, Modifiers::NONE);
        button(h, p, false, Modifiers::NONE);
    }
    h.run_steps(2);
}
fn key(h: &mut H, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(3);
}
fn write(h: &mut H, s: &str) {
    for c in s.chars() {
        h.event(Event::Text(c.to_string()));
        h.step();
    }
    h.run_steps(2);
}
/// A control of the panels by its name.
fn press(h: &mut H, label: &str) {
    let p = h.get_by_label(label).rect().center();
    click_px(h, p);
}
fn field(h: &mut H, label: &str, value: &str) {
    let p = h.get_by_role_and_label(egui::accesskit::Role::TextInput, label).rect().center();
    click_px(h, p);
    key(h, CMD, Key::A);
    write(h, value);
    key(h, Modifiers::NONE, Key::Enter);
}
fn shot(h: &mut H, name: &str) {
    if let Some(dir) = std::env::var_os("SIGMA_SHOTS") {
        h.run_steps(2);
        h.render().expect("a picture").save(std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
    }
}
fn rect(h: &mut H, a: (f64, f64), b: (f64, f64)) -> Id {
    key(h, Modifiers::NONE, Key::R);
    drag(h, a, b);
    one(h).id
}

#[test]
fn shapes_are_drawn_moved_and_undone() {
    let mut h = start("shapes");
    let id = rect(&mut h, (0.0, 0.0), (120.0, 80.0));
    let n = one(&mut h);
    assert_eq!((n.x, n.y, n.w, n.h), (0.0, 0.0, 120.0, 80.0));
    shot(&mut h, "1-rect");
    drag(&mut h, (60.0, 40.0), (160.0, 90.0));
    assert_eq!((one(&mut h).x, one(&mut h).y), (100.0, 50.0));
    // The corner on the bottom right.
    drag(&mut h, (220.0, 130.0), (260.0, 190.0));
    let n = one(&mut h);
    assert_eq!((n.x, n.y, n.w, n.h), (100.0, 50.0, 160.0, 140.0));
    key(&mut h, CMD, Key::Z);
    assert_eq!(one(&mut h).w, 120.0);
    key(&mut h, CMD, Key::Z);
    assert_eq!(one(&mut h).x, 0.0);
    key(&mut h, CMD, Key::Z);
    assert!(!tab(&mut h).ed.doc.has(id));
    key(&mut h, CMD | Modifiers::SHIFT, Key::Z);
    assert!(tab(&mut h).ed.doc.has(id));
    click(&mut h, 50.0, 40.0);
    key(&mut h, Modifiers::NONE, Key::ArrowRight);
    key(&mut h, Modifiers::SHIFT, Key::ArrowDown);
    assert_eq!((one(&mut h).x, one(&mut h).y), (1.0, 10.0));
    key(&mut h, Modifiers::NONE, Key::Num5);
    assert_eq!(one(&mut h).opacity, 0.5);
    key(&mut h, CMD, Key::D);
    assert_ne!(one(&mut h).id, id);
    key(&mut h, Modifiers::NONE, Key::Backspace);
    let t = tab(&mut h);
    assert_eq!(t.ed.doc.children(t.ed.page).len(), 1);
}

#[test]
fn panels_change_the_selection() {
    let mut h = start("panels");
    rect(&mut h, (0.0, 0.0), (120.0, 80.0));
    field(&mut h, "W", "100*2");
    field(&mut h, "X", "-30");
    field(&mut h, "Corner radius", "12");
    field(&mut h, "Hex color", "ff8800");
    press(&mut h, "Add stroke");
    press(&mut h, "Add effect");
    let n = one(&mut h);
    assert_eq!((n.w, n.x, n.radii), (200.0, -30.0, [12.0; 4]));
    assert_eq!(n.fills[0].color().to_hex(), "FF8800");
    assert_eq!((n.strokes.len(), n.effects.len()), (1, 1));
    shot(&mut h, "2-panel");
    press(&mut h, "Open color of Fill(0)");
    shot(&mut h, "3-picker");
    let r = h.get_by_label("Saturation and brightness").rect();
    drag_px(&mut h, r.center(), r.right_top() + vec2(-2.0, 2.0), Modifiers::NONE);
    let c = one(&mut h).fills[0].color();
    assert!(c.r > 0.95 && c.b < 0.05, "{c:?}");
    press(&mut h, "Linear gradient");
    assert!(matches!(one(&mut h).fills[0].kind, PaintKind::Gradient(_)));
    shot(&mut h, "4-gradient");
    // One step back in the history for one drag of the mouse.
    key(&mut h, Modifiers::NONE, Key::Escape);
    key(&mut h, CMD, Key::Z);
    key(&mut h, CMD, Key::Z);
    assert_eq!(one(&mut h).fills[0].color().to_hex(), "FF8800");
}

#[test]
fn texts_are_typed_and_styled() {
    let mut h = start("text");
    key(&mut h, Modifiers::NONE, Key::T);
    click(&mut h, 0.0, 0.0);
    write(&mut h, "Hello Мир vrt");
    let n = one(&mut h);
    assert_eq!(n.text().unwrap().text, "Hello Мир vrt");
    assert!(n.w > 60.0 && n.h > 14.0, "{} {}", n.w, n.h);
    key(&mut h, Modifiers::ALT | Modifiers::SHIFT, Key::ArrowLeft);
    key(&mut h, CMD, Key::B);
    let n = one(&mut h);
    let runs = &n.text().unwrap().runs;
    assert_eq!((runs.len(), runs[0].style.weight, runs[1].style.weight, runs[1].len), (2, 400, 700, 3));
    shot(&mut h, "5-text");
    key(&mut h, Modifiers::NONE, Key::Escape);
    field(&mut h, "Font size", "40");
    let n = one(&mut h);
    assert!(n.text().unwrap().runs.iter().all(|r| r.style.size == 40.0));
    assert!(n.h > 40.0);
    // An empty text goes away.
    key(&mut h, Modifiers::NONE, Key::T);
    click(&mut h, 0.0, 200.0);
    key(&mut h, Modifiers::NONE, Key::Escape);
    let t = tab(&mut h);
    assert_eq!(t.ed.doc.children(t.ed.page).len(), 1);
}

#[test]
fn frames_hold_and_lay_out_children() {
    let mut h = start("frames");
    key(&mut h, Modifiers::NONE, Key::F);
    drag(&mut h, (0.0, 0.0), (400.0, 300.0));
    let frame = one(&mut h).id;
    let a = rect(&mut h, (20.0, 20.0), (80.0, 80.0));
    let b = rect(&mut h, (120.0, 20.0), (180.0, 60.0));
    assert_eq!(tab(&mut h).ed.doc.parent(a), frame);
    drag(&mut h, (150.0, 40.0), (-100.0, 40.0));
    assert_ne!(tab(&mut h).ed.doc.parent(b), frame);
    drag(&mut h, (-100.0, 40.0), (150.0, 40.0));
    assert_eq!(tab(&mut h).ed.doc.parent(b), frame);
    shot(&mut h, "6-frame");
    tab(&mut h).ed.sel = vec![frame];
    key(&mut h, Modifiers::SHIFT, Key::A);
    let t = tab(&mut h);
    assert!(t.ed.doc.node(frame).layout.is_some());
    field(&mut h, "Gap", "50");
    let d = &tab(&mut h).ed.doc;
    assert_eq!(d.node(b).x - (d.node(a).x + d.node(a).w), 50.0);
    shot(&mut h, "7-auto-layout");
    key(&mut h, CMD | Modifiers::ALT, Key::K);
    assert_eq!(tab(&mut h).ed.doc.node(frame).role, Role::Component);
    press(&mut h, "Assets");
    h.run_steps(6);
    shot(&mut h, "8-assets");
    let name = tab(&mut h).ed.doc.node(frame).name.clone();
    press(&mut h, &format!("Component {name}"));
    let copy = one(&mut h);
    assert_eq!(copy.role, Role::Instance(frame));
    tab(&mut h).ed.doc.node_mut(a).fills = vec![Paint::solid(Color::hex(0x00ff00))];
    h.run_steps(3);
    let d = &tab(&mut h).ed.doc;
    assert_eq!(d.node(d.children(copy.id)[0]).fills[0].color(), Color::hex(0x00ff00));
}

#[test]
fn layers_are_named_grouped_and_moved() {
    let mut h = start("layers");
    let a = rect(&mut h, (0.0, 0.0), (50.0, 50.0));
    let b = rect(&mut h, (100.0, 0.0), (150.0, 50.0));
    tab(&mut h).ed.doc.node_mut(a).name = "first".into();
    tab(&mut h).ed.doc.node_mut(b).name = "second".into();
    let page = tab(&mut h).ed.page;
    tab(&mut h).ed.doc.node_mut(page).name = "页面 한국어 ↩ ภาษา".into();
    h.run_steps(2);
    let (pa, pb) = (h.get_by_label("Layer first").rect(), h.get_by_label("Layer second").rect());
    assert!(pb.top() < pa.top());
    drag_px(&mut h, pa.center(), pb.center_top() + vec2(0.0, 2.0), Modifiers::NONE);
    let t = tab(&mut h);
    assert_eq!(t.ed.doc.children(t.ed.page), [b, a]);
    let p = h.get_by_label("Layer first").rect().center();
    moved(&mut h, p);
    for _ in 0..2 {
        button(&mut h, p, true, Modifiers::NONE);
        button(&mut h, p, false, Modifiers::NONE);
    }
    h.run_steps(2);
    key(&mut h, CMD, Key::A);
    write(&mut h, "renamed");
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(tab(&mut h).ed.doc.node(a).name, "renamed");
    key(&mut h, CMD, Key::A);
    assert_eq!(tab(&mut h).ed.sel.len(), 2);
    key(&mut h, CMD, Key::G);
    let g = one(&mut h);
    assert_eq!((g.w, g.children.len()), (150.0, 2));
    double(&mut h, 25.0, 25.0);
    assert_eq!(one(&mut h).id, a);
    shot(&mut h, "9-group");
    press(&mut h, "Add page");
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(tab(&mut h).ed.doc.pages.len(), 2);
    let t = tab(&mut h);
    assert!(t.ed.doc.children(t.ed.page).is_empty());
}

#[test]
fn the_pen_draws_and_edits_paths() {
    let mut h = start("pen");
    key(&mut h, Modifiers::NONE, Key::P);
    click(&mut h, 0.0, 0.0);
    click(&mut h, 100.0, 0.0);
    drag(&mut h, (100.0, 100.0), (60.0, 140.0));
    click(&mut h, 0.0, 0.0);
    shot(&mut h, "10-pen");
    key(&mut h, Modifiers::NONE, Key::Escape);
    let n = one(&mut h);
    let Kind::Vector { paths, .. } = &n.kind else { panic!("{:?}", n.kind) };
    assert_eq!((paths.len(), paths[0].pts.len(), paths[0].closed), (1, 3, true));
    let (x, w) = (n.x, n.w);
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert!(tab(&mut h).canvas.vec.is_some());
    drag(&mut h, (100.0, 0.0), (200.0, 0.0));
    key(&mut h, Modifiers::NONE, Key::Enter);
    let n = one(&mut h);
    assert!(n.x == x && n.w > w + 50.0, "{} {}", n.x, n.w);
}

#[test]
fn copies_booleans_and_files() {
    let _turn = alone();
    let mut h = start("files");
    rect(&mut h, (0.0, 0.0), (100.0, 100.0));
    key(&mut h, Modifiers::NONE, Key::O);
    drag(&mut h, (50.0, 50.0), (150.0, 150.0));
    key(&mut h, CMD, Key::A);
    key(&mut h, Modifiers::ALT | Modifiers::SHIFT, Key::S);
    let b = one(&mut h);
    assert_eq!(b.kind, Kind::Boolean(BoolOp::Subtract));
    shot(&mut h, "11-boolean");
    h.event(Event::Copy);
    h.run_steps(2);
    let text = h.state().shared.clip.as_ref().unwrap().text.clone();
    h.event(Event::Paste(text));
    h.run_steps(2);
    assert_ne!(one(&mut h).id, b.id);
    h.event(Event::Paste("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"40\" height=\"40\"><circle cx=\"20\" cy=\"20\" r=\"20\" fill=\"red\"/></svg>".into()));
    h.run_steps(2);
    assert_eq!(one(&mut h).w, 40.0);
    // The file is written by itself.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while tab(&mut h).ed.dirty() || tab(&mut h).ed.path.is_none() {
        assert!(std::time::Instant::now() < until, "not saved");
        std::thread::sleep(std::time::Duration::from_millis(50));
        h.step();
    }
    let path = tab(&mut h).ed.path.clone().unwrap();
    let nodes = tab(&mut h).ed.doc.nodes.len();
    assert_eq!(sigma::io::open(&path).unwrap().nodes.len(), nodes);
    key(&mut h, CMD, Key::W);
    assert!(h.state().tabs.is_empty());
    h.run_steps(8);
    shot(&mut h, "12-home");
    let name = path.file_stem().unwrap().to_string_lossy().into_owned();
    press(&mut h, &format!("File {name}"));
    assert_eq!(tab(&mut h).ed.doc.nodes.len(), nodes);
}

#[test]
fn menus_search_and_themes() {
    let mut h = start("menus");
    let id = rect(&mut h, (0.0, 0.0), (120.0, 80.0));
    let p = at(&mut h, 60.0, 40.0);
    moved(&mut h, p);
    for pressed in [true, false] {
        h.event(Event::PointerButton { pos: p, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE });
        h.step();
    }
    h.run_steps(3);
    shot(&mut h, "20-context");
    press(&mut h, "Frame selection");
    let f = one(&mut h);
    assert!(f.is_frame() && f.children == [id]);
    key(&mut h, CMD, Key::K);
    write(&mut h, "zoom to sel");
    shot(&mut h, "21-actions");
    key(&mut h, Modifiers::NONE, Key::Enter);
    let t = tab(&mut h);
    assert!(t.canvas.view(&t.ed).zoom > 1.0);
    press(&mut h, "Main menu");
    h.run_steps(3);
    press(&mut h, "Object");
    h.run_steps(3);
    shot(&mut h, "22-menu");
    key(&mut h, Modifiers::NONE, Key::Escape);
    key(&mut h, Modifiers::NONE, Key::Escape);
    let ctx = h.ctx.clone();
    h.state_mut().run(sigma::ui::commands::Cmd::Theme, &ctx);
    h.state_mut().run(sigma::ui::commands::Cmd::Rulers, &ctx);
    h.run_steps(3);
    shot(&mut h, "23-dark");
    h.state_mut().run(sigma::ui::commands::Cmd::Theme, &ctx);
    h.state_mut().run(sigma::ui::commands::Cmd::Rulers, &ctx);
    h.state_mut().run(sigma::ui::commands::Cmd::Shortcuts, &ctx);
    h.run_steps(3);
    shot(&mut h, "24-shortcuts");
}

#[test]
fn colors_come_from_the_canvas_and_objects_turn() {
    let mut h = start("pick");
    rect(&mut h, (0.0, 0.0), (100.0, 100.0));
    field(&mut h, "Hex color", "3366cc");
    rect(&mut h, (150.0, 0.0), (250.0, 100.0));
    press(&mut h, "Open color of Fill(0)");
    press(&mut h, "Pick a color from the canvas");
    click(&mut h, 50.0, 50.0);
    assert_eq!(one(&mut h).fills[0].color().to_hex(), "3366CC");
    key(&mut h, Modifiers::NONE, Key::Escape);
    field(&mut h, "Rotation", "45");
    let n = one(&mut h);
    assert_eq!((n.rotation, n.x), (45.0, 150.0));
    let b = tab(&mut h).ed.bounds().unwrap();
    assert!((b.width() - 141.42).abs() < 0.1);
    // Outside of a corner the pointer turns the object.
    field(&mut h, "Rotation", "0");
    drag(&mut h, (260.0, 110.0), (260.0, -10.0));
    let r = one(&mut h).rotation;
    assert!((r + 90.0).abs() < 3.0, "{r}");
    shot(&mut h, "25-turned");
}

#[test]
fn pictures_are_pasted_and_shapes_keep_their_kind() {
    let mut h = start("picture");
    h.event(Event::PasteImage(std::sync::Arc::new(egui::ColorImage::filled([60, 40], egui::Color32::RED))));
    h.run_steps(2);
    let n = one(&mut h);
    assert!(matches!(n.fills[0].kind, PaintKind::Image { .. }));
    assert_eq!((n.w, n.h), (60.0, 40.0));
    // Looking at the points of a shape leaves it a shape.
    let id = rect(&mut h, (100.0, 100.0), (200.0, 200.0));
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert!(tab(&mut h).canvas.vec.is_some());
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(tab(&mut h).ed.doc.node(id).kind, Kind::Rect);
    // Alt makes a copy of what is dragged.
    let (a, b) = (at(&mut h, 150.0, 150.0), at(&mut h, 150.0, 0.0));
    drag_px(&mut h, a, b, Modifiers::ALT);
    assert_ne!(one(&mut h).id, id);
    assert_eq!(tab(&mut h).ed.doc.node(id).y, 100.0);
    // A frame around everything that the mouse touches.
    drag(&mut h, (-150.0, -150.0), (220.0, 220.0));
    assert_eq!(tab(&mut h).ed.sel.len(), 3);
    shot(&mut h, "26-many");
}

#[test]
fn big_files_stay_fast() {
    let mut h = start("big");
    let t = tab(&mut h);
    let page = t.ed.page;
    for i in 0..100 {
        let at = kurbo::Point::new((i % 10) as f64 * 420.0, (i / 10) as f64 * 320.0);
        let mut f = Node::new(Kind::Frame, &format!("Card {i}"), kurbo::Rect::from_origin_size(at, (400.0, 300.0)));
        f.fills = vec![Paint::solid(Color::WHITE)];
        let f = t.ed.doc.insert(f, page, None);
        for j in 0..50 {
            let at = kurbo::Point::new((j % 10) as f64 * 38.0 + 10.0, (j / 10) as f64 * 55.0 + 10.0);
            let r = kurbo::Rect::from_origin_size(at, (32.0, 40.0));
            let mut n = if j % 2 == 0 { Node::new(Kind::Rect, "r", r) } else { Node::new(Kind::Text(TextData::new("Text", TextStyle::default())), "t", r) };
            n.fills = vec![Paint::solid(Color::hex(0x336699 + j * 1000))];
            n.radii = [6.0; 4];
            t.ed.doc.insert(n, f, None);
        }
    }
    h.run_steps(5);
    key(&mut h, Modifiers::SHIFT, Key::Num1);
    shot(&mut h, "27-big");
    let (a, b) = (at(&mut h, 20.0, -15.0), at(&mut h, 900.0, 900.0));
    moved(&mut h, a);
    button(&mut h, a, true, Modifiers::NONE);
    let n = 60;
    let t0 = std::time::Instant::now();
    for i in 0..n {
        moved(&mut h, a + (b - a) * (i as f32 / n as f32));
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0 / n as f64;
    button(&mut h, b, false, Modifiers::NONE);
    println!("a frame of a drag among 5000 objects takes {ms:.1} ms");
    assert!(ms < 60.0, "{ms} ms");
}

#[test]
fn a_paste_from_figma_lands_in_view_and_is_one_step() {
    use pack::*;
    let mut h = start("figma");
    let nodes = vec![
        node(1, 0, "!", "CANVAS", "Page", [0.0; 4], vec![]),
        node(2, 1, "a", "FRAME", "One", [9000.0, 9000.0, 200.0, 100.0], vec![("fillPaints", solid(1.0, 0.0, 0.0))]),
        node(3, 1, "b", "ELLIPSE", "Two", [9300.0, 9000.0, 100.0, 100.0], vec![("fillPaints", photo(&[7; 20]))]),
    ];
    let html = html(&archive(nodes, vec![]));
    assert!(!h.state_mut().paste_figma("<p>plain</p>"));
    assert!(h.state_mut().paste_figma(&html));
    h.run_steps(3);
    let t = tab(&mut h);
    assert_eq!(t.ed.sel.len(), 2);
    let (a, b) = (t.ed.doc.bounds(t.ed.sel[0]), t.ed.doc.bounds(t.ed.sel[1]));
    assert_eq!((b.x0 - a.x0, b.y0 - a.y0), (300.0, 0.0));
    assert!(t.canvas.visible(t.canvas.view(&t.ed)).contains(a.center()));
    shot(&mut h, "13-figma");
    key(&mut h, CMD, Key::Z);
    assert_eq!(tab(&mut h).ed.doc.nodes.len(), 1);
}

#[test]
fn files_go_into_folders_and_the_theme_is_in_the_settings() {
    let _turn = alone();
    let mut h = start("folders");
    rect(&mut h, (0.0, 0.0), (100.0, 100.0));
    key(&mut h, CMD, Key::W);
    h.run_steps(8);
    let path = h.state().shared.settings.recent[0].clone();
    let name = path.file_stem().unwrap().to_string_lossy().into_owned();
    press(&mut h, "New folder");
    h.run_steps(2);
    shot(&mut h, "17-rename");
    write(&mut h, "Films");
    key(&mut h, Modifiers::NONE, Key::Enter);
    let folders = |h: &H| h.state().shared.settings.folders.iter().map(|f| f.name.clone()).collect::<Vec<_>>();
    assert_eq!(folders(&h), ["Films"]);
    press(&mut h, "All files");
    h.run_steps(3);
    let from = h.get_by_label(&format!("File {name}")).rect().center();
    let to = h.get_by_label("Folder Films").rect().center();
    drag_px(&mut h, from, to, Modifiers::NONE);
    assert_eq!(h.state().shared.settings.folder_of(&path), Some("Films"));
    h.run_steps(8);
    shot(&mut h, "14-folders");
    press(&mut h, "Folder Films");
    h.run_steps(3);
    // A new file made here belongs here.
    press(&mut h, "New design file");
    h.run_steps(3);
    rect(&mut h, (0.0, 0.0), (50.0, 50.0));
    key(&mut h, CMD, Key::W);
    assert_eq!(h.state().shared.settings.folders[0].files.len(), 2);
    h.run_steps(8);
    press(&mut h, "Settings");
    h.run_steps(2);
    shot(&mut h, "15-settings");
    press(&mut h, "Theme Dark");
    assert_eq!(h.state().shared.settings.dark, Some(true));
    h.run_steps(3);
    shot(&mut h, "16-dark");
    h.get_by_label(concat!("Sigma ", env!("CARGO_PKG_VERSION")));
    press(&mut h, "Theme Auto");
    assert_eq!(h.state().shared.settings.dark, None);
    press(&mut h, "Folder Films");
    assert!(h.query_by_label("Theme Auto").is_none());
}

/// A paste from Figma with a headline in a font that nobody has.
fn headline(family: &'static str) -> String {
    use pack::{V::*, *};
    // A square of one em, from the baseline up.
    let mut glyph = vec![];
    for (c, p) in [(1u8, [0.0f32, 0.0]), (2, [1.0, 0.0]), (2, [1.0, 1.0]), (2, [0.0, 1.0])] {
        glyph.push(c);
        p.iter().for_each(|v| glyph.extend(v.to_le_bytes()));
    }
    glyph.push(0);
    let spot = M(vec![("commandsBlob", I(0)), ("position", M(vec![("x", F(0.0)), ("y", F(50.0))])), ("fontSize", F(50.0)), ("firstCharacter", I(0))]);
    let text = vec![
        ("fontName", M(vec![("family", S(family)), ("style", S("Regular")), ("postscript", S(""))])),
        ("fontSize", F(50.0)),
        ("fillPaints", solid(1.0, 0.0, 0.5)),
        ("textData", M(vec![("characters", S("Shows"))])),
        ("derivedTextData", M(vec![("glyphs", L(vec![spot]))])),
    ];
    let nodes = vec![node(1, 0, "!", "CANVAS", "Page", [0.0; 4], vec![]), node(2, 1, "a", "TEXT", "Headline", [0.0, 0.0, 200.0, 60.0], text)];
    html(&archive(nodes, vec![glyph]))
}

/// Puts a family into the folder that stands for Google Fonts.
fn publish(name: &str, key: &str) {
    let dir = std::path::PathBuf::from(std::env::var_os("SIGMA_FONTS").unwrap()).join("ofl").join(key);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("METADATA.pb"), format!("name: \"{name}\"\nfonts {{\n  filename: \"A-Regular.ttf\"\n}}\n")).unwrap();
    std::fs::copy("/System/Library/Fonts/Supplemental/Georgia.ttf", dir.join("A-Regular.ttf")).unwrap();
}

fn wait_for_fonts(h: &mut H) {
    for _ in 0..200 {
        h.step();
        if !h.state().shared.fonts.busy() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    h.run_steps(3);
}

#[test]
fn missing_fonts_are_installed_and_shapes_turn_into_text() {
    let _turn = alone();
    let mut h = start("fonts");
    publish("Sigma Sample", "sigmasample");
    let texts = |h: &mut H| tab(h).ed.doc.nodes.values().filter(|n| n.text().is_some()).count();
    assert!(h.state_mut().paste_figma(&headline("Sigma Sample")));
    h.run_steps(3);
    assert_eq!(texts(&mut h), 0);
    let before = { let t = tab(&mut h); t.ed.doc.bounds(t.ed.sel[0]) };
    shot(&mut h, "30-missing");
    press(&mut h, "Install font");
    wait_for_fonts(&mut h);
    assert_eq!(texts(&mut h), 1);
    let n = one(&mut h);
    assert_eq!(n.text().unwrap().text, "Shows");
    assert!((n.x + n.w / 2.0 - before.center().x).abs() < 60.0, "{n:?} {before:?}");
    assert!(h.query_by_label("Install font").is_none());
    shot(&mut h, "31-installed");
    // Still one step.
    key(&mut h, CMD, Key::Z);
    assert_eq!(tab(&mut h).ed.doc.nodes.len(), 1);

    // Changed in the meantime: nothing is taken away.
    publish("Sigma Other", "sigmaother");
    assert!(h.state_mut().paste_figma(&headline("Sigma Other")));
    h.run_steps(3);
    let r = rect(&mut h, (-300.0, -200.0), (-200.0, -100.0));
    press(&mut h, "Install font");
    wait_for_fonts(&mut h);
    assert!(tab(&mut h).ed.doc.has(r));
    assert_eq!(texts(&mut h), 0);

    // Not in the collection.
    assert!(h.state_mut().paste_figma(&headline("Sigma Nowhere")));
    h.run_steps(3);
    press(&mut h, "Install font");
    wait_for_fonts(&mut h);
    assert!(h.state().shared.toast.as_ref().is_some_and(|t| t.2 && t.0.contains("Sigma Nowhere")));
    assert!(h.query_by_label("Install font").is_none());

    key(&mut h, CMD, Key::W);
    h.run_steps(5);
    press(&mut h, "Settings");
    h.run_steps(2);
    shot(&mut h, "32-fonts");
    h.get_by_label("Remove Sigma Sample");
}

#[test]
fn rows_of_the_file_menu_are_in_line() {
    let _turn = alone();
    let mut h = start("menu");
    rect(&mut h, (0.0, 0.0), (100.0, 100.0));
    key(&mut h, CMD, Key::W);
    h.run_steps(8);
    let name = h.state().shared.settings.recent[0].file_stem().unwrap().to_string_lossy().into_owned();
    let p = h.get_by_label(&format!("File {name}")).rect().center();
    h.event(Event::PointerMoved(p));
    for pressed in [true, false] {
        h.event(Event::PointerButton { pos: p, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE });
        h.step();
    }
    h.run_steps(3);
    let (a, b) = (h.get_by_label("Duplicate").rect(), h.get_by_label("Move to folder").rect());
    assert_eq!((a.x_range(), a.height(), a.bottom()), (b.x_range(), b.height(), b.top()));
    moved(&mut h, b.center());
    h.run_steps(6);
    // One is the button next to the files.
    assert_eq!(h.get_all_by_label("New folder").count(), 2);
    shot(&mut h, "33-menu");
}

#[test]
fn a_font_is_found_by_a_part_of_its_name_and_installed() {
    let mut h = start("choose");
    publish("Bungee Shade", "bungeeshade");
    assert!(!sigma::text::families().iter().any(|f| f == "Bungee Shade"), "this test needs a font that is not here");
    let samples = std::path::PathBuf::from(std::env::var_os("SIGMA_FONTS").unwrap()).join("samples");
    std::fs::create_dir_all(&samples).unwrap();
    std::fs::copy("/System/Library/Fonts/Supplemental/Georgia.ttf", samples.join("bungeeshade.ttf")).unwrap();
    key(&mut h, Modifiers::NONE, Key::T);
    let p = at(&mut h, 0.0, 0.0);
    click_px(&mut h, p);
    write(&mut h, "Shows");
    key(&mut h, Modifiers::NONE, Key::Escape);
    let family = |h: &mut H| one(h).text().unwrap().runs[0].style.family.clone();
    let open = |h: &mut H| {
        let p = h.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Font").rect().center();
        click_px(h, p);
        h.run_steps(3);
    };
    open(&mut h);
    shot(&mut h, "40-fonts");
    write(&mut h, "georg");
    press(&mut h, "Font Georgia");
    h.run_steps(3);
    assert_eq!(family(&mut h), "Georgia");
    open(&mut h);
    press(&mut h, "Kind Display");
    h.run_steps(2);
    // With a slip.
    write(&mut h, "bunge shaed");
    for _ in 0..30 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        h.step();
    }
    shot(&mut h, "41-search");
    press(&mut h, "Font Bungee Shade");
    wait_for_fonts(&mut h);
    assert_eq!(family(&mut h), "Bungee Shade");
    assert!(h.query_by_label("Kind Display").is_none(), "the list is closed");
    shot(&mut h, "42-chosen");
    key(&mut h, CMD, Key::Z);
    assert_eq!(family(&mut h), "Georgia");
}
