//! Turns nodes into a vello scene. The canvas, the thumbnails and the PNG export all go through here.

use std::collections::HashMap;
use std::sync::Arc;

use kurbo::{Affine, BezPath, Point, Rect, Shape, Vec2};
use vello::peniko::{self, Blob, Brush, Compose, Fill, ImageAlphaType, ImageBrush, ImageData, ImageFormat, Mix};
use vello::{AaConfig, AaSupport, RenderParams, Renderer, RendererOptions, Scene, wgpu};

use crate::geom;
use crate::model::*;

pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    vello: Renderer,
    cache: Cache,
}

/// Blurred pictures and decoded images: slow to make, and mostly the same from frame to frame.
#[derive(Default)]
struct Cache {
    /// Every image with its smaller copies, each half of the one before.
    images: HashMap<String, Option<Vec<ImageData>>>,
    blurs: HashMap<(Id, usize), Blurred>,
    tick: u64,
}

struct Blurred {
    nodes: Vec<Arc<Node>>,
    effect: Effect,
    scale: f64,
    image: ImageData,
    /// Where the picture goes, in the space of the node.
    place: Rect,
    used: u64,
}

const MAX_TEXTURE: f64 = 8192.0;

impl Gpu {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Result<Self, String> {
        let options = RendererOptions { antialiasing_support: AaSupport::area_only(), ..Default::default() };
        let vello = Renderer::new(&device, options).map_err(|e| e.to_string())?;
        Ok(Gpu { device, queue, vello, cache: Cache::default() })
    }

    /// For the command line and tests: a device of its own.
    pub fn standalone() -> Result<Self, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).map_err(|e| e.to_string())?;
        let desc = wgpu::DeviceDescriptor { required_limits: limits(&adapter), ..Default::default() };
        let (device, queue) = pollster::block_on(adapter.request_device(&desc)).map_err(|e| e.to_string())?;
        Gpu::new(device, queue)
    }

    pub fn texture(&self, w: u32, h: u32) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("canvas"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    }

    pub fn draw(&mut self, scene: &Scene, view: &wgpu::TextureView, w: u32, h: u32, base: Color) -> Result<(), String> {
        let params = RenderParams { base_color: color(base, 1.0), width: w, height: h, antialiasing_method: AaConfig::Area };
        self.vello.render_to_texture(&self.device, &self.queue, scene, view, &params).map_err(|e| e.to_string())
    }

    /// Renders and waits for the picture: rows of RGBA, premultiplied where it is see-through.
    pub fn pixels(&mut self, scene: &Scene, w: u32, h: u32, base: Color) -> Result<Vec<u8>, String> {
        let texture = self.texture(w, h);
        self.draw(scene, &texture.create_view(&Default::default()), w, h, base)?;
        self.read(&texture, 0, 0, w, h)
    }

    pub fn read(&self, texture: &wgpu::Texture, x: u32, y: u32, w: u32, h: u32) -> Result<Vec<u8>, String> {
        let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("read"),
            size: row as u64 * h as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        let mut from = texture.as_image_copy();
        from.origin = wgpu::Origin3d { x, y, z: 0 };
        enc.copy_texture_to_buffer(
            from,
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.queue.submit([enc.finish()]);
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| e.to_string())?;
        let data = slice.get_mapped_range().map_err(|e| e.to_string())?;
        Ok(data.chunks(row as usize).flat_map(|r| &r[..w as usize * 4]).copied().collect())
    }

    /// Everything on a page that `view`, a part of the page, shows. `to_screen` maps the page to pixels.
    pub fn page_scene(&mut self, doc: &Doc, page: Id, to_screen: Affine, view: Rect, hide: Option<Id>) -> Scene {
        self.cache.tick += 1;
        let tick = self.cache.tick;
        let ids = doc.children(page).to_vec();
        let scale = to_screen.determinant().abs().sqrt();
        let mut b = Builder { doc, gpu: self, scene: Scene::new(), layers: 0, to_screen, view, scale, hide };
        b.backdrop(crate::io::background(doc, page));
        b.children(&ids, Affine::IDENTITY);
        let scene = b.scene;
        self.cache.blurs.retain(|_, b| b.used + 120 > tick);
        scene
    }

    /// Only these nodes, with whatever is in them, at their place on the page.
    pub fn nodes_scene(&mut self, doc: &Doc, ids: &[Id], to_screen: Affine, view: Rect, base: Option<Color>) -> Scene {
        let scale = to_screen.determinant().abs().sqrt();
        let mut b = Builder { doc, gpu: self, scene: Scene::new(), layers: 0, to_screen, view, scale, hide: None };
        if let Some(c) = base {
            b.backdrop(c);
        }
        for id in ids {
            let parent = doc.world(doc.parent(*id));
            b.node(*id, parent);
        }
        b.scene
    }

    /// A picture of nodes with straight alpha. `area` is on the page.
    pub fn picture(&mut self, doc: &Doc, ids: &[Id], area: Rect, scale: f64, base: Option<Color>) -> Result<image::RgbaImage, String> {
        let scale = scale.min(MAX_TEXTURE / area.width().max(area.height()).max(1e-6));
        let (w, h) = (((area.width() * scale).round() as u32).max(1), ((area.height() * scale).round() as u32).max(1));
        let t = Affine::scale(scale) * Affine::translate(-area.origin().to_vec2());
        let scene = self.nodes_scene(doc, ids, t, area, base);
        let mut px = self.pixels(&scene, w, h, Color::BLACK.alpha(0.0))?;
        unpremultiply(&mut px);
        image::RgbaImage::from_raw(w, h, px).ok_or_else(|| "The picture has a wrong size".into())
    }
}

