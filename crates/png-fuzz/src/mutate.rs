//! Mutation of PNG files: raw byte mutations, chunk-aware mutations, chunk-body mutations and zlib-stream mutations,
//! and splicing of two files. Everything is driven by the caller's [`Rng`] so a case replays exactly.

use crate::pngfile::*;
use crate::prng::Rng;
use crate::synth::{ancillary_body, ANCILLARY};

/// Names of the mutation steps applied to a case (for the findings log).
pub type Trace = Vec<&'static str>;

fn raw_bitflip(rng: &mut Rng, b: &mut [u8]) {
    if b.is_empty() {
        return;
    }
    for _ in 0..1 + rng.below(3) {
        let i = rng.below(b.len());
        b[i] ^= 1 << rng.below(8);
    }
}

fn raw_replace(rng: &mut Rng, b: &mut [u8]) {
    if b.is_empty() {
        return;
    }
    for _ in 0..1 + rng.below(4) {
        let i = rng.below(b.len());
        b[i] = match rng.below(4) {
            0 => 0,
            1 => 0xff,
            _ => rng.byte(),
        };
    }
}

fn raw_insert_delete(rng: &mut Rng, b: &mut Vec<u8>) {
    if b.is_empty() || rng.chance(1, 2) {
        let i = rng.below(b.len() + 1);
        let n = 1 + rng.below(8);
        let ins = rng.bytes(n);
        b.splice(i..i, ins);
    } else {
        let i = rng.below(b.len());
        let n = (1 + rng.below(8)).min(b.len() - i);
        b.drain(i..i + n);
    }
}

fn truncate_raw(rng: &mut Rng, b: &mut Vec<u8>) {
    if b.is_empty() {
        return;
    }
    let n = match rng.below(3) {
        0 => rng.below(b.len()),
        1 => b.len().saturating_sub(1 + rng.below(16)),
        _ => rng.below(60).min(b.len()),
    };
    b.truncate(n);
}

fn pick_chunk(rng: &mut Rng, p: &Parsed) -> Option<usize> {
    if p.chunks.is_empty() {
        None
    } else {
        Some(rng.below(p.chunks.len()))
    }
}

fn find(p: &Parsed, ty: &[u8; 4]) -> Vec<usize> {
    p.chunks
        .iter()
        .enumerate()
        .filter(|(_, c)| c.is(ty))
        .map(|(i, _)| i)
        .collect()
}

fn corrupt_length(rng: &mut Rng, p: &mut Parsed) {
    if let Some(i) = pick_chunk(rng, p) {
        let real = p.chunks[i].data.len() as u32;
        p.chunks[i].len_override = Some(match rng.below(6) {
            0 => real.wrapping_add(1),
            1 => real.wrapping_sub(1),
            2 => real.wrapping_add(1 + rng.below(64) as u32),
            3 => 0x7fff_ffff,
            4 => 0xffff_ffff,
            _ => rng.interesting_u32(),
        });
    }
}

fn corrupt_crc(rng: &mut Rng, p: &mut Parsed) {
    if let Some(i) = pick_chunk(rng, p) {
        p.chunks[i].crc_override = Some(rng.u32());
    }
}

fn corrupt_type(rng: &mut Rng, p: &mut Parsed) {
    if let Some(i) = pick_chunk(rng, p) {
        let k = rng.below(4);
        let c = &mut p.chunks[i];
        match rng.below(3) {
            0 => c.ty[k] ^= 0x20, // case bit: critical/ancillary, private, reserved, safe-to-copy
            1 => c.ty[k] = rng.byte(),
            _ => c.ty = **rng.pick(ANCILLARY),
        }
    }
}

fn duplicate_chunk(rng: &mut Rng, p: &mut Parsed) {
    if let Some(i) = pick_chunk(rng, p) {
        let c = p.chunks[i].clone();
        let at = if rng.chance(1, 2) {
            i + 1
        } else {
            rng.below(p.chunks.len() + 1)
        };
        p.chunks.insert(at, c);
    }
}

