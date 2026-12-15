//! The gamma tests: threshold, transform, sBIT, 16-to-8, background composition and alpha mode.
// C: pngvalid.c:9129 GAMMA TESTS

use super::images::*;
use super::standard::*;
use super::*;
use crate::{err, out};
use std::cell::RefCell;
use std::rc::Rc;

/// `PNG_GAMMA_THRESHOLD` (`PNG_GAMMA_THRESHOLD_FIXED*.00001`)
const PNG_GAMMA_THRESHOLD: f64 = 5000.0 * 0.00001;

pub const ALPHA_MODE_OFFSET: i32 = 4;

/// `gamma_display`
pub struct GammaDisplay {
    pub this: StandardDisplay,
    pub pm: Pm,
    pub file_gamma: f64,
    pub screen_gamma: f64,
    pub background_gamma: f64,
    pub sbit: u8,
    pub threshold_test: bool,
    pub use_input_precision: bool,
    pub scale16: bool,
    pub expand16: bool,
    pub do_background: i32,
    pub background_color: Color16,
    pub maxerrout: f64,
    pub maxerrpc: f64,
    pub maxerrabs: f64,
}

/// `gamma_display_init`
// C: pngvalid.c:gamma_display_init
#[allow(clippy::too_many_arguments)]
fn gamma_display_init(
    pm: &Pm,
    id: u32,
    file_gamma: f64,
    screen_gamma: f64,
    sbit: u8,
    threshold_test: bool,
    use_input_precision: bool,
    scale16: bool,
    expand16: bool,
    do_background: i32,
    background_color: Option<&Color16>,
    background_gamma: f64,
) -> Result<GammaDisplay> {
    let uui = pm.r().use_update_info;
    let this = standard_display_init(pm, id, false, uui)?;
    let bc = match background_color {
        Some(b) if do_background != 0 => *b,
        _ => Color16::default(),
    };
    Ok(GammaDisplay {
        this,
        pm: pm.clone(),
        file_gamma,
        screen_gamma,
        background_gamma,
        sbit,
        threshold_test,
        use_input_precision,
        scale16,
        expand16,
        do_background,
        background_color: bc,
        maxerrout: 0.0,
        maxerrpc: 0.0,
        maxerrabs: 0.0,
    })
}

/// `gamma_info_imp`
// C: pngvalid.c:gamma_info_imp
fn gamma_info_imp(dp: &mut GammaDisplay, pp: &mut Png, pi: &mut Info) -> Result<()> {
    standard_info_part1(&mut dp.this, pp, pi)?;

    if dp.scale16 {
        pp.set_scale_16()?;
    }
    if dp.expand16 {
        pp.set_expand_16()?;
    }

    if dp.do_background >= ALPHA_MODE_OFFSET {
        let mode = dp.do_background - ALPHA_MODE_OFFSET;
        let sg = dp.screen_gamma;
        pp.set_alpha_mode(mode, sg)?;
        if mode == PNG_ALPHA_STANDARD && sg != 1.0 {
            pp.set_gamma(sg, dp.file_gamma)?;
        }
    } else {
        pp.set_gamma(dp.screen_gamma, dp.file_gamma)?;
        if dp.do_background != 0 {
            let bg = dp.background_gamma;
            let bc = dp.background_color;
            pp.set_background(Some(&bc), dp.do_background, 0, bg)?;
        }
    }

    let mut i = dp.this.use_update_info;
    loop {
        pp.read_update_info(pi)?;
        i -= 1;
        if i <= 0 {
            break;
        }
    }

    standard_info_part2(&mut dp.this, pp, pi, 1)
}

/// `validate_info`: a cache of all the information required to validate the values.
#[derive(Default)]
struct ValidateInfo {
    sbit: u8,
    use_input_precision: bool,
    do_background: i32,
    sbit_max: u32,
    isbit_shift: u32,
    outmax: u32,
    gamma_correction: f64,
    file_inverse: f64,
    screen_gamma: f64,
    screen_inverse: f64,
    background_red: f64,
    background_green: f64,
    background_blue: f64,
    maxabs: f64,
    maxpc: f64,
    maxcalc: f64,
    maxout: f64,
    maxout_total: f64,
    outlog: f64,
    outquant: i32,
}

// C: pngvalid.c:init_validate_info
fn init_validate_info(dp: &GammaDisplay, in_depth: i32, out_depth: i32) -> ValidateInfo {
    let mut vi = ValidateInfo::default();
    let outmax = 1u32.wrapping_shl(out_depth as u32).wrapping_sub(1);

    if dp.sbit > 0 && (dp.sbit as i32) < in_depth {
        vi.sbit = dp.sbit;
        vi.isbit_shift = (in_depth - dp.sbit as i32) as u32;
    } else {
        vi.sbit = in_depth as u8;
        vi.isbit_shift = 0;
    }
    vi.sbit_max = 1u32.wrapping_shl(vi.sbit as u32).wrapping_sub(1);

    vi.screen_gamma = dp.screen_gamma;
    if (vi.screen_gamma - 1.0).abs() < PNG_GAMMA_THRESHOLD {
        vi.screen_gamma = 0.0;
        vi.screen_inverse = 0.0;
    } else {
        vi.screen_inverse = 1.0 / vi.screen_gamma;
    }

    vi.use_input_precision = dp.use_input_precision;
    vi.outmax = outmax;
    {
        let m = dp.pm.r();
        vi.maxabs = abserr(&m, in_depth, out_depth);
        vi.maxpc = pcerr(&m, in_depth, out_depth);
        vi.maxcalc = calcerr(&m, in_depth, out_depth);
        vi.maxout = outerr(&m, in_depth, out_depth);
        vi.outquant = output_quantization_factor(&m, in_depth, out_depth);
        vi.maxout_total = vi.maxout + vi.outquant as f64 * 0.5;
        vi.outlog = outlog(&m, in_depth, out_depth);
    }

    if (dp.this.colour_type & PNG_COLOR_MASK_ALPHA) != 0
        || (dp.this.colour_type == 3 && dp.this.is_transparent)
        || ((dp.this.colour_type == 0 || dp.this.colour_type == 2) && dp.this.has_trns)
    {
        vi.do_background = dp.do_background;
        if vi.do_background != 0 {
            let bg_inverse = 1.0 / dp.background_gamma;
            let mut r = dp.background_color.red as f64;
            r /= outmax as f64;
            let mut g = dp.background_color.green as f64;
            g /= outmax as f64;
            let mut b = dp.background_color.blue as f64;
            b /= outmax as f64;
            r = r.powf(bg_inverse);
            g = g.powf(bg_inverse);
            b = b.powf(bg_inverse);
            vi.background_red = r;
            vi.background_green = g;
            vi.background_blue = b;
        }
    } else {
        vi.do_background = 0;
    }

    if vi.do_background == 0 {
        vi.background_red = 0.0;
        vi.background_green = 0.0;
        vi.background_blue = 0.0;
    }

    vi.gamma_correction = 1.0 / (dp.file_gamma * dp.screen_gamma);
    if (vi.gamma_correction - 1.0).abs() < PNG_GAMMA_THRESHOLD {
        vi.gamma_correction = 0.0;
    }

    vi.file_inverse = 1.0 / dp.file_gamma;
    if (vi.file_inverse - 1.0).abs() < PNG_GAMMA_THRESHOLD {
        vi.file_inverse = 0.0;
    }

    vi
}

