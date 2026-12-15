//! pngset.c exports (`png_set_*` of the info) plus the few png_struct-side setters that live next to them in the C
//! library (`png_set_user_limits`, `png_set_chunk_*_max`, `png_set_option`, `png_permit_mng_features`, ...).
//!
//! Memory handed in by the application is **copied before** the core runs (like the C library does, and so that
//! `png_set_X(png_get_X(...))` round trips, whose input points into the very info being modified, are safe). Every
//! owned temporary is moved into the closure given to [`api_info`], so it is dropped before an error is raised to
//! the application (setjmp/longjmp contract, PORTING.md).  Every setter touches the info (`InfoS::touch`) so the
//! lazily built C-layout views handed out by the getters are rebuilt.
use crate::errors::png_warning;
use crate::ffi::*;
use crate::util::*;
use rs_libpng::*;
use std::os::raw::{c_char, c_int};
use std::ptr;

// -------------------------------------------------------------------------------------------------------------
// Simple chunk setters
// -------------------------------------------------------------------------------------------------------------

// C: pngset.c:png_set_bKGD
#[no_mangle]
pub unsafe extern "C" fn png_set_bKGD(
    png_ptr: png_structp,
    info_ptr: png_infop,
    background: *const Color16,
) {
    if png_ptr.is_null() || info_ptr.is_null() || background.is_null() {
        return;
    }
    let bg = *background;
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_bKGD(&mut i.info, &bg);
        Ok(())
    })
}

// C: pngset.c:png_set_cHRM_fixed
#[no_mangle]
pub unsafe extern "C" fn png_set_cHRM_fixed(
    png_ptr: png_structp,
    info_ptr: png_infop,
    white_x: i32,
    white_y: i32,
    red_x: i32,
    red_y: i32,
    green_x: i32,
    green_y: i32,
    blue_x: i32,
    blue_y: i32,
) {
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_cHRM_fixed(
            &mut i.info,
            white_x,
            white_y,
            red_x,
            red_y,
            green_x,
            green_y,
            blue_x,
            blue_y,
        );
        Ok(())
    })
}

// C: pngset.c:png_set_cHRM_XYZ_fixed
#[no_mangle]
pub unsafe extern "C" fn png_set_cHRM_XYZ_fixed(
    png_ptr: png_structp,
    info_ptr: png_infop,
    red_x: i32,
    red_y: i32,
    red_z: i32,
    green_x: i32,
    green_y: i32,
    green_z: i32,
    blue_x: i32,
    blue_y: i32,
    blue_z: i32,
) {
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_cHRM_XYZ_fixed(
            &mut i.info,
            red_x,
            red_y,
            red_z,
            green_x,
            green_y,
            green_z,
            blue_x,
            blue_y,
            blue_z,
        )
    })
}

// C: pngset.c:png_set_cHRM
#[no_mangle]
pub unsafe extern "C" fn png_set_cHRM(
    png_ptr: png_structp,
    info_ptr: png_infop,
    white_x: f64,
    white_y: f64,
    red_x: f64,
    red_y: f64,
    green_x: f64,
    green_y: f64,
    blue_x: f64,
    blue_y: f64,
) {
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_cHRM(
            &mut i.info,
            white_x,
            white_y,
            red_x,
            red_y,
            green_x,
            green_y,
            blue_x,
            blue_y,
        )
    })
}

// C: pngset.c:png_set_cHRM_XYZ
#[no_mangle]
pub unsafe extern "C" fn png_set_cHRM_XYZ(
    png_ptr: png_structp,
    info_ptr: png_infop,
    red_x: f64,
    red_y: f64,
    red_z: f64,
    green_x: f64,
    green_y: f64,
    green_z: f64,
    blue_x: f64,
    blue_y: f64,
    blue_z: f64,
) {
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_cHRM_XYZ(
            &mut i.info,
            red_x,
            red_y,
            red_z,
            green_x,
            green_y,
            green_z,
            blue_x,
            blue_y,
            blue_z,
        )
    })
}

