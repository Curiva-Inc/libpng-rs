//! Transform setters: pngrtran.c / pngtrans.c / pngwtran.c exports (`png_set_expand*`, `png_set_strip_*`,
//! `png_set_gamma*`, `png_set_background*`, `png_set_filler`, ...), `png_set_crc_action`, `png_build_grayscale_palette`
//! and `png_convert_from_{struct_tm,time_t}`.
//!
//! The user-transform registration (`png_set_{read,write}_user_transform_fn`, `png_set_user_transform_info`,
//! `png_get_user_transform_ptr`) lives in `io.rs`.
use crate::ffi::*;
use crate::util::*;
use rs_libpng::*;
use std::os::raw::c_int;

/// `void png_set_xxx(png_structrp)` whose core method returns `Result<()>` (a transform setter that can raise
/// `png_app_error`).
macro_rules! rtran0 {
    ($name:ident, $method:ident) => {
        #[no_mangle]
        pub unsafe extern "C" fn $name(png_ptr: png_structp) {
            api(png_ptr, (), |s| s.png.$method())
        }
    };
}

/// `void png_set_xxx(png_structrp)` whose core method cannot fail.
macro_rules! plain0 {
    ($name:ident, $method:ident) => {
        #[no_mangle]
        pub unsafe extern "C" fn $name(png_ptr: png_structp) {
            api(png_ptr, (), |s| {
                s.png.$method();
                Ok(())
            })
        }
    };
}

// C: pngrtran.c:png_set_expand
rtran0!(png_set_expand, set_expand);
// C: pngrtran.c:png_set_palette_to_rgb
rtran0!(png_set_palette_to_rgb, set_palette_to_rgb);
// C: pngrtran.c:png_set_expand_gray_1_2_4_to_8
rtran0!(png_set_expand_gray_1_2_4_to_8, set_expand_gray_1_2_4_to_8);
// C: pngrtran.c:png_set_tRNS_to_alpha
rtran0!(png_set_tRNS_to_alpha, set_tRNS_to_alpha);
// C: pngrtran.c:png_set_expand_16
rtran0!(png_set_expand_16, set_expand_16);
// C: pngrtran.c:png_set_gray_to_rgb
rtran0!(png_set_gray_to_rgb, set_gray_to_rgb);
// C: pngrtran.c:png_set_scale_16
rtran0!(png_set_scale_16, set_scale_16);
// C: pngrtran.c:png_set_strip_16
rtran0!(png_set_strip_16, set_strip_16);
// C: pngrtran.c:png_set_strip_alpha
rtran0!(png_set_strip_alpha, set_strip_alpha);

// C: pngtrans.c:png_set_bgr
plain0!(png_set_bgr, set_bgr);
// C: pngtrans.c:png_set_swap
plain0!(png_set_swap, set_swap);
// C: pngtrans.c:png_set_packing
plain0!(png_set_packing, set_packing);
// C: pngtrans.c:png_set_packswap
plain0!(png_set_packswap, set_packswap);
// C: pngtrans.c:png_set_swap_alpha
plain0!(png_set_swap_alpha, set_swap_alpha);
// C: pngtrans.c:png_set_invert_alpha
plain0!(png_set_invert_alpha, set_invert_alpha);
// C: pngtrans.c:png_set_invert_mono
plain0!(png_set_invert_mono, set_invert_mono);

// C: pngtrans.c:png_set_interlace_handling
#[no_mangle]
pub unsafe extern "C" fn png_set_interlace_handling(png_ptr: png_structp) -> c_int {
    api(png_ptr, 1, |s| Ok(s.png.set_interlace_handling()))
}

// C: pngtrans.c:png_set_filler
#[no_mangle]
pub unsafe extern "C" fn png_set_filler(png_ptr: png_structp, filler: u32, filler_loc: c_int) {
    api(png_ptr, (), move |s| s.png.set_filler(filler, filler_loc))
}

