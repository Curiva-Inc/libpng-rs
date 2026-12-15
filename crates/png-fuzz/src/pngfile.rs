//! Minimal PNG container handling for mutation: CRC-32, Adler-32, stored-block zlib streams, chunk lists.

pub const SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

pub fn crc32(data: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (n, e) in t.iter_mut().enumerate() {
            let mut c = n as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xedb8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
            *e = c;
        }
        t
    });
    let mut c = 0xffff_ffffu32;
    for &b in data {
        c = t[((c ^ b as u32) & 0xff) as usize] ^ (c >> 8);
    }
    c ^ 0xffff_ffff
}

pub fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// A zlib stream made of stored deflate blocks (valid, uncompressed).
pub fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    if data.is_empty() {
        out.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
    }
    let mut i = 0;
    while i < data.len() {
        let n = (data.len() - i).min(65535);
        let last = i + n == data.len();
        out.push(last as u8);
        out.extend_from_slice(&(n as u16).to_le_bytes());
        out.extend_from_slice(&(!(n as u16)).to_le_bytes());
        out.extend_from_slice(&data[i..i + n]);
        i += n;
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

#[derive(Clone, Debug)]
pub struct Chunk {
    pub ty: [u8; 4],
    pub data: Vec<u8>,
    /// Declared length when it differs from `data.len()` (a lying length field); `None` = honest.
    pub len_override: Option<u32>,
    /// CRC to write; `None` = the correct one.
    pub crc_override: Option<u32>,
}

impl Chunk {
    pub fn new(ty: &[u8; 4], data: Vec<u8>) -> Chunk {
        Chunk {
            ty: *ty,
            data,
            len_override: None,
            crc_override: None,
        }
    }
    pub fn is(&self, t: &[u8; 4]) -> bool {
        &self.ty == t
    }
}

#[derive(Clone, Debug, Default)]
pub struct Parsed {
    /// First 8 bytes (normally the signature).
    pub sig: Vec<u8>,
    pub chunks: Vec<Chunk>,
    /// Bytes that could not be parsed as a chunk (kept verbatim at the end).
    pub tail: Vec<u8>,
}

/// Parse leniently: stops at the first chunk whose declared length runs past the end (the rest becomes `tail`).
pub fn parse(bytes: &[u8]) -> Parsed {
    let mut p = Parsed::default();
    if bytes.len() < 8 {
        p.tail = bytes.to_vec();
        return p;
    }
    p.sig = bytes[..8].to_vec();
    let mut i = 8;
    while i + 12 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]) as usize;
        if i + 12 + len > bytes.len() || len > 0x7fff_ffff {
            break;
        }
        let ty = [bytes[i + 4], bytes[i + 5], bytes[i + 6], bytes[i + 7]];
        let data = bytes[i + 8..i + 8 + len].to_vec();
        let crc = u32::from_be_bytes([
            bytes[i + 8 + len],
            bytes[i + 9 + len],
            bytes[i + 10 + len],
            bytes[i + 11 + len],
        ]);
        let good = {
            let mut c = Vec::with_capacity(4 + len);
            c.extend_from_slice(&ty);
            c.extend_from_slice(&data);
            crc32(&c)
        };
        p.chunks.push(Chunk {
            ty,
            data,
            len_override: None,
            crc_override: if crc == good { None } else { Some(crc) },
        });
        i += 12 + len;
    }
    p.tail = bytes[i..].to_vec();
    p
}

pub fn serialize(p: &Parsed) -> Vec<u8> {
    let mut out = p.sig.clone();
    for c in &p.chunks {
        let len = c.len_override.unwrap_or(c.data.len() as u32);
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&c.ty);
        out.extend_from_slice(&c.data);
        let crc = c.crc_override.unwrap_or_else(|| {
            let mut v = Vec::with_capacity(4 + c.data.len());
            v.extend_from_slice(&c.ty);
            v.extend_from_slice(&c.data);
            crc32(&v)
        });
        out.extend_from_slice(&crc.to_be_bytes());
    }
    out.extend_from_slice(&p.tail);
    out
}

pub fn build(chunks: Vec<Chunk>) -> Vec<u8> {
    serialize(&Parsed {
        sig: SIG.to_vec(),
        chunks,
        tail: Vec::new(),
    })
}

pub fn ihdr(width: u32, height: u32, depth: u8, ctype: u8, interlace: u8) -> Chunk {
    let mut d = Vec::new();
    d.extend_from_slice(&width.to_be_bytes());
    d.extend_from_slice(&height.to_be_bytes());
    d.extend_from_slice(&[depth, ctype, 0, 0, interlace]);
    Chunk::new(b"IHDR", d)
}

/// Concatenated IDAT payload and the index of the first IDAT chunk (if any).
pub fn idat_stream(p: &Parsed) -> (Vec<u8>, Option<usize>) {
    let mut v = Vec::new();
    let mut first = None;
    for (i, c) in p.chunks.iter().enumerate() {
        if c.is(b"IDAT") {
            first.get_or_insert(i);
            v.extend_from_slice(&c.data);
        }
    }
    (v, first)
}

/// Replace all IDAT chunks by new ones carrying `stream`, split in pieces of at most `piece` bytes (0 = one chunk).
pub fn set_idat_stream(p: &mut Parsed, stream: &[u8], piece: usize) {
    let (_, first) = idat_stream(p);
    let at = match first {
        Some(i) => i,
        None => {
            let n = p
                .chunks
                .iter()
                .position(|c| c.is(b"IEND"))
                .unwrap_or(p.chunks.len());
            n
        }
    };
    let mut kept = Vec::new();
    let mut inserted = false;
    for (i, c) in p.chunks.drain(..).enumerate() {
        if c.is(b"IDAT") {
            continue;
        }
        if i >= at && !inserted {
            push_idats(&mut kept, stream, piece);
            inserted = true;
        }
        kept.push(c);
    }
    if !inserted {
        push_idats(&mut kept, stream, piece);
    }
    p.chunks = kept;
}

fn push_idats(v: &mut Vec<Chunk>, stream: &[u8], piece: usize) {
    if piece == 0 || stream.len() <= piece {
        v.push(Chunk::new(b"IDAT", stream.to_vec()));
    } else {
        for part in stream.chunks(piece) {
            v.push(Chunk::new(b"IDAT", part.to_vec()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_known() {
        assert_eq!(crc32(b"IEND"), 0xae42_6082);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
    }

    #[test]
    fn roundtrip() {
        let png = build(vec![
            ihdr(1, 1, 8, 0, 0),
            Chunk::new(b"IDAT", zlib_stored(&[0, 7])),
            Chunk::new(b"IEND", vec![]),
        ]);
        let p = parse(&png);
        assert_eq!(p.chunks.len(), 3);
        assert!(p.tail.is_empty());
        assert_eq!(serialize(&p), png);
    }
}
