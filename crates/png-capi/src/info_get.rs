//! pngget.c exports (`png_get_*`). Getters that return pointers into the info hand out pointers into the info's own
//! `Vec`s or into the lazily built C-layout [`View`], valid until the info is modified or destroyed.
use crate::ffi::*;
use crate::handles::*;
use crate::util::*;
use rs_libpng::*;
use std::os::raw::{c_char, c_int};
use std::ptr;

// -------------------------------------------------------------------------------------------------------------
// View
// -------------------------------------------------------------------------------------------------------------

fn build_view(info: &Info) -> View {
    let mut v = View::default();
    // text
    v.text_strings.reserve(info.text.len() * 4);
    for t in info.text.iter() {
        let key = nul_terminated(&t.key);
        let text = t.text.as_ref().map(|x| nul_terminated(x));
        let lang = t.lang.as_ref().map(|x| nul_terminated(x));
        let lang_key = t.lang_key.as_ref().map(|x| nul_terminated(x));
        let mut c = CText {
            compression: t.compression,
            key: ptr::null_mut(),
            text: ptr::null_mut(),
            text_length: t.text_length,
            itxt_length: t.itxt_length,
            lang: ptr::null_mut(),
            lang_key: ptr::null_mut(),
        };
        v.text_strings.push(key);
        c.key = v.text_strings.last_mut().unwrap().as_mut_ptr() as *mut c_char;
        if let Some(s) = text {
            v.text_strings.push(s);
            c.text = v.text_strings.last_mut().unwrap().as_mut_ptr() as *mut c_char;
        }
        if let Some(s) = lang {
            v.text_strings.push(s);
            c.lang = v.text_strings.last_mut().unwrap().as_mut_ptr() as *mut c_char;
        }
        if let Some(s) = lang_key {
            v.text_strings.push(s);
            c.lang_key = v.text_strings.last_mut().unwrap().as_mut_ptr() as *mut c_char;
        }
        v.text.push(c);
    }
    // sPLT
    for s in info.splt_palettes.iter() {
        v.splt_names.push(nul_terminated(&s.name));
        let name = v.splt_names.last_mut().unwrap().as_mut_ptr() as *mut c_char;
        v.splt.push(CSplt {
            name,
            depth: s.depth,
            entries: s.entries.as_ptr() as *mut SPltEntry,
            nentries: s.entries.len() as i32,
        });
    }
    // unknown chunks
    for u in info.unknown_chunks.iter() {
        v.unknown.push(CUnknownChunk {
            name: u.name,
            data: u.data.as_ptr() as *mut u8,
            size: u.data.len(),
            location: u.location,
        });
    }
    // pCAL
    v.pcal_purpose = nul_terminated(&info.pcal_purpose);
    v.pcal_units = nul_terminated(&info.pcal_units);
    for p in info.pcal_params.iter() {
        v.pcal_param_strings.push(nul_terminated(p));
    }
    for s in v.pcal_param_strings.iter_mut() {
        v.pcal_params.push(s.as_mut_ptr() as *mut c_char);
    }
    v.pcal_params.push(ptr::null_mut());
    v.iccp_name = nul_terminated(&info.iccp_name);
    v.scal_w = nul_terminated(&info.scal_s_width);
    v.scal_h = nul_terminated(&info.scal_s_height);
    if let Some(rows) = info.row_pointers.as_ref() {
        for r in rows.iter() {
            v.rows.push(r.as_ptr() as *mut u8);
        }
    }
    v
}

/// The up-to-date view of `ip`.
pub unsafe fn view<'a>(ip: png_infop) -> &'a mut View {
    let i = &mut *ip;
    if i.view.is_none() || i.view_gen != i.gen {
        let old_rows = i.view.take().map(|v| v.rows);
        let mut nv = build_view(&i.info);
        // Keep the row pointer table at the same address while the rows themselves did not move: applications cache
        // the `png_get_rows()` result (pngtest hands it to `png_set_rows`) across unrelated info modifications.
        if let Some(o) = old_rows {
            if o == nv.rows {
                nv.rows = o;
            }
        }
        i.view = Some(Box::new(nv));
        i.view_gen = i.gen;
    }
    i.view.as_mut().unwrap()
}

// -------------------------------------------------------------------------------------------------------------
// Simple scalar getters
// -------------------------------------------------------------------------------------------------------------

macro_rules! scalar_getter {
    ($name:ident, $ret:ty, $method:ident, $null:expr) => {
        #[no_mangle]
        pub unsafe extern "C" fn $name(png_ptr: png_structp, info_ptr: png_infop) -> $ret {
            get_info(png_ptr, info_ptr, $null, |p, i| p.$method(&i.info))
        }
    };
}