/// `gamma_component_compose`: handles composition of a single non-alpha component.
// C: pngvalid.c:gamma_component_compose
fn gamma_component_compose(
    do_background: i32,
    mut input_sample: f64,
    alpha: f64,
    background: f64,
    compose: Option<&mut i32>,
) -> f64 {
    match do_background {
        PNG_BACKGROUND_GAMMA_SCREEN | PNG_BACKGROUND_GAMMA_FILE_V | PNG_BACKGROUND_GAMMA_UNIQUE => {
            if alpha < 1.0 {
                if alpha > 0.0 {
                    input_sample = input_sample * alpha + background * (1.0 - alpha);
                    if let Some(c) = compose {
                        *c = 1;
                    }
                } else {
                    input_sample = background;
                }
            }
        }
        x if (x == ALPHA_MODE_OFFSET + PNG_ALPHA_STANDARD
            || x == ALPHA_MODE_OFFSET + PNG_ALPHA_BROKEN
            || x == ALPHA_MODE_OFFSET + PNG_ALPHA_OPTIMIZED)
            && alpha < 1.0 =>
        {
            if alpha > 0.0 {
                input_sample *= alpha;
                if let Some(c) = compose {
                    *c = 1;
                }
            } else {
                input_sample = 0.0;
            }
        }
        _ => {}
    }
    input_sample
}

const PNG_BACKGROUND_GAMMA_FILE_V: i32 = 2;

