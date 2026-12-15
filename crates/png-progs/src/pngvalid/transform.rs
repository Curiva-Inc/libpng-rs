//! The transform tests: every `png_set_*` read transform is modelled by pngvalid's own implementation (operating on the
//! double precision `image_pixel`) and the result is compared with what libpng produces.
// C: pngvalid.c:5944 TRANSFORM TESTS

use super::images::*;
use super::standard::*;
use super::*;
use crate::common::exit;
use crate::err;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const DBL_EPSILON: f64 = f64::EPSILON;

/// `image_pixel`: a local (pngvalid) representation of a PNG pixel, in all its various forms.
#[derive(Clone, Copy, Default)]
pub struct ImagePixel {
    pub red: u32,
    pub green: u32,
    pub blue: u32,
    pub alpha: u32,
    pub palette_index: u32,
    pub colour_type: u8,
    pub bit_depth: u8,
    pub sample_depth: u8,
    pub have_trns: bool,
    pub swap_rgb: bool,
    pub alpha_first: bool,
    pub alpha_inverted: bool,
    pub mono_inverted: bool,
    pub swap16: bool,
    pub littleendian: bool,
    pub sig_bits: bool,
    pub redf: f64,
    pub greenf: f64,
    pub bluef: f64,
    pub alphaf: f64,
    pub rede: f64,
    pub greene: f64,
    pub bluee: f64,
    pub alphae: f64,
    pub red_sbit: u8,
    pub green_sbit: u8,
    pub blue_sbit: u8,
    pub alpha_sbit: u8,
}

/// `(1U<<b)-1` without the C undefined behaviour for silly `b`.
pub fn bitmax(b: u8) -> u32 {
    1u32.wrapping_shl(b as u32).wrapping_sub(1)
}

/// `1./(2*((1U<<b)-1))`
pub fn half_lsb(b: u8) -> f64 {
    1.0 / (2u32.wrapping_mul(bitmax(b)) as f64)
}

// C: pngvalid.c:image_pixel_setf
pub fn image_pixel_setf(this: &mut ImagePixel, r_max: u32, g_max: u32, b_max: u32, a_max: u32) {
    this.redf = this.red as f64 / r_max as f64;
    this.greenf = this.green as f64 / g_max as f64;
    this.bluef = this.blue as f64 / b_max as f64;
    this.alphaf = this.alpha as f64 / a_max as f64;

    this.rede = if this.red < r_max {
        this.redf * DBL_EPSILON
    } else {
        0.0
    };
    this.greene = if this.green < g_max {
        this.greenf * DBL_EPSILON
    } else {
        0.0
    };
    this.bluee = if this.blue < b_max {
        this.bluef * DBL_EPSILON
    } else {
        0.0
    };
    this.alphae = if this.alpha < a_max {
        this.alphaf * DBL_EPSILON
    } else {
        0.0
    };
}

/// `image_pixel_init`: initialize the structure for the next pixel.
// C: pngvalid.c:image_pixel_init
pub fn image_pixel_init(
    this: &mut ImagePixel,
    row: &[u8],
    colour_type: u8,
    bit_depth: u8,
    x: u32,
    palette: Option<&StorePalette>,
    format: Option<&ImagePixel>,
) {
    let sample_depth = if colour_type == PNG_COLOR_TYPE_PALETTE {
        8
    } else {
        bit_depth
    };
    let max = 1u32.wrapping_shl(sample_depth as u32).wrapping_sub(1);
    let swap16 = format.is_some_and(|f| f.swap16);
    let littleendian = format.is_some_and(|f| f.littleendian);
    let sig_bits = format.is_some_and(|f| f.sig_bits);

    let v = sample(row, colour_type, bit_depth, x, 0, swap16, littleendian);
    this.palette_index = v;
    this.red = v;
    this.green = v;
    this.blue = v;
    this.alpha = max;
    this.red_sbit = sample_depth;
    this.green_sbit = sample_depth;
    this.blue_sbit = sample_depth;
    this.alpha_sbit = sample_depth;

    if colour_type == 3 {
        if let Some(palette) = palette {
            let i = this.palette_index as usize;
            this.red = palette[i].red as u32;
            this.green = palette[i].green as u32;
            this.blue = palette[i].blue as u32;
            this.alpha = palette[i].alpha as u32;
        }
    } else {
        let mut i = 0u32;
        if (colour_type & 4) != 0 && format.is_some_and(|f| f.alpha_first) {
            this.alpha = this.red;
            let v = sample(row, colour_type, bit_depth, x, 1, swap16, littleendian);
            this.palette_index = v;
            this.red = v;
            this.green = v;
            this.blue = v;
            i = 1;
        }

        if colour_type & 2 != 0 {
            i += 1;
            this.green = sample(row, colour_type, bit_depth, x, i, swap16, littleendian);
            i += 1;
            if format.is_some_and(|f| f.swap_rgb) {
                this.red = sample(row, colour_type, bit_depth, x, i, swap16, littleendian);
            } else {
                this.blue = sample(row, colour_type, bit_depth, x, i, swap16, littleendian);
            }
        } else if format.is_some_and(|f| f.mono_inverted) {
            let v = this.red ^ max;
            this.red = v;
            this.green = v;
            this.blue = v;
        }

        if (colour_type & 4) != 0 {
            if !format.is_some_and(|f| f.alpha_first) {
                i += 1;
                this.alpha = sample(row, colour_type, bit_depth, x, i, swap16, littleendian);
            }
            if format.is_some_and(|f| f.alpha_inverted) {
                this.alpha ^= max;
            }
        }
    }

    match (sig_bits, format) {
        (true, Some(f)) => image_pixel_setf(
            this,
            bitmax(f.red_sbit),
            bitmax(f.green_sbit),
            bitmax(f.blue_sbit),
            bitmax(f.alpha_sbit),
        ),
        _ => image_pixel_setf(this, max, max, max, max),
    }

    this.colour_type = colour_type;
    this.bit_depth = bit_depth;
    this.sample_depth = sample_depth;
    this.have_trns = false;
    this.swap_rgb = false;
    this.alpha_first = false;
    this.alpha_inverted = false;
    this.mono_inverted = false;
    this.swap16 = false;
    this.littleendian = false;
    this.sig_bits = false;
}

/// `image_pixel_convert_PLTE`: convert a palette image to an rgb image.
// C: pngvalid.c:image_pixel_convert_PLTE
pub fn image_pixel_convert_plte(this: &mut ImagePixel) {
    if this.colour_type == PNG_COLOR_TYPE_PALETTE {
        if this.have_trns {
            this.colour_type = PNG_COLOR_TYPE_RGB_ALPHA;
            this.have_trns = false;
        } else {
            this.colour_type = PNG_COLOR_TYPE_RGB;
        }
        this.bit_depth = 8;
    }
}

