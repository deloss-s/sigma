//! Objects from Figma: the clipboard, whole files, and what goes wrong with them.

mod pack;

use std::io::Write;

use pack::{V::*, *};
use sigma::{figma, layout, model::*};

fn png(w: u32, h: u32) -> Vec<u8> {
    sigma::io::encode(&image::RgbaImage::from_fn(w, h, |x, _| image::Rgba([(x * 20) as u8, 0, 0, 255])), Format::Png).unwrap()
}

/// A board like the ones people make: a photo, a dark layer over it, a headline and a component with a copy.
fn board() -> Vec<u8> {
    let style = |family: &'static str| ("fontName", M(vec![("family", S(family)), ("style", S("SemiBold Italic")), ("postscript", S(""))]));
    let headline = vec![
        style("No Such Font"),
        ("fontSize", F(50.0)),
        ("fillPaints", solid(1.0, 0.5, 0.75)),
        ("textData", M(vec![("characters", S("Hi"))])),
        ("derivedTextData", M(vec![("glyphs", L(vec![M(vec![("commandsBlob", I(0)), ("position", M(vec![("x", F(10.0)), ("y", F(50.0))])), ("fontSize", F(50.0)), ("firstCharacter", I(0))])]))])),
    ];
    let plain = vec![
        style("Helvetica"),
        ("fontSize", F(20.0)),
        ("lineHeight", M(vec![("value", F(1.5)), ("units", E("RAW"))])),
        ("textData", M(vec![("characters", S("Привет, мир"))])),
        ("textAutoResize", E("WIDTH_AND_HEIGHT")),
        ("fillPaints", solid(0.0, 0.0, 0.0)),
    ];
    let hug = || ("stackPrimarySizing", E("RESIZE_TO_FIT"));
    let change = M(vec![("guidPath", M(vec![("guids", L(vec![guid(21)]))])), ("fillPaints", solid(0.0, 0.0, 1.0))]);
    // A square of one em, from the baseline up.
    let mut glyph = vec![];
    for (c, p) in [(1u8, [0.0f32, 0.0]), (2, [1.0, 0.0]), (2, [1.0, 1.0]), (2, [0.0, 1.0])] {
        glyph.push(c);
        p.iter().for_each(|v| glyph.extend(v.to_le_bytes()));
    }
    glyph.push(0);
    archive(
        vec![
            M(vec![("guid", guid(0)), ("type", E("DOCUMENT")), ("name", S("Document"))]),
            node(1, 0, "!", "CANVAS", "Main", [0.0; 4], vec![]),
            node(2, 0, "~", "CANVAS", "Internal", [0.0; 4], vec![("internalOnly", B(true))]),
            node(10, 1, "!", "FRAME", "Card", [500.0, 100.0, 400.0, 300.0], vec![("cornerRadius", F(12.0)), ("fillPaints", photo(&[0xab; 20]))]),
            // Out of order on purpose: the position decides.
            node(12, 10, "b", "TEXT", "Headline", [20.0, 30.0, 200.0, 60.0], headline),
            node(11, 10, "a", "RECTANGLE", "Shade", [0.0, 0.0, 400.0, 300.0], vec![("fillPaints", solid(0.0, 0.0, 0.0)), ("opacity", F(0.4))]),
            node(13, 10, "c", "TEXT", "Plain", [20.0, 200.0, 120.0, 30.0], plain),
            node(20, 2, "!", "SYMBOL", "Button", [0.0, 0.0, 60.0, 40.0], vec![("stackMode", E("HORIZONTAL")), hug(), ("stackHorizontalPadding", F(10.0)), ("stackPaddingRight", F(10.0))]),
            node(21, 20, "!", "ROUNDED_RECTANGLE", "Dot", [10.0, 0.0, 40.0, 40.0], vec![("fillPaints", solid(1.0, 0.0, 0.0))]),
            node(30, 1, "~", "INSTANCE", "Buy", [0.0, 0.0, 60.0, 40.0], vec![("symbolData", M(vec![("symbolID", guid(20)), ("symbolOverrides", L(vec![change]))]))]),
        ],
        vec![glyph],
    )
}

fn find(d: &Doc, name: &str) -> Node {
    d.nodes.values().find(|n| n.name == name).unwrap_or_else(|| panic!("no {name}")).as_ref().clone()
}