/// `gamma_component_validate`: this API returns the encoded *input* component, in the range 0..1.
// C: pngvalid.c:gamma_component_validate
#[allow(clippy::too_many_arguments)]
fn gamma_component_validate(
    name: &str,
    vi: &ValidateInfo,
    dp: &mut GammaDisplay,
    pp: &mut Png,
    id: u32,
    od: u32,
    alpha: f64,
    background: f64,
) -> Result<f64> {
    let isbit = id >> vi.isbit_shift;
    let sbit_max = vi.sbit_max;
    let outmax = vi.outmax;
    let do_background = vi.do_background;

    let mut i = isbit as f64;
    i /= sbit_max as f64;

    let od_f = od as f64;
    let outmax_f = outmax as f64;

    if alpha == 1.0
        || do_background == 0
        || do_background == ALPHA_MODE_OFFSET + PNG_ALPHA_PNG
        || (alpha < 0.0 && do_background != ALPHA_MODE_OFFSET + PNG_ALPHA_BROKEN)
    {
        let mut encoded_sample = i;
        if alpha >= 0.0 && vi.gamma_correction > 0.0 {
            encoded_sample = encoded_sample.powf(vi.gamma_correction);
        }
        encoded_sample *= outmax_f;

        let encoded_error = (od_f - encoded_sample).abs();
        if encoded_error > dp.maxerrout {
            dp.maxerrout = encoded_error;
        }
        if encoded_error < vi.maxout_total && encoded_error < vi.outlog {
            return Ok(i);
        }
    }

    // The slow route - attempt to do linear calculations.
    let mut input_sample = i;
    let mut compose = 0;
    let mut log_max_error = true;
    let mut pass: Option<&str> = None;

    if alpha >= 0.0 {
        if vi.file_inverse > 0.0 {
            input_sample = input_sample.powf(vi.file_inverse);
        }
        let mut tcompose = 0;
        input_sample = gamma_component_compose(
            do_background,
            input_sample,
            alpha,
            background,
            Some(&mut tcompose),
        );
        if tcompose != 0 {
            compose = 1;
        }
    }

    let mut output = od_f;
    output /= outmax_f;

    let mut output_is_encoded = vi.screen_gamma > 0.0;

    if alpha < 0.0 {
        if do_background != ALPHA_MODE_OFFSET + PNG_ALPHA_BROKEN {
            output_is_encoded = false;
            log_max_error = false;
        }
    } else if do_background == ALPHA_MODE_OFFSET + PNG_ALPHA_OPTIMIZED && alpha < 1.0 {
        if alpha > 0.0 {
            log_max_error = false;
        }
        output_is_encoded = false;
    }

    if output_is_encoded {
        output = output.powf(vi.screen_gamma);
    }

    let mut encoded_sample = input_sample;
    if output_is_encoded {
        encoded_sample = encoded_sample.powf(vi.screen_inverse);
    }
    encoded_sample *= outmax_f;

    let encoded_error = (od_f - encoded_sample).abs();

    if log_max_error && encoded_error > dp.maxerrout {
        dp.maxerrout = encoded_error;
    }

    if encoded_error < vi.maxout_total {
        if encoded_error < vi.outlog {
            return Ok(i);
        }
        pass = Some("less than maxout:\n");
    }

    let error = (input_sample - output).abs();

    if log_max_error && error > dp.maxerrabs {
        dp.maxerrabs = error;
    }

    if log_max_error && input_sample > 0.5 {
        let percentage_error = error / input_sample;
        if percentage_error > dp.maxerrpc {
            dp.maxerrpc = percentage_error;
        }
    }

    let mut es_lo;
    let mut es_hi;
    {
        let mut tmp = input_sample * vi.maxpc;
        if tmp < vi.maxabs {
            tmp = vi.maxabs;
        }
        if compose != 0 && tmp < vi.maxcalc {
            tmp = vi.maxcalc;
        }

        es_lo = encoded_sample - vi.maxout;
        if es_lo > 0.0 && input_sample - tmp > 0.0 {
            let mut low_value = input_sample - tmp;
            if output_is_encoded {
                low_value = low_value.powf(vi.screen_inverse);
            }
            low_value *= outmax_f;
            if low_value < es_lo {
                es_lo = low_value;
            }
            es_lo = (es_lo / vi.outquant as f64 - 0.5).ceil() * vi.outquant as f64;
        } else {
            es_lo = 0.0;
        }

        es_hi = encoded_sample + vi.maxout;
        if es_hi < outmax_f && input_sample + tmp < 1.0 {
            let mut high_value = input_sample + tmp;
            if output_is_encoded {
                high_value = high_value.powf(vi.screen_inverse);
            }
            high_value *= outmax_f;
            if high_value > es_hi {
                es_hi = high_value;
            }
            es_hi = (es_hi / vi.outquant as f64 + 0.5).floor() * vi.outquant as f64;
        } else {
            es_hi = outmax_f;
        }
    }

    if od_f >= es_lo && od_f <= es_hi {
        if encoded_error < vi.outlog {
            return Ok(i);
        }
        if pass.is_none() {
            pass = Some("within digitization limits:\n");
        }
    }

    let (is_lo, is_hi) = if pass.is_none() && vi.use_input_precision && dp.sbit != 0 {
        const SBIT_ERROR: f64 = 0.5;
        let mut tmp = (isbit as f64 - SBIT_ERROR) / sbit_max as f64;
        if tmp <= 0.0 {
            tmp = 0.0;
        } else if alpha >= 0.0 && vi.file_inverse > 0.0 && tmp < 1.0 {
            tmp = tmp.powf(vi.file_inverse);
        }
        tmp = gamma_component_compose(do_background, tmp, alpha, background, None);
        if output_is_encoded && tmp > 0.0 && tmp < 1.0 {
            tmp = tmp.powf(vi.screen_inverse);
        }
        let mut lo = (outmax_f * tmp - vi.maxout_total).ceil();
        if lo < 0.0 {
            lo = 0.0;
        }

        tmp = (isbit as f64 + SBIT_ERROR) / sbit_max as f64;
        if tmp >= 1.0 {
            tmp = 1.0;
        } else if alpha >= 0.0 && vi.file_inverse > 0.0 && tmp < 1.0 {
            tmp = tmp.powf(vi.file_inverse);
        }
        tmp = gamma_component_compose(do_background, tmp, alpha, background, None);
        if output_is_encoded && tmp > 0.0 && tmp < 1.0 {
            tmp = tmp.powf(vi.screen_inverse);
        }
        let mut hi = (outmax_f * tmp + vi.maxout_total).floor();
        if hi > outmax_f {
            hi = outmax_f;
        }

        if !(od_f < lo || od_f > hi) {
            if encoded_error < vi.outlog {
                return Ok(i);
            }
            pass = Some("within input precision limits:\n");
        }
        (lo, hi)
    } else {
        (es_lo, es_hi)
    };

    // Attempt to output a meaningful error/warning message.
    let mut msg = String::new();
    let precision = if outmax >= 1000 { 6 } else { 3 };
    let mut use_input = true;
    let mut use_background = false;
    let mut do_compose = false;

    if pass.is_some() {
        msg.push_str("\n\t");
    }

    match do_background {
        PNG_BACKGROUND_GAMMA_SCREEN | PNG_BACKGROUND_GAMMA_FILE_V | PNG_BACKGROUND_GAMMA_UNIQUE => {
            use_background = (0.0..1.0).contains(&alpha);
            do_compose = alpha > 0.0 && alpha < 1.0;
            use_input = alpha != 0.0;
        }
        x if x == ALPHA_MODE_OFFSET + PNG_ALPHA_STANDARD
            || x == ALPHA_MODE_OFFSET + PNG_ALPHA_BROKEN
            || x == ALPHA_MODE_OFFSET + PNG_ALPHA_OPTIMIZED =>
        {
            do_compose = alpha > 0.0 && alpha < 1.0;
            use_input = alpha != 0.0;
        }
        _ => {}
    }

    if (compose != 0) != do_compose {
        return Err(pp.error("internal error (compose)"));
    }

    msg.push_str(name);
    msg.push('(');
    msg.push_str(&id.to_string());
    if use_input || pass.is_some() {
        if isbit != id {
            msg.push_str(", sbit(");
            msg.push_str(&vi.sbit.to_string());
            msg.push_str("): ");
            msg.push_str(&isbit.to_string());
        }
        msg.push('/');
        msg.push_str(&vi.sbit_max.to_string());
    }
    msg.push(')');

    if compose != 0 || pass.is_some() {
        if use_input || pass.is_some() {
            if vi.file_inverse > 0.0 {
                msg.push('^');
                msg.push_str(&fmt_d(vi.file_inverse, 2));
            } else {
                msg.push_str("[linear]");
            }
            msg.push_str("*(alpha)");
            msg.push_str(&fmt_d(alpha, precision));
        }
        if use_background {
            msg.push_str(if use_input { "+" } else { " " });
            msg.push_str("(background)");
            msg.push_str(&fmt_d(background, precision));
            msg.push('*');
            msg.push_str(&fmt_d(1.0 - alpha, precision));
        }
    }

    if compose != 0 || alpha < 0.0 || pass.is_some() {
        msg.push_str(if pass.is_some() { " =\n\t" } else { " = " });
        msg.push_str(&fmt_d(input_sample, precision));
        msg.push_str(" (libpng: ");
        msg.push_str(&fmt_d(output, precision));
        msg.push(')');
        if output_is_encoded {
            msg.push_str(" ^");
            msg.push_str(&fmt_d(vi.screen_inverse, 2));
            msg.push_str("(to screen) =");
        } else {
            msg.push_str(" [screen is linear] =");
        }
    }

    if (compose == 0 && alpha >= 0.0) || pass.is_some() {
        if pass.is_some() {
            msg.push_str("\n\t[overall:");
        }
        if vi.gamma_correction > 0.0 {
            msg.push_str(" ^");
            msg.push_str(&fmt_d(vi.gamma_correction, 2));
            msg.push_str("(gamma correction) =");
        } else {
            msg.push_str(" [no gamma correction] =");
        }
        if pass.is_some() {
            msg.push(']');
        }
    }

    msg.push_str(if pass.is_some() { "\n\t" } else { " " });
    msg.push_str(&fmt_d(is_lo, 1));
    msg.push_str(" < ");
    msg.push_str(&fmt_d(encoded_sample, 1));
    msg.push_str(" (libpng: ");
    msg.push_str(&od.to_string());
    msg.push(')');
    msg.push('/');
    msg.push_str(&outmax.to_string());
    msg.push_str(" < ");
    msg.push_str(&fmt_d(is_hi, 1));

    let msg = trunc(msg, 256);
    match pass {
        None => pp.warning(msg),
        Some(p) => {
            let m = dp.pm.r();
            store_verbose(&m.this, pid(pp), p, &msg);
        }
    }
    Ok(i)
}