/// `image_pixel_add_alpha`: add an alpha channel; this will import the tRNS information.
// C: pngvalid.c:image_pixel_add_alpha
pub fn image_pixel_add_alpha(
    this: &mut ImagePixel,
    display: &StandardDisplay,
    for_background: bool,
) {
    if this.colour_type == PNG_COLOR_TYPE_PALETTE {
        image_pixel_convert_plte(this);
    }

    if (this.colour_type & PNG_COLOR_MASK_ALPHA) == 0 {
        if this.colour_type == PNG_COLOR_TYPE_GRAY {
            if !for_background && this.bit_depth < 8 {
                this.bit_depth = 8;
                this.sample_depth = 8;
            }
            if this.have_trns {
                this.have_trns = false;
                this.alphaf = if this.red == display.transparent[0] as u32 {
                    0.0
                } else {
                    1.0
                };
            } else {
                this.alphaf = 1.0;
            }
            this.colour_type = PNG_COLOR_TYPE_GRAY_ALPHA;
        } else if this.colour_type == PNG_COLOR_TYPE_RGB {
            if this.have_trns {
                this.have_trns = false;
                this.alphaf = if this.red == display.transparent[0] as u32
                    && this.green == display.transparent[1] as u32
                    && this.blue == display.transparent[2] as u32
                {
                    0.0
                } else {
                    1.0
                };
            } else {
                this.alphaf = 1.0;
            }
            this.colour_type = PNG_COLOR_TYPE_RGB_ALPHA;
        }

        this.alphae = 0.0;
        this.alpha_sbit = display.alpha_sbit;
    }
}

/// The transforms, in the order of the C global list (first entry is the one defined last in the C file).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tk {
    Shift,
    Packswap,
    Packing,
    AddAlpha,
    Filler,
    Swap,
    SwapAlpha,
    Bgr,
    InvertAlpha,
    Background,
    RgbToGray,
    StripAlpha,
    Strip16,
    Scale16,
    Expand16,
    ExpandGray124To8,
    Expand,
    GrayToRgb,
    TrnsToAlpha,
    PaletteToRgb,
}

/// The global list in C order (`image_transform_first` ... `list` ...).
pub const TK_LIST: [Tk; 20] = [
    Tk::Shift,
    Tk::Packswap,
    Tk::Packing,
    Tk::AddAlpha,
    Tk::Filler,
    Tk::Swap,
    Tk::SwapAlpha,
    Tk::Bgr,
    Tk::InvertAlpha,
    Tk::Background,
    Tk::RgbToGray,
    Tk::StripAlpha,
    Tk::Strip16,
    Tk::Scale16,
    Tk::Expand16,
    Tk::ExpandGray124To8,
    Tk::Expand,
    Tk::GrayToRgb,
    Tk::TrnsToAlpha,
    Tk::PaletteToRgb,
];

impl Tk {
    pub fn name(self) -> &'static str {
        match self {
            Tk::Shift => "shift",
            Tk::Packswap => "packswap",
            Tk::Packing => "packing",
            Tk::AddAlpha => "add_alpha",
            Tk::Filler => "filler",
            Tk::Swap => "swap",
            Tk::SwapAlpha => "swap_alpha",
            Tk::Bgr => "bgr",
            Tk::InvertAlpha => "invert_alpha",
            Tk::Background => "background",
            Tk::RgbToGray => "rgb_to_gray",
            Tk::StripAlpha => "strip_alpha",
            Tk::Strip16 => "strip_16",
            Tk::Scale16 => "scale_16",
            Tk::Expand16 => "expand_16",
            Tk::ExpandGray124To8 => "expand_gray_1_2_4_to_8",
            Tk::Expand => "expand",
            Tk::GrayToRgb => "gray_to_rgb",
            Tk::TrnsToAlpha => "tRNS_to_alpha",
            Tk::PaletteToRgb => "palette_to_rgb",
        }
    }

    fn idx(self) -> usize {
        TK_LIST.iter().position(|t| *t == self).unwrap()
    }

    /// The `add` function's return value: is the transform meaningful for this colour type and bit depth?
    // C: pngvalid.c:image_transform_png_set_*_add
    fn add_useful(self, colour_type: u8, bit_depth: u8) -> bool {
        match self {
            Tk::PaletteToRgb => colour_type == PNG_COLOR_TYPE_PALETTE,
            Tk::TrnsToAlpha => (colour_type & PNG_COLOR_MASK_ALPHA) == 0,
            Tk::GrayToRgb => (colour_type & PNG_COLOR_MASK_COLOR) == 0,
            Tk::Expand => (colour_type & PNG_COLOR_MASK_ALPHA) == 0,
            Tk::ExpandGray124To8 => (colour_type & PNG_COLOR_MASK_ALPHA) == 0,
            Tk::Expand16 => bit_depth < 16,
            Tk::Scale16 => bit_depth > 8,
            Tk::Strip16 => bit_depth > 8,
            Tk::StripAlpha => (colour_type & PNG_COLOR_MASK_ALPHA) != 0,
            Tk::RgbToGray => (colour_type & PNG_COLOR_MASK_COLOR) != 0,
            Tk::Background => true,
            Tk::InvertAlpha => (colour_type & 4) != 0,
            Tk::Bgr => colour_type == PNG_COLOR_TYPE_RGB || colour_type == PNG_COLOR_TYPE_RGB_ALPHA,
            Tk::SwapAlpha => {
                colour_type == PNG_COLOR_TYPE_GRAY_ALPHA || colour_type == PNG_COLOR_TYPE_RGB_ALPHA
            }
            Tk::Swap => bit_depth == 16,
            Tk::Filler | Tk::AddAlpha => {
                bit_depth >= 8
                    && (colour_type == PNG_COLOR_TYPE_RGB || colour_type == PNG_COLOR_TYPE_GRAY)
            }
            Tk::Packing => bit_depth < 8,
            Tk::Packswap => bit_depth < 8,
            Tk::Shift => colour_type != PNG_COLOR_TYPE_PALETTE,
        }
    }
}

/// The data the rgb_to_gray transform keeps between `ini`, `set` and `mod`.
#[derive(Clone, Copy, Default)]
struct RgbToGrayData {
    gamma: f64,
    red_to_set: f64,
    green_to_set: f64,
    red_coefficient: f64,
    green_coefficient: f64,
    blue_coefficient: f64,
    coefficients_overridden: bool,
}

struct TransformGlobals {
    enable: [bool; 20],
    local_use: [u32; 20],
    all_disabled: bool,
    rgb_to_gray: RgbToGrayData,
    background: ImagePixel,
    filler: (u32, i32),
    add_alpha: (u32, i32),
    shift: Color8,
}

thread_local! {
    static TG: RefCell<TransformGlobals> = RefCell::new(TransformGlobals {
        enable: [true; 20],
        local_use: [0; 20],
        all_disabled: false,
        rgb_to_gray: RgbToGrayData::default(),
        background: ImagePixel::default(),
        filler: (0, 0),
        add_alpha: (0, 0),
        shift: Color8::default(),
    });
}

/// `transform_display`
pub struct TransformDisplay {
    pub this: StandardDisplay,
    pub pm: Pm,
    pub transform_list: Vec<Tk>,
    pub max_gamma_8: u32,
    pub output_colour_type: u8,
    pub output_bit_depth: u8,
    pub unpacked: bool,
}

/// `transform_set_encoding`: set sRGB, cHRM and gAMA transforms as required by the current encoding.
// C: pngvalid.c:transform_set_encoding
pub fn transform_set_encoding(pm: &Pm) {
    let mut m = pm.m();
    modifier_set_encoding(&mut m);
    if modifier_color_encoding_is_set(&m) {
        if modifier_color_encoding_is_srgb(&m) {
            srgb_modification_init(&mut m, PNG_sRGB_INTENT_ABSOLUTE as u8);
        } else {
            let g = m.current_gamma;
            gama_modification_init(&mut m, g);
            if let Some(i) = m.current_encoding {
                let e = m.encodings[i];
                chrm_modification_init(&mut m, &e);
            }
        }
    }
}