// C: pngset.c:png_set_cICP
#[no_mangle]
pub unsafe extern "C" fn png_set_cICP(
    png_ptr: png_structp,
    info_ptr: png_infop,
    colour_primaries: u8,
    transfer_function: u8,
    matrix_coefficients: u8,
    video_full_range_flag: u8,
) {
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_cICP(
            &mut i.info,
            colour_primaries,
            transfer_function,
            matrix_coefficients,
            video_full_range_flag,
        );
        Ok(())
    })
}

// C: pngset.c:png_set_cLLI_fixed
#[no_mangle]
pub unsafe extern "C" fn png_set_cLLI_fixed(
    png_ptr: png_structp,
    info_ptr: png_infop,
    max_cll: u32,
    max_fall: u32,
) {
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_cLLI_fixed(&mut i.info, max_cll, max_fall)
    })
}

// C: pngset.c:png_set_cLLI
#[no_mangle]
pub unsafe extern "C" fn png_set_cLLI(
    png_ptr: png_structp,
    info_ptr: png_infop,
    max_cll: f64,
    max_fall: f64,
) {
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_cLLI(&mut i.info, max_cll, max_fall)
    })
}

// C: pngset.c:png_set_mDCV_fixed
#[no_mangle]
pub unsafe extern "C" fn png_set_mDCV_fixed(
    png_ptr: png_structp,
    info_ptr: png_infop,
    white_x: i32,
    white_y: i32,
    red_x: i32,
    red_y: i32,
    green_x: i32,
    green_y: i32,
    blue_x: i32,
    blue_y: i32,
    max_dl: u32,
    min_dl: u32,
) {
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_mDCV_fixed(
            &mut i.info,
            white_x,
            white_y,
            red_x,
            red_y,
            green_x,
            green_y,
            blue_x,
            blue_y,
            max_dl,
            min_dl,
        )
    })
}

// C: pngset.c:png_set_mDCV
#[no_mangle]
pub unsafe extern "C" fn png_set_mDCV(
    png_ptr: png_structp,
    info_ptr: png_infop,
    white_x: f64,
    white_y: f64,
    red_x: f64,
    red_y: f64,
    green_x: f64,
    green_y: f64,
    blue_x: f64,
    blue_y: f64,
    max_dl: f64,
    min_dl: f64,
) {
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_mDCV(
            &mut i.info,
            white_x,
            white_y,
            red_x,
            red_y,
            green_x,
            green_y,
            blue_x,
            blue_y,
            max_dl,
            min_dl,
        )
    })
}

// C: pngset.c:png_set_eXIf (always warns; use png_set_eXIf_1)
#[no_mangle]
pub unsafe extern "C" fn png_set_eXIf(png_ptr: png_structp, _info_ptr: png_infop, _exif: *mut u8) {
    png_warning(
        png_ptr,
        b"png_set_eXIf does not work; use png_set_eXIf_1\0".as_ptr() as *const c_char,
    );
}

// C: pngset.c:png_set_eXIf_1
#[no_mangle]
pub unsafe extern "C" fn png_set_eXIf_1(
    png_ptr: png_structp,
    info_ptr: png_infop,
    num_exif: u32,
    exif: *mut u8,
) {
    if png_ptr.is_null() || info_ptr.is_null() || exif.is_null() {
        return;
    }
    let data = slice_of(exif as *const u8, num_exif as usize).to_vec();
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_eXIf_1(&mut i.info, &data);
        Ok(())
    })
}

// C: pngset.c:png_set_gAMA_fixed
#[no_mangle]
pub unsafe extern "C" fn png_set_gAMA_fixed(
    png_ptr: png_structp,
    info_ptr: png_infop,
    file_gamma: i32,
) {
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_gAMA_fixed(&mut i.info, file_gamma);
        Ok(())
    })
}

// C: pngset.c:png_set_gAMA
#[no_mangle]
pub unsafe extern "C" fn png_set_gAMA(png_ptr: png_structp, info_ptr: png_infop, file_gamma: f64) {
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_gAMA(&mut i.info, file_gamma)
    })
}

