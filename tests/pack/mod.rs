//! Writes data the way Figma does, to test the reading without anybody's design.

use std::io::Write;

use base64::Engine;

pub enum V {
    B(bool),
    I(u64),
    F(f64),
    S(&'static str),
    E(&'static str),
    Raw(Vec<u8>),
    L(Vec<V>),
    M(Vec<(&'static str, V)>),
}
use V::*;

#[derive(Default)]
struct Schema {
    types: Vec<(String, u8, Vec<(String, i64, bool)>)>,
}

fn uint(mut v: u64, out: &mut Vec<u8>) {
    while v > 127 {
        out.push(v as u8 & 127 | 128);
        v >>= 7;
    }
    out.push(v as u8);
}
fn int(v: i64, out: &mut Vec<u8>) {
    uint((v << 1 ^ v >> 63) as u64, out);
}
fn text(s: &str, out: &mut Vec<u8>) {
    out.extend(s.as_bytes());
    out.push(0);
}

impl Schema {
    fn def(&mut self, name: &str, kind: u8) -> usize {
        self.types.iter().position(|t| t.0 == name).unwrap_or_else(|| {
            self.types.push((name.to_owned(), kind, vec![]));
            self.types.len() - 1
        })
    }
    fn slot(&mut self, t: usize, name: &str, ty: i64, list: bool) -> u64 {
        let f = &mut self.types[t].2;
        f.iter().position(|x| x.0 == name).unwrap_or_else(|| {
            f.push((name.to_owned(), ty, list));
            f.len() - 1
        }) as u64
            + 1
    }
    /// The type of a value under this name. A name means the same everywhere.
    fn ty(&mut self, name: &str, v: &V) -> i64 {
        match v {
            B(_) => -1,
            I(_) => -4,
            F(_) => -5,
            S(_) => -6,
            Raw(_) => -2,
            E(_) => self.def(name, 0) as i64,
            M(_) => self.def(name, 2) as i64,
            L(l) => self.ty(name, &l[0]),
        }
    }
    fn write(&mut self, name: &str, v: &V, out: &mut Vec<u8>) {
        match v {
            B(b) => out.push(*b as u8),
            I(i) => uint(*i, out),
            F(f) if *f == 0.0 => out.push(0),
            F(f) => out.extend((*f as f32).to_bits().rotate_right(23).to_le_bytes()),
            S(s) => text(s, out),
            E(s) => {
                let t = self.def(name, 0);
                uint(self.slot(t, s, 0, false), out);
            }
            Raw(b) => {
                uint(b.len() as u64, out);
                out.extend(b);
            }
            L(l) => {
                uint(l.len() as u64, out);
                l.iter().for_each(|v| self.write(name, v, out));
            }
            M(fields) => {
                let t = self.def(name, 2);
                for (k, v) in fields {
                    let ty = self.ty(k, v);
                    uint(self.slot(t, k, ty, matches!(v, L(_) | Raw(_))), out);
                    self.write(k, v, out);
                }
                out.push(0);
            }
        }
    }
}

/// The archive that is on the clipboard and inside a `.fig` file.
pub fn archive(nodes: Vec<V>, blobs: Vec<Vec<u8>>) -> Vec<u8> {
    let mut fields = vec![("nodeChanges", L(nodes))];
    if !blobs.is_empty() {
        fields.push(("blobs", L(blobs.into_iter().map(|b| M(vec![("bytes", Raw(b))])).collect())));
    }
    let mut s = Schema::default();
    let mut data = vec![];
    s.write("Message", &M(fields), &mut data);
    let mut schema = vec![];
    uint(s.types.len() as u64, &mut schema);
    for (name, kind, fields) in &s.types {
        text(name, &mut schema);
        schema.push(*kind);
        uint(fields.len() as u64, &mut schema);
        for (i, (name, ty, list)) in fields.iter().enumerate() {
            text(name, &mut schema);
            int(*ty, &mut schema);
            schema.push(*list as u8);
            uint(i as u64 + 1, &mut schema);
        }
    }
    let mut out = b"fig-kiwi\x65\0\0\0".to_vec();
    for part in [schema, data] {
        let mut z = flate2::write::DeflateEncoder::new(vec![], flate2::Compression::fast());
        z.write_all(&part).unwrap();
        let z = z.finish().unwrap();
        out.extend((z.len() as u32).to_le_bytes());
        out.extend(z);
    }
    out
}

pub fn html(archive: &[u8]) -> String {
    let b = base64::engine::general_purpose::STANDARD.encode(archive);
    format!("<meta charset='utf-8'><span data-metadata=\"&lt;!--(figmeta)e30=(/figmeta)--&gt;\"></span><span data-buffer=\"&lt;!--(figma){b}(/figma)--&gt;\"></span>")
}

pub fn guid(n: u64) -> V {
    M(vec![("sessionID", I(1)), ("localID", I(n))])
}

/// An object with a place, a size and more fields.
pub fn node(id: u64, parent: u64, pos: &'static str, ty: &'static str, name: &'static str, at: [f64; 4], more: Vec<(&'static str, V)>) -> V {
    let [x, y, w, h] = at;
    let mut f = vec![
        ("guid", guid(id)),
        ("parentIndex", M(vec![("guid", guid(parent)), ("position", S(pos))])),
        ("type", E(ty)),
        ("name", S(name)),
        ("size", M(vec![("x", F(w)), ("y", F(h))])),
        ("transform", M(vec![("m00", F(1.0)), ("m01", F(0.0)), ("m02", F(x)), ("m10", F(0.0)), ("m11", F(1.0)), ("m12", F(y))])),
    ];
    f.extend(more);
    M(f)
}

pub fn solid(r: f64, g: f64, b: f64) -> V {
    L(vec![M(vec![("type", E("SOLID")), ("color", M(vec![("r", F(r)), ("g", F(g)), ("b", F(b)), ("a", F(1.0))])), ("opacity", F(1.0)), ("visible", B(true))])])
}

/// A picture that is only named, shown in a box.
pub fn photo(hash: &[u8]) -> V {
    L(vec![M(vec![("type", E("IMAGE")), ("image", M(vec![("hash", Raw(hash.to_vec()))])), ("imageScaleMode", E("FILL"))])])
}
