//! Port of `contrib/tools/genpng.c`: generate an RGBA PNG containing circles, squares and lines, anti-aliased by
//! super-sampling with a bicubic filter, and write it to stdout with the simplified write API.
// C: contrib/tools/genpng.c
#![forbid(unsafe_code)]

use png_tools::cutil::*;
use rs_libpng::simplified::{image_size, Image};
use rs_libpng::PNG_FORMAT_LINEAR_RGB_ALPHA;
use std::io::Write;

struct Color {
    name: &'static [u8],
    red: f64,
    green: f64,
    blue: f64,
}

const COLORS: [Color; 12] = [
    Color {
        name: b"black",
        red: 0.0,
        green: 0.0,
        blue: 0.0,
    },
    Color {
        name: b"white",
        red: 1.0,
        green: 1.0,
        blue: 1.0,
    },
    Color {
        name: b"red",
        red: 1.0,
        green: 0.0,
        blue: 0.0,
    },
    Color {
        name: b"green",
        red: 0.0,
        green: 1.0,
        blue: 0.0,
    },
    Color {
        name: b"yellow",
        red: 1.0,
        green: 1.0,
        blue: 0.0,
    },
    Color {
        name: b"blue",
        red: 0.0,
        green: 0.0,
        blue: 1.0,
    },
    Color {
        name: b"brown",
        red: 0.5,
        green: 0.125,
        blue: 0.0,
    },
    Color {
        name: b"purple",
        red: 1.0,
        green: 0.0,
        blue: 1.0,
    },
    Color {
        name: b"pink",
        red: 1.0,
        green: 0.5,
        blue: 0.5,
    },
    Color {
        name: b"orange",
        red: 1.0,
        green: 0.5,
        blue: 0.0,
    },
    Color {
        name: b"gray",
        red: 0.0,
        green: 0.5,
        blue: 0.5,
    },
    Color {
        name: b"cyan",
        red: 0.0,
        green: 1.0,
        blue: 1.0,
    },
];

fn lossy(b: &[u8]) -> String {
    // The text is forwarded to stderr byte for byte; callers use `stderr_bytes` below.
    String::from_utf8_lossy(b).into_owned()
}

/// `fprintf(stderr, ...)` of a message that may contain argument bytes, then `exit(1)`.
fn fail(parts: &[&[u8]]) -> ! {
    let mut m = Vec::new();
    for p in parts {
        m.extend_from_slice(p);
    }
    stderr_write(&m);
    exit(1)
}

// C: genpng.c:color_of
fn color_of(arg: &[u8]) -> &'static Color {
    for c in COLORS.iter().rev() {
        if c.name == arg {
            return c;
        }
    }
    fail(&[b"genpng: invalid color ", arg, b"\n"])
}

// C: genpng.c:width_of
fn width_of(arg: &[u8]) -> f64 {
    if arg == b"filled" {
        return 0.0;
    }
    let (w, n) = strtod(arg);
    // `ep != NULL && *ep == 0 && w > 0` (strtod with no conversion leaves ep == arg)
    if n == arg.len() && w > 0.0 {
        return w;
    }
    fail(&[b"genpng: invalid line width ", arg, b"\n"])
}

// C: genpng.c:coordinate_of
fn coordinate_of(arg: &[u8]) -> f64 {
    let (w, n) = strtod(arg);
    if n == arg.len() {
        return w;
    }
    fail(&[b"genpng: invalid coordinate value ", arg, b"\n"])
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Square,
    Circle,
    Line,
}

#[derive(Clone, Copy)]
struct Arg {
    color: &'static Color,
    shape: Shape,
    /// `width != 0`: drawn with a line of that width; 0 is 'filled'
    width: f64,
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}

const OUTSIDE: i32 = -1;
const INSIDE: i32 = 1;
const FILTER_WEIGHT: f64 = 9.0;
const FILTER_WIDTH: f64 = 2.0;
const FILTER_STEPS: i32 = 8;