// C: pngset.c:png_set_hIST
#[no_mangle]
pub unsafe extern "C" fn png_set_hIST(png_ptr: png_structp, info_ptr: png_infop, hist: *const u16) {
    if png_ptr.is_null() || info_ptr.is_null() || hist.is_null() {
        return;
    }
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        // The C reads `info_ptr->num_palette` entries (after its own range check, which the core repeats).
        let n = i.info.num_palette as usize;
        let h = if (1..=PNG_MAX_PALETTE_LENGTH as usize).contains(&n) {
            slice_of(hist, n).to_vec()
        } else {
            Vec::new()
        };
        png.set_hIST(&mut i.info, &h);
        Ok(())
    })
}

// C: pngset.c:png_set_IHDR
#[no_mangle]
pub unsafe extern "C" fn png_set_IHDR(
    png_ptr: png_structp,
    info_ptr: png_infop,
    width: u32,
    height: u32,
    bit_depth: c_int,
    color_type: c_int,
    interlace_type: c_int,
    compression_type: c_int,
    filter_type: c_int,
) {
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_IHDR(
            &mut i.info,
            width,
            height,
            bit_depth,
            color_type,
            interlace_type,
            compression_type,
            filter_type,
        )
    })
}

// C: pngset.c:png_set_oFFs
#[no_mangle]
pub unsafe extern "C" fn png_set_oFFs(
    png_ptr: png_structp,
    info_ptr: png_infop,
    offset_x: i32,
    offset_y: i32,
    unit_type: c_int,
) {
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_oFFs(&mut i.info, offset_x, offset_y, unit_type);
        Ok(())
    })
}

// C: pngset.c:png_set_pCAL
#[no_mangle]
pub unsafe extern "C" fn png_set_pCAL(
    png_ptr: png_structp,
    info_ptr: png_infop,
    purpose: *const c_char,
    x0: i32,
    x1: i32,
    type_: c_int,
    nparams: c_int,
    units: *const c_char,
    params: *const *const c_char,
) {
    if png_ptr.is_null()
        || info_ptr.is_null()
        || purpose.is_null()
        || units.is_null()
        || (nparams > 0 && params.is_null())
    {
        return;
    }
    let purpose = cstr_bytes(purpose).to_vec();
    let units = cstr_bytes(units).to_vec();
    // The C validates `params[0..nparams]` only for a valid equation type and count (0..=255); a NULL
    // entry is an "Invalid format for pCAL parameter" error like a malformed number, which the core reports for any
    // entry that does not parse (an empty-string stand-in for NULL).  An out-of-range count never reads `params`.
    let plist: Vec<Vec<u8>> = if (0..=3).contains(&type_) && (1..=255).contains(&nparams) {
        (0..nparams as usize)
            .map(|k| {
                let s = *params.add(k);
                if s.is_null() {
                    b"?".to_vec()
                } else {
                    cstr_bytes(s).to_vec()
                }
            })
            .collect()
    } else if nparams > 0 {
        vec![Vec::new()] // non-empty: params != NULL; the core rejects the type/count before reading it
    } else {
        Vec::new()
    };
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        let refs: Vec<&[u8]> = plist.iter().map(|v| v.as_slice()).collect();
        png.set_pCAL(&mut i.info, &purpose, x0, x1, type_, nparams, &units, &refs)
    })
}

// C: pngset.c:png_set_sCAL_s
#[no_mangle]
pub unsafe extern "C" fn png_set_sCAL_s(
    png_ptr: png_structp,
    info_ptr: png_infop,
    unit: c_int,
    swidth: *const c_char,
    sheight: *const c_char,
) {
    if png_ptr.is_null() || info_ptr.is_null() {
        return;
    }
    let sw = cstr_bytes(swidth).to_vec();
    let sh = cstr_bytes(sheight).to_vec();
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_sCAL_s(&mut i.info, unit, &sw, &sh)
    })
}