/// `gamma_image_validate`
// C: pngvalid.c:gamma_image_validate
fn gamma_image_validate(dp: &mut GammaDisplay, pp: &mut Png, pi: &Info) -> Result<()> {
    let ps = dp.this.ps.clone();
    let in_ct = dp.this.colour_type;
    let in_bd = dp.this.bit_depth;
    let w = dp.this.w;
    let h = dp.this.h;
    let cb_row = dp.this.cb_row;
    let out_ct = pp.get_color_type(pi);
    let out_bd = pp.get_bit_depth(pi);

    let samples_per_pixel: u32 = if out_ct & 2 != 0 { 3 } else { 1 };
    let in_palette = dp.this.palette;
    let in_is_transparent = dp.this.is_transparent;
    let mut out_npalette = -1;
    let mut out_is_transparent = false;
    let mut out_palette: StorePalette = [PalEntry {
        red: 0,
        green: 0,
        blue: 0,
        alpha: 0,
    }; 256];

    let r = store_image_check(&ps.r().this, 0);
    thr(pp, r)?;

    let vi = init_validate_info(
        dp,
        if in_ct == 3 { 8 } else { in_bd as i32 },
        if out_ct == 3 { 8 } else { out_bd as i32 },
    );

    let mut processing = (vi.gamma_correction > 0.0 && !dp.threshold_test)
        || in_bd != out_bd
        || in_ct != out_ct
        || vi.do_background != 0;
    let process_trns = dp.this.has_trns && vi.do_background != 0;

    if in_ct == 3 && out_ct == 3 {
        processing = false;
    }

    if processing && out_ct == 3 {
        out_is_transparent = read_palette(&mut out_palette, &mut out_npalette, pp, pi)?;
    }

    for y in 0..h {
        let (off, cb) = image_row_off(&ps, pp, 0, y)?;
        let p_row = image_row_copy(&ps, off, cb);
        let mut std = [0u8; STANDARD_ROWMAX];
        transform_row(pp, &mut std, in_ct, in_bd, y)?;

        if processing {
            for x in 0..w {
                let mut alpha = 1.0f64;

                let in_index = if in_ct == 3 {
                    sample(&std, 3, in_bd, x, 0, false, false)
                } else {
                    256
                };
                let out_index = if out_ct == 3 {
                    sample(&std, 3, out_bd, x, 0, false, false)
                } else {
                    256
                };

                if (in_ct & PNG_COLOR_MASK_ALPHA) != 0 || (in_ct == 3 && in_is_transparent) {
                    let input_alpha = if in_ct == 3 {
                        dp.this.palette[in_index as usize].alpha as u32
                    } else {
                        sample(&std, in_ct, in_bd, x, samples_per_pixel, false, false)
                    };

                    let mut output_alpha = 65536u32;
                    if out_ct == 3 {
                        if out_is_transparent {
                            output_alpha = out_palette[out_index as usize].alpha as u32;
                        }
                    } else if (out_ct & PNG_COLOR_MASK_ALPHA) != 0 {
                        output_alpha =
                            sample(&p_row, out_ct, out_bd, x, samples_per_pixel, false, false);
                    }

                    if output_alpha != 65536 {
                        alpha = gamma_component_validate(
                            "alpha",
                            &vi,
                            dp,
                            pp,
                            input_alpha,
                            output_alpha,
                            -1.0,
                            0.0,
                        )?;
                    } else {
                        alpha = (input_alpha >> vi.isbit_shift) as f64;
                        alpha /= vi.sbit_max as f64;
                    }
                } else if process_trns {
                    match in_ct {
                        0 => {
                            if sample(&std, in_ct, in_bd, x, 0, false, false)
                                == dp.this.transparent[0] as u32
                            {
                                alpha = 0.0;
                            }
                        }
                        2 if sample(&std, in_ct, in_bd, x, 0, false, false)
                            == dp.this.transparent[0] as u32
                            && sample(&std, in_ct, in_bd, x, 1, false, false)
                                == dp.this.transparent[1] as u32
                            && sample(&std, in_ct, in_bd, x, 2, false, false)
                                == dp.this.transparent[2] as u32 =>
                        {
                            alpha = 0.0;
                        }
                        _ => {}
                    }
                }

                if (in_ct & PNG_COLOR_MASK_COLOR) == 0 {
                    gamma_component_validate(
                        "gray",
                        &vi,
                        dp,
                        pp,
                        sample(&std, in_ct, in_bd, x, 0, false, false),
                        sample(&p_row, out_ct, out_bd, x, 0, false, false),
                        alpha,
                        vi.background_red,
                    )?;
                } else {
                    let ids = [
                        if in_ct == 3 {
                            in_palette[in_index as usize].red as u32
                        } else {
                            sample(&std, in_ct, in_bd, x, 0, false, false)
                        },
                        if in_ct == 3 {
                            in_palette[in_index as usize].green as u32
                        } else {
                            sample(&std, in_ct, in_bd, x, 1, false, false)
                        },
                        if in_ct == 3 {
                            in_palette[in_index as usize].blue as u32
                        } else {
                            sample(&std, in_ct, in_bd, x, 2, false, false)
                        },
                    ];
                    let ods = [
                        if out_ct == 3 {
                            out_palette[out_index as usize].red as u32
                        } else {
                            sample(&p_row, out_ct, out_bd, x, 0, false, false)
                        },
                        if out_ct == 3 {
                            out_palette[out_index as usize].green as u32
                        } else {
                            sample(&p_row, out_ct, out_bd, x, 1, false, false)
                        },
                        if out_ct == 3 {
                            out_palette[out_index as usize].blue as u32
                        } else {
                            sample(&p_row, out_ct, out_bd, x, 2, false, false)
                        },
                    ];
                    gamma_component_validate(
                        "red",
                        &vi,
                        dp,
                        pp,
                        ids[0],
                        ods[0],
                        alpha,
                        vi.background_red,
                    )?;
                    gamma_component_validate(
                        "green",
                        &vi,
                        dp,
                        pp,
                        ids[1],
                        ods[1],
                        alpha,
                        vi.background_green,
                    )?;
                    gamma_component_validate(
                        "blue",
                        &vi,
                        dp,
                        pp,
                        ids[2],
                        ods[2],
                        alpha,
                        vi.background_blue,
                    )?;
                }
            }
        } else if std[..cb_row] != p_row[..cb_row] {
            let msg = format!("gamma: below threshold row {} changed", y);
            return Err(pp.error(trunc(msg, 64)));
        }
    }

    ps.m().this.validated = true;
    Ok(())
}