/// `sample_scale`
// C: pngvalid.c:sample_scale
pub fn sample_scale(sample_value: f64, scale: u32) -> u32 {
    let mut v = (sample_value * scale as f64 + 0.5).floor();
    if !(v > 0.0) {
        v = 0.0;
    } else if v > scale as f64 {
        v = scale as f64;
    }
    v as u32
}

/// `image_transform_mod_end`: at the end of the list recalculate the output image pixel value from the double precision
/// values set up by the preceding `mod` calls.
// C: pngvalid.c:image_transform_mod_end
fn mod_end(that: &mut ImagePixel) {
    let scale = 1u32.wrapping_shl(that.sample_depth as u32).wrapping_sub(1);
    let sig_bits = that.sig_bits;

    that.red = sample_scale(that.redf, scale);
    if sig_bits && that.red_sbit < that.sample_depth {
        that.red >>= that.sample_depth - that.red_sbit;
    }
    that.rede += half_lsb(that.red_sbit);

    if that.colour_type & PNG_COLOR_MASK_COLOR != 0 {
        that.green = sample_scale(that.greenf, scale);
        if sig_bits && that.green_sbit < that.sample_depth {
            that.green >>= that.sample_depth - that.green_sbit;
        }
        that.blue = sample_scale(that.bluef, scale);
        if sig_bits && that.blue_sbit < that.sample_depth {
            that.blue >>= that.sample_depth - that.blue_sbit;
        }
        that.greene += half_lsb(that.green_sbit);
        that.bluee += half_lsb(that.blue_sbit);
    } else {
        that.blue = that.red;
        that.green = that.red;
        that.bluef = that.redf;
        that.greenf = that.redf;
        that.bluee = that.rede;
        that.greene = that.rede;
    }

    if (that.colour_type & PNG_COLOR_MASK_ALPHA) != 0 || that.colour_type == PNG_COLOR_TYPE_PALETTE
    {
        that.alpha = sample_scale(that.alphaf, scale);
        that.alphae += half_lsb(that.alpha_sbit);
    } else {
        that.alpha = scale;
        that.alphaf = 1.0;
        that.alphae = 0.0;
    }

    if sig_bits && that.alpha_sbit < that.sample_depth {
        that.alpha >>= that.sample_depth - that.alpha_sbit;
    }
}

/// `transform_display_init`
// C: pngvalid.c:transform_display_init
pub fn transform_display_init(
    pm: &Pm,
    id: u32,
    transform_list: Vec<Tk>,
) -> Result<TransformDisplay> {
    let uui = pm.r().use_update_info;
    let this = standard_display_init(pm, id, false, uui)?;
    Ok(TransformDisplay {
        this,
        pm: pm.clone(),
        transform_list,
        max_gamma_8: 16,
        output_colour_type: 255,
        output_bit_depth: 255,
        unpacked: false,
    })
}

/// The `ini` chain.
// C: pngvalid.c:image_transform_png_set_rgb_to_gray_ini and image_transform_default_ini
fn ini_chain(that: &mut TransformDisplay) {
    for tk in that.transform_list.clone() {
        if tk == Tk::RgbToGray {
            rgb_to_gray_ini(that);
            return;
        }
    }
}

fn rgb_to_gray_ini(that: &mut TransformDisplay) {
    let pm = that.pm.clone();
    let mut m = pm.m();
    m.test_uses_encoding = true;

    let mut data = TG.with(|t| t.borrow().rgb_to_gray);
    if let Some(ei) = m.current_encoding {
        let e = m.encodings[ei];
        let white_y = e.red.y + e.green.y + e.blue.y;
        data.red_coefficient = e.red.y;
        data.green_coefficient = e.green.y;
        data.blue_coefficient = e.blue.y;
        if white_y != 1.0 {
            data.red_coefficient /= white_y;
            data.green_coefficient /= white_y;
            data.blue_coefficient /= white_y;
        }
    } else {
        data.red_coefficient = 6968.0 / 32768.0;
        data.green_coefficient = 23434.0 / 32768.0;
        data.blue_coefficient = 2366.0 / 32768.0;
    }

    data.gamma = m.current_gamma;
    if data.gamma == 0.0 {
        data.gamma = 1.0;
    }

    if m.test_exhaustive {
        data.coefficients_overridden = !data.coefficients_overridden;
        m.repeat = data.coefficients_overridden;
    } else {
        data.coefficients_overridden = random_choice() != 0;
    }

    if data.coefficients_overridden {
        let mut ru = random_u32();
        let mut total = (ru & 0xffff) as f64 / 65535.0;
        data.green_coefficient = total;
        ru >>= 16;
        data.red_coefficient = (1.0 - total) * (ru & 0xffff) as f64 / 65535.0;
        total += data.red_coefficient;
        data.blue_coefficient = 1.0 - total;
        data.red_to_set = data.red_coefficient;
        data.green_to_set = data.green_coefficient;
        m.encoding_ignored = true;
    } else {
        data.red_to_set = -1.0;
        data.green_to_set = -1.0;
    }

    if data.gamma != 1.0 {
        if that.this.bit_depth == 16 || m.assume_16_bit_calculations {
            if that.this.bit_depth < 16 {
                that.max_gamma_8 = PNG_MAX_GAMMA_8;
            }
            let base = if that.this.bit_depth == 16 || that.max_gamma_8 > 14 {
                8.0
            } else {
                6.0 + (1u32 << (15 - that.max_gamma_8)) as f64
            };
            m.limit += (base / 65535.0).powf(data.gamma);
        } else {
            m.limit += (2.0f64 / 255.0).powf(data.gamma);
        }
    } else if that.this.bit_depth != 16 && !m.assume_16_bit_calculations {
        m.limit += 4e-3;
    }
    TG.with(|t| t.borrow_mut().rgb_to_gray = data);
}