pub fn limits(adapter: &wgpu::Adapter) -> wgpu::Limits {
    let has = adapter.limits();
    let base = wgpu::Limits::default();
    wgpu::Limits {
        max_texture_dimension_2d: has.max_texture_dimension_2d.min(MAX_TEXTURE as u32 * 2),
        // Big scenes need buffers that are bigger than the default.
        max_buffer_size: has.max_buffer_size,
        max_storage_buffer_binding_size: has.max_storage_buffer_binding_size,
        ..base
    }
}

fn unpremultiply(px: &mut [u8]) {
    for p in px.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
}

pub fn color(c: Color, opacity: f32) -> peniko::Color {
    peniko::Color::new([c.r, c.g, c.b, c.a * opacity])
}

fn mix(b: Blend) -> Mix {
    match b {
        Blend::PassThrough | Blend::Normal => Mix::Normal,
        Blend::Darken => Mix::Darken,
        Blend::Multiply => Mix::Multiply,
        Blend::ColorBurn => Mix::ColorBurn,
        Blend::Lighten => Mix::Lighten,
        Blend::Screen => Mix::Screen,
        Blend::ColorDodge => Mix::ColorDodge,
        Blend::Overlay => Mix::Overlay,
        Blend::SoftLight => Mix::SoftLight,
        Blend::HardLight => Mix::HardLight,
        Blend::Difference => Mix::Difference,
        Blend::Exclusion => Mix::Exclusion,
        Blend::Hue => Mix::Hue,
        Blend::Saturation => Mix::Saturation,
        Blend::Color => Mix::Color,
        Blend::Luminosity => Mix::Luminosity,
    }
}

fn image_data(px: Vec<u8>, w: u32, h: u32, premultiplied: bool) -> ImageData {
    ImageData {
        data: Blob::new(Arc::new(px)),
        format: ImageFormat::Rgba8,
        alpha_type: if premultiplied { ImageAlphaType::AlphaPremultiplied } else { ImageAlphaType::Alpha },
        width: w,
        height: h,
    }
}

/// Decodes a file and turns it the way its camera held it.
pub fn decode(bytes: &[u8]) -> Option<image::DynamicImage> {
    use image::ImageDecoder;
    let mut d = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_decoder().ok()?;
    let turn = d.orientation().ok();
    let mut img = image::DynamicImage::from_decoder(d).ok()?;
    if let Some(t) = turn {
        img.apply_orientation(t);
    }
    Some(img)
}