/// `gamma_test`: a single test run checking a gamma transformation.
// C: pngvalid.c:gamma_test
#[allow(clippy::too_many_arguments)]
fn gamma_test(
    pm: &Pm,
    colour_type: u8,
    bit_depth: u8,
    palette_number: u32,
    interlace_type: i32,
    file_gamma: f64,
    screen_gamma: f64,
    sbit: u8,
    threshold_test: bool,
    name: &str,
    use_input_precision: bool,
    scale16: bool,
    expand16: bool,
    do_background: i32,
    bkgd_color: Option<&Color16>,
    bkgd_gamma: f64,
) {
    let mut slot: Option<Rh> = None;
    let mut result: Option<(f64, f64, f64)> = None;
    let r = gamma_test_body(
        pm,
        colour_type,
        bit_depth,
        palette_number,
        interlace_type,
        file_gamma,
        screen_gamma,
        sbit,
        threshold_test,
        name,
        use_input_precision,
        scale16,
        expand16,
        do_background,
        bkgd_color,
        bkgd_gamma,
        &mut slot,
        &mut result,
    );
    store_read_reset(pm, slot.take());
    modifier_reset(pm);

    // (the code after `modifier_reset` in the C `Try` block only runs on success)
    if r.is_err() {
        return;
    }
    let (maxerrout, maxerrabs, maxerrpc) = match result {
        Some(d) => d,
        None => return,
    };

    {
        let m = pm.r();
        if m.log && !threshold_test && !m.this.speed {
            err!(
                "{} bit {} {}: max error {:.6} ({}, {}%)\n",
                bit_depth,
                COLOUR_TYPES[colour_type as usize & 7],
                name,
                maxerrout,
                fmt_g(maxerrabs, 2),
                format_args!("{:>2}", fmt_g(100.0 * maxerrpc, 6))
            );
        }
    }

    let mut m = pm.m();
    let ct = colour_type;
    if ct == 0 || ct == 4 {
        match bit_depth {
            1 => {}
            2 => {
                if maxerrout > m.error_gray_2 {
                    m.error_gray_2 = maxerrout;
                }
            }
            4 => {
                if maxerrout > m.error_gray_4 {
                    m.error_gray_4 = maxerrout;
                }
            }
            8 => {
                if maxerrout > m.error_gray_8 {
                    m.error_gray_8 = maxerrout;
                }
            }
            16 if maxerrout > m.error_gray_16 => {
                m.error_gray_16 = maxerrout;
            }
            _ => {}
        }
    } else if ct == 2 || ct == 6 {
        match bit_depth {
            8 => {
                if maxerrout > m.error_color_8 {
                    m.error_color_8 = maxerrout;
                }
            }
            16 if maxerrout > m.error_color_16 => {
                m.error_color_16 = maxerrout;
            }
            _ => {}
        }
    } else if ct == 3 && maxerrout > m.error_indexed {
        m.error_indexed = maxerrout;
    }
}

#[allow(clippy::too_many_arguments)]
fn gamma_test_body(
    pm: &Pm,
    colour_type: u8,
    bit_depth: u8,
    palette_number: u32,
    interlace_type: i32,
    file_gamma: f64,
    screen_gamma: f64,
    sbit: u8,
    threshold_test: bool,
    name: &str,
    use_input_precision: bool,
    scale16: bool,
    expand16: bool,
    do_background: i32,
    bkgd_color: Option<&Color16>,
    bkgd_gamma: f64,
    slot: &mut Option<Rh>,
    result: &mut Option<(f64, f64, f64)>,
) -> Result<()> {
    let id = fileid(
        colour_type as u32,
        bit_depth as u32,
        palette_number,
        interlace_type as u32,
        0,
        0,
        0,
    );
    let mut d = gamma_display_init(
        pm,
        id,
        file_gamma,
        screen_gamma,
        sbit,
        threshold_test,
        use_input_precision,
        scale16,
        expand16,
        do_background,
        bkgd_color,
        bkgd_gamma,
    )?;

    {
        let mut m = pm.m();
        m.encoding_counter = 0;
        modifier_set_encoding(&mut m);
        m.current_gamma = d.file_gamma;

        m.modifications.clear();
        gama_modification_init(&mut m, d.file_gamma);
        srgb_modification_init(&mut m, 127);
        if d.sbit > 0 {
            sbit_modification_init(&mut m, d.sbit);
        }
        modification_reset_all(&mut m);
    }

    *slot = Some(set_modifier_for_read(pm, d.this.id, name)?);
    let Rh { pp, pi } = slot.as_mut().unwrap();
    standard_palette_init(&mut d.this);

    let progressive = pm.r().this.progressive;
    let dc = Rc::new(RefCell::new(d));
    if progressive {
        let (d1, d2, d3) = (dc.clone(), dc.clone(), dc.clone());
        pp.set_progressive_read_fn(
            0,
            Some(Box::new(move |p: &mut Png, i: &mut Info| {
                gamma_info_imp(&mut d1.borrow_mut(), p, i)
            })),
            Some(Box::new(
                move |p: &mut Png, row: Option<&mut [u8]>, y: u32, pass: i32| {
                    progressive_row(&d2.borrow().this, p, row, y, pass)
                },
            )),
            Some(Box::new(move |p: &mut Png, i: &mut Info| {
                // C: gamma_end
                let mut d = d3.borrow_mut();
                if !d.this.speed {
                    gamma_image_validate(&mut d, p, i)
                } else {
                    d.this.ps.m().this.validated = true;
                    Ok(())
                }
            })),
        );
        modifier_progressive_read(pm, pp, pi)?;
    } else {
        pp.read_info(pi)?;
        let mut dm = dc.borrow_mut();
        gamma_info_imp(&mut dm, pp, pi)?;
        sequential_row(&mut dm.this, pp, pi, -1, 0)?;
        if !dm.this.speed {
            gamma_image_validate(&mut dm, pp, pi)?;
        } else {
            dm.this.ps.m().this.validated = true;
        }
    }

    // The values needed for the logging that follows the reset.
    let d = dc.borrow();
    *result = Some((d.maxerrout, d.maxerrabs, d.maxerrpc));
    Ok(())
}

