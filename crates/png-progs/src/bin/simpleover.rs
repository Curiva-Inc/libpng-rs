//! Rust port of `contrib/examples/simpleover.c`: composite sprites (Porter-Duff 'over') onto a background PNG with
//! the simplified API.
//!
//! DEVIATIONS (all in situations where the C program has undefined behaviour or depends on the host):
//! * the per-sprite `tmpfile()` holding the sprite as an 8-bit RGBA PNG is an in-memory buffer;
//! * `sprite_op` reads and writes that fall outside the sprite buffer (an input PNG larger than its sprite: the C
//!   overruns the heap buffer) are skipped instead;
//! * a sprite buffer that cannot be allocated reports "sprite too large" (the C crashes in `memset(NULL, ...)`).
// C: contrib/examples/simpleover.c

use png_progs::common;
use png_progs::exutil::{argv_bytes, atol, err_parts, out_parts, path_of, try_alloc};
use rs_libpng::simplified::{image_size, Image};
use rs_libpng::{Color, PNG_FORMAT_LINEAR_RGB_ALPHA, PNG_FORMAT_RGB, PNG_IMAGE_FLAG_FAST};
use std::io::Write;

const CSPRITES: usize = 10;

struct Sprite {
    /// The sprite as a PNG (the C keeps it in a `tmpfile()`); `None` while the sprite is still being composed.
    file: Option<Vec<u8>>,
    /// 16-bit linear RGBA, native endian, `width * height * 4` samples.
    buffer: Vec<u8>,
    width: u32,
    height: u32,
    name: Vec<u8>,
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// A tiny `sscanf` scanner over a byte string (only the conversions simpleover uses).
struct Scan<'a> {
    s: &'a [u8],
    p: usize,
}

impl<'a> Scan<'a> {
    fn lit(&mut self, lit: &[u8]) -> bool {
        if self.s[self.p..].starts_with(lit) {
            self.p += lit.len();
            true
        } else {
            false
        }
    }

    fn skip_ws(&mut self) {
        while self.p < self.s.len() && is_space(self.s[self.p]) {
            self.p += 1;
        }
    }

    /// Optional sign and at least one decimal digit; returns (negative, saturated magnitude).
    fn digits(&mut self) -> Option<(bool, u128)> {
        self.skip_ws();
        let mut q = self.p;
        let mut neg = false;
        if q < self.s.len() && (self.s[q] == b'+' || self.s[q] == b'-') {
            neg = self.s[q] == b'-';
            q += 1;
        }
        let d0 = q;
        let mut v: u128 = 0;
        while q < self.s.len() && self.s[q].is_ascii_digit() {
            v = (v * 10 + (self.s[q] - b'0') as u128).min(1 << 80);
            q += 1;
        }
        if q == d0 {
            return None;
        }
        self.p = q;
        Some((neg, v))
    }

    /// `%d` (glibc: `strtol` result truncated to `int`).
    fn int(&mut self) -> Option<i32> {
        let (neg, v) = self.digits()?;
        let l: i64 = if neg {
            if v > (1u128 << 63) {
                i64::MIN
            } else {
                (v as i128).wrapping_neg() as i64
            }
        } else if v > i64::MAX as u128 {
            i64::MAX
        } else {
            v as i64
        };
        Some(l as i32)
    }

    /// `%u` (glibc: `strtoul` result truncated to `unsigned int`).
    fn uint(&mut self) -> Option<u32> {
        let (neg, v) = self.digits()?;
        let l: u64 = if v > u64::MAX as u128 {
            u64::MAX
        } else if neg {
            (v as u64).wrapping_neg()
        } else {
            v as u64
        };
        Some(l as u32)
    }

    /// `%15s`
    fn word(&mut self, max: usize) -> Option<Vec<u8>> {
        self.skip_ws();
        let st = self.p;
        while self.p < self.s.len() && !is_space(self.s[self.p]) && self.p - st < max {
            self.p += 1;
        }
        if self.p == st {
            None
        } else {
            Some(self.s[st..self.p].to_vec())
        }
    }
}

