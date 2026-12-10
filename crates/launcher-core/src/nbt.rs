//! Minecraft's NBT format: big-endian, named root tag, Java "modified UTF-8"
//! strings. Compounds keep their order and lists keep their element type, so
//! reading and writing a file gives back the same bytes.

use crate::{Error, Result};
use std::io::{Read, Write};
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub enum Tag {
    End,
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<i8>),
    String(String),
    /// Element type id plus the elements (the type matters for empty lists).
    List(u8, Vec<Tag>),
    Compound(Compound),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

/// An ordered compound tag.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Compound(pub Vec<(String, Tag)>);

impl Compound {
    pub fn new() -> Self { Compound(vec![]) }
    pub fn get(&self, key: &str) -> Option<&Tag> { self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v) }
    pub fn get_mut(&mut self, key: &str) -> Option<&mut Tag> { self.0.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v) }
    /// Replace the value in place, or append it.
    pub fn insert(&mut self, key: &str, value: Tag) {
        match self.get_mut(key) { Some(v) => *v = value, None => self.0.push((key.into(), value)) }
    }
    pub fn remove(&mut self, key: &str) -> Option<Tag> {
        let i = self.0.iter().position(|(k, _)| k == key)?;
        Some(self.0.remove(i).1)
    }
    pub fn str(&self, key: &str) -> Option<&str> { match self.get(key) { Some(Tag::String(s)) => Some(s), _ => None } }
    pub fn compound(&self, key: &str) -> Option<&Compound> { match self.get(key) { Some(Tag::Compound(c)) => Some(c), _ => None } }
    pub fn compound_mut(&mut self, key: &str) -> Option<&mut Compound> { match self.get_mut(key) { Some(Tag::Compound(c)) => Some(c), _ => None } }
    /// Any integer tag widened to i64.
    pub fn int(&self, key: &str) -> Option<i64> {
        match self.get(key)? {
            Tag::Byte(v) => Some(*v as i64),
            Tag::Short(v) => Some(*v as i64),
            Tag::Int(v) => Some(*v as i64),
            Tag::Long(v) => Some(*v),
            _ => None,
        }
    }
}

impl Tag {
    pub fn id(&self) -> u8 {
        match self {
            Tag::End => 0, Tag::Byte(_) => 1, Tag::Short(_) => 2, Tag::Int(_) => 3, Tag::Long(_) => 4,
            Tag::Float(_) => 5, Tag::Double(_) => 6, Tag::ByteArray(_) => 7, Tag::String(_) => 8,
            Tag::List(..) => 9, Tag::Compound(_) => 10, Tag::IntArray(_) => 11, Tag::LongArray(_) => 12,
        }
    }
    pub fn as_compound(&self) -> Option<&Compound> { match self { Tag::Compound(c) => Some(c), _ => None } }
    pub fn as_compound_mut(&mut self) -> Option<&mut Compound> { match self { Tag::Compound(c) => Some(c), _ => None } }
}

fn bad(msg: impl Into<String>) -> Error { Error::Other(format!("Invalid NBT data: {}", msg.into())) }

// ---------- reading ----------