scalar_getter!(png_get_rowbytes, usize, get_rowbytes, 0);
scalar_getter!(png_get_channels, u8, get_channels, 0);
scalar_getter!(png_get_image_width, u32, get_image_width, 0);
scalar_getter!(png_get_image_height, u32, get_image_height, 0);
scalar_getter!(png_get_bit_depth, u8, get_bit_depth, 0);
scalar_getter!(png_get_color_type, u8, get_color_type, 0);
scalar_getter!(png_get_filter_type, u8, get_filter_type, 0);
scalar_getter!(png_get_interlace_type, u8, get_interlace_type, 0);
scalar_getter!(png_get_compression_type, u8, get_compression_type, 0);
scalar_getter!(png_get_pixels_per_meter, u32, get_pixels_per_meter, 0);
scalar_getter!(png_get_x_pixels_per_meter, u32, get_x_pixels_per_meter, 0);
scalar_getter!(png_get_y_pixels_per_meter, u32, get_y_pixels_per_meter, 0);
scalar_getter!(png_get_pixel_aspect_ratio, f32, get_pixel_aspect_ratio, 0.0);
scalar_getter!(
    png_get_pixel_aspect_ratio_fixed,
    i32,
    get_pixel_aspect_ratio_fixed,
    0
);
scalar_getter!(png_get_x_offset_microns, i32, get_x_offset_microns, 0);
scalar_getter!(png_get_y_offset_microns, i32, get_y_offset_microns, 0);
scalar_getter!(png_get_x_offset_pixels, i32, get_x_offset_pixels, 0);
scalar_getter!(png_get_y_offset_pixels, i32, get_y_offset_pixels, 0);
scalar_getter!(png_get_pixels_per_inch, u32, get_pixels_per_inch, 0);
scalar_getter!(png_get_x_pixels_per_inch, u32, get_x_pixels_per_inch, 0);
scalar_getter!(png_get_y_pixels_per_inch, u32, get_y_pixels_per_inch, 0);
scalar_getter!(png_get_x_offset_inches, f32, get_x_offset_inches, 0.0);
scalar_getter!(png_get_y_offset_inches, f32, get_y_offset_inches, 0.0);

// C: pngget.c:png_get_x_offset_inches_fixed (can raise "fixed point overflow")
#[no_mangle]
pub unsafe extern "C" fn png_get_x_offset_inches_fixed(
    png_ptr: png_structp,
    info_ptr: png_infop,
) -> i32 {
    api_info(png_ptr, info_ptr, 0, |p, i| {
        Ok(p.get_x_offset_inches_fixed(&i.info))
    })
}

// C: pngget.c:png_get_y_offset_inches_fixed
#[no_mangle]
pub unsafe extern "C" fn png_get_y_offset_inches_fixed(
    png_ptr: png_structp,
    info_ptr: png_infop,
) -> i32 {
    api_info(png_ptr, info_ptr, 0, |p, i| {
        Ok(p.get_y_offset_inches_fixed(&i.info))
    })
}

// C: pngget.c:png_get_valid
#[no_mangle]
pub unsafe extern "C" fn png_get_valid(
    png_ptr: png_structp,
    info_ptr: png_infop,
    flag: u32,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |p, i| p.get_valid(&i.info, flag))
}

// C: pngget.c:png_get_signature
#[no_mangle]
pub unsafe extern "C" fn png_get_signature(png_ptr: png_structp, info_ptr: png_infop) -> *const u8 {
    get_info(png_ptr, info_ptr, ptr::null(), |_p, i| {
        i.info.signature.as_ptr()
    })
}

// C: pngget.c:png_get_rows
#[no_mangle]
pub unsafe extern "C" fn png_get_rows(png_ptr: png_structp, info_ptr: png_infop) -> *mut *mut u8 {
    if png_ptr.is_null() || info_ptr.is_null() {
        return ptr::null_mut();
    }
    let i = &mut *info_ptr;
    if !i.user_rows.is_null() {
        return i.user_rows;
    }
    if i.info.row_pointers.is_none() {
        return ptr::null_mut();
    }
    view(info_ptr).rows.as_mut_ptr()
}

// -------------------------------------------------------------------------------------------------------------
// Chunk getters
// -------------------------------------------------------------------------------------------------------------

// C: pngget.c:png_get_bKGD
#[no_mangle]
pub unsafe extern "C" fn png_get_bKGD(
    png_ptr: png_structp,
    info_ptr: png_infop,
    background: *mut *mut Color16,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |_p, i| {
        if i.info.valid & PNG_INFO_bKGD != 0 && !background.is_null() {
            *background = &mut i.info.background;
            return PNG_INFO_bKGD;
        }
        0
    })
}

// C: pngget.c:png_get_cHRM
#[no_mangle]
pub unsafe extern "C" fn png_get_cHRM(
    png_ptr: png_structp,
    info_ptr: png_infop,
    wx: *mut f64,
    wy: *mut f64,
    rx: *mut f64,
    ry: *mut f64,
    gx: *mut f64,
    gy: *mut f64,
    bx: *mut f64,
    by: *mut f64,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |p, i| match p.get_cHRM(&i.info) {
        Some(c) => {
            put(wx, c.whitex);
            put(wy, c.whitey);
            put(rx, c.redx);
            put(ry, c.redy);
            put(gx, c.greenx);
            put(gy, c.greeny);
            put(bx, c.bluex);
            put(by, c.bluey);
            PNG_INFO_cHRM
        }
        None => 0,
    })
}