/// `sscanf(s, "<prefix>%d,%d%c", &x, &y, &tombstone) == 2`
fn scan_xy(s: &[u8], prefix: &[u8]) -> Option<(i32, i32)> {
    let mut sc = Scan { s, p: 0 };
    if !sc.lit(prefix) {
        return None;
    }
    let x = sc.int()?;
    if !sc.lit(b",") {
        return None;
    }
    let y = sc.int()?;
    // `%c`: a character after the second number makes it 3 conversions
    if sc.p < sc.s.len() {
        return None;
    }
    Some((x, y))
}

fn rd16(b: &[u8], i: usize) -> Option<u16> {
    let p = i.checked_mul(2)?;
    Some(u16::from_ne_bytes([*b.get(p)?, *b.get(p + 1)?]))
}

fn wr16(b: &mut [u8], i: usize, v: u16) {
    if let Some(p) = i.checked_mul(2) {
        if let Some(d) = b.get_mut(p..p + 2) {
            d.copy_from_slice(&v.to_ne_bytes());
        }
    }
}

/// The Porter-Duff 'Over' operator.
// C: simpleover.c:sprite_op
fn sprite_op(sprite: &mut Sprite, x_offset: i32, y_offset: i32, image: &Image, buffer: &[u8]) {
    if (y_offset < 0 || (y_offset as u32) < sprite.height)
        && (x_offset < 0 || (x_offset as u32) < sprite.width)
    {
        let mut y: u32 = 0;
        if y_offset < 0 {
            y = (y_offset as u32).wrapping_neg(); // Skip to first visible row
        }
        loop {
            let mut x: u32 = 0;
            if x_offset < 0 {
                x = (x_offset as u32).wrapping_neg();
            }
            loop {
                // In and out are RGBA values, so:
                let in_idx = (y.wrapping_mul(image.width).wrapping_add(x)).wrapping_mul(4) as usize;
                let in_pixel: Option<[u16; 4]> = (|| {
                    Some([
                        rd16(buffer, in_idx)?,
                        rd16(buffer, in_idx + 1)?,
                        rd16(buffer, in_idx + 2)?,
                        rd16(buffer, in_idx + 3)?,
                    ])
                })();
                if let Some(inp) = in_pixel {
                    let mut in_alpha = inp[3] as u32;
                    // When the input alpha is 0 the output is not changed.
                    if in_alpha > 0 {
                        let out_idx = (y
                            .wrapping_add(y_offset as u32)
                            .wrapping_mul(sprite.width)
                            .wrapping_add(x.wrapping_add(x_offset as u32)))
                        .wrapping_mul(4) as usize;
                        // This is the weight to apply to the output:
                        in_alpha = 65535 - in_alpha;
                        if in_alpha > 0 {
                            for (c, &v) in inp.iter().enumerate() {
                                if let Some(o) = rd16(&sprite.buffer, out_idx + c) {
                                    let mut tmp = (o as u32).wrapping_mul(in_alpha);
                                    tmp = tmp.wrapping_add(tmp >> 16).wrapping_add(32769) >> 16;
                                    wr16(
                                        &mut sprite.buffer,
                                        out_idx + c,
                                        tmp.wrapping_add(v as u32) as u16,
                                    );
                                }
                            }
                        } else {
                            for (c, &v) in inp.iter().enumerate() {
                                if rd16(&sprite.buffer, out_idx + c).is_some() {
                                    wr16(&mut sprite.buffer, out_idx + c, v);
                                }
                            }
                        }
                    }
                }
                x = x.wrapping_add(1);
                if x >= image.width {
                    break;
                }
            }
            y = y.wrapping_add(1);
            if y >= image.height {
                break;
            }
        }
    }
}

/// Cursor over the remaining arguments (`int *argc, const char ***argv`).
struct Args<'a> {
    v: &'a [Vec<u8>],
    pos: usize,
}

impl<'a> Args<'a> {
    fn left(&self) -> usize {
        self.v.len() - self.pos
    }
    fn cur(&self) -> &'a [u8] {
        &self.v[self.pos]
    }
    fn next(&mut self) {
        self.pos += 1;
    }
}