struct Reader<'a> { buf: &'a [u8], pos: usize }

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).filter(|&e| e <= self.buf.len()).ok_or_else(|| bad("unexpected end of data"))?;
        let s = &self.buf[self.pos..end];
        self.pos = end;
        Ok(s)
    }
    fn arr<const N: usize>(&mut self) -> Result<[u8; N]> { Ok(self.take(N)?.try_into().unwrap()) }
    fn u8(&mut self) -> Result<u8> { Ok(self.take(1)?[0]) }
    fn i16(&mut self) -> Result<i16> { Ok(i16::from_be_bytes(self.arr()?)) }
    fn i32(&mut self) -> Result<i32> { Ok(i32::from_be_bytes(self.arr()?)) }
    fn i64(&mut self) -> Result<i64> { Ok(i64::from_be_bytes(self.arr()?)) }
    fn len(&mut self) -> Result<usize> {
        let n = self.i32()?;
        // A negative length is how some writers say "empty".
        let n = n.max(0) as usize;
        // Each element is at least one byte; refuse lengths the data can't hold.
        if n > self.buf.len() - self.pos { return Err(bad("length runs past the end of the data")); }
        Ok(n)
    }
    fn string(&mut self) -> Result<String> {
        let n = u16::from_be_bytes(self.arr()?) as usize;
        decode_mutf8(self.take(n)?)
    }
    fn payload(&mut self, id: u8, depth: usize) -> Result<Tag> {
        if depth > 512 { return Err(bad("nested too deeply")); }
        Ok(match id {
            0 => Tag::End,
            1 => Tag::Byte(self.u8()? as i8),
            2 => Tag::Short(self.i16()?),
            3 => Tag::Int(self.i32()?),
            4 => Tag::Long(self.i64()?),
            5 => Tag::Float(f32::from_bits(self.i32()? as u32)),
            6 => Tag::Double(f64::from_bits(self.i64()? as u64)),
            7 => { let n = self.len()?; Tag::ByteArray(self.take(n)?.iter().map(|&b| b as i8).collect()) }
            8 => Tag::String(self.string()?),
            9 => {
                let elem = self.u8()?;
                let n = self.len()?;
                let mut v = Vec::with_capacity(n.min(4096));
                for _ in 0..n { v.push(self.payload(elem, depth + 1)?); }
                Tag::List(elem, v)
            }
            10 => {
                let mut c = Compound::new();
                loop {
                    let t = self.u8()?;
                    if t == 0 { break; }
                    let name = self.string()?;
                    let v = self.payload(t, depth + 1)?;
                    c.0.push((name, v));
                }
                Tag::Compound(c)
            }
            11 => { let n = self.len()?; let mut v = Vec::with_capacity(n.min(4096)); for _ in 0..n { v.push(self.i32()?); } Tag::IntArray(v) }
            12 => { let n = self.len()?; let mut v = Vec::with_capacity(n.min(4096)); for _ in 0..n { v.push(self.i64()?); } Tag::LongArray(v) }
            other => return Err(bad(format!("unknown tag type {other}"))),
        })
    }
}

/// Read uncompressed NBT: returns the root's name and value.
pub fn from_bytes(buf: &[u8]) -> Result<(String, Tag)> {
    let mut r = Reader { buf, pos: 0 };
    let id = r.u8()?;
    if id == 0 { return Ok((String::new(), Tag::End)); }
    let name = r.string()?;
    let tag = r.payload(id, 0)?;
    Ok((name, tag))
}

// ---------- writing ----------

fn put_string(out: &mut Vec<u8>, s: &str) -> Result<()> {
    let b = encode_mutf8(s);
    let n = u16::try_from(b.len()).map_err(|_| bad("string longer than 65535 bytes"))?;
    out.extend(n.to_be_bytes());
    out.extend(b);
    Ok(())
}

fn put_len(out: &mut Vec<u8>, n: usize) -> Result<()> {
    out.extend(i32::try_from(n).map_err(|_| bad("array too long"))?.to_be_bytes());
    Ok(())
}

fn put_payload(out: &mut Vec<u8>, t: &Tag) -> Result<()> {
    match t {
        Tag::End => {}
        Tag::Byte(v) => out.push(*v as u8),
        Tag::Short(v) => out.extend(v.to_be_bytes()),
        Tag::Int(v) => out.extend(v.to_be_bytes()),
        Tag::Long(v) => out.extend(v.to_be_bytes()),
        Tag::Float(v) => out.extend(v.to_bits().to_be_bytes()),
        Tag::Double(v) => out.extend(v.to_bits().to_be_bytes()),
        Tag::ByteArray(v) => { put_len(out, v.len())?; out.extend(v.iter().map(|&b| b as u8)); }
        Tag::String(s) => put_string(out, s)?,
        Tag::List(elem, v) => {
            if let Some(x) = v.iter().find(|x| x.id() != *elem) {
                return Err(bad(format!("list of type {elem} holds a tag of type {}", x.id())));
            }
            out.push(*elem);
            put_len(out, v.len())?;
            for x in v { put_payload(out, x)?; }
        }
        Tag::Compound(c) => {
            for (k, v) in &c.0 {
                out.push(v.id());
                put_string(out, k)?;
                put_payload(out, v)?;
            }
            out.push(0);
        }
        Tag::IntArray(v) => { put_len(out, v.len())?; for x in v { out.extend(x.to_be_bytes()); } }
        Tag::LongArray(v) => { put_len(out, v.len())?; for x in v { out.extend(x.to_be_bytes()); } }
    }
    Ok(())
}