#[test]
fn a_copy_from_figma_is_pasted_whole() {
    let mut d = Doc::default();
    let page = d.pages[0];
    let bytes = figma::in_html(&html(&board())).unwrap();
    assert!(figma::in_html("<b>text</b>").is_none());
    let (ids, notes) = figma::paste(&mut d, &bytes, page, &Default::default()).unwrap();
    assert_eq!(ids.len(), 2);
    assert_eq!((notes.fonts, notes.pictures), (vec!["No Such Font".to_owned()], 1));
    let card = find(&d, "Card");
    assert_eq!((card.x, card.y, card.w, card.radii[0]), (500.0, 100.0, 400.0, 12.0));
    let names: Vec<_> = card.children.iter().map(|c| d.node(*c).name.clone()).collect();
    assert_eq!(names, ["Shade", "Headline", "Plain"]);
    assert_eq!(find(&d, "Shade").opacity, 0.4);
    // Without the font the headline is a shape in a box of the size of the text.
    let head = find(&d, "Headline");
    let shape = d.node(head.children[0]);
    assert_eq!((head.w, head.h), (200.0, 60.0));
    assert_eq!((shape.x, shape.y, shape.w, shape.h), (10.0, 0.0, 50.0, 50.0));
    assert_eq!(shape.fills[0].color().to_hex(), "FF80BF");
    let plain = find(&d, "Plain");
    let run = &plain.text().unwrap().runs[0].style;
    assert_eq!((run.size, run.weight, run.italic, run.line_height), (20.0, 600, true, LineHeight::Percent(150.0)));
    // The copy of the component has its own color and keeps the layout.
    let buy = find(&d, "Buy");
    assert_eq!(buy.sizing.0, Sizing::Hug);
    assert_eq!(d.node(buy.children[0]).fills[0].color().to_hex(), "0000FF");
    let before = d.clone();
    layout::settle(&mut d, page);
    assert_eq!(find(&d, "Buy").w, before.node(buy.id).w);
}

#[test]
fn a_file_brings_its_pictures_and_fills_in_missing_ones() {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    let key = "ab".repeat(20);
    for (name, b) in [("canvas.fig".to_owned(), board()), (format!("images/{key}"), png(8, 4))] {
        z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(&b).unwrap();
    }
    let file = z.finish().unwrap().into_inner();
    assert!(figma::is_fig(&file) && !figma::is_fig(b"PK junk"));
    let (d, pictures, notes) = figma::open(&file).unwrap();
    assert_eq!(notes.pictures, 0);
    let pages: Vec<_> = d.pages.iter().map(|p| d.node(*p).name.clone()).collect();
    assert_eq!(pages, ["Main"]);
    assert!(d.images.contains_key(&key));
    // It survives our own file format.
    let back = sigma::io::from_bytes(&sigma::io::to_bytes(&d, None).unwrap()).unwrap();
    assert_eq!((back.nodes.len(), back.images.len()), (d.nodes.len(), 1));

    let mut other = Doc::default();
    let page = other.pages[0];
    figma::paste(&mut other, &board(), page, &Default::default()).unwrap();
    assert!(other.images.is_empty());
    assert_eq!(figma::fill_in(&mut other, &pictures), 1);
    assert!(other.images.contains_key(&key));
}

#[test]
fn damaged_data_is_refused_and_does_not_crash() {
    let good = board();
    let mut d = Doc::default();
    let page = d.pages[0];
    for n in [0, 5, 12, 14, 40, good.len() / 2, good.len() - 3] {
        assert!(figma::paste(&mut d, &good[..n], page, &Default::default()).is_err(), "{n}");
    }
    for i in (12..good.len()).step_by(7) {
        let mut b = good.clone();
        b[i] ^= 0x55;
        let _ = figma::paste(&mut Doc::default(), &b, page, &Default::default());
    }
}

#[test]
fn a_part_of_a_picture_is_cut_out() {
    let b = figma::crop(&png(8, 4), kurbo::Rect::new(0.25, 0.0, 0.75, 0.5)).unwrap();
    let img = image::load_from_memory(&b).unwrap().to_rgba8();
    assert_eq!((img.dimensions(), img.get_pixel(0, 0).0[0]), ((4, 2), 40));
}

#[test]
fn a_photo_in_an_svg_of_figma_is_kept() {
    use base64::Engine;
    let b = base64::engine::general_purpose::STANDARD.encode(png(8, 4));
    let svg = format!(
        r##"<svg width="80" height="40" xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"><rect width="80" height="40" fill="url(#p)"/><rect width="80" height="40" fill="black" fill-opacity="0.4"/>
        <defs><pattern id="p" patternContentUnits="objectBoundingBox" width="1" height="1"><use xlink:href="#i" transform="scale(0.125 0.25)"/></pattern><image id="i" width="8" height="4" xlink:href="data:image/png;base64,{b}"/></defs></svg>"##
    );
    let mut d = Doc::default();
    let page = d.pages[0];
    sigma::svg::import(&mut d, svg.as_bytes(), "x", page).unwrap();
    let found = d.nodes.values().find_map(|n| n.fills.iter().find(|f| matches!(f.kind, PaintKind::Image { mode: ImageMode::Stretch, .. })));
    assert!(found.is_some() && d.images.len() == 1);
}
