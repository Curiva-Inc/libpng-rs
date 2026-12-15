//! Synthetic PNG generation (valid or nearly valid files with a rich set of ancillary chunks) and
//! structured chunk-body templates, used both as corpus entries and as chunk bodies for the mutators.

use crate::pngfile::*;
use crate::prng::Rng;

pub const ANCILLARY: &[&[u8; 4]] = &[
    b"gAMA", b"cHRM", b"sRGB", b"iCCP", b"cICP", b"mDCV", b"cLLI", b"sBIT", b"bKGD", b"hIST",
    b"pHYs", b"oFFs", b"pCAL", b"sCAL", b"sPLT", b"tEXt", b"zTXt", b"iTXt", b"eXIf", b"tIME",
    b"tRNS", b"PLTE", b"juNk", b"vpAg",
];

pub fn channels(ctype: u8) -> usize {
    match ctype {
        0 => 1,
        2 => 3,
        3 => 1,
        4 => 2,
        6 => 4,
        _ => 1,
    }
}

pub fn rowbytes(width: u32, depth: u8, ctype: u8) -> usize {
    let pd = depth as usize * channels(ctype);
    (width as usize * pd).div_ceil(8)
}

/// Row geometry of each Adam7 pass: (width, height) (zero-size passes omitted).
pub fn adam7(width: u32, height: u32) -> Vec<(u32, u32)> {
    const XS: [u32; 7] = [0, 4, 0, 2, 0, 1, 0];
    const XI: [u32; 7] = [8, 8, 4, 4, 2, 2, 1];
    const YS: [u32; 7] = [0, 0, 4, 0, 2, 0, 1];
    const YI: [u32; 7] = [8, 8, 8, 4, 4, 2, 2];
    let mut v = Vec::new();
    for p in 0..7 {
        let w = if width > XS[p] {
            (width - XS[p]).div_ceil(XI[p])
        } else {
            0
        };
        let h = if height > YS[p] {
            (height - YS[p]).div_ceil(YI[p])
        } else {
            0
        };
        if w > 0 && h > 0 {
            v.push((w, h));
        }
    }
    v
}

fn valid_depth(rng: &mut Rng, ctype: u8) -> u8 {
    match ctype {
        0 => *rng.pick(&[1, 2, 4, 8, 16]),
        3 => *rng.pick(&[1, 2, 4, 8]),
        _ => *rng.pick(&[8, 16]),
    }
}

/// Raw (filtered) image data of a valid image: random pixels, filter type chosen per row.
pub fn image_data(
    rng: &mut Rng,
    width: u32,
    height: u32,
    depth: u8,
    ctype: u8,
    interlace: u8,
    npal: usize,
) -> Vec<u8> {
    let mut out = Vec::new();
    let passes: Vec<(u32, u32)> = if interlace == 1 {
        adam7(width, height)
    } else {
        vec![(width, height)]
    };
    for (w, h) in passes {
        let rb = rowbytes(w, depth, ctype);
        for _ in 0..h {
            out.push(rng.below(5) as u8);
            for _ in 0..rb {
                let mut b = rng.byte();
                if ctype == 3 && depth == 8 {
                    b = rng.below(npal.max(1)) as u8;
                }
                out.push(b);
            }
        }
    }
    out
}

fn text_key(rng: &mut Rng) -> Vec<u8> {
    let names: &[&[u8]] = &[
        b"Title",
        b"Author",
        b"Comment",
        b"Software",
        b"Description",
        b"Raw profile type exif",
    ];
    let mut k = rng.pick(names).to_vec();
    if rng.chance(1, 8) {
        k.push(b' ');
        k.extend_from_slice(
            &rng.rbytes(4)
                .iter()
                .map(|b| b'a' + b % 26)
                .collect::<Vec<_>>(),
        );
    }
    k
}

fn text_body(rng: &mut Rng) -> Vec<u8> {
    let n = rng.below(60);
    (0..n).map(|_| 32 + rng.below(90) as u8).collect()
}

/// A plausible ICC profile (valid header, no tags): enough to pass most of libpng's checks.
pub fn icc_profile(rng: &mut Rng, gray: bool) -> Vec<u8> {
    let extra = rng.below(40) * 4;
    let len = 132 + extra;
    let mut p = vec![0u8; len];
    p[0..4].copy_from_slice(&(len as u32).to_be_bytes());
    p[8..12].copy_from_slice(&0x0210_0000u32.to_be_bytes());
    p[12..16].copy_from_slice(b"mntr");
    p[16..20].copy_from_slice(if gray { b"GRAY" } else { b"RGB " });
    p[20..24].copy_from_slice(b"XYZ ");
    p[24..26].copy_from_slice(&2020u16.to_be_bytes());
    p[26..28].copy_from_slice(&1u16.to_be_bytes());
    p[28..30].copy_from_slice(&1u16.to_be_bytes());
    p[36..40].copy_from_slice(b"acsp");
    p[68..72].copy_from_slice(&0x0000_f6d6u32.to_be_bytes());
    p[72..76].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    p[76..80].copy_from_slice(&0x0000_d32du32.to_be_bytes());
    for b in p[132..].iter_mut() {
        *b = rng.byte();
    }
    p
}