// C: pngset.c:png_set_sCAL
#[no_mangle]
pub unsafe extern "C" fn png_set_sCAL(
    png_ptr: png_structp,
    info_ptr: png_infop,
    unit: c_int,
    width: f64,
    height: f64,
) {
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_sCAL(&mut i.info, unit, width, height)
    })
}

// C: pngset.c:png_set_sCAL_fixed
#[no_mangle]
pub unsafe extern "C" fn png_set_sCAL_fixed(
    png_ptr: png_structp,
    info_ptr: png_infop,
    unit: c_int,
    width: i32,
    height: i32,
) {
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_sCAL_fixed(&mut i.info, unit, width, height)
    })
}

// C: pngset.c:png_set_pHYs
#[no_mangle]
pub unsafe extern "C" fn png_set_pHYs(
    png_ptr: png_structp,
    info_ptr: png_infop,
    res_x: u32,
    res_y: u32,
    unit_type: c_int,
) {
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_pHYs(&mut i.info, res_x, res_y, unit_type);
        Ok(())
    })
}

// C: pngset.c:png_set_PLTE
#[no_mangle]
pub unsafe extern "C" fn png_set_PLTE(
    png_ptr: png_structp,
    info_ptr: png_infop,
    palette: *const Color,
    num_palette: c_int,
) {
    if png_ptr.is_null() || info_ptr.is_null() {
        return;
    }
    // At most 256 entries are ever used (a larger count is rejected before the palette is read).
    let n = if num_palette > 0 {
        (num_palette as usize).min(PNG_MAX_PALETTE_LENGTH as usize)
    } else {
        0
    };
    let pal = slice_of(palette, n).to_vec();
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_PLTE(&mut i.info, &pal, num_palette)
    })
}

// C: pngset.c:png_set_sBIT
#[no_mangle]
pub unsafe extern "C" fn png_set_sBIT(
    png_ptr: png_structp,
    info_ptr: png_infop,
    sig_bit: *const Color8,
) {
    if png_ptr.is_null() || info_ptr.is_null() || sig_bit.is_null() {
        return;
    }
    let sb = *sig_bit;
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_sBIT(&mut i.info, &sb);
        Ok(())
    })
}

// C: pngset.c:png_set_sRGB
#[no_mangle]
pub unsafe extern "C" fn png_set_sRGB(
    png_ptr: png_structp,
    info_ptr: png_infop,
    srgb_intent: c_int,
) {
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_sRGB(&mut i.info, srgb_intent);
        Ok(())
    })
}

// C: pngset.c:png_set_sRGB_gAMA_and_cHRM
#[no_mangle]
pub unsafe extern "C" fn png_set_sRGB_gAMA_and_cHRM(
    png_ptr: png_structp,
    info_ptr: png_infop,
    srgb_intent: c_int,
) {
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_sRGB_gAMA_and_cHRM(&mut i.info, srgb_intent);
        Ok(())
    })
}

// C: pngset.c:png_set_iCCP
#[no_mangle]
pub unsafe extern "C" fn png_set_iCCP(
    png_ptr: png_structp,
    info_ptr: png_infop,
    name: *const c_char,
    compression_type: c_int,
    profile: *const u8,
    proflen: u32,
) {
    if png_ptr.is_null() || info_ptr.is_null() || name.is_null() || profile.is_null() {
        return;
    }
    let name = cstr_bytes(name).to_vec();
    let prof = slice_of(profile, proflen as usize).to_vec();
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_iCCP(&mut i.info, &name, compression_type, &prof)
    })
}

/// One `png_text` copied into the core's owned form (`None` = a NULL `key`, which the C skips).
unsafe fn owned_text(t: &CText) -> Option<Text> {
    if t.key.is_null() {
        return None;
    }
    Some(Text {
        compression: t.compression,
        key: cstr_bytes(t.key).to_vec(),
        text: cstr_opt(t.text).map(|s| s.to_vec()),
        text_length: t.text_length,
        itxt_length: t.itxt_length,
        lang: cstr_opt(t.lang).map(|s| s.to_vec()),
        lang_key: cstr_opt(t.lang_key).map(|s| s.to_vec()),
    })
}