// C: pngget.c:png_get_cHRM_XYZ
#[no_mangle]
pub unsafe extern "C" fn png_get_cHRM_XYZ(
    png_ptr: png_structp,
    info_ptr: png_infop,
    rx: *mut f64,
    ry: *mut f64,
    rz: *mut f64,
    gx: *mut f64,
    gy: *mut f64,
    gz: *mut f64,
    bx: *mut f64,
    by: *mut f64,
    bz: *mut f64,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |p, i| match p.get_cHRM_XYZ(&i.info) {
        Some(c) => {
            put(rx, c.red_x);
            put(ry, c.red_y);
            put(rz, c.red_z);
            put(gx, c.green_x);
            put(gy, c.green_y);
            put(gz, c.green_z);
            put(bx, c.blue_x);
            put(by, c.blue_y);
            put(bz, c.blue_z);
            PNG_INFO_cHRM
        }
        None => 0,
    })
}

// C: pngget.c:png_get_cHRM_fixed
#[no_mangle]
pub unsafe extern "C" fn png_get_cHRM_fixed(
    png_ptr: png_structp,
    info_ptr: png_infop,
    wx: *mut i32,
    wy: *mut i32,
    rx: *mut i32,
    ry: *mut i32,
    gx: *mut i32,
    gy: *mut i32,
    bx: *mut i32,
    by: *mut i32,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |p, i| {
        match p.get_cHRM_fixed(&i.info) {
            Some(c) => {
                put(wx, c.whitex);
                put(wy, c.whitey);
                put(rx, c.redx);
                put(ry, c.redy);
                put(gx, c.greenx);
                put(gy, c.greeny);
                put(bx, c.bluex);
                put(by, c.bluey);
                PNG_INFO_cHRM
            }
            None => 0,
        }
    })
}

// C: pngget.c:png_get_cHRM_XYZ_fixed
#[no_mangle]
pub unsafe extern "C" fn png_get_cHRM_XYZ_fixed(
    png_ptr: png_structp,
    info_ptr: png_infop,
    rx: *mut i32,
    ry: *mut i32,
    rz: *mut i32,
    gx: *mut i32,
    gy: *mut i32,
    gz: *mut i32,
    bx: *mut i32,
    by: *mut i32,
    bz: *mut i32,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |p, i| {
        match p.get_cHRM_XYZ_fixed(&i.info) {
            Some(c) => {
                put(rx, c.red_x);
                put(ry, c.red_y);
                put(rz, c.red_z);
                put(gx, c.green_x);
                put(gy, c.green_y);
                put(gz, c.green_z);
                put(bx, c.blue_x);
                put(by, c.blue_y);
                put(bz, c.blue_z);
                PNG_INFO_cHRM
            }
            None => 0,
        }
    })
}

// C: pngget.c:png_get_cICP
#[no_mangle]
pub unsafe extern "C" fn png_get_cICP(
    png_ptr: png_structp,
    info_ptr: png_infop,
    colour_primaries: *mut u8,
    transfer_function: *mut u8,
    matrix_coefficients: *mut u8,
    video_full_range_flag: *mut u8,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |_p, i| {
        if i.info.valid & PNG_INFO_cICP != 0
            && !colour_primaries.is_null()
            && !transfer_function.is_null()
            && !matrix_coefficients.is_null()
            && !video_full_range_flag.is_null()
        {
            *colour_primaries = i.info.cicp_colour_primaries;
            *transfer_function = i.info.cicp_transfer_function;
            *matrix_coefficients = i.info.cicp_matrix_coefficients;
            *video_full_range_flag = i.info.cicp_video_full_range_flag;
            return PNG_INFO_cICP;
        }
        0
    })
}

// C: pngget.c:png_get_cLLI
#[no_mangle]
pub unsafe extern "C" fn png_get_cLLI(
    png_ptr: png_structp,
    info_ptr: png_infop,
    max_cll: *mut f64,
    max_fall: *mut f64,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |p, i| match p.get_cLLI(&i.info) {
        Some((a, b)) => {
            put(max_cll, a);
            put(max_fall, b);
            PNG_INFO_cLLI
        }
        None => 0,
    })
}

// C: pngget.c:png_get_cLLI_fixed
#[no_mangle]
pub unsafe extern "C" fn png_get_cLLI_fixed(
    png_ptr: png_structp,
    info_ptr: png_infop,
    max_cll: *mut u32,
    max_fall: *mut u32,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |p, i| {
        match p.get_cLLI_fixed(&i.info) {
            Some((a, b)) => {
                put(max_cll, a);
                put(max_fall, b);
                PNG_INFO_cLLI
            }
            None => 0,
        }
    })
}

// C: pngget.c:png_get_eXIf (always warns, returns 0)
#[no_mangle]
pub unsafe extern "C" fn png_get_eXIf(
    png_ptr: png_structp,
    info_ptr: png_infop,
    _exif: *mut *mut u8,
) -> u32 {
    api_info(png_ptr, info_ptr, 0, |p, _i| Ok(p.get_eXIf()))
}