/// `gamma_threshold_test`
// C: pngvalid.c:gamma_threshold_test
fn gamma_threshold_test(
    pm: &Pm,
    colour_type: u8,
    bit_depth: u8,
    interlace_type: i32,
    file_gamma: f64,
    screen_gamma: f64,
) {
    let mut name = String::from("threshold ");
    name.push_str(&fmt_d(file_gamma, 3));
    name.push('/');
    name.push_str(&fmt_d(screen_gamma, 3));
    let name = trunc(name, 64);
    gamma_test(
        pm,
        colour_type,
        bit_depth,
        0,
        interlace_type,
        file_gamma,
        screen_gamma,
        0,
        true,
        &name,
        false,
        false,
        false,
        0,
        None,
        0.0,
    );
}

/// `perform_gamma_threshold_tests`
// C: pngvalid.c:perform_gamma_threshold_tests
fn perform_gamma_threshold_tests(pm: &Pm) {
    let mut colour_type = 0u8;
    let mut bit_depth = 0u8;
    let mut palette_number = 0u32;

    loop {
        let (lbg, trns) = {
            let m = pm.r();
            (m.test_lbg_gamma_threshold, m.test_trns)
        };
        if !next_format(
            &mut colour_type,
            &mut bit_depth,
            &mut palette_number,
            lbg,
            trns,
        ) {
            break;
        }
        if palette_number < 2 {
            let it = pm.r().interlace_type;
            let mut test_gamma = 1.0f64;
            while test_gamma >= 0.4 {
                gamma_threshold_test(pm, colour_type, bit_depth, it, test_gamma, 1.0 / test_gamma);
                test_gamma *= 0.95;
            }
            gamma_threshold_test(pm, colour_type, bit_depth, it, 0.45455, 2.2);
            if fail(pm) {
                return;
            }
        }
    }
}

/// `gamma_transform_test`
// C: pngvalid.c:gamma_transform_test
#[allow(clippy::too_many_arguments)]
fn gamma_transform_test(
    pm: &Pm,
    colour_type: u8,
    bit_depth: u8,
    palette_number: u32,
    interlace_type: i32,
    file_gamma: f64,
    screen_gamma: f64,
    sbit: u8,
    use_input_precision: bool,
    scale16: bool,
) {
    let mut name = String::new();
    if sbit != bit_depth && sbit != 0 {
        name.push_str("sbit(");
        name.push_str(&sbit.to_string());
        name.push_str(") ");
    } else {
        name.push_str("gamma ");
    }
    if scale16 {
        name.push_str("16to8 ");
    }
    name.push_str(&fmt_d(file_gamma, 3));
    name.push_str("->");
    name.push_str(&fmt_d(screen_gamma, 3));
    let name = trunc(name, 64);

    let expand16 = pm.r().test_gamma_expand16;
    gamma_test(
        pm,
        colour_type,
        bit_depth,
        palette_number,
        interlace_type,
        file_gamma,
        screen_gamma,
        sbit,
        false,
        &name,
        use_input_precision,
        scale16,
        expand16,
        0,
        None,
        0.0,
    );
}

/// `perform_gamma_transform_tests`
// C: pngvalid.c:perform_gamma_transform_tests
fn perform_gamma_transform_tests(pm: &Pm) {
    let mut colour_type = 0u8;
    let mut bit_depth = 0u8;
    let mut palette_number = 0u32;

    loop {
        let (lbg, trns) = {
            let m = pm.r();
            (m.test_lbg_gamma_transform, m.test_trns)
        };
        if !next_format(
            &mut colour_type,
            &mut bit_depth,
            &mut palette_number,
            lbg,
            trns,
        ) {
            break;
        }
        let n = pm.r().ngamma_tests;
        for i in 0..n {
            for j in 0..n {
                if i != j {
                    let (it, gi, gj, uip) = {
                        let m = pm.r();
                        (
                            m.interlace_type,
                            m.gammas[i as usize],
                            m.gammas[j as usize],
                            m.use_input_precision,
                        )
                    };
                    gamma_transform_test(
                        pm,
                        colour_type,
                        bit_depth,
                        palette_number,
                        it,
                        1.0 / gi,
                        gj,
                        0,
                        uip,
                        false,
                    );
                    if fail(pm) {
                        return;
                    }
                }
            }
        }
    }
}