// C: pngset.c:png_set_text
#[no_mangle]
pub unsafe extern "C" fn png_set_text(
    png_ptr: png_structp,
    info_ptr: png_infop,
    text_ptr: *const CText,
    num_text: c_int,
) {
    if png_ptr.is_null() || info_ptr.is_null() {
        return;
    }
    let owned: Vec<Option<Text>> = if num_text > 0 && !text_ptr.is_null() {
        slice_of(text_ptr, num_text as usize)
            .iter()
            .map(|t| owned_text(t))
            .collect()
    } else {
        Vec::new()
    };
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        let refs: Vec<Option<&Text>> = owned.iter().map(|o| o.as_ref()).collect();
        png.set_text_opt(&mut i.info, &refs)
    })
}

// C: pngset.c:png_set_tIME
#[no_mangle]
pub unsafe extern "C" fn png_set_tIME(
    png_ptr: png_structp,
    info_ptr: png_infop,
    mod_time: *const Time,
) {
    if png_ptr.is_null() || info_ptr.is_null() || mod_time.is_null() {
        return;
    }
    let t = *mod_time;
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_tIME(&mut i.info, &t);
        Ok(())
    })
}

// C: pngset.c:png_set_tRNS
#[no_mangle]
pub unsafe extern "C" fn png_set_tRNS(
    png_ptr: png_structp,
    info_ptr: png_infop,
    trans_alpha: *const u8,
    num_trans: c_int,
    trans_color: *const Color16,
) {
    if png_ptr.is_null() || info_ptr.is_null() {
        return;
    }
    let alpha: Option<Vec<u8>> = if trans_alpha.is_null() {
        None
    } else {
        let n = if (1..=PNG_MAX_PALETTE_LENGTH as c_int).contains(&num_trans) {
            num_trans as usize
        } else {
            0
        };
        Some(slice_of(trans_alpha, n).to_vec())
    };
    let color = if trans_color.is_null() {
        None
    } else {
        Some(*trans_color)
    };
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_tRNS(&mut i.info, alpha.as_deref(), num_trans, color.as_ref())
    })
}

/// One `png_sPLT_t` copied into the core's owned form (`None` = NULL name or entries, an invalid input entry).
unsafe fn owned_splt(e: &CSplt) -> Option<SPlt> {
    if e.name.is_null() || e.entries.is_null() {
        return None;
    }
    let n = if e.nentries > 0 {
        e.nentries as usize
    } else {
        0
    };
    Some(SPlt {
        name: cstr_bytes(e.name).to_vec(),
        depth: e.depth,
        entries: slice_of(e.entries as *const SPltEntry, n).to_vec(),
    })
}

// C: pngset.c:png_set_sPLT
#[no_mangle]
pub unsafe extern "C" fn png_set_sPLT(
    png_ptr: png_structp,
    info_ptr: png_infop,
    entries: *const CSplt,
    nentries: c_int,
) {
    if png_ptr.is_null() || info_ptr.is_null() || nentries <= 0 || entries.is_null() {
        return;
    }
    let owned: Vec<Option<SPlt>> = slice_of(entries, nentries as usize)
        .iter()
        .map(|e| owned_splt(e))
        .collect();
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        let refs: Vec<Option<&SPlt>> = owned.iter().map(|o| o.as_ref()).collect();
        png.set_sPLT_opt(&mut i.info, &refs)
    })
}

// C: pngset.c:png_set_unknown_chunks
#[no_mangle]
pub unsafe extern "C" fn png_set_unknown_chunks(
    png_ptr: png_structp,
    info_ptr: png_infop,
    unknowns: *const CUnknownChunk,
    num_unknowns: c_int,
) {
    if png_ptr.is_null() || info_ptr.is_null() || num_unknowns <= 0 || unknowns.is_null() {
        return;
    }
    let owned: Vec<UnknownChunk> = slice_of(unknowns, num_unknowns as usize)
        .iter()
        .map(|u| UnknownChunk {
            name: u.name,
            data: slice_of(u.data as *const u8, u.size).to_vec(),
            location: u.location,
        })
        .collect();
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_unknown_chunks(&mut i.info, &owned)
    })
}