fn delete_chunk(rng: &mut Rng, p: &mut Parsed) {
    if let Some(i) = pick_chunk(rng, p) {
        p.chunks.remove(i);
    }
}

fn reorder_chunks(rng: &mut Rng, p: &mut Parsed) {
    if p.chunks.len() >= 2 {
        let (a, b) = (rng.below(p.chunks.len()), rng.below(p.chunks.len()));
        p.chunks.swap(a, b);
    }
}

fn garbage_between(rng: &mut Rng, p: &mut Parsed, ctype: u8, depth: u8) {
    let at = rng.below(p.chunks.len() + 1);
    let c = match rng.below(3) {
        0 => {
            let ty = rng.pick(ANCILLARY);
            {
                let np = 1 + rng.below(256);
                Chunk::new(ty, ancillary_body(rng, ty, ctype, depth, np))
            }
        }
        1 => {
            let ty = [rng.byte(), rng.byte(), rng.byte(), rng.byte()];
            Chunk::new(&ty, rng.rbytes(40))
        }
        _ => {
            let mut c = Chunk::new(b"juNk", rng.rbytes(40));
            c.ty[rng.below(4)] ^= 0x20 * rng.below(2) as u8;
            c
        }
    };
    p.chunks.insert(at, c);
    if rng.chance(1, 5) {
        // raw bytes that are not a chunk at all
        let n = 1 + rng.below(20);
        let g = rng.bytes(n);
        let mut s = serialize(p);
        let pos = rng.below(s.len() + 1);
        s.splice(pos..pos, g);
        *p = parse(&s);
    }
}

fn header_of(p: &Parsed) -> (u8, u8) {
    match p.chunks.first() {
        Some(c) if c.is(b"IHDR") && c.data.len() >= 13 => (c.data[9], c.data[8]),
        _ => (2, 8),
    }
}

fn mutate_ihdr(rng: &mut Rng, p: &mut Parsed) {
    let Some(i) = find(p, b"IHDR").first().copied() else {
        return;
    };
    let d = &mut p.chunks[i].data;
    if d.len() < 13 {
        d.resize(13, 0);
    }
    match rng.below(9) {
        0 => d[0..4].copy_from_slice(&rng.interesting_u32().to_be_bytes()),
        1 => d[4..8].copy_from_slice(&rng.interesting_u32().to_be_bytes()),
        2 => d[8] = *rng.pick(&[0, 1, 2, 3, 4, 8, 15, 16, 17, 255]),
        3 => d[9] = *rng.pick(&[0, 1, 2, 3, 4, 5, 6, 7, 255]),
        4 => d[10] = rng.byte(),
        5 => d[11] = *rng.pick(&[0, 1, 64, 255]),
        6 => d[12] = *rng.pick(&[0, 1, 2, 255]),
        7 => {
            // small plausible dimension change keeps the file mostly decodable
            let w = u32::from_be_bytes([d[0], d[1], d[2], d[3]]);
            let nw = (w as i64 + rng.range(-3, 3)).clamp(0, 1 << 20) as u32;
            d[0..4].copy_from_slice(&nw.to_be_bytes());
        }
        _ => {
            let n = *rng.pick(&[0usize, 5, 12, 14, 20, 40]);
            d.resize(n, 0);
        }
    }
}

