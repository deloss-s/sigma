//! Typing into a text on the canvas.

use std::rc::Rc;
use std::time::{Duration, Instant};

use egui::{Color32, Event, ImeEvent, Key, Shape, Stroke, Ui};
use kurbo::{Point, Rect};
use parley::{Affinity, Cursor, Selection};

use super::canvas::Canvas;
use super::commands::Cmd;
use crate::editor::{Editor, View};
use crate::model::*;
use crate::text::{self, TextLayout};

pub struct TextEdit {
    pub id: Id,
    pub sel: Selection,
    /// The unfinished word of an input method, inside of the text.
    compose: Option<std::ops::Range<usize>>,
    /// For the next letters, when a style was changed with nothing selected.
    pub pending: Option<TextStyle>,
    /// The layer is called like the text.
    pub names: bool,
    typed: Instant,
    blink: Instant,
}

impl TextEdit {
    pub fn new(ed: &Editor, id: Id, at: Option<Point>) -> Self {
        let l = layout(ed, id);
        let n = ed.doc.node(id);
        let len = n.text().map_or(0, |t| t.text.len());
        let mut t = TextEdit {
            id,
            sel: Selection::new(Cursor::from_byte_index(&l.layout, 0, Affinity::Downstream), Cursor::from_byte_index(&l.layout, len, Affinity::Upstream)),
            compose: None,
            pending: None,
            names: n.text().is_some_and(|t| t.text.lines().next().unwrap_or("").chars().take(60).collect::<String>() == n.name),
            typed: Instant::now() - Duration::from_secs(9),
            blink: Instant::now(),
        };
        if let Some(p) = at {
            t.press(ed, p, false);
        }
        t
    }

    pub fn range(&self) -> std::ops::Range<usize> {
        self.sel.text_range()
    }

    /// Letters typed shortly one after another are undone together.
    pub fn typing(&self, ui: &Ui) -> bool {
        let left = Duration::from_millis(700).saturating_sub(self.typed.elapsed());
        if !left.is_zero() {
            ui.ctx().request_repaint_after(left);
        }
        !left.is_zero()
    }

    fn local(&self, ed: &Editor, p: Point) -> (Rc<TextLayout>, f32, f32) {
        let l = layout(ed, self.id);
        let q = ed.doc.world(self.id).inverse() * p;
        let (x, y) = text::to_layout(&l, q);
        (l, x, y)
    }
    pub fn press(&mut self, ed: &Editor, p: Point, extend: bool) {
        let (l, x, y) = self.local(ed, p);
        self.sel = if extend { self.sel.extend_to_point(&l.layout, x, y) } else { Selection::from_point(&l.layout, x, y) };
        self.moved();
    }
    pub fn drag(&mut self, ed: &Editor, p: Point) {
        let (l, x, y) = self.local(ed, p);
        self.sel = self.sel.extend_to_point(&l.layout, x, y);
        self.moved();
    }
    pub fn select_word(&mut self, ed: &Editor, p: Point) {
        let (l, x, y) = self.local(ed, p);
        self.sel = Selection::word_from_point(&l.layout, x, y);
        self.moved();
    }
    pub fn select_all(&mut self, ed: &Editor) {
        let l = layout(ed, self.id);
        let len = ed.doc.node(self.id).text().map_or(0, |t| t.text.len());
        self.sel = Selection::new(Cursor::from_byte_index(&l.layout, 0, Affinity::Downstream), Cursor::from_byte_index(&l.layout, len, Affinity::Upstream));
        self.moved();
    }
    fn moved(&mut self) {
        self.pending = None;
        self.blink = Instant::now();
    }
    /// After a change of style from the panel the letters stand elsewhere.
    pub fn refresh(&mut self, ed: &Editor) {
        let l = layout(ed, self.id);
        self.sel = self.sel.refresh(&l.layout);
    }

    fn replace(&mut self, ed: &mut Editor, range: std::ops::Range<usize>, with: &str, select: Option<std::ops::Range<usize>>) {
        let style = self.pending.take();
        let Some(t) = ed.doc.node_mut(self.id).text_mut() else { return };
        t.replace(range.clone(), with, style);
        crate::text::autosize(ed.doc.node_mut(self.id));
        let l = layout(ed, self.id);
        let end = range.start + with.len();
        let (a, b) = select.map_or((end, end), |s| (range.start + s.start, range.start + s.end));
        let at = |i| Cursor::from_byte_index(&l.layout, i, Affinity::Downstream);
        self.sel = Selection::new(at(a), at(b));
        self.typed = Instant::now();
        self.blink = Instant::now();
    }

    fn insert(&mut self, ed: &mut Editor, s: &str) {
        let r = self.compose.take().unwrap_or_else(|| self.range());
        self.replace(ed, r, s, None);
    }