// C: simpleover.c:create_sprite
fn create_sprite(sprite: &mut Sprite, args: &mut Args) -> bool {
    // Read the arguments and create this sprite.
    while args.left() > 0 {
        let a = args.cur();
        // `x` and `y` are re-declared (as 0) on every iteration of the C loop: the values parsed from `--at=x,y`
        // are discarded when the loop body ends, so the option has no effect in the C program (and none here).
        let (x, y) = (0i32, 0i32);

        if a.starts_with(b"--") {
            // The only supported option is --at.
            if scan_xy(a, b"--at=").is_none() {
                break; // success; caller will parse this option
            }
            args.next();
        } else {
            // The argument has to be a file name
            let mut image = Image::new();

            if image.begin_read_from_file(&path_of(a)) {
                image.format = PNG_FORMAT_LINEAR_RGB_ALPHA as u32;

                match try_alloc(image_size(&image) as usize) {
                    Some(mut buffer) => {
                        if image.finish_read(&mut buffer, 0, None) {
                            sprite_op(sprite, x, y, &image, &buffer);
                            args.next();
                            // And continue to the next argument
                            continue;
                        } else {
                            err_parts(&[
                                b"simpleover: read ",
                                a,
                                b": ",
                                image.message_bytes(),
                                b"\n",
                            ]);
                        }
                    }
                    None => {
                        simpleover_err(&format!(
                            "simpleover: out of memory: {} bytes\n",
                            image_size(&image)
                        ));
                        image.free();
                    }
                }
            } else {
                // Failed to read the first argument:
                err_parts(&[b"simpleover: ", a, b": ", image.message_bytes(), b"\n"]);
            }
            return false; // failure
        }
    }

    // All the sprite operations have completed successfully. Save the RGBA buffer as a PNG using the simplified write
    // API.
    let mut save = Image::new();
    save.width = sprite.width;
    save.height = sprite.height;
    save.format = PNG_FORMAT_LINEAR_RGB_ALPHA as u32;
    save.flags = PNG_IMAGE_FLAG_FAST as u32;
    save.colormap_entries = 0;

    let mut file: Vec<u8> = Vec::new();
    if save.write_to_stdio(&mut file, true, &sprite.buffer, 0, None) {
        // Success; the buffer is no longer needed:
        sprite.file = Some(file);
        sprite.buffer = Vec::new();
        true
    } else {
        err_parts(&[
            b"simpleover: write sprite ",
            &sprite.name,
            b": ",
            save.message_bytes(),
            b"\n",
        ]);
        false
    }
}

fn simpleover_err(s: &str) {
    err_parts(&[s.as_bytes()]);
}

// C: simpleover.c:add_sprite
fn add_sprite(output: &Image, out_buf: &mut [u8], sprite: &Sprite, args: &mut Args) -> bool {
    // Given a --add argument naming this sprite, perform the operations listed in the following arguments.
    while args.left() > 0 {
        let a = args.cur();

        if a.starts_with(b"--") {
            return true; // success
        }

        if let Some((x, y)) = scan_xy(a, b"") {
            // Now add the new image into the sprite data, but only if it will fit.
            if x < 0
                || y < 0
                || (x as u32) >= output.width
                || (y as u32) >= output.height
                || sprite.width > output.width.wrapping_sub(x as u32)
                || sprite.height > output.height.wrapping_sub(y as u32)
            {
                err_parts(&[
                    b"simpleover: sprite ",
                    &sprite.name,
                    format!(" @ ({},{}) outside image\n", x, y).as_bytes(),
                ]);
                return false; // error
            } else {
                // Since we know the sprite fits we can just read it into the output using the simplified API.
                let mut inp = Image::new();
                let data = sprite.file.clone().unwrap_or_default();
                if inp.begin_read_from_reader(std::io::Cursor::new(data)) {
                    inp.format = PNG_FORMAT_RGB as u32; // force compose
                    let off = ((y as u32).wrapping_mul(output.width).wrapping_add(x as u32))
                        .wrapping_mul(3) as usize;
                    let stride = output.width.wrapping_mul(3) as i32;
                    let tail = out_buf.get_mut(off..).unwrap_or(&mut []);
                    if inp.finish_read(tail, stride, None) {
                        args.next();
                        continue;
                    }
                }
                // The read failed:
                err_parts(&[
                    b"simpleover: add sprite ",
                    &sprite.name,
                    b": ",
                    inp.message_bytes(),
                    b"\n",
                ]);
                return false; // error
            }
        } else {
            err_parts(&[
                b"simpleover: --add='",
                &sprite.name,
                b"': invalid position ",
                a,
                b"\n",
            ]);
            return false; // error
        }
    }
    true // ok
}

