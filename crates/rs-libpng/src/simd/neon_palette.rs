//! Port of arm/palette_neon_intrinsics.c.
//!
//! The C code works on `png_ptr->palette` (always 256 zero-initialised entries) and `png_ptr->trans_alpha`;
//! here the `Vec`s may be shorter, entries past their end read as 0 (the calloc'd tail of the C arrays).
use crate::types::*;
use core::arch::aarch64::*;

fn pal(png: &Png, i: usize) -> [u8; 3] {
    png.palette
        .get(i)
        .map_or([0, 0, 0], |c| [c.red, c.green, c.blue])
}

/// C: palette_neon_intrinsics.c:png_riffle_palette_neon
///
/// Build an RGBA8 palette from the separate RGB and alpha palettes into `png.riffled_palette` (resized to
/// 256 * 4 bytes here; the C caller does the `png_malloc`).
pub fn png_riffle_palette_neon(png: &mut Png) {
    let num_trans = i32::from(png.num_trans);
    let mut riffled = std::mem::take(&mut png.riffled_palette);
    riffled.clear();
    riffled.resize(256 * 4, 0);

    // Initially black, opaque.
    // SAFETY: register-only intrinsics.
    let mut w = unsafe {
        uint8x16x4_t(
            vdupq_n_u8(0x00),
            vdupq_n_u8(0x00),
            vdupq_n_u8(0x00),
            vdupq_n_u8(0xff),
        )
    };

    // First, riffle the RGB colours into an RGBA8 palette.
    // The alpha component is set to opaque for now.
    let mut i = 0;
    while i < 256 {
        let mut src = [0u8; 48];
        for k in 0..16 {
            src[k * 3..k * 3 + 3].copy_from_slice(&pal(png, i + k));
        }
        // SAFETY: src is a 48-byte array (vld3q_u8 reads 48 bytes); the destination slice is exactly 64 bytes
        // (vst4q_u8 writes 64 bytes), indexed in bounds because riffled.len() == 1024 and i + 16 <= 256.
        unsafe {
            let v = vld3q_u8(src.as_ptr());
            w.0 = v.0;
            w.1 = v.1;
            w.2 = v.2;
            let dst = &mut riffled[i * 4..i * 4 + 64];
            vst4q_u8(dst.as_mut_ptr(), w);
        }
        i += 16;
    }

    // Fix up the missing transparency values.
    for i in 0..num_trans.max(0) as usize {
        riffled[i * 4 + 3] = png.trans_alpha.get(i).copied().unwrap_or(0);
    }
    png.riffled_palette = riffled;
}

/// C: palette_neon_intrinsics.c:png_do_expand_palette_rgba8_neon
///
/// Expands a palettized row into RGBA8. `ssp`/`ddp` are the C `png_bytepp` pointers as indices into `row`.
pub fn png_do_expand_palette_rgba8_neon(
    png: &Png,
    row_info: &RowInfo,
    row: &mut [u8],
    ssp: &mut isize,
    ddp: &mut isize,
) -> u32 {
    let row_width = row_info.width;
    const PIXELS_PER_CHUNK: u32 = 4;
    if row_width < PIXELS_PER_CHUNK || png.riffled_palette.len() < 256 * 4 {
        return 0;
    }

    // This function originally gets the last byte of the output row.
    // The NEON part writes forward from a given position, so we have
    // to seek this back by 4 pixels x 4 bytes.
    *ddp -= (PIXELS_PER_CHUNK * 4 - 1) as isize;

    let mut i: u32 = 0;
    while i + PIXELS_PER_CHUNK <= row_width {
        let sp = *ssp - i as isize;
        let dp = *ddp - i as isize * 4;
        // Defensive bounds (always satisfied for rows built by pngrtran.c).
        if sp < 3 || dp < 0 || dp as usize + 16 > row.len() || sp as usize >= row.len() {
            break;
        }
        let (sp, dp) = (sp as usize, dp as usize);
        let idx = [row[sp - 3], row[sp - 2], row[sp - 1], row[sp]];
        let mut e = [[0u8; 4]; 4];
        for (k, ix) in idx.iter().enumerate() {
            let o = usize::from(*ix) * 4;
            e[k].copy_from_slice(&png.riffled_palette[o..o + 4]);
        }
        let mut out = [0u8; 16];
        // SAFETY: e[k] are 4-byte arrays (loaded as u32 via a 4-byte array copy, no unaligned pointer cast);
        // out is a 16-byte array (vst1q_u8 writes 16 bytes).
        unsafe {
            let mut cur = vdupq_n_u32(u32::from_ne_bytes(e[0]));
            cur = vsetq_lane_u32::<1>(u32::from_ne_bytes(e[1]), cur);
            cur = vsetq_lane_u32::<2>(u32::from_ne_bytes(e[2]), cur);
            cur = vsetq_lane_u32::<3>(u32::from_ne_bytes(e[3]), cur);
            vst1q_u8(out.as_mut_ptr(), vreinterpretq_u8_u32(cur));
        }
        row[dp..dp + 16].copy_from_slice(&out);
        i += PIXELS_PER_CHUNK;
    }

    // Undo the pre-adjustment of *ddp before the pointer handoff,
    // so the scalar fallback in pngrtran.c receives a dp that points
    // to the correct position.
    *ddp += (PIXELS_PER_CHUNK * 4 - 1) as isize;
    *ssp -= i as isize;
    *ddp -= i as isize * 4;
    i
}