#[rustfmt::skip]
const BICUBIC: [[f64; 2]; 16] = [
    [1.0000000000, 4.5000000000],
    [0.9638671875, 3.5000000000],
    [0.8671875000, 2.5361328125],
    [0.7275390625, 1.6689453125],
    [0.5625000000, 0.9414062500],
    [0.3896484375, 0.3789062500],
    [0.2265625000, -0.0107421875],
    [0.0908203125, -0.2373046875],
    [0.0, -0.3281250000],
    [-0.0478515625, -0.3281250000],
    [-0.0703125000, -0.2802734375],
    [-0.0732421875, -0.2099609375],
    [-0.0625000000, -0.1367187500],
    [-0.0439453125, -0.0742187500],
    [-0.0234375000, -0.0302734375],
    [-0.0068359375, -0.0068359375],
];

impl Arg {
    fn inside(&self, x: f64, y: f64) -> i32 {
        match (self.shape, self.width != 0.0) {
            (Shape::Square, false) => inside_square_filled(self, x, y),
            (Shape::Square, true) => inside_square(self, x, y),
            (Shape::Circle, false) => inside_circle_filled(self, x, y),
            (Shape::Circle, true) => inside_circle(self, x, y),
            (Shape::Line, _) => inside_line(self, x, y),
        }
    }
    fn check(&self, x: f64, y: f64) -> i32 {
        match (self.shape, self.width != 0.0) {
            (Shape::Square, false) => check_square_filled(self, x, y),
            (Shape::Square, true) => check_square(self, x, y),
            (Shape::Circle, false) => check_circle_filled(self, x, y),
            (Shape::Circle, true) => check_circle(self, x, y),
            (Shape::Line, _) => check_line(self, x, y),
        }
    }
}

// C: genpng.c:alpha_calc
fn alpha_calc(arg: &Arg, x: f64, y: f64) -> f64 {
    match arg.check(x, y) {
        OUTSIDE => 0.0,
        INSIDE => 1.0,
        _ => {
            let filter_d = (FILTER_WIDTH as i32) * FILTER_STEPS - 1;
            let mut alpha = 0.0;
            for dy in -filter_d..=filter_d {
                let wy = BICUBIC[dy.unsigned_abs() as usize][0];
                if wy != 0.0 {
                    let mut alphay = 0.0;
                    for dx in -filter_d..=filter_d {
                        let wx = BICUBIC[dx.unsigned_abs() as usize][0];
                        // NOTE: `dx/16` is integer division in the C (always 0 here); kept as is.
                        if wx != 0.0 && arg.inside(x + (dx / 16) as f64, y + (dy / 16) as f64) != 0
                        {
                            alphay += wx;
                        }
                    }
                    alpha += wy * alphay;
                }
            }
            alpha / (FILTER_WEIGHT * FILTER_WEIGHT)
        }
    }
}

// C: genpng.c:square_check
fn square_check(x: f64, y: f64, x1: f64, y1: f64, x2: f64, y2: f64) -> i32 {
    (((x < x1) ^ (x < x2)) as i32) & (((y < y1) ^ (y < y2)) as i32)
}

fn inside_square_filled(a: &Arg, x: f64, y: f64) -> i32 {
    square_check(x, y, a.x1, a.y1, a.x2, a.y2)
}

// C: genpng.c:square_check_line
fn square_check_line(a: &Arg, x: f64, y: f64, w: f64) -> i32 {
    let cx = (a.x1 + a.x2) / 2.0;
    let mut wx = (a.x1 - a.x2).abs() / 2.0;
    let cy = (a.y1 + a.y2) / 2.0;
    let mut wy = (a.y1 - a.y2).abs() / 2.0;

    if square_check(x, y, cx - wx - w, cy - wy - w, cx + wx + w, cy + wy + w) != 0 {
        wx -= w;
        wy -= w;
        if wx > 0.0 && wy > 0.0 && square_check(x, y, cx - wx, cy - wy, cx + wx, cy + wy) != 0 {
            return INSIDE;
        }
        return 0;
    }
    OUTSIDE
}

fn check_square_filled(a: &Arg, x: f64, y: f64) -> i32 {
    square_check_line(a, x, y, FILTER_WIDTH)
}