/// A mostly valid body for the ancillary chunk `ty` of an image of colour type `ctype`/`depth` with `npal` entries.
pub fn ancillary_body(rng: &mut Rng, ty: &[u8; 4], ctype: u8, depth: u8, npal: usize) -> Vec<u8> {
    let be32 = |v: u32| v.to_be_bytes().to_vec();
    let be16 = |v: u16| v.to_be_bytes().to_vec();
    match ty {
        b"gAMA" => be32(*rng.pick(&[45455u32, 100000, 22727, 0, 1, 220000])),
        b"cHRM" => {
            let base = [31270u32, 32900, 64000, 33000, 30000, 60000, 15000, 6000];
            let mut v = Vec::new();
            for (i, b) in base.iter().enumerate() {
                let x = if rng.chance(1, 6) {
                    rng.below(100000) as u32
                } else {
                    *b
                };
                let _ = i;
                v.extend(be32(x));
            }
            v
        }
        b"sRGB" => vec![rng.below(5) as u8],
        b"iCCP" => {
            let mut v = text_key(rng);
            v.push(0);
            v.push(0);
            let prof = icc_profile(rng, ctype == 0 || ctype == 4);
            v.extend(zlib_stored(&prof));
            v
        }
        b"cICP" => vec![
            *rng.pick(&[1u8, 9, 12, 0]),
            *rng.pick(&[1u8, 13, 16, 18, 0]),
            0,
            rng.below(2) as u8,
        ],
        b"mDCV" => {
            let mut v = Vec::new();
            for _ in 0..8 {
                v.extend(be16(rng.below(50000) as u16));
            }
            v.extend(be32(rng.below(100_000_000) as u32));
            v.extend(be32(rng.below(10000) as u32));
            v
        }
        b"cLLI" => {
            let mut v = be32(rng.below(1_000_000) as u32);
            v.extend(be32(rng.below(1_000_000) as u32));
            v
        }
        b"sBIT" => {
            let n = match ctype {
                0 => 1,
                2 | 3 => 3,
                4 => 2,
                _ => 4,
            };
            let maxd = if ctype == 3 { 8 } else { depth.max(1) };
            (0..n).map(|_| 1 + rng.below(maxd as usize) as u8).collect()
        }
        b"bKGD" => match ctype {
            3 => vec![rng.below(npal.max(1)) as u8],
            0 | 4 => be16(rng.below(1 << depth.min(16)) as u16),
            _ => {
                let mut v = Vec::new();
                for _ in 0..3 {
                    v.extend(be16(rng.below(1 << depth.min(16)) as u16));
                }
                v
            }
        },
        b"hIST" => {
            let mut v = Vec::new();
            for _ in 0..npal {
                v.extend(be16(rng.u32() as u16));
            }
            v
        }
        b"pHYs" => {
            let mut v = be32(rng.below(20000) as u32);
            v.extend(be32(rng.below(20000) as u32));
            v.push(rng.below(3) as u8);
            v
        }
        b"oFFs" => {
            let mut v = be32(rng.u32());
            v.extend(be32(rng.u32()));
            v.push(rng.below(3) as u8);
            v
        }
        b"pCAL" => {
            let ty = rng.below(4) as u8;
            let np = [2usize, 3, 3, 4][ty as usize];
            let mut v = b"purpose".to_vec();
            v.push(0);
            v.extend(be32(0));
            v.extend(be32(rng.below(100000) as u32 + 1));
            v.push(ty);
            v.push(np as u8);
            v.extend_from_slice(b"unit");
            for i in 0..np {
                v.push(0);
                v.extend_from_slice(format!("{}.{}", i + 1, rng.below(100)).as_bytes());
            }
            v
        }
        b"sCAL" => {
            let mut v = vec![1 + rng.below(2) as u8];
            v.extend_from_slice(format!("{}.{}", rng.below(10), rng.below(100)).as_bytes());
            v.push(0);
            v.extend_from_slice(format!("{}.{}", rng.below(10), rng.below(100)).as_bytes());
            v
        }
        b"sPLT" => {
            let d: u8 = if rng.chance(1, 2) { 8 } else { 16 };
            let mut v = text_key(rng);
            v.push(0);
            v.push(d);
            let n = rng.below(5);
            for _ in 0..n {
                if d == 8 {
                    v.extend((0..4).map(|_| rng.byte()));
                } else {
                    v.extend((0..4).flat_map(|_| be16(rng.u32() as u16)));
                }
                v.extend(be16(rng.u32() as u16));
            }
            v
        }
        b"tEXt" => {
            let mut v = text_key(rng);
            v.push(0);
            v.extend(text_body(rng));
            v
        }
        b"zTXt" => {
            let mut v = text_key(rng);
            v.push(0);
            v.push(0);
            v.extend(zlib_stored(&text_body(rng)));
            v
        }
        b"iTXt" => {
            let mut v = text_key(rng);
            v.push(0);
            let compressed = rng.chance(1, 2);
            v.push(compressed as u8);
            v.push(0);
            v.extend_from_slice(*rng.pick(&[&b"en"[..], b"", b"de-DE"]));
            v.push(0);
            v.extend_from_slice(*rng.pick(&[&b"Titel"[..], b""]));
            v.push(0);
            let body = text_body(rng);
            if compressed {
                v.extend(zlib_stored(&body));
            } else {
                v.extend(body);
            }
            v
        }
        b"eXIf" => {
            let mut v = if rng.chance(1, 2) {
                b"MM\0*".to_vec()
            } else {
                b"II*\0".to_vec()
            };
            v.extend(rng.rbytes(30));
            v
        }
        b"tIME" => {
            let mut v = be16(*rng.pick(&[2026u16, 1999, 0, 65535]));
            v.extend_from_slice(&[
                1 + rng.below(13) as u8,
                1 + rng.below(32) as u8,
                rng.below(25) as u8,
                rng.below(61) as u8,
                rng.below(62) as u8,
            ]);
            v
        }
        b"tRNS" => match ctype {
            0 => be16(rng.below(1 << depth.min(16)) as u16),
            2 => (0..3)
                .flat_map(|_| be16(rng.below(1 << depth.min(16)) as u16))
                .collect(),
            3 => (0..rng.below(npal + 1)).map(|_| rng.byte()).collect(),
            _ => rng.rbytes(8),
        },
        b"PLTE" => (0..npal * 3).map(|_| rng.byte()).collect(),
        _ => rng.rbytes(20),
    }
}