// C: pngtrans.c:png_set_add_alpha
#[no_mangle]
pub unsafe extern "C" fn png_set_add_alpha(png_ptr: png_structp, filler: u32, filler_loc: c_int) {
    api(png_ptr, (), move |s| {
        s.png.set_add_alpha(filler, filler_loc)
    })
}

// C: pngtrans.c:png_set_shift
#[no_mangle]
pub unsafe extern "C" fn png_set_shift(png_ptr: png_structp, true_bits: *const Color8) {
    let tb = if true_bits.is_null() {
        None
    } else {
        Some(*true_bits)
    };
    api(png_ptr, (), move |s| s.png.set_shift(tb.as_ref()))
}

// C: pngrtran.c:png_set_rgb_to_gray
#[no_mangle]
pub unsafe extern "C" fn png_set_rgb_to_gray(
    png_ptr: png_structp,
    error_action: c_int,
    red: f64,
    green: f64,
) {
    api(png_ptr, (), move |s| {
        s.png.set_rgb_to_gray(error_action, red, green)
    })
}

// C: pngrtran.c:png_set_rgb_to_gray_fixed
#[no_mangle]
pub unsafe extern "C" fn png_set_rgb_to_gray_fixed(
    png_ptr: png_structp,
    error_action: c_int,
    red: i32,
    green: i32,
) {
    api(png_ptr, (), move |s| {
        s.png.set_rgb_to_gray_fixed(error_action, red, green)
    })
}

// C: pngrtran.c:png_set_alpha_mode
#[no_mangle]
pub unsafe extern "C" fn png_set_alpha_mode(png_ptr: png_structp, mode: c_int, output_gamma: f64) {
    api(png_ptr, (), move |s| {
        s.png.set_alpha_mode(mode, output_gamma)
    })
}

// C: pngrtran.c:png_set_alpha_mode_fixed
#[no_mangle]
pub unsafe extern "C" fn png_set_alpha_mode_fixed(
    png_ptr: png_structp,
    mode: c_int,
    output_gamma: i32,
) {
    api(png_ptr, (), move |s| {
        s.png.set_alpha_mode_fixed(mode, output_gamma)
    })
}

// C: pngrtran.c:png_set_background
#[no_mangle]
pub unsafe extern "C" fn png_set_background(
    png_ptr: png_structp,
    background_color: *const Color16,
    background_gamma_code: c_int,
    need_expand: c_int,
    background_gamma: f64,
) {
    let bg = if background_color.is_null() {
        None
    } else {
        Some(*background_color)
    };
    api(png_ptr, (), move |s| {
        s.png.set_background(
            bg.as_ref(),
            background_gamma_code,
            need_expand,
            background_gamma,
        )
    })
}

// C: pngrtran.c:png_set_background_fixed
#[no_mangle]
pub unsafe extern "C" fn png_set_background_fixed(
    png_ptr: png_structp,
    background_color: *const Color16,
    background_gamma_code: c_int,
    need_expand: c_int,
    background_gamma: i32,
) {
    let bg = if background_color.is_null() {
        None
    } else {
        Some(*background_color)
    };
    api(png_ptr, (), move |s| {
        s.png.set_background_fixed(
            bg.as_ref(),
            background_gamma_code,
            need_expand,
            background_gamma,
        )
    })
}

// C: pngrtran.c:png_set_gamma
#[no_mangle]
pub unsafe extern "C" fn png_set_gamma(png_ptr: png_structp, scrn_gamma: f64, file_gamma: f64) {
    api(png_ptr, (), move |s| {
        s.png.set_gamma(scrn_gamma, file_gamma)
    })
}

// C: pngrtran.c:png_set_gamma_fixed
#[no_mangle]
pub unsafe extern "C" fn png_set_gamma_fixed(
    png_ptr: png_structp,
    scrn_gamma: i32,
    file_gamma: i32,
) {
    api(png_ptr, (), move |s| {
        s.png.set_gamma_fixed(scrn_gamma, file_gamma)
    })
}