/// C: palette_neon_intrinsics.c:png_do_expand_palette_rgb8_neon
///
/// Expands a palettized row into RGB8.
pub fn png_do_expand_palette_rgb8_neon(
    png: &Png,
    row_info: &RowInfo,
    row: &mut [u8],
    ssp: &mut isize,
    ddp: &mut isize,
) -> u32 {
    let row_width = row_info.width;
    const PIXELS_PER_CHUNK: u32 = 8;
    if row_width <= PIXELS_PER_CHUNK {
        return 0;
    }

    // Seeking this back by 8 pixels x 3 bytes.
    *ddp -= (PIXELS_PER_CHUNK * 3 - 1) as isize;

    let mut i: u32 = 0;
    while i + PIXELS_PER_CHUNK <= row_width {
        let sp = *ssp - i as isize;
        let dp = *ddp - i as isize * 3;
        if sp < 7 || dp < 0 || dp as usize + 24 > row.len() || sp as usize >= row.len() {
            break;
        }
        let (sp, dp) = (sp as usize, dp as usize);
        let mut c = [[0u8; 3]; 8];
        for k in 0..8 {
            c[k] = pal(png, usize::from(row[sp - 7 + k]));
        }
        let mut out = [0u8; 24];
        // SAFETY: c[k] are 3-byte arrays (vld3_dup_u8 / vld3_lane_u8 read 3 bytes); out is a 24-byte array
        // (vst3_u8 writes 24 bytes).
        unsafe {
            let mut cur = vld3_dup_u8(c[0].as_ptr());
            cur = vld3_lane_u8::<1>(c[1].as_ptr(), cur);
            cur = vld3_lane_u8::<2>(c[2].as_ptr(), cur);
            cur = vld3_lane_u8::<3>(c[3].as_ptr(), cur);
            cur = vld3_lane_u8::<4>(c[4].as_ptr(), cur);
            cur = vld3_lane_u8::<5>(c[5].as_ptr(), cur);
            cur = vld3_lane_u8::<6>(c[6].as_ptr(), cur);
            cur = vld3_lane_u8::<7>(c[7].as_ptr(), cur);
            vst3_u8(out.as_mut_ptr(), cur);
        }
        row[dp..dp + 24].copy_from_slice(&out);
        i += PIXELS_PER_CHUNK;
    }

    // Undo the pre-adjustment of *ddp before the pointer handoff,
    // so the scalar fallback in pngrtran.c receives a dp that points
    // to the correct position.
    *ddp += (PIXELS_PER_CHUNK * 3 - 1) as isize;
    *ssp -= i as isize;
    *ddp -= i as isize * 3;
    i
}