impl Cache {
    fn image(&mut self, doc: &Doc, key: &str) -> Option<&Vec<ImageData>> {
        // One that is not here yet may still be found.
        if !doc.images.contains_key(key) {
            return None;
        }
        if !self.images.contains_key(key) {
            let made = doc.images.get(key).and_then(|b| decode(b)).map(|mut img| {
                if img.width().max(img.height()) > 4096 {
                    img = img.resize(4096, 4096, image::imageops::FilterType::Triangle);
                }
                let mut rgba = img.to_rgba8();
                let mut all = vec![];
                loop {
                    let (w, h) = rgba.dimensions();
                    let next = (w.max(h) > 32).then(|| image::imageops::thumbnail(&rgba, (w / 2).max(1), (h / 2).max(1)));
                    all.push(image_data(rgba.into_raw(), w, h, false));
                    match next {
                        Some(n) => rgba = n,
                        None => break all,
                    }
                }
            });
            self.images.insert(key.to_owned(), made);
        }
        self.images[key].as_ref()
    }
}

/// How to paint one fill in a box of this size: the brush and where it goes.
struct Look {
    brush: Brush,
    transform: Option<Affine>,
    /// A fitted picture does not cover the whole shape.
    clip: Option<Rect>,
}

struct Builder<'a> {
    doc: &'a Doc,
    gpu: &'a mut Gpu,
    scene: Scene,
    /// How many layers are open.
    layers: usize,
    to_screen: Affine,
    view: Rect,
    scale: f64,
    hide: Option<Id>,
}