// C: pngget.c:png_get_eXIf_1
#[no_mangle]
pub unsafe extern "C" fn png_get_eXIf_1(
    png_ptr: png_structp,
    info_ptr: png_infop,
    num_exif: *mut u32,
    exif: *mut *mut u8,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |_p, i| {
        if i.info.valid & PNG_INFO_eXIf != 0 && !exif.is_null() {
            put(num_exif, i.info.num_exif);
            *exif = i.info.exif.as_mut_ptr();
            return PNG_INFO_eXIf;
        }
        0
    })
}

// C: pngget.c:png_get_gAMA
#[no_mangle]
pub unsafe extern "C" fn png_get_gAMA(
    png_ptr: png_structp,
    info_ptr: png_infop,
    file_gamma: *mut f64,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |p, i| match p.get_gAMA(&i.info) {
        Some(g) if !file_gamma.is_null() => {
            *file_gamma = g;
            PNG_INFO_gAMA
        }
        _ => 0,
    })
}

// C: pngget.c:png_get_gAMA_fixed
#[no_mangle]
pub unsafe extern "C" fn png_get_gAMA_fixed(
    png_ptr: png_structp,
    info_ptr: png_infop,
    file_gamma: *mut i32,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |p, i| {
        match p.get_gAMA_fixed(&i.info) {
            Some(g) => {
                put(file_gamma, g);
                PNG_INFO_gAMA
            }
            None => 0,
        }
    })
}

// C: pngget.c:png_get_hIST
#[no_mangle]
pub unsafe extern "C" fn png_get_hIST(
    png_ptr: png_structp,
    info_ptr: png_infop,
    hist: *mut *mut u16,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |_p, i| {
        if i.info.valid & PNG_INFO_hIST != 0 && !hist.is_null() {
            *hist = i.info.hist.as_mut_ptr();
            return PNG_INFO_hIST;
        }
        0
    })
}

// C: pngget.c:png_get_IHDR
#[no_mangle]
pub unsafe extern "C" fn png_get_IHDR(
    png_ptr: png_structp,
    info_ptr: png_infop,
    width: *mut u32,
    height: *mut u32,
    bit_depth: *mut c_int,
    color_type: *mut c_int,
    interlace_type: *mut c_int,
    compression_type: *mut c_int,
    filter_type: *mut c_int,
) -> u32 {
    if png_ptr.is_null() || info_ptr.is_null() {
        return 0;
    }
    {
        let i = &(*info_ptr).info;
        put(width, i.width);
        put(height, i.height);
        put(bit_depth, i.bit_depth as c_int);
        put(color_type, i.color_type as c_int);
        put(compression_type, i.compression_type as c_int);
        put(filter_type, i.filter_type as c_int);
        put(interlace_type, i.interlace_type as c_int);
    }
    // The values were assigned; the core re-checks them (png_check_IHDR) and may raise an error.
    api_info(png_ptr, info_ptr, 1, |p, i| p.get_IHDR(&i.info).map(|_| 1))
}

// C: pngget.c:png_get_mDCV
#[no_mangle]
pub unsafe extern "C" fn png_get_mDCV(
    png_ptr: png_structp,
    info_ptr: png_infop,
    wx: *mut f64,
    wy: *mut f64,
    rx: *mut f64,
    ry: *mut f64,
    gx: *mut f64,
    gy: *mut f64,
    bx: *mut f64,
    by: *mut f64,
    max_dl: *mut f64,
    min_dl: *mut f64,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |p, i| match p.get_mDCV(&i.info) {
        Some(m) => {
            put(wx, m.white_x);
            put(wy, m.white_y);
            put(rx, m.red_x);
            put(ry, m.red_y);
            put(gx, m.green_x);
            put(gy, m.green_y);
            put(bx, m.blue_x);
            put(by, m.blue_y);
            put(max_dl, m.mastering_max_dl);
            put(min_dl, m.mastering_min_dl);
            PNG_INFO_mDCV
        }
        None => 0,
    })
}

// C: pngget.c:png_get_mDCV_fixed
#[no_mangle]
pub unsafe extern "C" fn png_get_mDCV_fixed(
    png_ptr: png_structp,
    info_ptr: png_infop,
    wx: *mut i32,
    wy: *mut i32,
    rx: *mut i32,
    ry: *mut i32,
    gx: *mut i32,
    gy: *mut i32,
    bx: *mut i32,
    by: *mut i32,
    max_dl: *mut u32,
    min_dl: *mut u32,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |p, i| {
        match p.get_mDCV_fixed(&i.info) {
            Some(m) => {
                put(wx, m.white_x);
                put(wy, m.white_y);
                put(rx, m.red_x);
                put(ry, m.red_y);
                put(gx, m.green_x);
                put(gy, m.green_y);
                put(bx, m.blue_x);
                put(by, m.blue_y);
                put(max_dl, m.mastering_max_dl);
                put(min_dl, m.mastering_min_dl);
                PNG_INFO_mDCV
            }
            None => 0,
        }
    })
}

