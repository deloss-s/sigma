//! The binary format of Figma ("kiwi"). The data brings its own schema, so fields are read by name
//! and a newer Figma does not break the reading.

use std::collections::HashMap;
use std::io::Read;
use std::rc::Rc;

/// Bigger than any real document, but small enough not to fill the memory.
const LIMIT: u64 = 1 << 30;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(Rc<str>),
    Bytes(Rc<Vec<u8>>),
    Enum(Rc<str>),
    List(Rc<Vec<Value>>),
    Map(Rc<Map>),
}

/// A message or a struct. Every getter is forgiving: a missing or strange field is simply not there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Map(pub HashMap<Rc<str>, Value>);

impl Map {
    pub fn has(&self, k: &str) -> bool {
        self.0.contains_key(k)
    }
    pub fn num(&self, k: &str) -> Option<f64> {
        match self.0.get(k)? {
            Value::Float(v) if v.is_finite() => Some(*v),
            Value::Int(v) => Some(*v as f64),
            _ => None,
        }
    }
    pub fn int(&self, k: &str) -> Option<usize> {
        self.num(k).filter(|v| *v >= 0.0).map(|v| v as usize)
    }
    pub fn bool(&self, k: &str) -> Option<bool> {
        if let Value::Bool(v) = self.0.get(k)? { Some(*v) } else { None }
    }
    pub fn text(&self, k: &str) -> Option<&str> {
        if let Value::Text(v) = self.0.get(k)? { Some(v) } else { None }
    }
    /// The name of an enum value, or "".
    pub fn name(&self, k: &str) -> &str {
        if let Some(Value::Enum(v)) = self.0.get(k) { v } else { "" }
    }
    pub fn bytes(&self, k: &str) -> Option<&Rc<Vec<u8>>> {
        if let Value::Bytes(v) = self.0.get(k)? { Some(v) } else { None }
    }
    pub fn map(&self, k: &str) -> Option<&Rc<Map>> {
        if let Value::Map(v) = self.0.get(k)? { Some(v) } else { None }
    }
    pub fn list(&self, k: &str) -> &[Value] {
        if let Some(Value::List(v)) = self.0.get(k) { v } else { &[] }
    }
    pub fn maps(&self, k: &str) -> impl Iterator<Item = &Rc<Map>> {
        self.list(k).iter().filter_map(|v| if let Value::Map(m) = v { Some(m) } else { None })
    }
    /// Takes over every field that `other` has.
    pub fn merge(&mut self, other: &Map) {
        self.0.extend(other.0.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
}

struct Bytes<'a> {
    b: &'a [u8],
    at: usize,
}

type Res<T> = Result<T, String>;

fn cut() -> String {
    "The data from Figma is cut short".into()
}

impl<'a> Bytes<'a> {
    fn byte(&mut self) -> Res<u8> {
        let v = *self.b.get(self.at).ok_or_else(cut)?;
        self.at += 1;
        Ok(v)
    }
    fn take(&mut self, n: usize) -> Res<&'a [u8]> {
        let end = self.at.checked_add(n).filter(|e| *e <= self.b.len()).ok_or_else(cut)?;
        let v = &self.b[self.at..end];
        self.at = end;
        Ok(v)
    }
    fn uint(&mut self) -> Res<u64> {
        let mut v = 0;
        for i in 0..10 {
            let b = self.byte()?;
            // The ninth byte of a 64-bit number is used whole.
            if i == 8 {
                return Ok(v | (b as u64) << 56);
            }
            v |= ((b & 127) as u64) << (7 * i);
            if b & 128 == 0 {
                break;
            }
        }
        Ok(v)
    }
    fn int(&mut self) -> Res<i64> {
        let v = self.uint()?;
        Ok((v >> 1) as i64 ^ -((v & 1) as i64))
    }
    /// The exponent comes first, so that a zero takes one byte.
    fn float(&mut self) -> Res<f64> {
        if self.b.get(self.at) == Some(&0) {
            self.at += 1;
            return Ok(0.0);
        }
        let b = self.take(4)?;
        let v = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        Ok(f32::from_bits(v.rotate_left(23)) as f64)
    }
    fn text(&mut self) -> Res<Rc<str>> {
        let rest = &self.b[self.at.min(self.b.len())..];
        let n = rest.iter().position(|b| *b == 0).ok_or_else(cut)?;
        self.at += n + 1;
        Ok(String::from_utf8_lossy(&rest[..n]).into())
    }
}

#[derive(PartialEq)]
enum Shape {
    Enum,
    Struct,
    Message,
}