impl Builder<'_> {
    /// The background is part of the scene, so that a background blur sees it too.
    fn backdrop(&mut self, c: Color) {
        let r = self.view.inflate(2.0 / self.scale, 2.0 / self.scale);
        self.scene.fill(Fill::NonZero, self.to_screen, color(c, 1.0), None, &r);
    }
    fn push(&mut self, blend: Blend, compose: Compose, alpha: f32) {
        let view = self.view.inflate(2.0 / self.scale, 2.0 / self.scale);
        let mode = peniko::BlendMode { mix: mix(blend), compose };
        self.scene.push_layer(Fill::NonZero, mode, alpha, self.to_screen, &view);
        self.layers += 1;
    }
    fn push_clip(&mut self, t: Affine, path: &BezPath, rule: Fill) {
        self.scene.push_clip_layer(rule, self.to_screen * t, path);
        self.layers += 1;
    }
    fn pop(&mut self) {
        self.scene.pop_layer();
        self.layers -= 1;
    }

    fn children(&mut self, ids: &[Id], parent: Affine) {
        // A mask holds for everything above it, up to the next mask.
        let mut mask = None;
        for id in ids {
            let Some(n) = self.doc.get(*id) else { continue };
            if n.mask && n.visible {
                self.end_mask(&mut mask, parent);
                self.push(Blend::Normal, Compose::SrcOver, 1.0);
                mask = Some(*id);
                continue;
            }
            self.node(*id, parent);
        }
        self.end_mask(&mut mask, parent);
    }
    fn end_mask(&mut self, mask: &mut Option<Id>, parent: Affine) {
        if let Some(id) = mask.take() {
            self.push(Blend::Normal, Compose::DestIn, 1.0);
            self.node(id, parent);
            self.pop();
            self.pop();
        }
    }

    fn node(&mut self, id: Id, parent: Affine) {
        let Some(n) = self.doc.get(id).cloned() else { return };
        if !n.visible || n.opacity <= 0.0 || self.hide == Some(id) {
            return;
        }
        let t = parent * n.transform();
        let over = n.overflow();
        let seen = t.transform_rect_bbox(n.local_rect().inflate(over, over)).overlaps(self.view.inflate(1.0, 1.0));
        // What is in an unclipped frame can lie anywhere.
        let holds_all = !n.is_container() || (n.is_frame() && n.clip) || matches!(n.kind, Kind::Boolean(_));
        if !seen && holds_all {
            return;
        }
        if let Some((i, e)) = n.effects.iter().enumerate().find(|(_, e)| e.visible && e.kind == EffectKind::LayerBlur && e.blur > 0.0) {
            let plain = !n.blend.is_plain();
            if plain {
                self.push(n.blend, Compose::SrcOver, 1.0);
            }
            self.blurred(&n, i, e, t, true);
            if plain {
                self.pop();
            }
            return;
        }
        let layer = n.opacity < 1.0 || !n.blend.is_plain();
        if layer {
            self.push(n.blend, Compose::SrcOver, n.opacity);
        }
        self.content(&n, t, seen);
        if layer {
            self.pop();
        }
    }

    fn content(&mut self, n: &Node, t: Affine, seen: bool) {
        let shape = geom::outline(self.doc, n);
        let rule = geom::fill_rule(n);
        let effects: Vec<(usize, Effect)> = n.effects.iter().copied().enumerate().filter(|(_, e)| e.visible).collect();
        if seen {
            for (i, e) in &effects {
                match e.kind {
                    EffectKind::BackgroundBlur => self.background(n, t, &shape, rule, e),
                    EffectKind::DropShadow => self.shadow(n, *i, e, t, &shape),
                    _ => {}
                }
            }
            self.fills(n, t, &shape, rule);
        }
        let inner: Vec<_> = effects.iter().filter(|(_, e)| e.kind == EffectKind::InnerShadow).collect();
        if n.is_frame() || matches!(n.kind, Kind::Group) {
            if n.clip && n.is_frame() {
                self.push_clip(t, &shape, rule);
            }
            self.children(&n.children, t);
            if n.clip && n.is_frame() {
                self.pop();
            }
        }
        if seen {
            for (i, e) in inner {
                self.inner_shadow(n, *i, e, t, &shape, rule);
            }
            self.strokes(n, t, &shape, rule);
        }
    }

    fn fills(&mut self, n: &Node, t: Affine, shape: &BezPath, rule: Fill) {
        if n.is_line() {
            return;
        }
        for p in n.fills.iter().filter(|p| p.visible) {
            let Some(look) = self.look(p, n.w, n.h) else { continue };
            if !p.blend.is_plain() {
                self.push(p.blend, Compose::SrcOver, 1.0);
            }
            if let Some(c) = look.clip {
                self.push_clip(t, &c.to_path(0.1), Fill::NonZero);
            }
            if n.text().is_some() {
                self.text(n, t, &look, p.opacity);
            } else {
                self.scene.fill(rule, self.to_screen * t, &look.brush, look.transform, shape);
            }
            if look.clip.is_some() {
                self.pop();
            }
            if !p.blend.is_plain() {
                self.pop();
            }
        }
        // Runs with their own color show even when the node has no fill.
        if n.text().is_some_and(|t| t.runs.iter().any(|r| r.style.color.is_some())) && !n.fills.iter().any(|p| p.visible) {
            let look = Look { brush: Brush::Solid(peniko::Color::TRANSPARENT), transform: None, clip: None };
            self.text(n, t, &look, 1.0);
        }
    }

    fn text(&mut self, n: &Node, t: Affine, look: &Look, opacity: f32) {
        let Some(l) = crate::text::layout(n) else { return };
        let base = self.to_screen * t;
        let scene = std::cell::RefCell::new(&mut self.scene);
        let brush = |ink: Option<Color>| match ink {
            Some(c) => (Brush::Solid(color(c, opacity)), None),
            None => (look.brush.clone(), look.transform),
        };
        crate::text::each_run(
            &l,
            &mut |g| {
                let (b, bt) = brush(g.ink);
                let mut s = scene.borrow_mut();
                let glyphs = g.glyphs.iter().map(|(id, x, y)| vello::Glyph { id: *id, x: *x, y: *y });
                let mut d = s.draw_glyphs(g.font).transform(base).glyph_transform(g.skew).font_size(g.size).hint(false).brush_transform(bt).normalized_coords(&g.coords);
                if g.embolden {
                    let by = g.size as f64 / 40.0;
                    d = d.font_embolden(vello::FontEmbolden::new(kurbo::Diagonal2::new(by, by)));
                }
                d.brush(&b).draw(Fill::NonZero, glyphs);
            },
            &mut |r, ink| {
                let (b, bt) = brush(ink);
                scene.borrow_mut().fill(Fill::NonZero, base, &b, bt, &r);
            },
        );
    }

    fn strokes(&mut self, n: &Node, t: Affine, shape: &BezPath, rule: Fill) {
        if n.stroke_width() <= 0.0 {
            return;
        }
        let ts = self.to_screen * t;
        let align = if n.is_open_path() || n.text().is_some() { StrokeAlign::Center } else { n.stroke.align };
        let sides = n.stroke.sides.filter(|_| n.has_corners()).map(|w| geom::sides_path(n, w));
        let wide = geom::kurbo_stroke(&n.stroke, n.stroke.weight * if align == StrokeAlign::Center { 1.0 } else { 2.0 });
        let (tip_fill, tip_line) = geom::tips(n);
        for p in n.strokes.iter().filter(|p| p.visible) {
            let Some(look) = self.look(p, n.w, n.h) else { continue };
            if !p.blend.is_plain() {
                self.push(p.blend, Compose::SrcOver, 1.0);
            }
            if let Some(s) = &sides {
                self.scene.fill(Fill::NonZero, ts, &look.brush, look.transform, s);
            } else {
                match align {
                    StrokeAlign::Center => {}
                    StrokeAlign::Inside => self.push_clip(t, shape, rule),
                    StrokeAlign::Outside => self.push_clip(t, &outside(shape, n), Fill::EvenOdd),
                }
                self.scene.stroke(&wide, ts, &look.brush, look.transform, shape);
                if align != StrokeAlign::Center {
                    self.pop();
                }
            }
            if !tip_fill.is_empty() {
                self.scene.fill(Fill::NonZero, ts, &look.brush, look.transform, &tip_fill);
            }
            if !tip_line.is_empty() {
                let plain = geom::kurbo_stroke(&Stroke { dash: 0.0, ..n.stroke.clone() }, n.stroke.weight);
                self.scene.stroke(&plain, ts, &look.brush, look.transform, &tip_line);
            }
            if !p.blend.is_plain() {
                self.pop();
            }
        }
    }

    fn look(&mut self, p: &Paint, w: f64, h: f64) -> Option<Look> {
        let at = |p: Point| Point::new(p.x * w, p.y * h);
        Some(match &p.kind {
            PaintKind::Solid(c) => Look { brush: Brush::Solid(color(*c, p.opacity)), transform: None, clip: None },
            PaintKind::Gradient(g) => {
                let (a, b) = (at(g.from), at(g.to));
                let stops: Vec<peniko::ColorStop> = g.stops.iter().map(|s| (s.at, color(s.color, p.opacity)).into()).collect();
                let d = b - a;
                let turn = Affine::translate(a.to_vec2()) * Affine::rotate(d.atan2());
                let (grad, transform) = match g.ty {
                    GradientType::Linear => (peniko::Gradient::new_linear(a, b), None),
                    GradientType::Radial => (peniko::Gradient::new_radial(a, d.hypot().max(1e-3) as f32), None),
                    GradientType::Angular => (peniko::Gradient::new_sweep(Point::ZERO, 0.0, std::f32::consts::TAU), Some(turn)),
                };
                Look { brush: Brush::Gradient(grad.with_stops(&stops[..])), transform, clip: None }
            }
            PaintKind::Image { image, mode, scale } => {
                let to_px = self.scale;
                let Some(levels) = self.gpu.cache.image(self.doc, image) else {
                    // So that the place of a missing picture can be seen.
                    let gray = Color::hex(0xd9d9d9);
                    return Some(Look { brush: Brush::Solid(color(gray, p.opacity)), transform: None, clip: None });
                };
                let (iw, ih) = (levels[0].width as f64, levels[0].height as f64);
                let k = match mode {
                    ImageMode::Fill => (w / iw).max(h / ih),
                    ImageMode::Fit => (w / iw).min(h / ih),
                    ImageMode::Tile => *scale,
                    ImageMode::Stretch => 1.0,
                };
                let (kx, ky) = if *mode == ImageMode::Stretch { (w / iw, h / ih) } else { (k, k) };
                // The smallest copy that still has a pixel for every pixel of the screen.
                let shrink = 1.0 / (kx.max(ky) * to_px).max(1e-6);
                let level = (shrink.log2().floor().max(0.0) as usize).min(levels.len() - 1);
                let img = &levels[level];
                let place = if *mode == ImageMode::Tile { Vec2::ZERO } else { Vec2::new((w - iw * kx) / 2.0, (h - ih * ky) / 2.0) };
                let t = Affine::translate(place) * Affine::scale_non_uniform(iw * kx / img.width as f64, ih * ky / img.height as f64);
                let extend = if *mode == ImageMode::Tile { peniko::Extend::Repeat } else { peniko::Extend::Pad };
                let clip = (*mode == ImageMode::Fit).then(|| Rect::from_origin_size(place.to_point(), (iw * kx, ih * ky)));
                let brush = ImageBrush::new(img.clone()).with_extend(extend).with_alpha(p.opacity);
                Look { brush: Brush::Image(brush), transform: Some(t), clip }
            }
        })
    }

    fn shadow(&mut self, n: &Node, i: usize, e: &Effect, t: Affine, shape: &BezPath) {
        let filled = n.fills.iter().any(|f| f.visible);
        // Under a see-through fill the shadow would show, so it is cut out there.
        let boxy = n.has_corners() || matches!(n.kind, Kind::Ellipse { .. } | Kind::Polygon { .. } | Kind::Star { .. });
        let cut = boxy && filled && (n.opacity < 1.0 || !n.fills.iter().any(Paint::is_opaque));
        if cut {
            self.push_clip(t, &outside(shape, n), Fill::EvenOdd);
        }
        let same = n.radii.iter().all(|r| *r == n.radii[0]);
        let plain = n.has_corners() && filled && same && (n.stroke_width() == 0.0 || n.stroke.align == StrokeAlign::Inside);
        if plain {
            let r = n.local_rect().inflate(e.spread, e.spread) + Vec2::new(e.x, e.y);
            if r.width() > 0.0 && r.height() > 0.0 {
                let radius = geom::clamp_radii(n.local_rect(), n.radii)[0];
                let radius = if radius > 0.0 { (radius + e.spread).max(0.0) } else { 0.0 };
                if e.blur > 0.0 {
                    self.scene.draw_blurred_rounded_rect(self.to_screen * t, r, color(e.color, 1.0), radius, e.blur / 2.0);
                } else {
                    self.scene.fill(Fill::NonZero, self.to_screen * t, color(e.color, 1.0), None, &geom::rounded_rect(r, [radius; 4]));
                }
            }
        } else {
            self.blurred(n, i, e, t, false);
        }
        if cut {
            self.pop();
        }
    }

    /// The shadow falls from the edge inwards: the outside of the shape is what gets blurred.
    fn inner_shadow(&mut self, n: &Node, i: usize, e: &Effect, t: Affine, shape: &BezPath, rule: Fill) {
        if n.is_group() && shape.is_empty() {
            return;
        }
        self.push_clip(t, shape, rule);
        self.blurred(n, i, e, t, false);
        self.pop();
    }

    /// Draws the node, or its shadow, out of focus. The picture is made once and kept until something changes.
    fn blurred(&mut self, n: &Node, i: usize, e: &Effect, t: Affine, whole: bool) {
        let sigma = e.blur / 2.0;
        // A blurred picture has no small details, so a small one is enough.
        let want = self.scale * t.determinant().abs().sqrt();
        let enough = if sigma > 0.0 { want.min(8.0 / sigma) } else { want };
        let scale = 2f64.powf(enough.log2().ceil());
        let nodes: Vec<Arc<Node>> = self.doc.subtree(n.id).iter().filter_map(|i| self.doc.get(*i).cloned()).collect();
        let tick = self.gpu.cache.tick;
        if let Some(b) = self.gpu.cache.blurs.get_mut(&(n.id, i))
            && b.scale == scale
            && b.effect == *e
            && same_but_place(&b.nodes, &nodes)
        {
            b.used = tick;
            let (image, place) = (b.image.clone(), b.place);
            self.stamp(&image, place, t);
            return;
        }
        let inv = t.inverse();
        // What is in a group or an unclipped frame may stick out of its box.
        let mut area = n.local_rect().inflate(n.stroke_width() * 2.0, n.stroke_width() * 2.0);
        if n.is_container() && !n.clip {
            for x in nodes.iter().skip(1) {
                area = area.union((inv * self.doc.world(x.id)).transform_rect_bbox(x.local_rect().inflate(x.overflow(), x.overflow())));
            }
        }
        let reach = sigma * 3.0 + e.spread.abs() + 2.0 / scale;
        let mut place = area.inflate(reach, reach);
        let inner = e.kind == EffectKind::InnerShadow;
        if !whole {
            place = place + Vec2::new(e.x, e.y);
            if inner {
                place = place.union(area.inflate(1.0, 1.0));
            }
        }
        let scale = scale.min(2048.0 / place.width().max(place.height()).max(1.0));
        let (w, h) = (((place.width() * scale).ceil() as u32).max(1), ((place.height() * scale).ceil() as u32).max(1));
        place = Rect::from_origin_size(place.origin(), (w as f64 / scale, h as f64 / scale));
        let to_image = Affine::scale(scale) * Affine::translate(-place.origin().to_vec2());

        let mut sub = Builder { doc: self.doc, gpu: &mut *self.gpu, scene: Scene::new(), layers: 0, to_screen: to_image, view: place, scale, hide: None };
        let shape = geom::outline(sub.doc, n);
        let rule = geom::fill_rule(n);
        if whole {
            let mut bare = n.clone();
            bare.effects.retain(|e| e.kind != EffectKind::LayerBlur && e.kind != EffectKind::BackgroundBlur);
            sub.content(&bare, Affine::IDENTITY, true);
        } else {
            let by = Affine::translate((e.x, e.y));
            let ink = Color::BLACK;
            if inner {
                sub.scene.fill(Fill::NonZero, to_image, color(ink, 1.0), None, &place);
                sub.scene.push_layer(Fill::NonZero, Compose::DestOut, 1.0, to_image, &place);
                sub.scene.fill(rule, to_image * by, color(ink, 1.0), None, &shape);
                sub.scene.pop_layer();
                if e.spread > 0.0 {
                    sub.scene.stroke(&kurbo::Stroke::new(e.spread * 2.0), to_image * by, color(ink, 1.0), None, &shape);
                }
            } else {
                let mut bare = n.clone();
                bare.effects.clear();
                (bare.x, bare.y) = (0.0, 0.0);
                let grown = n.fills.iter().any(|f| f.visible) && n.text().is_none();
                if grown && e.spread > 0.0 {
                    sub.scene.stroke(&kurbo::Stroke::new(e.spread * 2.0).with_join(kurbo::Join::Miter), to_image * by, color(ink, 1.0), None, &shape);
                }
                sub.content(&bare, by, true);
                if grown && e.spread < 0.0 {
                    sub.scene.push_layer(Fill::NonZero, Compose::DestOut, 1.0, to_image, &place);
                    sub.scene.stroke(&kurbo::Stroke::new(-e.spread * 2.0), to_image * by, color(ink, 1.0), None, &shape);
                    sub.scene.pop_layer();
                }
            }
        }
        let scene = sub.scene;
        let Ok(mut px) = self.gpu.pixels(&scene, w, h, Color::BLACK.alpha(0.0)) else { return };
        if !whole {
            tint(&mut px, e.color);
        }
        blur(&mut px, w as usize, h as usize, sigma * scale);
        if whole && n.opacity < 1.0 {
            px.iter_mut().for_each(|v| *v = (*v as f32 * n.opacity).round() as u8);
        }
        let image = image_data(px, w, h, true);
        self.stamp(&image, place, t);
        let kept = 2f64.powf(enough.log2().ceil());
        self.gpu.cache.blurs.insert((n.id, i), Blurred { nodes, effect: *e, scale: kept, image, place, used: tick });
    }

    fn stamp(&mut self, image: &ImageData, place: Rect, t: Affine) {
        let k = Affine::translate(place.origin().to_vec2())
            * Affine::scale_non_uniform(place.width() / image.width as f64, place.height() / image.height as f64);
        self.scene.draw_image(image, self.to_screen * t * k);
    }

    /// Blurs what has been drawn so far and shows it through the shape.
    fn background(&mut self, n: &Node, t: Affine, shape: &BezPath, rule: Fill, e: &Effect) {
        let sigma = e.blur / 2.0;
        let seen = t.transform_rect_bbox(n.local_rect()).intersect(self.view);
        if sigma <= 0.0 || seen.width() <= 0.0 || seen.height() <= 0.0 {
            return;
        }
        let reach = sigma * 3.0;
        let area = seen.inflate(reach, reach);
        let scale = self.scale.min(6.0 / sigma).min(2048.0 / area.width().max(area.height()));
        let (w, h) = (((area.width() * scale).ceil() as u32).max(1), ((area.height() * scale).ceil() as u32).max(1));
        let mut so_far = self.scene.clone();
        for _ in 0..self.layers {
            so_far.pop_layer();
        }
        let mut scene = Scene::new();
        scene.append(&so_far, Some(Affine::scale(scale) * Affine::translate(-area.origin().to_vec2()) * self.to_screen.inverse()));
        let Ok(mut px) = self.gpu.pixels(&scene, w, h, Color::BLACK.alpha(0.0)) else { return };
        blur(&mut px, w as usize, h as usize, sigma * scale);
        let image = image_data(px, w, h, true);
        // The sharp picture makes way for the blurred one.
        self.scene.push_layer(rule, Compose::DestOut, 1.0, self.to_screen * t, shape);
        self.scene.fill(Fill::NonZero, self.to_screen, color(Color::BLACK, 1.0), None, &area);
        self.scene.pop_layer();
        self.push_clip(t, shape, rule);
        self.stamp(&image, Rect::from_origin_size(area.origin(), (w as f64 / scale, h as f64 / scale)), Affine::IDENTITY);
        self.pop();
    }
}