// C: pngget.c:png_get_oFFs
#[no_mangle]
pub unsafe extern "C" fn png_get_oFFs(
    png_ptr: png_structp,
    info_ptr: png_infop,
    offset_x: *mut i32,
    offset_y: *mut i32,
    unit_type: *mut c_int,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |_p, i| {
        if i.info.valid & PNG_INFO_oFFs != 0
            && !offset_x.is_null()
            && !offset_y.is_null()
            && !unit_type.is_null()
        {
            *offset_x = i.info.x_offset;
            *offset_y = i.info.y_offset;
            *unit_type = i.info.offset_unit_type as c_int;
            return PNG_INFO_oFFs;
        }
        0
    })
}

// C: pngget.c:png_get_pCAL
#[no_mangle]
pub unsafe extern "C" fn png_get_pCAL(
    png_ptr: png_structp,
    info_ptr: png_infop,
    purpose: *mut *mut c_char,
    x0: *mut i32,
    x1: *mut i32,
    type_: *mut c_int,
    nparams: *mut c_int,
    units: *mut *mut c_char,
    params: *mut *mut *mut c_char,
) -> u32 {
    if png_ptr.is_null() || info_ptr.is_null() {
        return 0;
    }
    let valid = (*info_ptr).info.valid & PNG_INFO_pCAL != 0;
    if valid
        && !purpose.is_null()
        && !x0.is_null()
        && !x1.is_null()
        && !type_.is_null()
        && !nparams.is_null()
        && !units.is_null()
        && !params.is_null()
    {
        let (p0, p1, t, n) = {
            let i = &(*info_ptr).info;
            (i.pcal_x0, i.pcal_x1, i.pcal_type, i.pcal_nparams)
        };
        let v = view(info_ptr);
        *purpose = v.pcal_purpose.as_mut_ptr() as *mut c_char;
        *x0 = p0;
        *x1 = p1;
        *type_ = t as c_int;
        *nparams = n as c_int;
        *units = v.pcal_units.as_mut_ptr() as *mut c_char;
        *params = v.pcal_params.as_mut_ptr();
        return PNG_INFO_pCAL;
    }
    0
}

// C: pngget.c:png_get_pHYs
#[no_mangle]
pub unsafe extern "C" fn png_get_pHYs(
    png_ptr: png_structp,
    info_ptr: png_infop,
    res_x: *mut u32,
    res_y: *mut u32,
    unit_type: *mut c_int,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |_p, i| {
        let mut retval = 0;
        if i.info.valid & PNG_INFO_pHYs != 0 {
            if !res_x.is_null() {
                *res_x = i.info.x_pixels_per_unit;
                retval |= PNG_INFO_pHYs;
            }
            if !res_y.is_null() {
                *res_y = i.info.y_pixels_per_unit;
                retval |= PNG_INFO_pHYs;
            }
            if !unit_type.is_null() {
                *unit_type = i.info.phys_unit_type as c_int;
                retval |= PNG_INFO_pHYs;
            }
        }
        retval
    })
}

// C: pngget.c:png_get_pHYs_dpi
#[no_mangle]
pub unsafe extern "C" fn png_get_pHYs_dpi(
    png_ptr: png_structp,
    info_ptr: png_infop,
    res_x: *mut u32,
    res_y: *mut u32,
    unit_type: *mut c_int,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |_p, i| {
        let mut retval = 0;
        if i.info.valid & PNG_INFO_pHYs != 0 {
            if !res_x.is_null() {
                *res_x = i.info.x_pixels_per_unit;
                retval |= PNG_INFO_pHYs;
            }
            if !res_y.is_null() {
                *res_y = i.info.y_pixels_per_unit;
                retval |= PNG_INFO_pHYs;
            }
            if !unit_type.is_null() {
                *unit_type = i.info.phys_unit_type as c_int;
                retval |= PNG_INFO_pHYs;
                if *unit_type == 1 {
                    if !res_x.is_null() {
                        *res_x = (*res_x as f64 * 0.0254 + 0.50) as u32;
                    }
                    if !res_y.is_null() {
                        *res_y = (*res_y as f64 * 0.0254 + 0.50) as u32;
                    }
                }
            }
        }
        retval
    })
}

// C: pngget.c:png_get_PLTE
#[no_mangle]
pub unsafe extern "C" fn png_get_PLTE(
    png_ptr: png_structp,
    info_ptr: png_infop,
    palette: *mut *mut Color,
    num_palette: *mut c_int,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |_p, i| {
        if i.info.valid & PNG_INFO_PLTE != 0 && !palette.is_null() {
            *palette = i.info.palette.as_mut_ptr();
            put(num_palette, i.info.num_palette as c_int);
            return PNG_INFO_PLTE;
        }
        0
    })
}

// C: pngget.c:png_get_sBIT
#[no_mangle]
pub unsafe extern "C" fn png_get_sBIT(
    png_ptr: png_structp,
    info_ptr: png_infop,
    sig_bit: *mut *mut Color8,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |_p, i| {
        if i.info.valid & PNG_INFO_sBIT != 0 && !sig_bit.is_null() {
            *sig_bit = &mut i.info.sig_bit;
            return PNG_INFO_sBIT;
        }
        0
    })
}

