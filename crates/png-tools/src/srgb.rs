//! Port of `contrib/tools/sRGB.h`: sRGB calculation functions (arguments and results are in 0..1.0).
// C: contrib/tools/sRGB.h

// C: sRGB.h:sRGB_from_linear
pub fn srgb_from_linear(l: f64) -> f64 {
    if l <= 0.0031308 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    }
}

// C: sRGB.h:linear_from_sRGB
pub fn linear_from_srgb(s: f64) -> f64 {
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

/// CIE Y from linear sRGB (rounded coefficients).
// C: sRGB.h:YfromRGB
pub fn y_from_rgb(r: f64, g: f64, b: f64) -> f64 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}