/// The `set` chain.
// C: pngvalid.c:image_transform_png_set_*_set
fn set_chain(chain: &[Tk], that: &mut TransformDisplay, pp: &mut Png, pi: &mut Info) -> Result<()> {
    for &tk in chain {
        match tk {
            Tk::PaletteToRgb => pp.set_palette_to_rgb()?,
            Tk::TrnsToAlpha => {
                pp.set_tRNS_to_alpha()?;
                if that.this.has_trns {
                    that.this.is_transparent = true;
                }
            }
            Tk::GrayToRgb => pp.set_gray_to_rgb()?,
            Tk::Expand => {
                pp.set_expand()?;
                if that.this.has_trns {
                    that.this.is_transparent = true;
                }
            }
            Tk::ExpandGray124To8 => pp.set_expand_gray_1_2_4_to_8()?,
            Tk::Expand16 => {
                pp.set_expand_16()?;
                if that.this.has_trns {
                    that.this.is_transparent = true;
                }
            }
            Tk::Scale16 => {
                pp.set_scale_16()?;
                that.max_gamma_8 = PNG_MAX_GAMMA_8;
            }
            Tk::Strip16 => {
                pp.set_strip_16()?;
                that.max_gamma_8 = PNG_MAX_GAMMA_8;
            }
            Tk::StripAlpha => pp.set_strip_alpha()?,
            Tk::RgbToGray => rgb_to_gray_set(that, pp, pi)?,
            Tk::Background => background_set(that, pp)?,
            Tk::InvertAlpha => pp.set_invert_alpha(),
            Tk::Bgr => pp.set_bgr(),
            Tk::SwapAlpha => pp.set_swap_alpha(),
            Tk::Swap => pp.set_swap(),
            Tk::Filler => {
                let filler = random_u32();
                let flags = random_choice();
                TG.with(|t| t.borrow_mut().filler = (filler, flags));
                pp.set_filler(filler, flags)?;
                that.this.filler = 1;
            }
            Tk::AddAlpha => {
                let filler = random_u32();
                let flags = random_choice();
                TG.with(|t| t.borrow_mut().add_alpha = (filler, flags));
                pp.set_add_alpha(filler, flags)?;
            }
            Tk::Packing => {
                pp.set_packing();
                that.unpacked = true;
            }
            Tk::Packswap => {
                pp.set_packswap();
                that.this.littleendian = true;
            }
            Tk::Shift => {
                let depth = that.this.bit_depth as u32;
                let d = Color8 {
                    red: (random_mod(depth) + 1) as u8,
                    green: (random_mod(depth) + 1) as u8,
                    blue: (random_mod(depth) + 1) as u8,
                    gray: (random_mod(depth) + 1) as u8,
                    alpha: (random_mod(depth) + 1) as u8,
                };
                TG.with(|t| t.borrow_mut().shift = d);
                pp.set_shift(Some(&d))?;
            }
        }
    }
    Ok(())
}

// C: pngvalid.c:image_transform_png_set_rgb_to_gray_set
fn rgb_to_gray_set(that: &mut TransformDisplay, pp: &mut Png, pi: &mut Info) -> Result<()> {
    let data = TG.with(|t| t.borrow().rgb_to_gray);
    pp.set_rgb_to_gray(1, data.red_to_set, data.green_to_set)?;

    let have_encoding = that.pm.r().current_encoding.is_some();
    if have_encoding {
        if let Some(x) = pp.get_cHRM_XYZ(pi) {
            let mut o = modifier_current_encoding(&that.pm.r());
            normalize_color_encoding(&mut o);

            if data.red_to_set == -1.0
                && data.green_to_set == -1.0
                && ((o.red.y - data.red_coefficient).abs() > DBL_EPSILON
                    || (o.green.y - data.green_coefficient).abs() > DBL_EPSILON
                    || (o.blue.y - data.blue_coefficient).abs() > DBL_EPSILON)
            {
                return Err(pp.error("internal pngvalid cHRM coefficient error"));
            }

            let e = ColorEncoding {
                gamma: o.gamma,
                red: CieColor {
                    x: x.red_x,
                    y: x.red_y,
                    z: x.red_z,
                },
                green: CieColor {
                    x: x.green_x,
                    y: x.green_y,
                    z: x.green_z,
                },
                blue: CieColor {
                    x: x.blue_x,
                    y: x.blue_y,
                    z: x.blue_z,
                },
            };

            let mut maxe = 0.0f64;
            let mut el = "-";
            let mut check = |name: &'static str, a: f64, b: f64| {
                let err = (a - b).abs();
                if err > maxe {
                    maxe = err;
                    el = name;
                }
            };
            check("red(X)", o.red.x, e.red.x);
            check("red(Y)", o.red.y, e.red.y);
            check("red(Z)", o.red.z, e.red.z);
            check("green(X)", o.green.x, e.green.x);
            check("green(Y)", o.green.y, e.green.y);
            check("green(Z)", o.green.z, e.green.z);
            check("blue(X)", o.blue.x, e.blue.x);
            check("blue(Y)", o.blue.y, e.blue.y);
            check("blue(Z)", o.blue.z, e.blue.z);

            if maxe >= 1e-5 {
                let mut buffer = String::from("FP cHRM ");
                buffer.push_str(el);
                buffer.push_str(" error: ");
                buffer.push_str(&fmt_d(maxe, 7));
                buffer.push(' ');
                buffer.push_str(&fmt_color_encoding(Some(&o), 0.0));
                buffer.push_str(" -> ");
                buffer.push_str(&fmt_color_encoding(Some(&e), 0.0));
                return Err(pp.error(trunc(buffer, 256)));
            }
        }
    }
    Ok(())
}

// C: pngvalid.c:image_transform_png_set_background_set
fn background_set(that: &mut TransformDisplay, pp: &mut Png) -> Result<()> {
    let mut random_bytes = [0u8; 8];
    randomize_bytes(&mut random_bytes);

    let mut colour_type = that.this.colour_type;
    let bit_depth;
    let expand;
    if colour_type == 3 {
        colour_type = PNG_COLOR_TYPE_RGB;
        bit_depth = 8;
        expand = 0;
    } else {
        if that.this.has_trns {
            that.this.is_transparent = true;
        }
        bit_depth = that.this.bit_depth;
        expand = 1;
    }

    let mut data = ImagePixel::default();
    image_pixel_init(
        &mut data,
        &random_bytes,
        colour_type,
        bit_depth,
        0,
        None,
        None,
    );

    // R8(back): the garbage in the unused fields is random; advance the generator by sizeof(png_color_16) = 10.
    let mut raw = [0u8; 10];
    randomize_bytes(&mut raw);
    let mut back = Color16 {
        index: raw[0],
        red: u16::from_ne_bytes([raw[2], raw[3]]),
        green: u16::from_ne_bytes([raw[4], raw[5]]),
        blue: u16::from_ne_bytes([raw[6], raw[7]]),
        gray: u16::from_ne_bytes([raw[8], raw[9]]),
    };
    if colour_type & PNG_COLOR_MASK_COLOR != 0 {
        back.red = data.red as u16;
        back.green = data.green as u16;
        back.blue = data.blue as u16;
    } else {
        back.gray = data.red as u16;
    }
    TG.with(|t| t.borrow_mut().background = data);

    pp.set_background(
        Some(&back),
        rs_libpng::rtran::PNG_BACKGROUND_GAMMA_FILE,
        expand,
        0.0,
    )
}