/// A synthetic image: random valid header and data, plus a random subset of ancillary chunks (with valid bodies),
/// placed before or after PLTE/IDAT as the spec wants (mostly).
pub fn synth_png(rng: &mut Rng) -> Vec<u8> {
    let ctype = *rng.pick(&[0u8, 2, 3, 4, 6]);
    let depth = valid_depth(rng, ctype);
    let wmax = if rng.chance(1, 8) { 70 } else { 20 };
    let hmax = if rng.chance(1, 8) { 40 } else { 14 };
    let width = 1 + rng.below(wmax) as u32;
    let height = 1 + rng.below(hmax) as u32;
    let interlace = rng.below(2) as u8;
    let npal = if ctype == 3 {
        1 + rng.below(1usize << depth.min(8))
    } else {
        0
    };
    let mut chunks = vec![ihdr(width, height, depth, ctype, interlace)];
    let mut pre = Vec::new();
    let mut post = Vec::new();
    for t in ANCILLARY {
        if rng.chance(1, 3) {
            match *t {
                b"PLTE" => {
                    if ctype == 3 || (ctype == 2 || ctype == 6) && rng.chance(1, 4) {
                        continue;
                    }
                }
                b"hIST" | b"bKGD" | b"tRNS" | b"sBIT" => {}
                _ => {}
            }
            let np = if ctype == 3 { npal } else { 1 + rng.below(256) };
            let body = ancillary_body(rng, t, ctype, depth, np);
            let c = Chunk::new(t, body);
            match *t {
                b"tIME" | b"tEXt" | b"zTXt" | b"iTXt" | b"eXIf" if rng.chance(1, 2) => post.push(c),
                b"hIST" | b"bKGD" | b"tRNS" | b"PLTE" => {}
                _ => pre.push(c),
            }
        }
    }
    chunks.extend(pre);
    if ctype == 3 {
        chunks.push(Chunk::new(
            b"PLTE",
            (0..npal * 3).map(|_| rng.byte()).collect(),
        ));
    } else if (ctype == 2 || ctype == 6) && rng.chance(1, 4) {
        let n = 1 + rng.below(256);
        chunks.push(Chunk::new(
            b"PLTE",
            (0..n * 3).map(|_| rng.byte()).collect(),
        ));
    }
    for t in [b"tRNS", b"bKGD", b"hIST"] {
        if rng.chance(1, 3) && (t != b"hIST" || ctype == 3) {
            chunks.push(Chunk::new(t, ancillary_body(rng, t, ctype, depth, npal)));
        }
    }
    let raw = image_data(rng, width, height, depth, ctype, interlace, npal);
    let z = zlib_stored(&raw);
    let piece = if rng.chance(1, 3) {
        1 + rng.below(40)
    } else {
        0
    };
    let mut tmp = Parsed {
        sig: SIG.to_vec(),
        chunks: Vec::new(),
        tail: Vec::new(),
    };
    set_idat_stream(&mut tmp, &z, piece);
    chunks.extend(tmp.chunks);
    chunks.extend(post);
    chunks.push(Chunk::new(b"IEND", vec![]));
    build(chunks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synth_parses() {
        let mut r = Rng::new(9);
        for _ in 0..50 {
            let p = synth_png(&mut r);
            let q = parse(&p);
            assert!(q.tail.is_empty());
            assert!(q.chunks.first().unwrap().is(b"IHDR"));
            assert!(q.chunks.last().unwrap().is(b"IEND"));
        }
    }
}