// C: pngrtran.c:png_set_quantize
#[no_mangle]
pub unsafe extern "C" fn png_set_quantize(
    png_ptr: png_structp,
    palette: *mut Color,
    num_palette: c_int,
    maximum_colors: c_int,
    histogram: *const u16,
    full_quantize: c_int,
) {
    if png_ptr.is_null() {
        return;
    }
    if palette.is_null() {
        // The C only checks png_rtran_ok() (which can raise png_app_error) and returns.
        api(png_ptr, (), |s| s.png.rtran_ok(false).map(|_| ()));
        return;
    }
    // The core sorts/reduces the application's palette in place (like the C): work on a copy of its
    // `num_palette` entries and copy the result back once the core has finished (nothing with a destructor may be
    // alive when an error is raised, so the copy-back goes through a result slot owned by this frame).
    let n = if num_palette > 0 {
        num_palette as usize
    } else {
        0
    };
    let mut work: Vec<Color> = slice_of(palette as *const Color, n).to_vec();
    let hist: Option<Vec<u16>> = if histogram.is_null() {
        None
    } else {
        Some(slice_of(histogram, n).to_vec())
    };
    let r = run_core(png_ptr, |s| {
        let r = s.png.set_quantize(
            &mut work,
            num_palette,
            maximum_colors,
            hist.as_deref(),
            full_quantize,
        );
        Ok(r)
    });
    // `work` holds what the core did to the palette, also when it failed half way (C modified it in place).
    if n > 0 {
        std::ptr::copy_nonoverlapping(work.as_ptr(), palette, n);
    }
    drop(work);
    drop(hist);
    match r {
        Ok(Ok(())) => {}
        Ok(Err(e)) => raise(png_ptr, if e.longjmp_val == 0 { 1 } else { e.longjmp_val }),
        Err(v) => raise(png_ptr, v),
    }
}

// C: pngrtran.c:png_set_crc_action
#[no_mangle]
pub unsafe extern "C" fn png_set_crc_action(
    png_ptr: png_structp,
    crit_action: c_int,
    ancil_action: c_int,
) {
    api(png_ptr, (), move |s| {
        s.png.set_crc_action(crit_action, ancil_action);
        Ok(())
    })
}

// C: png.c:png_build_grayscale_palette
#[no_mangle]
pub unsafe extern "C" fn png_build_grayscale_palette(bit_depth: c_int, palette: *mut Color) {
    if palette.is_null() {
        return;
    }
    let n = match bit_depth {
        1 => 2,
        2 => 4,
        4 => 16,
        8 => 256,
        _ => return,
    };
    rs_libpng::png::build_grayscale_palette(bit_depth, std::slice::from_raw_parts_mut(palette, n));
}

// C: pngwrite.c:png_convert_from_struct_tm
#[no_mangle]
pub unsafe extern "C" fn png_convert_from_struct_tm(ptime: *mut Time, ttime: *const libc::tm) {
    if ptime.is_null() || ttime.is_null() {
        return;
    }
    let t = &*ttime;
    let tm = rs_libpng::write::Tm {
        tm_sec: t.tm_sec,
        tm_min: t.tm_min,
        tm_hour: t.tm_hour,
        tm_mday: t.tm_mday,
        tm_mon: t.tm_mon,
        tm_year: t.tm_year,
        tm_wday: t.tm_wday,
        tm_yday: t.tm_yday,
        tm_isdst: t.tm_isdst,
    };
    rs_libpng::write::convert_from_struct_tm(&mut *ptime, &tm);
}

// C: pngwrite.c:png_convert_from_time_t
#[no_mangle]
pub unsafe extern "C" fn png_convert_from_time_t(ptime: *mut Time, ttime: libc::time_t) {
    if ptime.is_null() {
        return;
    }
    rs_libpng::write::convert_from_time_t(&mut *ptime, ttime as i64);
}