/// The `mod` chain: apply pngvalid's implementation of each transform to the pixel.
// C: pngvalid.c:image_transform_png_set_*_mod
pub fn mod_chain(chain: &[Tk], that: &mut ImagePixel, display: &TransformDisplay) {
    for &tk in chain {
        match tk {
            Tk::PaletteToRgb => {
                if that.colour_type == PNG_COLOR_TYPE_PALETTE {
                    image_pixel_convert_plte(that);
                }
            }
            Tk::TrnsToAlpha => {
                if that.colour_type == PNG_COLOR_TYPE_PALETTE {
                    image_pixel_convert_plte(that);
                }
                if that.have_trns {
                    image_pixel_add_alpha(that, &display.this, false);
                } else {
                    if that.bit_depth < 8 {
                        that.bit_depth = 8;
                    }
                    if that.sample_depth < 8 {
                        that.sample_depth = 8;
                    }
                }
            }
            Tk::GrayToRgb => {
                if (that.colour_type & PNG_COLOR_MASK_COLOR) == 0 && that.have_trns {
                    image_pixel_add_alpha(that, &display.this, false);
                }
                if that.colour_type == PNG_COLOR_TYPE_GRAY {
                    if that.bit_depth < 8 {
                        that.bit_depth = 8;
                        that.sample_depth = 8;
                    }
                    that.colour_type = PNG_COLOR_TYPE_RGB;
                } else if that.colour_type == PNG_COLOR_TYPE_GRAY_ALPHA {
                    that.colour_type = PNG_COLOR_TYPE_RGB_ALPHA;
                }
            }
            Tk::Expand | Tk::ExpandGray124To8 => {
                if that.colour_type == PNG_COLOR_TYPE_PALETTE {
                    image_pixel_convert_plte(that);
                } else if that.bit_depth < 8 {
                    that.bit_depth = 8;
                    that.sample_depth = 8;
                }
                if that.have_trns {
                    image_pixel_add_alpha(that, &display.this, false);
                }
            }
            Tk::Expand16 => {
                if that.colour_type == PNG_COLOR_TYPE_PALETTE {
                    image_pixel_convert_plte(that);
                }
                if that.have_trns {
                    image_pixel_add_alpha(that, &display.this, false);
                }
                if that.bit_depth < 16 {
                    that.bit_depth = 16;
                    that.sample_depth = 16;
                }
            }
            Tk::Scale16 | Tk::Strip16 => {
                if that.bit_depth == 16 {
                    that.bit_depth = 8;
                    that.sample_depth = 8;
                    that.red_sbit = that.red_sbit.min(8);
                    that.green_sbit = that.green_sbit.min(8);
                    that.blue_sbit = that.blue_sbit.min(8);
                    that.alpha_sbit = that.alpha_sbit.min(8);
                }
            }
            Tk::StripAlpha => {
                if that.colour_type == PNG_COLOR_TYPE_GRAY_ALPHA {
                    that.colour_type = PNG_COLOR_TYPE_GRAY;
                } else if that.colour_type == PNG_COLOR_TYPE_RGB_ALPHA {
                    that.colour_type = PNG_COLOR_TYPE_RGB;
                }
                that.have_trns = false;
                that.alphaf = 1.0;
            }
            Tk::RgbToGray => rgb_to_gray_mod(that, display),
            Tk::Background => background_mod(that, display),
            Tk::InvertAlpha => {
                if that.colour_type & 4 != 0 {
                    that.alpha_inverted = true;
                }
            }
            Tk::Bgr => {
                if that.colour_type == PNG_COLOR_TYPE_RGB
                    || that.colour_type == PNG_COLOR_TYPE_RGB_ALPHA
                {
                    that.swap_rgb = true;
                }
            }
            Tk::SwapAlpha => {
                if that.colour_type == PNG_COLOR_TYPE_GRAY_ALPHA
                    || that.colour_type == PNG_COLOR_TYPE_RGB_ALPHA
                {
                    that.alpha_first = true;
                }
            }
            Tk::Swap => {
                if that.bit_depth == 16 {
                    that.swap16 = true;
                }
            }
            Tk::Filler | Tk::AddAlpha => {
                let (filler, flags) = TG.with(|t| {
                    let t = t.borrow();
                    if tk == Tk::Filler {
                        t.filler
                    } else {
                        t.add_alpha
                    }
                });
                if that.bit_depth >= 8
                    && (that.colour_type == PNG_COLOR_TYPE_RGB
                        || that.colour_type == PNG_COLOR_TYPE_GRAY)
                {
                    let max = 1u32.wrapping_shl(that.bit_depth as u32).wrapping_sub(1);
                    that.alpha = filler & max;
                    that.alphaf = that.alpha as f64 / max as f64;
                    that.alphae = 0.0;
                    that.colour_type |= 4;
                    that.alpha_first = flags == PNG_FILLER_BEFORE;
                }
            }
            Tk::Packing => {
                if that.bit_depth < 8 {
                    that.bit_depth = 8;
                }
            }
            Tk::Packswap => {
                if that.bit_depth < 8 {
                    that.littleendian = true;
                }
            }
            Tk::Shift => {
                let data = TG.with(|t| t.borrow().shift);
                if that.colour_type != PNG_COLOR_TYPE_PALETTE {
                    that.sig_bits = true;
                    if that.colour_type & 2 != 0 {
                        that.red_sbit = data.red;
                        that.green_sbit = data.green;
                        that.blue_sbit = data.blue;
                    } else {
                        that.red_sbit = data.gray;
                        that.green_sbit = data.gray;
                        that.blue_sbit = data.gray;
                    }
                    that.alpha_sbit = data.alpha;
                }
            }
        }
    }
    mod_end(that);
}

// C: pngvalid.c:image_transform_png_set_background_mod
fn background_mod(that: &mut ImagePixel, display: &TransformDisplay) {
    let data = TG.with(|t| t.borrow().background);
    if that.have_trns && that.colour_type != PNG_COLOR_TYPE_PALETTE {
        image_pixel_add_alpha(that, &display.this, true);
    }

    if that.alphaf < 1.0 {
        if that.alphaf <= 0.0 {
            that.redf = data.redf;
            that.greenf = data.greenf;
            that.bluef = data.bluef;
            that.rede = data.rede;
            that.greene = data.greene;
            that.bluee = data.bluee;
            that.red_sbit = data.red_sbit;
            that.green_sbit = data.green_sbit;
            that.blue_sbit = data.blue_sbit;
        } else {
            let alf = 1.0 - that.alphaf;
            that.redf = that.redf * that.alphaf + data.redf * alf;
            that.rede = that.rede * that.alphaf + data.rede * alf + DBL_EPSILON;
            that.greenf = that.greenf * that.alphaf + data.greenf * alf;
            that.greene = that.greene * that.alphaf + data.greene * alf + DBL_EPSILON;
            that.bluef = that.bluef * that.alphaf + data.bluef * alf;
            that.bluee = that.bluee * that.alphaf + data.bluee * alf + DBL_EPSILON;
        }
        that.alphaf = 1.0;
        that.alphae = 0.0;
    }

    if that.colour_type == PNG_COLOR_TYPE_RGB_ALPHA {
        that.colour_type = PNG_COLOR_TYPE_RGB;
    } else if that.colour_type == PNG_COLOR_TYPE_GRAY_ALPHA {
        that.colour_type = PNG_COLOR_TYPE_GRAY;
    }
}

fn dd(v: f64, d: i32, r: bool) -> f64 {
    digitize(v * (1.0 - DBL_EPSILON), d, r) * (1.0 - DBL_EPSILON)
}

fn du(v: f64, d: i32, r: bool) -> f64 {
    digitize(v * (1.0 + DBL_EPSILON), d, r) * (1.0 + DBL_EPSILON)
}