fn inside_square(a: &Arg, x: f64, y: f64) -> i32 {
    (square_check_line(a, x, y, a.width / 2.0) == 0) as i32
}

fn check_square(a: &Arg, x: f64, y: f64) -> i32 {
    let mut w = a.width / 2.0;
    if square_check_line(a, x, y, w + FILTER_WIDTH) == 0 {
        w -= FILTER_WIDTH;
        if w > 0.0 && square_check_line(a, x, y, w) == 0 {
            return INSIDE;
        }
        0
    } else {
        OUTSIDE
    }
}

// C: genpng.c:circle_check
fn circle_check(x: f64, y: f64, x1: f64, y1: f64, x2: f64, y2: f64) -> i32 {
    if square_check(x, y, x1, y1, x2, y2) != 0 {
        let cx = (x1 + x2) / 2.0;
        let cy = (y1 + y2) / 2.0;
        let dx = x1 - x2;
        let dy = y1 - y2;
        let x = (x - cx) / dx;
        let y = (y - cy) / dy;
        return (x * x + y * y < 0.25) as i32;
    }
    0
}

fn inside_circle_filled(a: &Arg, x: f64, y: f64) -> i32 {
    circle_check(x, y, a.x1, a.y1, a.x2, a.y2)
}

// C: genpng.c:circle_check_line
fn circle_check_line(a: &Arg, x: f64, y: f64, w: f64) -> i32 {
    let cx = (a.x1 + a.x2) / 2.0;
    let mut wx = (a.x1 - a.x2).abs() / 2.0;
    let cy = (a.y1 + a.y2) / 2.0;
    let mut wy = (a.y1 - a.y2).abs() / 2.0;

    if circle_check(x, y, cx - wx - w, cy - wy - w, cx + wx + w, cy + wy + w) != 0 {
        wx -= w;
        wy -= w;
        if wx > 0.0 && wy > 0.0 && circle_check(x, y, cx - wx, cy - wy, cx + wx, cy + wy) != 0 {
            return INSIDE;
        }
        return 0;
    }
    OUTSIDE
}

fn check_circle_filled(a: &Arg, x: f64, y: f64) -> i32 {
    circle_check_line(a, x, y, FILTER_WIDTH)
}

fn inside_circle(a: &Arg, x: f64, y: f64) -> i32 {
    (circle_check_line(a, x, y, a.width / 2.0) == 0) as i32
}

fn check_circle(a: &Arg, x: f64, y: f64) -> i32 {
    let mut w = a.width / 2.0;
    if circle_check_line(a, x, y, w + FILTER_WIDTH) == 0 {
        w -= FILTER_WIDTH;
        if w > 0.0 && circle_check_line(a, x, y, w) == 0 {
            return INSIDE;
        }
        0
    } else {
        OUTSIDE
    }
}

// C: genpng.c:line_check
#[allow(clippy::too_many_arguments)]
fn line_check(x: f64, y: f64, x1: f64, y1: f64, x2: f64, y2: f64, w: f64, expand: f64) -> i32 {
    let lx = x2 - x1;
    let ly = y2 - y1;
    let len2 = lx * lx + ly * ly;
    let x = x - x1;
    let y = y - y1;
    let cross = x * ly - y * lx;
    if cross * cross >= (w + expand) * (w + expand) * len2 {
        return 0;
    }
    let dot = lx * x + ly * y;
    (dot > -expand && dot < len2 + expand) as i32
}

fn inside_line(a: &Arg, x: f64, y: f64) -> i32 {
    line_check(x, y, a.x1, a.y1, a.x2, a.y2, a.width / 2.0, 0.0)
}

fn check_line(a: &Arg, x: f64, y: f64) -> i32 {
    if line_check(x, y, a.x1, a.y1, a.x2, a.y2, a.width / 2.0, FILTER_WIDTH) != 0 {
        if a.width > 2.0 * FILTER_WIDTH
            && line_check(x, y, a.x1, a.y1, a.x2, a.y2, a.width / 2.0, -FILTER_WIDTH) != 0
        {
            return INSIDE;
        }
        return 0;
    }
    OUTSIDE
}