// C: pngget.c:png_get_sRGB
#[no_mangle]
pub unsafe extern "C" fn png_get_sRGB(
    png_ptr: png_structp,
    info_ptr: png_infop,
    file_srgb_intent: *mut c_int,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |p, i| match p.get_sRGB(&i.info) {
        Some(v) => {
            put(file_srgb_intent, v);
            PNG_INFO_sRGB
        }
        None => 0,
    })
}

// C: pngget.c:png_get_iCCP
#[no_mangle]
pub unsafe extern "C" fn png_get_iCCP(
    png_ptr: png_structp,
    info_ptr: png_infop,
    name: *mut *mut c_char,
    compression_type: *mut c_int,
    profile: *mut *mut u8,
    proflen: *mut u32,
) -> u32 {
    if png_ptr.is_null() || info_ptr.is_null() {
        return 0;
    }
    if (*info_ptr).info.valid & PNG_INFO_iCCP != 0
        && !name.is_null()
        && !profile.is_null()
        && !proflen.is_null()
    {
        let (pl, ct) = match (*png_ptr).png.get_iCCP(&(*info_ptr).info) {
            Some(r) => (r.proflen, r.compression_type),
            None => return 0,
        };
        let v = view(info_ptr);
        *name = v.iccp_name.as_mut_ptr() as *mut c_char;
        *profile = (*info_ptr).info.iccp_profile.as_mut_ptr();
        *proflen = pl;
        put(compression_type, ct);
        return PNG_INFO_iCCP;
    }
    0
}

// C: pngget.c:png_get_sPLT
#[no_mangle]
pub unsafe extern "C" fn png_get_sPLT(
    png_ptr: png_structp,
    info_ptr: png_infop,
    spalettes: *mut *mut CSplt,
) -> c_int {
    if png_ptr.is_null() || info_ptr.is_null() || spalettes.is_null() {
        return 0;
    }
    let n = (*info_ptr).info.splt_palettes.len();
    let v = view(info_ptr);
    *spalettes = if n == 0 {
        ptr::null_mut()
    } else {
        v.splt.as_mut_ptr()
    };
    n as c_int
}

// C: pngget.c:png_get_text
#[no_mangle]
pub unsafe extern "C" fn png_get_text(
    png_ptr: png_structp,
    info_ptr: png_infop,
    text_ptr: *mut *mut CText,
    num_text: *mut c_int,
) -> c_int {
    if png_ptr.is_null() || info_ptr.is_null() {
        return 0;
    }
    let n = (*info_ptr).info.text.len();
    if n > 0 {
        let v = view(info_ptr);
        if !text_ptr.is_null() {
            *text_ptr = v.text.as_mut_ptr();
        }
        put(num_text, n as c_int);
        return n as c_int;
    }
    put(num_text, 0);
    0
}

// C: pngget.c:png_get_tIME
#[no_mangle]
pub unsafe extern "C" fn png_get_tIME(
    png_ptr: png_structp,
    info_ptr: png_infop,
    mod_time: *mut *mut Time,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |_p, i| {
        if i.info.valid & PNG_INFO_tIME != 0 && !mod_time.is_null() {
            *mod_time = &mut i.info.mod_time;
            return PNG_INFO_tIME;
        }
        0
    })
}

// C: pngget.c:png_get_tRNS
#[no_mangle]
pub unsafe extern "C" fn png_get_tRNS(
    png_ptr: png_structp,
    info_ptr: png_infop,
    trans_alpha: *mut *mut u8,
    num_trans: *mut c_int,
    trans_color: *mut *mut Color16,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |_p, i| {
        let mut retval = 0;
        if i.info.valid & PNG_INFO_tRNS != 0 {
            if i.info.color_type == PNG_COLOR_TYPE_PALETTE as u8 {
                if !trans_alpha.is_null() {
                    *trans_alpha = if i.info.trans_alpha.is_empty() {
                        ptr::null_mut()
                    } else {
                        i.info.trans_alpha.as_mut_ptr()
                    };
                    retval |= PNG_INFO_tRNS;
                }
                if !trans_color.is_null() {
                    *trans_color = &mut i.info.trans_color;
                }
            } else {
                if !trans_color.is_null() {
                    *trans_color = &mut i.info.trans_color;
                    retval |= PNG_INFO_tRNS;
                }
                if !trans_alpha.is_null() {
                    *trans_alpha = ptr::null_mut();
                }
            }
            if !num_trans.is_null() {
                *num_trans = i.info.num_trans as c_int;
                retval |= PNG_INFO_tRNS;
            }
        }
        retval
    })
}

// C: pngget.c:png_get_sCAL
#[no_mangle]
pub unsafe extern "C" fn png_get_sCAL(
    png_ptr: png_structp,
    info_ptr: png_infop,
    unit: *mut c_int,
    width: *mut f64,
    height: *mut f64,
) -> u32 {
    get_info(png_ptr, info_ptr, 0, |p, i| match p.get_sCAL(&i.info) {
        Some((u, w, h)) => {
            put(unit, u);
            put(width, w);
            put(height, h);
            PNG_INFO_sCAL
        }
        None => 0,
    })
}