// C: pngset.c:png_set_unknown_chunk_location
#[no_mangle]
pub unsafe extern "C" fn png_set_unknown_chunk_location(
    png_ptr: png_structp,
    info_ptr: png_infop,
    chunk: c_int,
    location: c_int,
) {
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_unknown_chunk_location(&mut i.info, chunk, location)
    })
}

// C: pngset.c:png_set_keep_unknown_chunks
#[no_mangle]
pub unsafe extern "C" fn png_set_keep_unknown_chunks(
    png_ptr: png_structp,
    keep: c_int,
    chunk_list: *const u8,
    num_chunks_in: c_int,
) {
    if png_ptr.is_null() {
        return;
    }
    // The list (5 bytes per chunk) is only read after the C's count check; copy it under the same condition.
    let list: Option<Vec<u8>> = if num_chunks_in > 0 && !chunk_list.is_null() {
        let old = (*png_ptr).png.chunk_list.len() as u64;
        if (num_chunks_in as u64) + old > (u32::MAX / 5) as u64 {
            Some(Vec::new()) // the core raises "too many chunks" before reading it
        } else {
            Some(slice_of(chunk_list, num_chunks_in as usize * 5).to_vec())
        }
    } else {
        None
    };
    api(png_ptr, (), move |s| {
        s.png
            .set_keep_unknown_chunks(keep, list.as_deref(), num_chunks_in)
    })
}

// C: png.c:png_handle_as_unknown
#[no_mangle]
pub unsafe extern "C" fn png_handle_as_unknown(
    png_ptr: png_structp,
    chunk_name: *const u8,
) -> c_int {
    if png_ptr.is_null() || chunk_name.is_null() {
        return PNG_HANDLE_CHUNK_AS_DEFAULT;
    }
    get(png_ptr, PNG_HANDLE_CHUNK_AS_DEFAULT, |p| {
        p.handle_as_unknown(slice_of(chunk_name, 4))
    })
}

// C: pngset.c:png_permit_mng_features
#[no_mangle]
pub unsafe extern "C" fn png_permit_mng_features(
    png_ptr: png_structp,
    mng_features_permitted: u32,
) -> u32 {
    if png_ptr.is_null() {
        return 0;
    }
    (*png_ptr).png.permit_mng_features(mng_features_permitted)
}

// C: pngset.c:png_set_rows
#[no_mangle]
pub unsafe extern "C" fn png_set_rows(
    png_ptr: png_structp,
    info_ptr: png_infop,
    row_pointers: *mut *mut u8,
) {
    if png_ptr.is_null() || info_ptr.is_null() {
        return;
    }
    // `info->row_pointers` is the application's table (`user_rows`) or the library-owned rows of a read; the latter
    // is what png_get_rows hands out through the view.
    let (cur_user, cur_rust, rust_ptr) = {
        let i = &*info_ptr;
        let rust_ptr = match (&i.view, i.info.row_pointers.is_some()) {
            (Some(v), true) if i.view_gen == i.gen => v.rows.as_ptr() as *mut *mut u8,
            _ => ptr::null_mut(),
        };
        (i.user_rows, i.info.row_pointers.is_some(), rust_ptr)
    };
    let same = if !cur_user.is_null() {
        cur_user == row_pointers
    } else {
        cur_rust && !rust_ptr.is_null() && rust_ptr == row_pointers
    };
    let has_current = !cur_user.is_null() || cur_rust;
    if has_current && !same {
        crate::mem::png_free_data(png_ptr, info_ptr, PNG_FREE_ROWS, 0);
    }
    let i = &mut *info_ptr;
    i.touch();
    if !same {
        // The old table is gone (freed above, or left to the application when `free_me` did not own it).
        i.info.row_pointers = None;
        i.user_rows = row_pointers;
    }
    if !row_pointers.is_null() {
        i.info.valid |= PNG_INFO_IDAT;
    }
}