// C: genpng.c:shape_of (the NULL entries of `shape_defs` are the filled lines)
fn shape_of(arg: &[u8], width: f64) -> Shape {
    let shape = match arg {
        b"square" => Shape::Square,
        b"circle" => Shape::Circle,
        b"line" => Shape::Line,
        _ => fail(&[b"genpng: ", arg, b": not a valid shape name\n"]),
    };
    if shape == Shape::Line && width == 0.0 {
        fail(&[b"genpng: filled ", arg, b" not supported\n"]);
    }
    shape
}

// C: genpng.c:parse_arg
fn parse_arg(argv: &[Vec<u8>]) -> Arg {
    let color = color_of(&argv[0]);
    let width = width_of(&argv[1]);
    let shape = shape_of(&argv[2], width);
    Arg {
        color,
        shape,
        width,
        x1: coordinate_of(&argv[3]),
        y1: coordinate_of(&argv[4]),
        x2: coordinate_of(&argv[5]),
        y2: coordinate_of(&argv[6]),
    }
}

// C: genpng.c:read_wh
fn read_wh(name: &str, s: &[u8]) -> u32 {
    let (ul, n) = strtoul(s, 10);
    // `ep != NULL && *ep == 0 && ul > 0 && ul <= 0x7fffffff` (no conversion: ep == str, ul == 0)
    if n == s.len() && ul > 0 && ul <= 0x7fff_ffff {
        return ul as u32;
    }
    fail(&[b"genpng: ", name.as_bytes(), b": invalid number ", s, b"\n"])
}

/// Round to nearest, ties away from zero, then `(png_uint_16)` the way the C compiler does it on the platforms the
/// oracle runs on (double -> int conversion, low 16 bits kept).
fn to_u16(v: f64) -> u16 {
    (v.round() as i32) as u16
}

// C: genpng.c:pixel
fn pixel(p: &mut [u16], args: &[Arg], x: f64, y: f64) {
    let (mut r, mut g, mut b, mut a) = (0f64, 0f64, 0f64, 0f64);
    let mut nargs = args.len() as isize;
    loop {
        nargs -= 1;
        if !(nargs >= 0 && a != 1.0) {
            break;
        }
        let ar = &args[nargs as usize];
        let alpha = alpha_calc(ar, x, y) * (1.0 - a);
        r += alpha * ar.color.red;
        g += alpha * ar.color.green;
        b += alpha * ar.color.blue;
        a += alpha;
    }

    if a > 0.0 {
        if a > 1.0 {
            if r > 1.0 {
                r = 1.0;
            }
            if g > 1.0 {
                g = 1.0;
            }
            if b > 1.0 {
                b = 1.0;
            }
            a = 1.0;
        }
        p[0] = to_u16(r * 65535.0);
        p[1] = to_u16(g * 65535.0);
        p[2] = to_u16(b * 65535.0);
        p[3] = to_u16(a * 65535.0);
    } else {
        p[0] = 0;
        p[1] = 0;
        p[2] = 0;
        p[3] = 0;
    }
}

const USAGE: &str = "genpng: usage: genpng [--8bit] width height {shape}\n Generate a transparent PNG in RGBA (truecolor+alpha) format\n containing the given shape or shapes.  Shapes are defined:\n\n  shape ::= color width shape x1 y1 x2 y2\n  color ::= black|white|red|green|yellow|blue\n  color ::= brown|purple|pink|orange|gray|cyan\n  width ::= filled|<number>\n  shape ::= circle|square|line\n  x1,x2 ::= <number>\n  y1,y2 ::= <number>\n\n Numbers are floating point numbers describing points relative to\n the top left of the output PNG as pixel coordinates.  The 'width'\n parameter is either the width of the line (in output pixels) used\n to draw the shape or 'filled' to indicate that the shape should\n be filled with the color.\n\n Colors are interpreted loosely to give access to the eight full\n intensity RGB values:\n\n  black, red, green, blue, yellow, cyan, purple, white,\n\n Cyan is full intensity blue+green; RGB(0,1,1), plus the following\n lower intensity values:\n\n  brown:  red+orange:  RGB(0.5, 0.125, 0) (dark red+orange)\n  pink:   red+white:   RGB(1.0, 0.5,   0.5)\n  orange: red+yellow:  RGB(1.0, 0.5,   0)\n  gray:   black+white: RGB(0.5, 0.5,   0.5)\n\n The RGB values are selected to make detection of aliasing errors\n easy. The names are selected to make the description of errors\n easy.\n\n The PNG is written to stdout, if --8bit is given a 32bpp RGBA sRGB\n file is produced, otherwise a 64bpp RGBA linear encoded file is\n written.\n";