// C: pngvalid.c:image_transform_png_set_rgb_to_gray_mod (the DIGITIZE branch)
fn rgb_to_gray_mod(that: &mut ImagePixel, display: &TransformDisplay) {
    let data = TG.with(|t| t.borrow().rgb_to_gray);
    if (that.colour_type & PNG_COLOR_MASK_COLOR) != 0 {
        if that.colour_type == PNG_COLOR_TYPE_PALETTE {
            image_pixel_convert_plte(that);
        }

        let assume16 = display.pm.r().assume_16_bit_calculations;
        let sample_depth = that.sample_depth as u32;
        let calc_depth = if assume16 { 16 } else { sample_depth };
        let gamma_depth = if sample_depth == 16 {
            display.max_gamma_8
        } else if assume16 {
            display.max_gamma_8
        } else {
            sample_depth
        };

        let mut r = that.redf;
        let mut rlo = r;
        let mut rhi = r;
        rlo -= that.rede;
        rlo = dd(rlo, calc_depth as i32, true);
        rhi += that.rede;
        rhi = du(rhi, calc_depth as i32, true);

        let mut g = that.greenf;
        let mut glo = g;
        let mut ghi = g;
        glo -= that.greene;
        glo = dd(glo, calc_depth as i32, true);
        ghi += that.greene;
        ghi = du(ghi, calc_depth as i32, true);

        let mut b = that.bluef;
        let mut blo = b;
        let mut bhi = b;
        blo -= that.bluee;
        blo = dd(blo, calc_depth as i32, true);
        bhi += that.bluee;
        bhi = du(bhi, calc_depth as i32, true);

        let isgray = r == g && g == b;

        if data.gamma != 1.0 {
            let power = 1.0 / data.gamma;
            let abse = 0.5 / if sample_depth == 16 { 65535.0 } else { 255.0 };

            if gamma_depth != calc_depth {
                let gd = gamma_depth as i32;
                rlo = dd(rlo, gd, false);
                rhi = du(rhi, gd, false);
                glo = dd(glo, gd, false);
                ghi = du(ghi, gd, false);
                blo = dd(blo, gd, false);
                bhi = du(bhi, gd, false);
            }

            let cd = calc_depth as i32;
            r = r.powf(power);
            rlo = dd(rlo.powf(power) - abse, cd, true);
            rhi = du(rhi.powf(power) + abse, cd, true);

            g = g.powf(power);
            glo = dd(glo.powf(power) - abse, cd, true);
            ghi = du(ghi.powf(power) + abse, cd, true);

            b = b.powf(power);
            blo = dd(blo.powf(power) - abse, cd, true);
            bhi = du(bhi.powf(power) + abse, cd, true);
        }

        let mut gray =
            r * data.red_coefficient + g * data.green_coefficient + b * data.blue_coefficient;
        let mut graylo;
        let mut grayhi;
        {
            let do_round = data.gamma != 1.0 || calc_depth == 16;
            let ce = 2.0 / 32768.0;
            graylo = dd(
                rlo * (data.red_coefficient - ce)
                    + glo * (data.green_coefficient - ce)
                    + blo * (data.blue_coefficient - ce),
                calc_depth as i32,
                do_round,
            );
            if graylo > gray {
                graylo = gray;
            }
            grayhi = du(
                rhi * (data.red_coefficient + ce)
                    + ghi * (data.green_coefficient + ce)
                    + bhi * (data.blue_coefficient + ce),
                calc_depth as i32,
                do_round,
            );
            if grayhi < gray {
                grayhi = gray;
            }
        }

        if data.gamma != 1.0 {
            let power = data.gamma;
            if gamma_depth != sample_depth {
                let gd = gamma_depth as i32;
                rlo = dd(rlo, gd, false);
                rhi = du(rhi, gd, false);
                glo = dd(glo, gd, false);
                ghi = du(ghi, gd, false);
                blo = dd(blo, gd, false);
                bhi = du(bhi, gd, false);
            }
            let _ = (rlo, rhi, glo, ghi, blo, bhi);
            gray = gray.powf(power);
            graylo = dd(graylo.powf(power), sample_depth as i32, true);
            grayhi = du(grayhi.powf(power), sample_depth as i32, true);
        }

        let err = if isgray {
            (that.rede + that.greene + that.bluee) / 3.0
        } else {
            let mut err = (grayhi - gray).abs();
            if (gray - graylo).abs() > err {
                err = (graylo - gray).abs();
            }
            err
        };

        that.bluef = gray;
        that.greenf = gray;
        that.redf = gray;
        that.bluee = err;
        that.greene = err;
        that.rede = err;

        if that.red_sbit > that.green_sbit {
            that.red_sbit = that.green_sbit;
        }
        if that.red_sbit > that.blue_sbit {
            that.red_sbit = that.blue_sbit;
        }
        that.blue_sbit = that.red_sbit;
        that.green_sbit = that.red_sbit;

        if that.colour_type == PNG_COLOR_TYPE_RGB {
            that.colour_type = PNG_COLOR_TYPE_GRAY;
        } else if that.colour_type == PNG_COLOR_TYPE_RGB_ALPHA {
            that.colour_type = PNG_COLOR_TYPE_GRAY_ALPHA;
        }
    }
}

/// `transform_info_imp`
// C: pngvalid.c:transform_info_imp
pub fn transform_info_imp(dp: &mut TransformDisplay, pp: &mut Png, pi: &mut Info) -> Result<()> {
    standard_info_part1(&mut dp.this, pp, pi)?;

    let chain = dp.transform_list.clone();
    set_chain(&chain, dp, pp, pi)?;

    let mut i = dp.this.use_update_info;
    loop {
        pp.read_update_info(pi)?;
        i -= 1;
        if i <= 0 {
            break;
        }
    }

    standard_info_part2(&mut dp.this, pp, pi, 1)?;

    dp.output_colour_type = pp.get_color_type(pi);
    dp.output_bit_depth = pp.get_bit_depth(pi);

    if dp.output_bit_depth >= 8
        && (dp.output_colour_type == PNG_COLOR_TYPE_RGB
            || dp.output_colour_type == PNG_COLOR_TYPE_GRAY)
        && dp.this.filler != 0
    {
        dp.output_colour_type |= 4;
    }

    let ok = match dp.output_colour_type {
        PNG_COLOR_TYPE_PALETTE if dp.output_bit_depth > 8 => false,
        PNG_COLOR_TYPE_PALETTE | PNG_COLOR_TYPE_GRAY
            if matches!(dp.output_bit_depth, 1 | 2 | 4) =>
        {
            true
        }
        _ => matches!(dp.output_bit_depth, 8 | 16),
    };
    if !ok {
        let msg = format!(
            "invalid final bit depth: colour type({}) with bit depth: {}",
            dp.output_colour_type, dp.output_bit_depth
        );
        return Err(pp.error(trunc(msg, 128)));
    }

    // Use a test pixel to check that the output agrees with what we expect.
    let mut test_pixel = ImagePixel::default();
    test_pixel.colour_type = dp.this.colour_type;
    test_pixel.bit_depth = dp.this.bit_depth;
    test_pixel.sample_depth = if test_pixel.colour_type == PNG_COLOR_TYPE_PALETTE {
        8
    } else {
        test_pixel.bit_depth
    };
    test_pixel.have_trns = dp.this.is_transparent;
    test_pixel.red_sbit = test_pixel.sample_depth;
    test_pixel.green_sbit = test_pixel.sample_depth;
    test_pixel.blue_sbit = test_pixel.sample_depth;
    test_pixel.alpha_sbit = test_pixel.sample_depth;

    mod_chain(&chain, &mut test_pixel, dp);

    if test_pixel.colour_type != dp.output_colour_type {
        let msg = format!(
            "colour type {} expected {}",
            dp.output_colour_type, test_pixel.colour_type
        );
        return Err(pp.error(trunc(msg, 128)));
    }
    if test_pixel.bit_depth != dp.output_bit_depth {
        let msg = format!(
            "bit depth {} expected {}",
            dp.output_bit_depth, test_pixel.bit_depth
        );
        return Err(pp.error(trunc(msg, 128)));
    }

    if test_pixel.colour_type == PNG_COLOR_TYPE_PALETTE && test_pixel.sample_depth != 8 {
        return Err(pp.error("pngvalid: internal: palette sample depth not 8"));
    } else if dp.unpacked && test_pixel.bit_depth != 8 {
        return Err(pp.error("pngvalid: internal: bad unpacked pixel depth"));
    } else if !dp.unpacked
        && test_pixel.colour_type != PNG_COLOR_TYPE_PALETTE
        && test_pixel.bit_depth != test_pixel.sample_depth
    {
        let msg = format!(
            "internal: sample depth {} expected {}",
            test_pixel.sample_depth, test_pixel.bit_depth
        );
        return Err(pp.error(trunc(msg, 128)));
    } else if test_pixel.bit_depth != dp.output_bit_depth {
        let msg = format!(
            "internal: bit depth {} expected {}",
            dp.output_bit_depth, test_pixel.bit_depth
        );
        return Err(pp.error(trunc(msg, 128)));
    }
    Ok(())
}