// C: pngset.c:png_set_invalid
#[no_mangle]
pub unsafe extern "C" fn png_set_invalid(png_ptr: png_structp, info_ptr: png_infop, mask: c_int) {
    api_info(png_ptr, info_ptr, (), move |png, i| {
        i.touch();
        png.set_invalid(&mut i.info, mask);
        Ok(())
    })
}

// -------------------------------------------------------------------------------------------------------------
// png_struct-side setters of pngset.c / png.c
// -------------------------------------------------------------------------------------------------------------

// C: pngset.c:png_set_compression_buffer_size
#[no_mangle]
pub unsafe extern "C" fn png_set_compression_buffer_size(png_ptr: png_structp, size: usize) {
    api(png_ptr, (), move |s| {
        s.png.set_compression_buffer_size(size)
    })
}

// C: pngset.c:png_set_user_limits
#[no_mangle]
pub unsafe extern "C" fn png_set_user_limits(
    png_ptr: png_structp,
    user_width_max: u32,
    user_height_max: u32,
) {
    if png_ptr.is_null() {
        return;
    }
    (*png_ptr)
        .png
        .set_user_limits(user_width_max, user_height_max);
}

// C: pngset.c:png_set_chunk_cache_max
#[no_mangle]
pub unsafe extern "C" fn png_set_chunk_cache_max(png_ptr: png_structp, user_chunk_cache_max: u32) {
    if png_ptr.is_null() {
        return;
    }
    (*png_ptr).png.set_chunk_cache_max(user_chunk_cache_max);
}

// C: pngset.c:png_set_chunk_malloc_max
#[no_mangle]
pub unsafe extern "C" fn png_set_chunk_malloc_max(
    png_ptr: png_structp,
    user_chunk_malloc_max: usize,
) {
    if png_ptr.is_null() {
        return;
    }
    (*png_ptr).png.set_chunk_malloc_max(user_chunk_malloc_max);
}

// C: pngset.c:png_set_check_for_invalid_index
#[no_mangle]
pub unsafe extern "C" fn png_set_check_for_invalid_index(png_ptr: png_structp, allowed: c_int) {
    if png_ptr.is_null() {
        return;
    }
    (*png_ptr).png.set_check_for_invalid_index(allowed);
}

// C: png.c:png_set_option
#[no_mangle]
pub unsafe extern "C" fn png_set_option(
    png_ptr: png_structp,
    option: c_int,
    onoff: c_int,
) -> c_int {
    if png_ptr.is_null() {
        return PNG_OPTION_INVALID;
    }
    (*png_ptr).png.set_option(option, onoff)
}

// -------------------------------------------------------------------------------------------------------------
// pngwrite.c compression-parameter setters (the same group as png_set_text_compression_*, listed in this package)
// -------------------------------------------------------------------------------------------------------------

macro_rules! png_int_setter {
    ($name:ident, $method:ident) => {
        #[no_mangle]
        pub unsafe extern "C" fn $name(png_ptr: png_structp, value: c_int) {
            api(png_ptr, (), move |s| {
                s.png.$method(value);
                Ok(())
            })
        }
    };
}

png_int_setter!(png_set_compression_level, set_compression_level);
png_int_setter!(png_set_compression_mem_level, set_compression_mem_level);
png_int_setter!(png_set_compression_strategy, set_compression_strategy);
png_int_setter!(png_set_compression_window_bits, set_compression_window_bits);
png_int_setter!(png_set_compression_method, set_compression_method);
png_int_setter!(png_set_text_compression_level, set_text_compression_level);
png_int_setter!(
    png_set_text_compression_mem_level,
    set_text_compression_mem_level
);
png_int_setter!(
    png_set_text_compression_strategy,
    set_text_compression_strategy
);
png_int_setter!(
    png_set_text_compression_window_bits,
    set_text_compression_window_bits
);
png_int_setter!(png_set_text_compression_method, set_text_compression_method);