fn mutate_palette(rng: &mut Rng, p: &mut Parsed) {
    let idx = find(p, b"PLTE");
    if let Some(&i) = idx.first() {
        let d = &mut p.chunks[i].data;
        match rng.below(5) {
            0 => {
                let n = *rng.pick(&[0usize, 1, 2, 3, 4, 255, 256, 257, 258, 300, 768, 771]);
                d.resize(n * 3, 0x55);
            }
            1 => d.truncate(d.len().saturating_sub(1 + rng.below(2))),
            2 => d.push(rng.byte()),
            3 => {
                let n = d.len() / 3 * 3;
                d.truncate(n);
                let k = rng.below(40);
                d.truncate(k * 3);
            }
            _ => {
                if !d.is_empty() {
                    let k = rng.below(d.len());
                    d[k] = rng.byte();
                }
            }
        }
    } else {
        // add one with a random size
        let n = *rng.pick(&[0usize, 1, 2, 4, 16, 256, 257]);
        let at = find(p, b"IDAT").first().copied().unwrap_or(p.chunks.len());
        p.chunks.insert(at, Chunk::new(b"PLTE", rng.bytes(n * 3)));
    }
}

fn mutate_body_bytes(rng: &mut Rng, d: &mut Vec<u8>) {
    match rng.below(8) {
        0 => d.clear(),
        1 => {
            let n = rng.below(d.len() + 1);
            d.truncate(n);
        }
        2 => {
            let extra = rng.rbytes1(8);
            d.extend(extra);
        }
        3 => {
            if !d.is_empty() {
                let i = rng.below(d.len());
                d[i] = *rng.pick(&[0u8, 1, 0x7f, 0x80, 0xff]);
            }
        }
        4 => {
            if !d.is_empty() {
                let i = rng.below(d.len());
                d[i] ^= 1 << rng.below(8);
            }
        }
        5 => {
            // overwrite a 32-bit field with a boundary value
            if d.len() >= 4 {
                let i = rng.below(d.len() - 3);
                d[i..i + 4].copy_from_slice(&rng.interesting_u32().to_be_bytes());
            }
        }
        6 => {
            // overwrite a 16-bit field
            if d.len() >= 2 {
                let i = rng.below(d.len() - 1);
                d[i..i + 2].copy_from_slice(&(rng.interesting_u32() as u16).to_be_bytes());
            }
        }
        _ => {
            // replace a NUL separator or insert one
            if let Some(i) = d.iter().position(|&b| b == 0) {
                d[i] = rng.byte();
            } else if !d.is_empty() {
                let i = rng.below(d.len());
                d[i] = 0;
            }
        }
    }
}

/// Mutate (or create) an ancillary chunk's body.
fn mutate_ancillary(rng: &mut Rng, p: &mut Parsed) {
    let (ctype, depth) = header_of(p);
    let ty: &[u8; 4] = if rng.chance(2, 3) {
        // prefer a chunk type that is present
        let present: Vec<usize> = (0..p.chunks.len())
            .filter(|&i| !p.chunks[i].is(b"IDAT") && !p.chunks[i].is(b"IHDR"))
            .collect();
        if present.is_empty() {
            *rng.pick(ANCILLARY)
        } else {
            let i = *rng.pick(&present);
            let t = p.chunks[i].ty;
            mutate_body_bytes(rng, &mut p.chunks[i].data);
            if rng.chance(1, 4) {
                mutate_body_bytes(rng, &mut p.chunks[i].data);
            }
            p.chunks[i].crc_override = if rng.chance(1, 12) {
                Some(rng.u32())
            } else {
                None
            };
            let _ = t;
            return;
        }
    } else {
        *rng.pick(ANCILLARY)
    };
    let np = 1 + rng.below(256);
    let mut body = ancillary_body(rng, ty, ctype, depth, np);
    if rng.chance(2, 3) {
        mutate_body_bytes(rng, &mut body);
    }
    let at = if rng.chance(1, 2) {
        find(p, b"IDAT").first().copied().unwrap_or(p.chunks.len())
    } else {
        rng.below(p.chunks.len() + 1)
    };
    p.chunks.insert(at, Chunk::new(ty, body));
}