/// `transform_range_check`
// C: pngvalid.c:transform_range_check
#[allow(clippy::too_many_arguments)]
pub fn transform_range_check(
    pp: &mut Png,
    r: u32,
    g: u32,
    b: u32,
    a: u32,
    in_digitized: u32,
    in_: f64,
    out: u32,
    sample_depth: u8,
    err: f64,
    _limit: f64,
    name: &str,
    digitization_error: f64,
) -> Result<()> {
    let max = 1u32.wrapping_shl(sample_depth as u32).wrapping_sub(1) as f64;
    let in_min = ((in_ - err) * max - digitization_error).ceil();
    let in_max = ((in_ + err) * max + digitization_error).floor();
    if !(out as f64 >= in_min && out as f64 <= in_max) {
        let mut message = String::from(name);
        message.push_str(" output value error: rgba(");
        message.push_str(&format!("{},{},{},{}", r, g, b, a));
        message.push_str("): ");
        message.push_str(&out.to_string());
        message.push_str(" expected: ");
        message.push_str(&in_digitized.to_string());
        message.push_str(" (");
        message.push_str(&fmt_d((in_ - err) * max, 3));
        message.push_str("..");
        message.push_str(&fmt_d((in_ + err) * max, 3));
        message.push(')');
        return Err(pp.error(trunc(message, 256)));
    }
    Ok(())
}

/// `transform_image_validate`
// C: pngvalid.c:transform_image_validate
pub fn transform_image_validate(dp: &TransformDisplay, pp: &mut Png, pi: &Info) -> Result<()> {
    let ps = dp.this.ps.clone();
    let in_ct = dp.this.colour_type;
    let in_bd = dp.this.bit_depth;
    let w = dp.this.w;
    let h = dp.this.h;
    let out_ct = dp.output_colour_type;
    let out_bd = dp.output_bit_depth;
    let sample_depth = if out_ct == PNG_COLOR_TYPE_PALETTE {
        8
    } else {
        out_bd
    };
    let red_sbit = dp.this.red_sbit;
    let green_sbit = dp.this.green_sbit;
    let blue_sbit = dp.this.blue_sbit;
    let alpha_sbit = dp.this.alpha_sbit;
    let have_trns = dp.this.is_transparent;
    let digitization_error;

    let r = store_image_check(&ps.r().this, 0);
    thr(pp, r)?;

    let mut out_palette: StorePalette = [PalEntry {
        red: 0x5e,
        green: 0x5e,
        blue: 0x5e,
        alpha: 0x5e,
    }; 256];
    if out_ct == PNG_COLOR_TYPE_PALETTE {
        let mut npalette = -1;
        let _ = read_palette(&mut out_palette, &mut npalette, pp, pi)?;
        if npalette != dp.this.npalette {
            return Err(pp.error("unexpected change in palette size"));
        }
        digitization_error = 0.5;
    } else {
        let in_sample_depth = if in_ct == PNG_COLOR_TYPE_PALETTE || in_bd < 16 {
            8
        } else {
            in_bd
        };
        if sample_depth != 16 || in_sample_depth > 8 || !dp.pm.r().calculations_use_input_precision
        {
            digitization_error = 0.5;
        } else {
            digitization_error = 0.5 * 257.0;
        }
    }

    let limit = dp.pm.r().limit;
    for y in 0..h {
        let (off, cb) = image_row_off(&ps, pp, 0, y)?;
        let p_row = image_row_copy(&ps, off, cb);

        let mut std = [0u8; STANDARD_ROWMAX];
        transform_row(pp, &mut std, in_ct, in_bd, y)?;

        for x in 0..w {
            let mut in_pixel = ImagePixel::default();
            image_pixel_init(
                &mut in_pixel,
                &std,
                in_ct,
                in_bd,
                x,
                Some(&dp.this.palette),
                None,
            );

            in_pixel.red_sbit = red_sbit;
            in_pixel.green_sbit = green_sbit;
            in_pixel.blue_sbit = blue_sbit;
            in_pixel.alpha_sbit = alpha_sbit;
            in_pixel.have_trns = have_trns;

            let (r, g, b, a) = (in_pixel.red, in_pixel.green, in_pixel.blue, in_pixel.alpha);

            mod_chain(&dp.transform_list, &mut in_pixel, dp);

            let mut out_pixel = ImagePixel::default();
            image_pixel_init(
                &mut out_pixel,
                &p_row,
                out_ct,
                out_bd,
                x,
                Some(&out_palette),
                Some(&in_pixel),
            );

            if in_ct == PNG_COLOR_TYPE_PALETTE
                && out_ct == PNG_COLOR_TYPE_PALETTE
                && in_pixel.palette_index != out_pixel.palette_index
            {
                return Err(pp.error("unexpected transformed palette index"));
            }

            if in_pixel.red != out_pixel.red {
                transform_range_check(
                    pp,
                    r,
                    g,
                    b,
                    a,
                    in_pixel.red,
                    in_pixel.redf,
                    out_pixel.red,
                    sample_depth,
                    in_pixel.rede,
                    limit + half_lsb(in_pixel.red_sbit),
                    "red/gray",
                    digitization_error,
                )?;
            }
            if (out_ct & PNG_COLOR_MASK_COLOR) != 0 && in_pixel.green != out_pixel.green {
                transform_range_check(
                    pp,
                    r,
                    g,
                    b,
                    a,
                    in_pixel.green,
                    in_pixel.greenf,
                    out_pixel.green,
                    sample_depth,
                    in_pixel.greene,
                    limit + half_lsb(in_pixel.green_sbit),
                    "green",
                    digitization_error,
                )?;
            }
            if (out_ct & PNG_COLOR_MASK_COLOR) != 0 && in_pixel.blue != out_pixel.blue {
                transform_range_check(
                    pp,
                    r,
                    g,
                    b,
                    a,
                    in_pixel.blue,
                    in_pixel.bluef,
                    out_pixel.blue,
                    sample_depth,
                    in_pixel.bluee,
                    limit + half_lsb(in_pixel.blue_sbit),
                    "blue",
                    digitization_error,
                )?;
            }
            if (out_ct & PNG_COLOR_MASK_ALPHA) != 0 && in_pixel.alpha != out_pixel.alpha {
                transform_range_check(
                    pp,
                    r,
                    g,
                    b,
                    a,
                    in_pixel.alpha,
                    in_pixel.alphaf,
                    out_pixel.alpha,
                    sample_depth,
                    in_pixel.alphae,
                    limit + half_lsb(in_pixel.alpha_sbit),
                    "alpha",
                    digitization_error,
                )?;
            }
        }
    }

    ps.m().this.validated = true;
    Ok(())
}