    /// Returns true when the editing is over.
    pub fn keys(&mut self, ui: &Ui, ed: &mut Editor, cmds: &mut Vec<Cmd>) -> bool {
        for e in ui.input(|i| i.events.clone()) {
            match e {
                Event::Text(s) if self.compose.is_none() && !ui.input(|i| i.modifiers.command) => self.insert(ed, &s),
                Event::Paste(s) => self.insert(ed, &s),
                Event::Ime(ImeEvent::Preedit { text, .. }) => {
                    let r = self.compose.take().unwrap_or_else(|| self.range());
                    if text.is_empty() && r.is_empty() {
                        continue;
                    }
                    self.replace(ed, r.clone(), &text, None);
                    self.compose = (!text.is_empty()).then(|| r.start..r.start + text.len());
                }
                Event::Ime(ImeEvent::Commit(s)) => self.insert(ed, &s),
                Event::Copy | Event::Cut => {
                    let r = self.range();
                    if r.is_empty() {
                        continue;
                    }
                    if let Some(t) = ed.doc.node(self.id).text() {
                        ui.ctx().copy_text(t.text[r.clone()].to_owned());
                    }
                    if e == Event::Cut {
                        self.replace(ed, r, "", None);
                    }
                }
                Event::Key { key, physical_key, pressed: true, modifiers: m, .. } => {
                    let l = layout(ed, self.id);
                    let l = &l.layout;
                    let word = m.alt || (m.ctrl && !cfg!(target_os = "macos"));
                    let line = m.command && cfg!(target_os = "macos");
                    let s = self.sel;
                    let next = match key {
                        Key::Escape => return true,
                        Key::Enter if m.command => return true,
                        Key::Enter => {
                            self.insert(ed, "\n");
                            continue;
                        }
                        Key::Backspace | Key::Delete => {
                            let back = key == Key::Backspace;
                            let gone = if !s.is_collapsed() {
                                s
                            } else {
                                match (back, word, line) {
                                    (true, _, true) => s.line_start(l, true),
                                    (true, true, _) => s.previous_visual_word(l, true),
                                    (true, ..) => s.previous_visual(l, true),
                                    (false, true, _) => s.next_visual_word(l, true),
                                    (false, ..) => s.next_visual(l, true),
                                }
                            };
                            let r = gone.text_range();
                            if !r.is_empty() {
                                self.replace(ed, r, "", None);
                            }
                            continue;
                        }
                        Key::ArrowLeft if line => s.line_start(l, m.shift),
                        Key::ArrowRight if line => s.line_end(l, m.shift),
                        Key::ArrowUp if line => s.move_lines(l, isize::MIN / 2, m.shift),
                        Key::ArrowDown if line => s.move_lines(l, isize::MAX / 2, m.shift),
                        Key::ArrowLeft if word => s.previous_visual_word(l, m.shift),
                        Key::ArrowRight if word => s.next_visual_word(l, m.shift),
                        Key::ArrowLeft => s.previous_visual(l, m.shift),
                        Key::ArrowRight => s.next_visual(l, m.shift),
                        Key::ArrowUp => s.previous_line(l, m.shift),
                        Key::ArrowDown => s.next_line(l, m.shift),
                        Key::Home => s.line_start(l, m.shift),
                        Key::End => s.line_end(l, m.shift),
                        Key::A if m.command => {
                            self.select_all(ed);
                            continue;
                        }
                        _ => {
                            // Commands with ⌘ work here too; plain letters are text.
                            if m.command
                                && let Some(c) = super::commands::find(m, key, physical_key)
                            {
                                cmds.push(c);
                            }
                            continue;
                        }
                    };
                    self.sel = next;
                    self.moved();
                }
                _ => {}
            }
        }
        false
    }

    pub fn paint(&self, ui: &Ui, p: &egui::Painter, c: &Canvas, ed: &Editor, v: View) {
        let Some(n) = ed.doc.get(self.id) else { return };
        let l = layout(ed, self.id);
        let t = ed.doc.world(self.id);
        let accent = Color32::from_rgb(0x0d, 0x99, 0xff);
        let quad = |b: parley::BoundingBox| super::paint::text_box(c, v, t, Rect::new(b.x0, b.y0 + l.top, b.x1, b.y1 + l.top));
        p.add(Shape::closed_line(super::paint::text_box(c, v, t, n.local_rect()), Stroke::new(1.0, accent)));
        for (b, _) in self.sel.geometry(&l.layout) {
            p.add(Shape::convex_polygon(quad(b), accent.gamma_multiply(0.3), Stroke::NONE));
        }
        if let Some(r) = &self.compose {
            let s = Selection::new(Cursor::from_byte_index(&l.layout, r.start, Affinity::Downstream), Cursor::from_byte_index(&l.layout, r.end, Affinity::Upstream));
            for (b, _) in s.geometry(&l.layout) {
                let q = quad(b);
                p.line_segment([q[3], q[2]], Stroke::new(1.0, accent));
            }
        }
        let b = self.sel.focus().geometry(&l.layout, 0.0);
        let q = quad(b);
        let period = 530;
        let phase = self.blink.elapsed().as_millis() as u64 % (2 * period);
        if self.sel.is_collapsed() && phase < period {
            // Dark or light, whichever can be seen on the page.
            p.line_segment([q[0], q[3]], Stroke::new(1.5, accent));
        }
        ui.ctx().request_repaint_after(Duration::from_millis(period - phase % period));
        let caret = egui::Rect::from_points(&[q[0], q[3], q[0] + egui::vec2(1.0, 0.0)]);
        let area = egui::Rect::from_points(&super::paint::text_box(c, v, t, n.local_rect()));
        ui.ctx().output_mut(|o| {
            o.ime = Some(egui::output::IMEOutput { purpose: egui::IMEPurpose::Normal, rect: area, cursor_rect: caret, should_interrupt_composition: false });
        });
    }
}

fn layout(ed: &Editor, id: Id) -> Rc<TextLayout> {
    text::layout(ed.doc.node(id)).expect("the node is a text")
}