/// Mutations of a zlib stream (also used on the zlib part of zTXt/iCCP/iTXt).
fn mutate_zstream(rng: &mut Rng, z: &mut Vec<u8>) {
    if z.len() < 2 {
        z.extend(rng.bytes(2));
        return;
    }
    match rng.below(11) {
        0 => {
            // bad adler
            let n = z.len();
            if n >= 4 {
                let k = n - 1 - rng.below(4);
                z[k] ^= 1 << rng.below(8);
            }
        }
        1 => {
            // bad window size: CINFO > 7 or a varying one (keeping FCHECK valid half the time)
            let cinfo = *rng.pick(&[0u8, 1, 4, 6, 7, 8, 15]);
            z[0] = (cinfo << 4) | (z[0] & 0x0f);
            if rng.chance(1, 2) {
                fix_fcheck(z);
            }
        }
        2 => {
            // bad method
            z[0] = (z[0] & 0xf0) | *rng.pick(&[0u8, 1, 7, 9, 15]);
            fix_fcheck(z);
        }
        3 => {
            // preset dictionary flag
            z[1] |= 0x20;
            if rng.chance(1, 2) {
                fix_fcheck(z);
            }
        }
        4 => {
            // bad FCHECK
            z[1] ^= 1 << rng.below(5);
        }
        5 => {
            // extra data after the stream
            let extra = rng.rbytes1(20);
            z.extend(extra);
        }
        6 => {
            let n = rng.below(z.len());
            z.truncate(n);
        }
        7 => {
            let i = 2 + rng.below(z.len() - 2);
            if i < z.len() {
                z[i] ^= 1 << rng.below(8);
            }
        }
        8 => {
            // wrong stored-block length complement
            if z.len() > 8 && z[2] & 6 == 0 {
                z[5] ^= 1;
            }
        }
        9 => {
            // remove the adler trailer only
            let n = z.len().saturating_sub(4);
            z.truncate(n);
        }
        _ => {
            // append a second stream
            let extra = zlib_stored(&rng.rbytes(10));
            z.extend(extra);
        }
    }
}

fn fix_fcheck(z: &mut [u8]) {
    let v = (z[0] as u32) << 8 | (z[1] as u32 & 0xe0);
    z[1] = (z[1] & 0xe0) | ((31 - v % 31) % 31) as u8;
}

fn mutate_idat_stream(rng: &mut Rng, p: &mut Parsed) {
    let (mut z, _) = idat_stream(p);
    if z.is_empty() {
        return;
    }
    mutate_zstream(rng, &mut z);
    let piece = if rng.chance(1, 3) {
        1 + rng.below(64)
    } else {
        0
    };
    set_idat_stream(p, &z, piece);
}

/// Mutate the zlib stream embedded in a zTXt/iCCP/iTXt body.
fn mutate_text_zstream(rng: &mut Rng, p: &mut Parsed) {
    let cands: Vec<usize> = (0..p.chunks.len())
        .filter(|&i| p.chunks[i].is(b"zTXt") || p.chunks[i].is(b"iCCP") || p.chunks[i].is(b"iTXt"))
        .collect();
    let Some(&i) = (if cands.is_empty() {
        None
    } else {
        Some(rng.pick(&cands))
    }) else {
        // none present: create an iCCP / zTXt with a mutated stream
        let ty = if rng.chance(1, 2) { b"iCCP" } else { b"zTXt" };
        let (ctype, depth) = header_of(p);
        let mut body = ancillary_body(rng, ty, ctype, depth, 0);
        if let Some(k) = body.iter().position(|&b| b == 0) {
            let mut z = body.split_off(k + 2);
            mutate_zstream(rng, &mut z);
            body.extend(z);
        }
        let at = find(p, b"IDAT").first().copied().unwrap_or(p.chunks.len());
        p.chunks.insert(at, Chunk::new(ty, body));
        return;
    };
    let is_itxt = p.chunks[i].ty == *b"iTXt";
    let d = &mut p.chunks[i].data;
    // find the stream start: after the keyword NUL (+ method byte); iTXt has more fields
    let start = if let Some(k) = d.iter().position(|&b| b == 0) {
        if is_itxt {
            let d = &p.chunks[i].data;
            let mut pos = k + 3; // flag, method
            for _ in 0..2 {
                match d.get(pos..).and_then(|s| s.iter().position(|&b| b == 0)) {
                    Some(q) => pos += q + 1,
                    None => {
                        pos = d.len();
                        break;
                    }
                }
            }
            pos.min(d.len())
        } else {
            (k + 2).min(d.len())
        }
    } else {
        0
    };
    let d = &mut p.chunks[i].data;
    let mut z = d.split_off(start);
    mutate_zstream(rng, &mut z);
    d.extend(z);
}