/// `transform_test`: a single test run.
// C: pngvalid.c:transform_test
pub fn transform_test(pm: &Pm, id: u32, transform_list: Vec<Tk>, name: &str) {
    let mut slot: Option<Rh> = None;
    let _ = transform_test_body(pm, id, transform_list, name, &mut slot);
    store_read_reset(pm, slot.take());
    modifier_reset(pm);
}

fn transform_test_body(
    pm: &Pm,
    id: u32,
    transform_list: Vec<Tk>,
    name: &str,
    slot: &mut Option<Rh>,
) -> Result<()> {
    let mut d = transform_display_init(pm, id, transform_list)?;

    transform_set_encoding(pm);
    ini_chain(&mut d);

    let mut full_name = trunc(name.to_string(), 256);
    {
        let m = pm.r();
        full_name.push_str(&fmt_current_encoding(&m));
    }
    let full_name = trunc(full_name, 256);

    *slot = Some(set_modifier_for_read(pm, id, &full_name)?);
    let Rh { pp, pi } = slot.as_mut().unwrap();
    standard_palette_init(&mut d.this);

    let progressive = pm.r().this.progressive;
    let dc = Rc::new(RefCell::new(d));
    if progressive {
        let (d1, d2, d3) = (dc.clone(), dc.clone(), dc.clone());
        pp.set_progressive_read_fn(
            0,
            Some(Box::new(move |p: &mut Png, i: &mut Info| {
                transform_info_imp(&mut d1.borrow_mut(), p, i)
            })),
            Some(Box::new(
                move |p: &mut Png, row: Option<&mut [u8]>, y: u32, pass: i32| {
                    progressive_row(&d2.borrow().this, p, row, y, pass)
                },
            )),
            Some(Box::new(move |p: &mut Png, i: &mut Info| {
                // C: transform_end
                let d = d3.borrow();
                if !d.this.speed {
                    transform_image_validate(&d, p, i)
                } else {
                    d.this.ps.m().this.validated = true;
                    Ok(())
                }
            })),
        );
        modifier_progressive_read(pm, pp, pi)?;
    } else {
        // (modifier_read is installed by set_modifier_for_read)
        pp.read_info(pi)?;
        let mut d = dc.borrow_mut();
        transform_info_imp(&mut d, pp, pi)?;
        sequential_row(&mut d.this, pp, pi, -1, 0)?;
        if !d.this.speed {
            transform_image_validate(&d, pp, pi)?;
        } else {
            d.this.ps.m().this.validated = true;
        }
    }
    Ok(())
}

/// `transform_enable`
// C: pngvalid.c:transform_enable
pub fn transform_enable(name: &str) {
    let mut found_it = false;
    TG.with(|t| {
        let mut t = t.borrow_mut();
        let all_disabled = t.all_disabled;
        for (i, tk) in TK_LIST.iter().enumerate() {
            if tk.name() == name {
                t.enable[i] = true;
                found_it = true;
            } else if !all_disabled {
                t.enable[i] = false;
            }
        }
        t.all_disabled = true;
    });
    if !found_it {
        err!("pngvalid: --transform-enable={}: unknown transform\n", name);
        exit(99);
    }
}

/// `transform_disable`
// C: pngvalid.c:transform_disable
pub fn transform_disable(name: &str) {
    for (i, tk) in TK_LIST.iter().enumerate() {
        if tk.name() == name {
            TG.with(|t| t.borrow_mut().enable[i] = false);
            return;
        }
    }
    err!(
        "pngvalid: --transform-disable={}: unknown transform\n",
        name
    );
    exit(99);
}

fn image_transform_reset_count() {
    TG.with(|t| t.borrow_mut().local_use = [0; 20]);
}

fn image_transform_test_counter(counter: u32, max: u32) -> bool {
    let mut counter = counter;
    let lu = TG.with(|t| t.borrow().local_use);
    for i in 0..TK_LIST.len() {
        counter >>= 1;
        if max > 1 && lu[i] < max {
            return true;
        }
    }
    max <= 1 && counter == 0
}

/// `image_transform_add`: build the next transform chain; returns the counter (0 at the end).
// C: pngvalid.c:image_transform_add
pub fn image_transform_add(
    this: &mut Vec<Tk>,
    max: u32,
    counter_in: u32,
    name: &mut String,
    colour_type: u8,
    bit_depth: u8,
) -> u32 {
    let mut counter = counter_in;
    loop {
        if counter == 0 {
            image_transform_reset_count();
            counter = if max <= 1 { 1 } else { random_32() };
        } else {
            match max {
                0 => counter = counter.wrapping_add(1),
                1 => counter <<= 1,
                _ => counter = random_32(),
            }
        }

        this.clear();
        let mut mask = 1u32;
        for (i, &tk) in TK_LIST.iter().enumerate() {
            let (enabled, local_use) = TG.with(|t| {
                let t = t.borrow();
                (t.enable[i], t.local_use[i])
            });
            if (counter & mask) != 0 && enabled && (max == 0 || local_use < max) {
                this.insert(0, tk);
                if tk.add_useful(colour_type, bit_depth) || max == 0 {
                    name.push_str(" +");
                    name.push_str(tk.name());
                } else {
                    this.remove(0);
                    TG.with(|t| t.borrow_mut().local_use[i] = max);
                }
            }
            mask <<= 1;
            let _ = tk.idx();
        }

        if !this.is_empty() {
            return counter;
        }
        if !image_transform_test_counter(counter, max) {
            return 0;
        }
    }
}

/// `perform_transform_test`
// C: pngvalid.c:perform_transform_test
pub fn perform_transform_test(pm: &Pm) {
    let mut colour_type = 0u8;
    let mut bit_depth = 0u8;
    let mut palette_number = 0u32;

    loop {
        let (lbg, trns) = {
            let m = pm.r();
            (m.test_lbg, m.test_trns)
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
        let mut counter = 0u32;
        let base = String::from("transform:");

        loop {
            let mut name = base.clone();
            let mut list: Vec<Tk> = Vec::new();
            counter = image_transform_add(&mut list, 1, counter, &mut name, colour_type, bit_depth);
            if counter == 0 {
                break;
            }
            loop {
                pm.m().repeat = false;
                let it = pm.r().interlace_type;
                transform_test(
                    pm,
                    fileid(
                        colour_type as u32,
                        bit_depth as u32,
                        palette_number,
                        it as u32,
                        0,
                        0,
                        0,
                    ),
                    list.clone(),
                    &trunc(name.clone(), 64),
                );
                if fail(pm) {
                    return;
                }
                if !pm.r().repeat {
                    break;
                }
            }
        }
    }
}

#[allow(dead_code)]
fn _unused(_: &Cell<u8>) {}