/// Result of the `sscanf("--sprite=%u,%u,%15s%c")`: conversions done, plus the values stored so far.
struct SpriteSpec {
    n: i32,
    width: u32,
    height: u32,
    name: Vec<u8>,
}

fn scan_sprite(s: &[u8]) -> SpriteSpec {
    let mut r = SpriteSpec {
        n: 0,
        width: 0,
        height: 0,
        name: Vec::new(),
    };
    let mut sc = Scan { s, p: 0 };
    if !sc.lit(b"--sprite=") {
        return r;
    }
    match sc.uint() {
        Some(w) => {
            r.width = w;
            r.n = 1;
        }
        None => return r,
    }
    if !sc.lit(b",") {
        return r;
    }
    match sc.uint() {
        Some(h) => {
            r.height = h;
            r.n = 2;
        }
        None => return r,
    }
    if !sc.lit(b",") {
        return r;
    }
    // The C format is `"--sprite=%u,%u,%" str(sprite_name_chars) "s%c"` where `str(a)` is `#a`: the macro argument is
    // NOT expanded, so the format actually is `%s` followed by the literal text "prite_name_charss%c". The word read
    // by `%s` is unbounded (no 15 character limit; names longer than 15 overflow `name` in C) and the literal can
    // never match (the character after a word is white space or the end), so a name gives exactly 3 conversions.
    match sc.word(usize::MAX) {
        Some(nm) => {
            r.name = nm;
            r.n = 3;
        }
        None => return r,
    }
    r
}

// C: simpleover.c:simpleover_process
fn simpleover_process(output: &Image, out_buf: &mut [u8], argv: &[Vec<u8>]) -> bool {
    let mut result = true;
    let mut sprites: Vec<Sprite> = Vec::new();
    let mut args = Args { v: argv, pos: 0 };

    {
        while args.left() > 0 {
            result = false; // fail
            let a = args.cur();

            if a.starts_with(b"--sprite=") {
                if sprites.len() < CSPRITES {
                    let spec = scan_sprite(a);

                    if (spec.n == 2 || spec.n == 3) && spec.width > 0 && spec.height > 0 {
                        let mut name = spec.name.clone();
                        // Default a name if not given.
                        if name.is_empty() {
                            name = format!("sprite-{}", sprites.len() + 1).into_bytes();
                        }

                        // Allocate a buffer for the sprite and calculate the buffer size:
                        let mut buf_size: u64 = 8;
                        buf_size = buf_size.wrapping_mul(spec.width as u64);
                        buf_size = buf_size.wrapping_mul(spec.height as u64);

                        // This can overflow a (size_t); check for this:
                        let tmp = buf_size / spec.width as u64 / spec.height as u64;
                        if tmp == 8 {
                            if let Some(buffer) = try_alloc(buf_size as usize) {
                                args.next();
                                sprites.push(Sprite {
                                    file: None,
                                    buffer,
                                    width: spec.width,
                                    height: spec.height,
                                    name,
                                });
                                let last = sprites.len() - 1;
                                if create_sprite(&mut sprites[last], &mut args) {
                                    result = true; // still ok
                                    continue;
                                }
                                break; // error
                            }
                        }

                        // Overflow, or OOM
                        err_parts(&[b"simpleover: ", a, b": sprite too large\n"]);
                        break;
                    } else {
                        err_parts(&[
                            b"simpleover: ",
                            a,
                            format!(": invalid sprite ({},{})\n", spec.width, spec.height)
                                .as_bytes(),
                        ]);
                        break;
                    }
                } else {
                    err_parts(&[b"simpleover: ", a, b": too many sprites\n"]);
                    break;
                }
            } else if a.starts_with(b"--add=") {
                let name = &a[6..];
                args.next();
                let mut found = false;
                for sp in sprites.iter().rev() {
                    if sp.name.as_slice() == name {
                        if !add_sprite(output, out_buf, sp, &mut args) {
                            return false; // goto out
                        }
                        found = true;
                        break;
                    }
                }
                if !found {
                    // sprite not found
                    err_parts(&[b"simpleover: --add='", name, b"': sprite not found\n"]);
                    break;
                }
            } else {
                err_parts(&[b"simpleover: ", a, b": unrecognized operation\n"]);
                break;
            }

            result = true; // ok
        }
    }
    result
}