// C: pngget.c:png_get_sCAL_fixed
#[no_mangle]
pub unsafe extern "C" fn png_get_sCAL_fixed(
    png_ptr: png_structp,
    info_ptr: png_infop,
    unit: *mut c_int,
    width: *mut i32,
    height: *mut i32,
) -> u32 {
    api_info(png_ptr, info_ptr, 0, |p, i| {
        match p.get_sCAL_fixed(&i.info)? {
            Some((u, w, h)) => {
                put(unit, u);
                put(width, w);
                put(height, h);
                Ok(PNG_INFO_sCAL)
            }
            None => Ok(0),
        }
    })
}

// C: pngget.c:png_get_sCAL_s
#[no_mangle]
pub unsafe extern "C" fn png_get_sCAL_s(
    png_ptr: png_structp,
    info_ptr: png_infop,
    unit: *mut c_int,
    width: *mut *mut c_char,
    height: *mut *mut c_char,
) -> u32 {
    if png_ptr.is_null() || info_ptr.is_null() {
        return 0;
    }
    if (*info_ptr).info.valid & PNG_INFO_sCAL != 0 {
        let u = (*info_ptr).info.scal_unit as c_int;
        let v = view(info_ptr);
        put(unit, u);
        if !width.is_null() {
            *width = v.scal_w.as_mut_ptr() as *mut c_char;
        }
        if !height.is_null() {
            *height = v.scal_h.as_mut_ptr() as *mut c_char;
        }
        return PNG_INFO_sCAL;
    }
    0
}

// C: pngget.c:png_get_unknown_chunks
#[no_mangle]
pub unsafe extern "C" fn png_get_unknown_chunks(
    png_ptr: png_structp,
    info_ptr: png_infop,
    unknowns: *mut *mut CUnknownChunk,
) -> c_int {
    if png_ptr.is_null() || info_ptr.is_null() || unknowns.is_null() {
        return 0;
    }
    let n = (*info_ptr).info.unknown_chunks.len();
    let v = view(info_ptr);
    *unknowns = if n == 0 {
        ptr::null_mut()
    } else {
        v.unknown.as_mut_ptr()
    };
    n as c_int
}

// -------------------------------------------------------------------------------------------------------------
// png_struct getters
// -------------------------------------------------------------------------------------------------------------

// C: pngget.c:png_get_rgb_to_gray_status
#[no_mangle]
pub unsafe extern "C" fn png_get_rgb_to_gray_status(png_ptr: png_structp) -> u8 {
    get(png_ptr, 0, |p| p.get_rgb_to_gray_status())
}

// C: pngget.c:png_get_compression_buffer_size
#[no_mangle]
pub unsafe extern "C" fn png_get_compression_buffer_size(png_ptr: png_structp) -> usize {
    get(png_ptr, 0, |p| p.get_compression_buffer_size())
}

// C: pngget.c:png_get_user_width_max
#[no_mangle]
pub unsafe extern "C" fn png_get_user_width_max(png_ptr: png_structp) -> u32 {
    get(png_ptr, 0, |p| p.get_user_width_max())
}

// C: pngget.c:png_get_user_height_max
#[no_mangle]
pub unsafe extern "C" fn png_get_user_height_max(png_ptr: png_structp) -> u32 {
    get(png_ptr, 0, |p| p.get_user_height_max())
}

// C: pngget.c:png_get_chunk_cache_max
#[no_mangle]
pub unsafe extern "C" fn png_get_chunk_cache_max(png_ptr: png_structp) -> u32 {
    get(png_ptr, 0, |p| p.get_chunk_cache_max())
}

// C: pngget.c:png_get_chunk_malloc_max
#[no_mangle]
pub unsafe extern "C" fn png_get_chunk_malloc_max(png_ptr: png_structp) -> usize {
    get(png_ptr, 0, |p| p.get_chunk_malloc_max())
}

// C: pngget.c:png_get_io_state
#[no_mangle]
pub unsafe extern "C" fn png_get_io_state(png_ptr: png_structp) -> u32 {
    get(png_ptr, 0, |p| p.get_io_state())
}

// C: pngget.c:png_get_io_chunk_type
#[no_mangle]
pub unsafe extern "C" fn png_get_io_chunk_type(png_ptr: png_structp) -> u32 {
    get(png_ptr, 0, |p| p.get_io_chunk_type())
}

// C: pngget.c:png_get_palette_max
#[no_mangle]
pub unsafe extern "C" fn png_get_palette_max(png_ptr: png_structp, info_ptr: png_infop) -> c_int {
    get_info(png_ptr, info_ptr, -1, |p, i| p.get_palette_max(&i.info))
}

// -------------------------------------------------------------------------------------------------------------
// Strings and byte helpers
// -------------------------------------------------------------------------------------------------------------

macro_rules! static_cstr {
    ($f:expr) => {{
        static CELL: std::sync::OnceLock<std::ffi::CString> = std::sync::OnceLock::new();
        CELL.get_or_init(|| std::ffi::CString::new($f).unwrap())
            .as_ptr()
    }};
}