/// `stdout` as an `io::Write` for the simplified writer, through the emulated C stdio buffer.
struct Stdout;
impl Write for Stdout {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        stdout_write(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        stdout_flush();
        Ok(())
    }
}

fn main() {
    let mut argv = args_bytes();
    let mut convert_to_8bit = false;

    // There is one option: --8bit
    if argv.len() > 1 && argv[1] == b"--8bit" {
        argv.remove(1);
        convert_to_8bit = true;
    }
    let argc = argv.len();

    if argc >= 3 {
        let mut image = Image::new();
        image.opaque = None;
        image.width = read_wh("width", &argv[1]);
        image.height = read_wh("height", &argv[2]);
        image.format = PNG_FORMAT_LINEAR_RGB_ALPHA as u32;
        image.flags = 0;
        image.colormap_entries = 0;

        const MAX_SHAPES: usize = 256;
        let mut arg_list: Vec<Arg> = Vec::new();
        while 3 + 7 * (arg_list.len() + 1) <= argc && arg_list.len() < MAX_SHAPES {
            let k = arg_list.len();
            arg_list.push(parse_arg(&argv[3 + 7 * k..3 + 7 * k + 7]));
        }
        let nshapes = arg_list.len();

        if 3 + 7 * nshapes != argc {
            fail(&[
                b"genpng: ",
                &argv[3 + 7 * nshapes],
                b": too many arguments\n",
            ]);
        }

        // Guard against overflow: `image.height > ((size_t)(-1))/(8*image.width)` with `8*image.width` evaluated in
        // 32-bit unsigned arithmetic.  When that wraps to 0 the C divides by zero (undefined; the aarch64 `udiv`
        // yields 0, so the guard fires); `unwrap_or(0)` is that behaviour without a panic.
        let w8 = 8u32.wrapping_mul(image.width);
        if image.height as u64 > u64::MAX.checked_div(w8 as u64).unwrap_or(0) {
            stderr_write(b"genpng: image buffer would be too big");
            exit(1);
        }

        // Create the buffer.
        let size = image_size(&image) as usize;
        let mut buffer: Vec<u16> = Vec::new();
        if size > 0 && buffer.try_reserve_exact(size / 2).is_ok() {
            buffer.extend(std::iter::repeat_n(0u16, size / 2));
            for y in 0..image.height {
                for x in 0..image.width {
                    let idx =
                        4u32.wrapping_mul(x.wrapping_add(y.wrapping_mul(image.width))) as usize;
                    if let Some(p) = buffer.get_mut(idx..idx + 4) {
                        pixel(p, &arg_list, x as f64, y as f64);
                    }
                }
            }

            // Write the result (to stdout)
            let bytes: Vec<u8> = buffer.iter().flat_map(|v| v.to_ne_bytes()).collect();
            drop(buffer);
            let mut out = Stdout;
            if image.write_to_stdio(&mut out, convert_to_8bit, &bytes, 0, None) {
                exit(0);
            } else {
                stderr_write(
                    format!("genpng: write stdout: {}\n", lossy(image.message_bytes())).as_bytes(),
                );
            }
        } else {
            stderr_write(format!("genpng: out of memory: {} bytes\n", size).as_bytes());
        }
    } else {
        stderr_write(USAGE.as_bytes());
    }
    exit(1);
}