struct Field {
    name: Rc<str>,
    ty: i64,
    list: bool,
    id: u64,
}

struct Type {
    shape: Shape,
    fields: Vec<Field>,
    by_id: HashMap<u64, usize>,
}

struct Schema {
    types: Vec<Type>,
    message: usize,
}

fn schema(b: &[u8]) -> Res<Schema> {
    let mut b = Bytes { b, at: 0 };
    let mut types = vec![];
    let mut message = None;
    for i in 0..b.uint()? as usize {
        if &*b.text()? == "Message" {
            message = Some(i);
        }
        let shape = match b.byte()? {
            0 => Shape::Enum,
            1 => Shape::Struct,
            _ => Shape::Message,
        };
        let mut fields = vec![];
        for _ in 0..b.uint()? {
            fields.push(Field { name: b.text()?, ty: b.int()?, list: b.byte()? != 0, id: b.uint()? });
        }
        let by_id = fields.iter().enumerate().map(|(i, f)| (f.id, i)).collect();
        types.push(Type { shape, fields, by_id });
    }
    Ok(Schema { types, message: message.ok_or("The data from Figma has no document")? })
}

impl Schema {
    fn field(&self, b: &mut Bytes, f: &Field, depth: u32) -> Res<Value> {
        if !f.list {
            return self.value(b, f.ty, depth);
        }
        let n = b.uint()? as usize;
        // -2 is a byte.
        if f.ty == -2 {
            return Ok(Value::Bytes(Rc::new(b.take(n)?.to_vec())));
        }
        let mut out = vec![];
        for _ in 0..n {
            out.push(self.value(b, f.ty, depth)?);
            // An item without a single byte could repeat for ever.
            if out.len() > LIMIT as usize / 64 {
                return Err(cut());
            }
        }
        Ok(Value::List(Rc::new(out)))
    }

    fn value(&self, b: &mut Bytes, ty: i64, depth: u32) -> Res<Value> {
        Ok(match ty {
            -1 => Value::Bool(b.byte()? != 0),
            -2 => Value::Int(b.byte()? as i64),
            -3 | -7 => Value::Int(b.int()?),
            -4 | -8 => Value::Int(b.uint()? as i64),
            -5 => Value::Float(b.float()?),
            -6 => Value::Text(b.text()?),
            _ => {
                let t = usize::try_from(ty).ok().and_then(|i| self.types.get(i)).ok_or("The data from Figma has an unknown type")?;
                if t.shape == Shape::Enum {
                    let v = b.uint()?;
                    return Ok(Value::Enum(t.by_id.get(&v).map_or_else(|| "".into(), |i| t.fields[*i].name.clone())));
                }
                if depth > 60 {
                    return Err("The data from Figma is nested too deep".into());
                }
                let mut map = Map::default();
                if t.shape == Shape::Struct {
                    for f in &t.fields {
                        map.0.insert(f.name.clone(), self.field(b, f, depth + 1)?);
                    }
                } else {
                    loop {
                        let id = b.uint()?;
                        if id == 0 {
                            break;
                        }
                        let f = &t.fields[*t.by_id.get(&id).ok_or("The data from Figma has an unknown field")?];
                        map.0.insert(f.name.clone(), self.field(b, f, depth + 1)?);
                    }
                }
                Value::Map(Rc::new(map))
            }
        })
    }
}

fn unpack(b: &[u8]) -> Res<Vec<u8>> {
    let mut out = vec![];
    let done = if b.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        let d = ruzstd::decoding::StreamingDecoder::new(b).map_err(|e| e.to_string())?;
        d.take(LIMIT).read_to_end(&mut out)
    } else {
        flate2::read::DeflateDecoder::new(b).take(LIMIT).read_to_end(&mut out)
    };
    done.map_err(|e| format!("The data from Figma is damaged: {e}"))?;
    Ok(out)
}

/// "fig-kiwi", a version, then the schema and the document, each packed and with its length before it.
pub fn read(b: &[u8]) -> Res<Rc<Map>> {
    if !b.starts_with(b"fig-") {
        return Err("This is not data from Figma".into());
    }
    let mut b = Bytes { b, at: 12 };
    let mut part = || {
        let n = b.take(4)?;
        unpack(b.take(u32::from_le_bytes([n[0], n[1], n[2], n[3]]) as usize)?)
    };
    let s = schema(&part()?)?;
    let data = part()?;
    match s.value(&mut Bytes { b: &data, at: 0 }, s.message as i64, 0)? {
        Value::Map(m) => Ok(m),
        _ => Err(cut()),
    }
}