// C: png.c:png_get_copyright
#[no_mangle]
pub unsafe extern "C" fn png_get_copyright(_png_ptr: png_structp) -> *const c_char {
    static_cstr!(rs_libpng::png::get_copyright())
}

// C: png.c:png_get_libpng_ver
#[no_mangle]
pub unsafe extern "C" fn png_get_libpng_ver(_png_ptr: png_structp) -> *const c_char {
    static_cstr!(rs_libpng::png::get_libpng_ver())
}

// C: png.c:png_get_header_ver
#[no_mangle]
pub unsafe extern "C" fn png_get_header_ver(_png_ptr: png_structp) -> *const c_char {
    static_cstr!(rs_libpng::png::get_header_ver())
}

// C: png.c:png_get_header_version
#[no_mangle]
pub unsafe extern "C" fn png_get_header_version(_png_ptr: png_structp) -> *const c_char {
    static_cstr!(rs_libpng::png::get_header_version())
}

// C: png.c:png_access_version_number
#[no_mangle]
pub unsafe extern "C" fn png_access_version_number() -> u32 {
    rs_libpng::png::access_version_number()
}

// C: png.c:png_sig_cmp
#[no_mangle]
pub unsafe extern "C" fn png_sig_cmp(sig: *const u8, start: usize, num_to_check: usize) -> c_int {
    let mut n = num_to_check;
    if n > 8 {
        n = 8;
    } else if n < 1 {
        return -1;
    }
    if start > 7 {
        return -1;
    }
    if start + n > 8 {
        n = 8 - start;
    }
    rs_libpng::png::sig_cmp(slice_of(sig, start + n), start, n)
}

// C: pngrutil.c:png_get_uint_32
#[no_mangle]
pub unsafe extern "C" fn png_get_uint_32(buf: *const u8) -> u32 {
    rs_libpng::rutil::get_uint_32(slice_of(buf, 4))
}

// C: pngrutil.c:png_get_uint_16
#[no_mangle]
pub unsafe extern "C" fn png_get_uint_16(buf: *const u8) -> u16 {
    rs_libpng::rutil::get_uint_16(slice_of(buf, 2))
}

// C: pngrutil.c:png_get_int_32
#[no_mangle]
pub unsafe extern "C" fn png_get_int_32(buf: *const u8) -> i32 {
    rs_libpng::rutil::get_int_32(slice_of(buf, 4))
}

// C: pngrutil.c:png_get_uint_31
#[no_mangle]
pub unsafe extern "C" fn png_get_uint_31(png_ptr: png_structp, buf: *const u8) -> u32 {
    api(png_ptr, 0, |s| s.png.get_uint_31(slice_of(buf, 4)))
}

// C: png.c:png_save_uint_32
#[no_mangle]
pub unsafe extern "C" fn png_save_uint_32(buf: *mut u8, i: u32) {
    if !buf.is_null() {
        rs_libpng::png::save_uint_32(std::slice::from_raw_parts_mut(buf, 4), i);
    }
}

// C: png.c:png_save_int_32
#[no_mangle]
pub unsafe extern "C" fn png_save_int_32(buf: *mut u8, i: i32) {
    if !buf.is_null() {
        rs_libpng::png::save_int_32(std::slice::from_raw_parts_mut(buf, 4), i);
    }
}

// C: png.c:png_save_uint_16
#[no_mangle]
pub unsafe extern "C" fn png_save_uint_16(buf: *mut u8, i: u32) {
    if !buf.is_null() {
        rs_libpng::png::save_uint_16(std::slice::from_raw_parts_mut(buf, 2), i);
    }
}

// C: png.c:png_convert_to_rfc1123_buffer
#[no_mangle]
pub unsafe extern "C" fn png_convert_to_rfc1123_buffer(
    out: *mut c_char,
    ptime: *const Time,
) -> c_int {
    if out.is_null() || ptime.is_null() {
        return 0;
    }
    let mut buf = [0u8; 29];
    let ok = rs_libpng::png::convert_to_rfc1123_buffer(&mut buf, &*ptime);
    if ok {
        ptr::copy_nonoverlapping(buf.as_ptr(), out as *mut u8, 29);
    }
    ok as c_int
}

// C: png.c:png_convert_to_rfc1123
#[no_mangle]
pub unsafe extern "C" fn png_convert_to_rfc1123(
    png_ptr: png_structp,
    ptime: *const Time,
) -> *const c_char {
    if png_ptr.is_null() || ptime.is_null() {
        return ptr::null();
    }
    let t = *ptime;
    api(png_ptr, ptr::null(), move |s| {
        match s.png.convert_to_rfc1123(&t) {
            Some(v) => {
                let n = v.len().min(28);
                s.c.time_buf = [0; 32];
                s.c.time_buf[..n].copy_from_slice(&v[..n]);
                Ok(s.c.time_buf.as_ptr() as *const c_char)
            }
            None => Ok(ptr::null()),
        }
    })
}

#[allow(dead_code)]
fn _unused_imports() -> Option<InfoS> {
    None
}