/// Everything but the shape, as an even-odd path.
fn outside(shape: &BezPath, n: &Node) -> BezPath {
    let far = 1000.0 + n.overflow() * 4.0;
    let mut p = n.local_rect().inflate(far, far).to_path(0.1);
    p.extend(shape.elements().iter().copied());
    p
}

fn same_but_place(a: &[Arc<Node>], b: &[Arc<Node>]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).enumerate().all(|(i, (x, y))| {
            Arc::ptr_eq(x, y)
                || (i == 0 && {
                    let plain = |n: &Node| Node { x: 0.0, y: 0.0, rotation: 0.0, parent: 0, name: String::new(), effects: vec![], ..n.clone() };
                    x.w == y.w && x.h == y.h && plain(x) == plain(y)
                })
        })
}

fn tint(px: &mut [u8], c: Color) {
    let [r, g, b, _] = c.bytes();
    for p in px.as_chunks_mut::<4>().0 {
        let a = p[3] as f32 / 255.0 * c.a;
        *p = [(r as f32 * a) as u8, (g as f32 * a) as u8, (b as f32 * a) as u8, (a * 255.0).round() as u8];
    }
}

/// Three box blurs one after another: very close to a gaussian. Works on premultiplied pixels.
fn blur(px: &mut Vec<u8>, w: usize, h: usize, sigma: f64) {
    if sigma < 0.3 {
        return;
    }
    let mut a: Vec<[f32; 4]> = px.as_chunks::<4>().0.iter().map(|p| p.map(|v| v as f32)).collect();
    let mut b = vec![[0f32; 4]; a.len()];
    let ideal = (12.0 * sigma * sigma / 3.0 + 1.0).sqrt();
    let mut low = ideal.floor() as i64;
    if low % 2 == 0 {
        low -= 1;
    }
    let low = low.max(1);
    let m = ((12.0 * sigma * sigma - (3 * low * low + 12 * low + 9) as f64) / (-4 * low - 4) as f64).round() as i64;
    for pass in 0..3 {
        let r = ((if pass < m { low } else { low + 2 }) / 2) as usize;
        box_rows(&a, &mut b, w, h, r);
        box_rows(&b, &mut a, h, w, r);
    }
    for (p, v) in px.as_chunks_mut::<4>().0.iter_mut().zip(&a) {
        *p = v.map(|x| x.round().clamp(0.0, 255.0) as u8);
    }
}

/// Blurs along the rows and writes the result turned on its side, so that the second call does the columns.
fn box_rows(from: &[[f32; 4]], to: &mut [[f32; 4]], w: usize, h: usize, r: usize) {
    let k = 1.0 / (2 * r + 1) as f32;
    for y in 0..h {
        let row = &from[y * w..(y + 1) * w];
        let mut sum = [0f32; 4];
        for p in row.iter().take(r) {
            (0..4).for_each(|c| sum[c] += p[c]);
        }
        for x in 0..w {
            if let Some(p) = row.get(x + r) {
                (0..4).for_each(|c| sum[c] += p[c]);
            }
            if x > r {
                (0..4).for_each(|c| sum[c] -= row[x - r - 1][c]);
            }
            to[x * h + y] = sum.map(|v| v * k);
        }
    }
}