/// Write uncompressed NBT with a named root.
pub fn to_bytes(name: &str, tag: &Tag) -> Result<Vec<u8>> {
    let mut out = vec![tag.id()];
    if matches!(tag, Tag::End) { return Ok(out); }
    put_string(&mut out, name)?;
    put_payload(&mut out, tag)?;
    Ok(out)
}

// ---------- files ----------

/// An NBT file as read from disk, remembering whether it was gzipped.
#[derive(Debug, Clone, PartialEq)]
pub struct NbtFile { pub name: String, pub root: Tag, pub gzip: bool }

impl NbtFile {
    pub fn from_bytes(data: &[u8]) -> Result<Self> {
        let gzip = data.starts_with(&[0x1f, 0x8b]);
        let (name, root) = if gzip {
            let mut raw = vec![];
            flate2::read::GzDecoder::new(data).read_to_end(&mut raw).map_err(|e| bad(e.to_string()))?;
            from_bytes(&raw)?
        } else { from_bytes(data)? };
        Ok(NbtFile { name, root, gzip })
    }
    pub fn read(path: &Path) -> Result<Self> {
        let data = std::fs::read(path).map_err(|source| Error::Io { path: path.into(), source })?;
        Self::from_bytes(&data).map_err(|e| Error::Other(format!("{} is damaged ({e})", path.display())))
    }
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let raw = to_bytes(&self.name, &self.root)?;
        if !self.gzip { return Ok(raw); }
        let mut enc = flate2::write::GzEncoder::new(vec![], flate2::Compression::default());
        enc.write_all(&raw).map_err(|e| bad(e.to_string()))?;
        enc.finish().map_err(|e| bad(e.to_string()))
    }
    /// Write via a temporary file and rename, so a crash never leaves half a file.
    pub fn write(&self, path: &Path) -> Result<()> {
        let bytes = self.to_bytes()?;
        let tmp = path.with_extension("pl-tmp");
        std::fs::write(&tmp, bytes).map_err(|source| Error::Io { path: tmp.clone(), source })?;
        std::fs::rename(&tmp, path).map_err(|source| Error::Io { path: path.into(), source })
    }
}

// ---------- modified UTF-8 ----------

/// Java's modified UTF-8: NUL is two bytes, characters outside the BMP are
/// surrogate pairs of three bytes each.
fn encode_mutf8(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for u in s.encode_utf16() {
        match u {
            0x0001..=0x007f => out.push(u as u8),
            0x0000 | 0x0080..=0x07ff => {
                out.push(0xc0 | (u >> 6) as u8);
                out.push(0x80 | (u & 0x3f) as u8);
            }
            _ => {
                out.push(0xe0 | (u >> 12) as u8);
                out.push(0x80 | ((u >> 6) & 0x3f) as u8);
                out.push(0x80 | (u & 0x3f) as u8);
            }
        }
    }
    out
}