fn truncate_at_chunk(rng: &mut Rng, p: &mut Parsed) {
    if p.chunks.is_empty() {
        return;
    }
    let keep = rng.below(p.chunks.len() + 1);
    p.chunks.truncate(keep);
    p.tail.clear();
    if rng.chance(1, 2) {
        // cut inside the next chunk header: leave a few bytes of a chunk
        p.tail = rng.rbytes(12);
    }
}

/// Splice: head of `a` (up to a chunk boundary) and tail of `b`.
pub fn splice(rng: &mut Rng, a: &[u8], b: &[u8]) -> Vec<u8> {
    let (pa, pb) = (parse(a), parse(b));
    let ia = rng.below(pa.chunks.len() + 1);
    let ib = rng.below(pb.chunks.len() + 1);
    let mut out = Parsed {
        sig: pa.sig.clone(),
        chunks: pa.chunks[..ia].to_vec(),
        tail: Vec::new(),
    };
    out.chunks.extend_from_slice(&pb.chunks[ib..]);
    if rng.chance(1, 4) {
        // raw splice at arbitrary offsets
        let x = rng.below(a.len() + 1);
        let y = rng.below(b.len() + 1);
        let mut v = a[..x].to_vec();
        v.extend_from_slice(&b[y..]);
        return v;
    }
    serialize(&out)
}