/// A `Write` that goes through the C-style `stdout` buffer of `common`.
struct CStdout;

impl Write for CStdout {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        common::out_bytes(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        common::flush_stdout();
        Ok(())
    }
}

fn usage() {
    // The C string literal is one concatenation; spaces at the start of a line are significant.
    let text = concat!(
        "simpleover: usage: simpleover background.png [output.png]\n",
        "  Output 'background.png' as a 24-bit RGB PNG file in 'output.png'\n",
        "   or, if not given, stdout.  'background.png' will be composited\n",
        "   on fully saturated green.\n",
        "\n",
        "  Optionally, before output, process additional PNG files:\n",
        "\n",
        "   --sprite=width,height,name {[--at=x,y] {sprite.png}}\n",
        "    Produce a transparent sprite of size (width,height) and with\n",
        "     name 'name'.\n",
        "    For each sprite.png composite it is using a Porter-Duff 'Over'\n",
        "     operation at offset (x,y) in the sprite, defaulting to (0,0).\n",
        "     Input PNGs will be truncated to the area of the sprite.\n",
        "\n",
        "   --add='name' {x,y}\n",
        "    Optionally, before output, composite a sprite, 'name', which\n",
        "     must have been previously produced using --sprite at each\n",
        "     offset (x,y) in the output image.  Each sprite must fit\n",
        "     completely within the output image.\n",
        "\n",
        "  PNG files are processed in the order they occur on the command\n",
        "  line and thus the first PNG processed appears as the bottommost\n",
        "  in the output image.\n",
    );
    err_parts(&[text.as_bytes()]);
}

fn run(argv: &[Vec<u8>]) -> i32 {
    let mut result = 1; // default to fail

    if argv.len() >= 2 {
        let mut argi = 2;
        let mut output: Option<&[u8]> = None;

        if argv.len() > 2 && argv[2].first() != Some(&b'-') {
            // not an operation
            output = Some(&argv[2]);
            argi = 3;
        }

        let mut image = Image::new();

        if image.begin_read_from_file(&path_of(&argv[1])) {
            image.format = PNG_FORMAT_RGB as u32; // 24-bit RGB

            match try_alloc(image_size(&image) as usize) {
                Some(mut buffer) => {
                    let background = Color {
                        red: 0,
                        green: 0xff,
                        blue: 0,
                    }; // fully saturated green
                    if image.finish_read_with_background(Some(background), &mut buffer, 0, None) {
                        // Perform the remaining operations:
                        let rest = if argi <= argv.len() {
                            &argv[argi..]
                        } else {
                            &argv[argv.len()..]
                        };
                        if simpleover_process(&image, &mut buffer, rest) {
                            // Write the output:
                            let ok = match output {
                                Some(o) => {
                                    image.write_to_file(&path_of(o), false, &buffer, 0, None)
                                }
                                None => image.write_to_stdio(&mut CStdout, false, &buffer, 0, None),
                            };
                            if ok {
                                result = 0;
                            } else {
                                err_parts(&[
                                    b"simpleover: write ",
                                    output.unwrap_or(b"stdout"),
                                    b": ",
                                    image.message_bytes(),
                                    b"\n",
                                ]);
                            }
                        }
                        // else simpleover_process writes an error message
                    } else {
                        err_parts(&[
                            b"simpleover: read ",
                            &argv[1],
                            b": ",
                            image.message_bytes(),
                            b"\n",
                        ]);
                    }
                }
                None => {
                    simpleover_err(&format!(
                        "simpleover: out of memory: {} bytes\n",
                        image_size(&image)
                    ));
                    image.free();
                }
            }
        } else {
            // Failed to read the first argument:
            err_parts(&[
                b"simpleover: ",
                &argv[1],
                b": ",
                image.message_bytes(),
                b"\n",
            ]);
        }
    } else {
        usage();
    }

    result
}

fn main() {
    let argv = argv_bytes();
    let r = run(&argv);
    common::exit(r);
}

// keep the helper imports used even when a feature of the program is compiled out
#[allow(dead_code)]
fn _unused() {
    let _ = atol;
    let _ = out_parts;
}