fn decode_mutf8(b: &[u8]) -> Result<String> {
    // Fast path: plain ASCII without NUL is identical in both encodings.
    if b.iter().all(|&c| c != 0 && c < 0x80) { return Ok(String::from_utf8(b.to_vec()).unwrap()); }
    let mut units = Vec::with_capacity(b.len());
    let mut i = 0;
    let cont = |i: usize| -> Result<u16> {
        match b.get(i) { Some(&c) if c & 0xc0 == 0x80 => Ok((c & 0x3f) as u16), _ => Err(bad("bad string encoding")) }
    };
    while i < b.len() {
        let c = b[i];
        if c < 0x80 { units.push(c as u16); i += 1; }
        else if c & 0xe0 == 0xc0 { units.push(((c & 0x1f) as u16) << 6 | cont(i + 1)?); i += 2; }
        else if c & 0xf0 == 0xe0 { units.push(((c & 0x0f) as u16) << 12 | cont(i + 1)? << 6 | cont(i + 2)?); i += 3; }
        else { return Err(bad("bad string encoding")); }
    }
    // Unpaired surrogates can't be held in a Rust String.
    String::from_utf16(&units).map_err(|_| bad("string holds an unpaired surrogate"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Tag {
        let mut inner = Compound::new();
        inner.insert("name", Tag::String("Ünïcødé 🎮 \0 nul".into()));
        inner.insert("f", Tag::Float(1.5));
        let mut c = Compound::new();
        c.insert("b", Tag::Byte(-3));
        c.insert("s", Tag::Short(-300));
        c.insert("i", Tag::Int(123456));
        c.insert("l", Tag::Long(-9_000_000_000));
        c.insert("d", Tag::Double(std::f64::consts::PI));
        c.insert("ba", Tag::ByteArray(vec![1, -1, 0]));
        c.insert("empty", Tag::List(10, vec![]));
        c.insert("ints", Tag::List(3, vec![Tag::Int(1), Tag::Int(2)]));
        c.insert("nested", Tag::Compound(inner.clone()));
        c.insert("comps", Tag::List(10, vec![Tag::Compound(inner)]));
        c.insert("ia", Tag::IntArray(vec![i32::MIN, 0, i32::MAX]));
        c.insert("la", Tag::LongArray(vec![i64::MIN, 7]));
        c.insert("nan", Tag::Float(f32::from_bits(0x7fc0_1234)));
        Tag::Compound(c)
    }

    #[test]
    fn round_trip_all_types() {
        let t = sample();
        let bytes = to_bytes("root", &t).unwrap();
        let (name, back) = from_bytes(&bytes).unwrap();
        assert_eq!(name, "root");
        // NaN != NaN, so compare bytes rather than values.
        assert_eq!(to_bytes(&name, &back).unwrap(), bytes);
        let Tag::Compound(c) = &back else { panic!() };
        assert_eq!(c.compound("nested").unwrap().str("name"), Some("Ünïcødé 🎮 \0 nul"));
        assert_eq!(c.int("l"), Some(-9_000_000_000));
    }

    #[test]
    fn gzip_round_trip() {
        let f = NbtFile { name: String::new(), root: sample(), gzip: true };
        let bytes = f.to_bytes().unwrap();
        assert_eq!(&bytes[..2], &[0x1f, 0x8b]);
        let back = NbtFile::from_bytes(&bytes).unwrap();
        assert!(back.gzip);
        assert_eq!(to_bytes("", &back.root).unwrap(), to_bytes("", &f.root).unwrap());
    }

    #[test]
    fn mutf8_matches_java() {
        assert_eq!(encode_mutf8("\0"), vec![0xc0, 0x80]);
        // U+1F3AE as a surrogate pair, three bytes each.
        assert_eq!(encode_mutf8("🎮"), vec![0xed, 0xa0, 0xbc, 0xed, 0xbe, 0xae]);
        assert_eq!(decode_mutf8(&[0xed, 0xa0, 0xbc, 0xed, 0xbe, 0xae]).unwrap(), "🎮");
    }

    #[test]
    fn truncated_is_an_error() {
        let bytes = to_bytes("", &sample()).unwrap();
        assert!(from_bytes(&bytes[..bytes.len() - 3]).is_err());
        assert!(from_bytes(&[10, 0, 0, 9, 0, 1, b'x', 3, 0x7f, 0xff, 0xff, 0xff]).is_err());
    }
}