/// `perform_gamma_sbit_tests`
// C: pngvalid.c:perform_gamma_sbit_tests
fn perform_gamma_sbit_tests(pm: &Pm) {
    let mut sbit = pm.r().sbitlow;
    while (sbit as u32) < (1 << 4) {
        let mut colour_type = 0u8;
        let mut bit_depth = 0u8;
        let mut npalette = 0u32;

        loop {
            let (lbg, trns) = {
                let m = pm.r();
                (m.test_lbg_gamma_sbit, m.test_trns)
            };
            if !next_format(&mut colour_type, &mut bit_depth, &mut npalette, lbg, trns) {
                break;
            }
            if (colour_type & PNG_COLOR_MASK_ALPHA) == 0
                && ((colour_type == 3 && sbit < 8) || (colour_type != 3 && sbit < bit_depth))
            {
                let n = pm.r().ngamma_tests;
                for i in 0..n {
                    for j in 0..n {
                        if i != j {
                            let (it, gi, gj, uip) = {
                                let m = pm.r();
                                (
                                    m.interlace_type,
                                    m.gammas[i as usize],
                                    m.gammas[j as usize],
                                    m.use_input_precision_sbit,
                                )
                            };
                            gamma_transform_test(
                                pm,
                                colour_type,
                                bit_depth,
                                npalette,
                                it,
                                1.0 / gi,
                                gj,
                                sbit,
                                uip,
                                false,
                            );
                            if fail(pm) {
                                return;
                            }
                        }
                    }
                }
            }
        }
        sbit += 1;
    }
}

/// `perform_gamma_scale16_tests`
// C: pngvalid.c:perform_gamma_scale16_tests
fn perform_gamma_scale16_tests(pm: &Pm) {
    let n = pm.r().ngamma_tests;
    for i in 0..n {
        for j in 0..n {
            let (gi, gj) = {
                let m = pm.r();
                (m.gammas[i as usize], m.gammas[j as usize])
            };
            if i != j && (gj / gi - 1.0).abs() >= PNG_GAMMA_THRESHOLD {
                for ct in [0u8, 2, 4, 6] {
                    let (it, uip) = {
                        let m = pm.r();
                        (m.interlace_type, m.use_input_precision_16to8)
                    };
                    gamma_transform_test(
                        pm,
                        ct,
                        16,
                        0,
                        it,
                        1.0 / gi,
                        gj,
                        PNG_MAX_GAMMA_8 as u8,
                        uip,
                        true,
                    );
                    if fail(pm) {
                        return;
                    }
                }
            }
        }
    }
}

/// `gamma_composition_test`
// C: pngvalid.c:gamma_composition_test
#[allow(clippy::too_many_arguments)]
fn gamma_composition_test(
    pm: &Pm,
    colour_type: u8,
    bit_depth: u8,
    palette_number: u32,
    interlace_type: i32,
    file_gamma: f64,
    screen_gamma: f64,
    use_input_precision: bool,
    do_background: i32,
    expand_16: bool,
) {
    let (base, bg): (&str, f64) = match do_background {
        PNG_BACKGROUND_GAMMA_SCREEN => (" bckg(Screen):", 1.0 / screen_gamma),
        PNG_BACKGROUND_GAMMA_FILE_V => (" bckg(File):", file_gamma),
        PNG_BACKGROUND_GAMMA_UNIQUE => (" bckg(Unique):", (file_gamma + screen_gamma) / 3.0),
        x if x == ALPHA_MODE_OFFSET + PNG_ALPHA_PNG => (" alpha(PNG)", 4.0),
        x if x == ALPHA_MODE_OFFSET + PNG_ALPHA_STANDARD => (" alpha(Porter-Duff)", 4.0),
        x if x == ALPHA_MODE_OFFSET + PNG_ALPHA_OPTIMIZED => (" alpha(Optimized)", 4.0),
        x if x == ALPHA_MODE_OFFSET + PNG_ALPHA_BROKEN => (" alpha(Broken)", 4.0),
        _ => ("", 4.0),
    };

    let mut background = Color16::default();
    if expand_16 || bit_depth == 16 {
        let mut r = random_32();
        background.red = r as u16;
        background.green = (r >> 16) as u16;
        r = random_32();
        background.blue = r as u16;
        background.gray = (r >> 16) as u16;

        if expand_16
            && (do_background == PNG_BACKGROUND_GAMMA_UNIQUE
                || do_background == PNG_BACKGROUND_GAMMA_FILE_V)
            && (bg * screen_gamma - 1.0).abs() > PNG_GAMMA_THRESHOLD
        {
            background.red = (background.red >> 8) * 257;
            background.green = (background.green >> 8) * 257;
            background.blue = (background.blue >> 8) * 257;
            background.gray = (background.gray >> 8) * 257;
        }
    } else {
        let r = random_32();
        background.red = (r as u8) as u16;
        background.green = ((r >> 8) as u8) as u16;
        background.blue = ((r >> 16) as u8) as u16;
        background.gray = ((r >> 24) as u8) as u16;
    }

    background.index = 193;

    if colour_type & PNG_COLOR_MASK_COLOR == 0 {
        if bit_depth < 8 {
            background.gray &= ((1u32 << bit_depth) - 1) as u16;
        }
        background.red = background.gray;
        background.green = background.gray;
        background.blue = background.gray;
    }

    let mut name = String::from("gamma ");
    name.push_str(&fmt_d(file_gamma, 3));
    name.push_str("->");
    name.push_str(&fmt_d(screen_gamma, 3));
    name.push_str(base);
    if do_background < ALPHA_MODE_OFFSET {
        name.push('(');
        if colour_type & PNG_COLOR_MASK_COLOR != 0 {
            name.push_str(&format!(
                "{},{},{}",
                background.red, background.green, background.blue
            ));
        } else {
            name.push_str(&background.gray.to_string());
        }
        name.push_str(")^");
        name.push_str(&fmt_d(bg, 3));
    }
    let name = trunc(name, 128);

    gamma_test(
        pm,
        colour_type,
        bit_depth,
        palette_number,
        interlace_type,
        file_gamma,
        screen_gamma,
        0,
        false,
        &name,
        use_input_precision,
        false,
        expand_16,
        do_background,
        Some(&background),
        bg,
    );
}