/// Apply 1..=3 random mutation steps to `base` (and sometimes splice with `other`).
pub fn mutate(rng: &mut Rng, base: &[u8], other: &[u8]) -> (Vec<u8>, Trace) {
    let mut trace: Trace = Vec::new();
    let mut cur = base.to_vec();
    if rng.chance(1, 14) {
        cur = splice(rng, base, other);
        trace.push("splice");
    }
    // Mostly single-step mutants: stacked mutations break the header or the zlib stream early and every session then
    // ends in the same first error, leaving the later stages (transforms, ancillary chunks, write) unexercised.
    let steps = if rng.chance(3, 5) {
        1
    } else {
        2 + rng.below(2)
    };
    for _ in 0..steps {
        let which = rng.below(28);
        // raw mutations work on the serialized bytes; chunk mutations on the parsed form
        let raw = matches!(which, 0..=3);
        if raw {
            match which {
                0 => {
                    raw_bitflip(rng, &mut cur);
                    trace.push("bitflip");
                }
                1 => {
                    raw_replace(rng, &mut cur);
                    trace.push("byte-replace");
                }
                2 => {
                    raw_insert_delete(rng, &mut cur);
                    trace.push("insert-delete");
                }
                _ => {
                    truncate_raw(rng, &mut cur);
                    trace.push("truncate-raw");
                }
            }
            continue;
        }
        let mut p = parse(&cur);
        let (ctype, depth) = header_of(&p);
        match which {
            4 => {
                corrupt_length(rng, &mut p);
                trace.push("corrupt-length");
            }
            5 => {
                corrupt_crc(rng, &mut p);
                trace.push("corrupt-crc");
            }
            6 => {
                corrupt_type(rng, &mut p);
                trace.push("corrupt-type");
            }
            7 => {
                duplicate_chunk(rng, &mut p);
                trace.push("dup-chunk");
            }
            8 => {
                delete_chunk(rng, &mut p);
                trace.push("del-chunk");
            }
            9 => {
                reorder_chunks(rng, &mut p);
                trace.push("reorder");
            }
            10 => {
                truncate_at_chunk(rng, &mut p);
                trace.push("truncate-chunk");
            }
            11 => {
                garbage_between(rng, &mut p, ctype, depth);
                trace.push("garbage-between");
            }
            12..=14 => {
                mutate_ihdr(rng, &mut p);
                trace.push("ihdr");
            }
            15 | 16 => {
                mutate_palette(rng, &mut p);
                trace.push("palette");
            }
            17..=20 => {
                mutate_ancillary(rng, &mut p);
                trace.push("ancillary");
            }
            21 | 22 => {
                mutate_idat_stream(rng, &mut p);
                trace.push("idat-zstream");
            }
            23 | 24 => {
                mutate_text_zstream(rng, &mut p);
                trace.push("text-zstream");
            }
            25 => {
                // lengthen/shorten image data: change the number of rows the stream carries
                let (mut z, _) = idat_stream(&p);
                if z.len() > 8 {
                    let cut = rng.below(z.len() - 6);
                    z.drain(2 + cut / 2..2 + cut / 2 + 1);
                }
                set_idat_stream(&mut p, &z, 0);
                trace.push("idat-byte-delete");
            }
            26 => {
                // make the IDAT valid zlib of the wrong amount of data
                let (ctype, depth) = header_of(&p);
                let (w, h, il) = match p.chunks.first() {
                    Some(c) if c.is(b"IHDR") && c.data.len() >= 13 => (
                        u32::from_be_bytes([c.data[0], c.data[1], c.data[2], c.data[3]]),
                        u32::from_be_bytes([c.data[4], c.data[5], c.data[6], c.data[7]]),
                        c.data[12],
                    ),
                    _ => (1, 1, 0),
                };
                if w < 4096
                    && h < 4096
                    && matches!(ctype, 0 | 2 | 3 | 4 | 6)
                    && matches!(depth, 1 | 2 | 4 | 8 | 16)
                {
                    let mut raw = crate::synth::image_data(rng, w, h, depth, ctype, il.min(1), 256);
                    match rng.below(3) {
                        0 => raw.truncate(rng.below(raw.len() + 1)),
                        1 => raw.extend(rng.rbytes1(30)),
                        _ => {
                            if !raw.is_empty() {
                                let i = rng.below(raw.len());
                                raw[i] = rng.byte(); // may also break a filter byte
                            }
                        }
                    }
                    set_idat_stream(
                        &mut p,
                        &zlib_stored(&raw),
                        if rng.chance(1, 3) {
                            1 + rng.below(50)
                        } else {
                            0
                        },
                    );
                }
                trace.push("idat-rewrite");
            }
            _ => {
                // chunk-body mutation of a random existing chunk (any type)
                if let Some(i) = pick_chunk(rng, &p) {
                    if !p.chunks[i].is(b"IDAT") {
                        mutate_body_bytes(rng, &mut p.chunks[i].data);
                    }
                }
                trace.push("body");
            }
        }
        cur = serialize(&p);
    }
    (cur, trace)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::synth_png;

    #[test]
    fn mutate_is_deterministic_and_changes() {
        let mut r = Rng::new(1);
        let base = synth_png(&mut r);
        let other = synth_png(&mut r);
        let mut changed = 0;
        for case in 0..300 {
            let mut a = Rng::for_case(7, case);
            let mut b = Rng::for_case(7, case);
            let (x, _) = mutate(&mut a, &base, &other);
            let (y, _) = mutate(&mut b, &base, &other);
            assert_eq!(x, y);
            if x != base {
                changed += 1;
            }
        }
        assert!(changed > 250, "only {changed} of 300 mutated");
    }
}