/// `perform_gamma_composition_tests`
// C: pngvalid.c:perform_gamma_composition_tests
fn perform_gamma_composition_tests(pm: &Pm, do_background: i32, expand_16: bool) {
    let mut colour_type = 0u8;
    let mut bit_depth = 0u8;
    let mut palette_number = 0u32;

    loop {
        let (lbg, trns) = {
            let m = pm.r();
            (m.test_lbg_gamma_composition, m.test_trns)
        };
        if !next_format(
            &mut colour_type,
            &mut bit_depth,
            &mut palette_number,
            lbg,
            trns,
        ) {
            break;
        }
        if (colour_type & PNG_COLOR_MASK_ALPHA) != 0 || (colour_type != 3 && palette_number != 0) {
            let n = pm.r().ngamma_tests;
            for i in 0..n {
                for j in 0..n {
                    let (it, gi, gj, uip) = {
                        let m = pm.r();
                        (
                            m.interlace_type,
                            m.gammas[i as usize],
                            m.gammas[j as usize],
                            m.use_input_precision,
                        )
                    };
                    gamma_composition_test(
                        pm,
                        colour_type,
                        bit_depth,
                        palette_number,
                        it,
                        1.0 / gi,
                        gj,
                        uip,
                        do_background,
                        expand_16,
                    );
                    if fail(pm) {
                        return;
                    }
                }
            }
        }
    }
}

/// `init_gamma_errors`
// C: pngvalid.c:init_gamma_errors
fn init_gamma_errors(pm: &Pm) {
    let mut m = pm.m();
    m.error_gray_2 = -1.0;
    m.error_gray_4 = -1.0;
    m.error_gray_8 = -1.0;
    m.error_color_8 = -1.0;
    m.error_indexed = -1.0;
    m.error_gray_16 = -1.0;
    m.error_color_16 = -1.0;
}

fn print_one(leader: &str, err: f64) {
    if err != -1.0 {
        out!(" {} {:.5}\n", leader, err);
    }
}

/// `summarize_gamma_errors`
// C: pngvalid.c:summarize_gamma_errors
fn summarize_gamma_errors(pm: &Pm, who: Option<&str>, low_bit_depth: bool, indexed: bool) {
    match who {
        Some(w) => out!("\nGamma correction with {}:\n", w),
        None => out!("\nBasic gamma correction:\n"),
    }
    let m = pm.r();
    if low_bit_depth {
        print_one(" 2 bit gray: ", m.error_gray_2);
        print_one(" 4 bit gray: ", m.error_gray_4);
        print_one(" 8 bit gray: ", m.error_gray_8);
        print_one(" 8 bit color:", m.error_color_8);
        if indexed {
            print_one(" indexed:    ", m.error_indexed);
        }
    }
    print_one("16 bit gray: ", m.error_gray_16);
    print_one("16 bit color:", m.error_color_16);
}

/// `perform_gamma_test`
// C: pngvalid.c:perform_gamma_test
pub fn perform_gamma_test(pm: &Pm, summary: bool) {
    let calculations_use_input_precision = pm.r().calculations_use_input_precision;
    let maxout8 = pm.r().maxout8;

    let (speed, thr_test) = {
        let m = pm.r();
        (m.this.speed, m.test_gamma_threshold)
    };
    if !speed && thr_test {
        perform_gamma_threshold_tests(pm);
        if fail(pm) {
            return;
        }
    }

    if pm.r().test_gamma_transform {
        if summary {
            out!("Gamma correction error summary\n\n");
            out!("The printed value is the maximum error in the pixel values\n");
            out!("calculated by the libpng gamma correction code.  The error\n");
            out!("is calculated as the difference between the output pixel\n");
            out!("value (always an integer) and the ideal value from the\n");
            out!("libpng specification (typically not an integer).\n\n");

            out!("Expect this value to be less than .5 for 8 bit formats,\n");
            out!("less than 1 for formats with fewer than 8 bits and a small\n");
            out!("number (typically less than 5) for the 16 bit formats.\n");
            out!("For performance reasons the value for 16 bit formats\n");
            out!("increases when the image file includes an sBIT chunk.\n");
        }

        init_gamma_errors(pm);
        if pm.r().test_gamma_expand16 {
            pm.m().calculations_use_input_precision = true;
        }
        perform_gamma_transform_tests(pm);
        if !calculations_use_input_precision {
            pm.m().calculations_use_input_precision = false;
        }

        if summary {
            summarize_gamma_errors(pm, None, true, true);
        }
        if fail(pm) {
            return;
        }
    }

    if pm.r().test_gamma_sbit {
        init_gamma_errors(pm);
        perform_gamma_sbit_tests(pm);
        if summary {
            let low = pm.r().sbitlow < 8;
            summarize_gamma_errors(pm, Some("sBIT"), low, true);
        }
        if fail(pm) {
            return;
        }
    }

    if pm.r().test_gamma_scale16 {
        init_gamma_errors(pm);
        perform_gamma_scale16_tests(pm);
        if summary {
            let (g, c) = {
                let m = pm.r();
                (m.error_gray_16, m.error_color_16)
            };
            out!("\nGamma correction with 16 to 8 bit reduction:\n");
            out!(" 16 bit gray:  {:.5}\n", g);
            out!(" 16 bit color: {:.5}\n", c);
        }
        if fail(pm) {
            return;
        }
    }

    if pm.r().test_gamma_background {
        init_gamma_errors(pm);
        let expand16 = pm.r().test_gamma_expand16;
        if expand16 {
            let mut m = pm.m();
            m.calculations_use_input_precision = true;
            m.maxout8 = 0.499;
        }
        perform_gamma_composition_tests(pm, PNG_BACKGROUND_GAMMA_UNIQUE, expand16);
        if !calculations_use_input_precision {
            pm.m().calculations_use_input_precision = false;
        }
        pm.m().maxout8 = maxout8;

        if summary {
            summarize_gamma_errors(pm, Some("background"), true, false);
        }
        if fail(pm) {
            return;
        }
    }

    if pm.r().test_gamma_alpha_mode {
        init_gamma_errors(pm);
        let expand16 = pm.r().test_gamma_expand16;
        if expand16 {
            pm.m().calculations_use_input_precision = true;
        }
        let mut do_background = ALPHA_MODE_OFFSET + PNG_ALPHA_STANDARD;
        while do_background <= ALPHA_MODE_OFFSET + PNG_ALPHA_BROKEN && !fail(pm) {
            perform_gamma_composition_tests(pm, do_background, expand16);
            do_background += 1;
        }
        if !calculations_use_input_precision {
            pm.m().calculations_use_input_precision = false;
        }
        if summary {
            summarize_gamma_errors(pm, Some("alpha mode"), true, false);
        }
        if fail(pm) {}
    }
}
