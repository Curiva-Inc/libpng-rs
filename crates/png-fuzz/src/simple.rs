//! Rust executor of the simplified-API sessions of `png-oracle` (`drv_simple.inc`): runs a [`SimpleReadCase`] /
//! [`SimpleWriteCase`] against `rs-libpng` and produces a transcript identical to the C driver's for the original.
//! (png-difftest has no executor for these, so the fuzzer carries its own; keep it in sync with `drv_simple.inc`.)

use png_oracle::{SimpleReadCase, SimpleWriteCase, WriteResult};
use rs_libpng::simplified::{
    image_buffer_size, image_colormap_size, image_pixel_component_size, image_row_stride,
    image_sample_size, Image,
};
use rs_libpng::*;
use std::fmt::Write as _;

pub fn fnv(b: &[u8]) -> u64 {
    let mut h: u64 = 1469598103934665603;
    for &x in b {
        h ^= u64::from(x);
        h = h.wrapping_mul(1099511628211);
    }
    h
}

fn esc(out: &mut String, s: &[u8]) {
    for &c in s {
        if (0x20..=0x7e).contains(&c) && c != b'\\' && c != b'"' {
            out.push(c as char);
        } else {
            let _ = write!(out, "\\x{:02x}", c);
        }
    }
}

fn row_line(t: &mut String, verbose: bool, tag: &str, idx: u64, row: &[u8]) {
    let _ = write!(t, "R {} {} {:016x}", tag, idx, fnv(row));
    if verbose {
        t.push(' ');
        for &c in row {
            let _ = write!(t, "{:02x}", c);
        }
    }
    t.push('\n');
}

fn stride_for(mode: i32, im: &Image) -> i32 {
    let tight = image_row_stride(im) as i32;
    match mode {
        1 => tight,
        2 => tight.wrapping_neg(),
        3 => tight.wrapping_add(7),
        _ => 0,
    }
}

fn image_line(t: &mut String, tag: &str, im: &Image) {
    let _ = write!(
        t,
        "{} v={} w={} h={} fmt={:x} flags={:x} cmap={} woe={} msg=",
        tag,
        im.version,
        im.width,
        im.height,
        im.format,
        im.flags,
        im.colormap_entries,
        im.warning_or_error
    );
    esc(t, im.message_bytes());
    t.push('\n');
}

fn abs_or_default(stride: i32, im: &Image) -> u32 {
    if stride < 0 {
        stride.wrapping_neg() as u32
    } else if stride == 0 {
        image_row_stride(im)
    } else {
        stride as u32
    }
}

pub fn simple_read(c: &SimpleReadCase) -> String {
    let mut t = String::new();
    let rounds = if c.two_pass != 0 { 2 } else { 1 };
    let verbose = c.verbose != 0;
    let mut image = Image::default();
    for round in 0..rounds {
        let pre = if round == 1 { "SR2" } else { "SR" };
        image.version = if c.version_bad != 0 {
            0
        } else {
            PNG_IMAGE_VERSION as u32
        };
        let mut ret = if c.source == 1 {
            image.begin_read_from_reader(std::io::Cursor::new(c.data.clone()))
        } else {
            image.begin_read_from_memory(&c.data)
        };
        let _ = writeln!(t, "{} begin ret={}", pre, ret as i32);
        image_line(&mut t, "SR info", &image);
        if ret {
            let fmt = if c.format == 0xFFFF_FFFF {
                image.format
            } else {
                c.format
            };
            let bg = if c.bg_mode != 0 {
                Some(Color {
                    red: c.bg[0],
                    green: c.bg[1],
                    blue: c.bg[2],
                })
            } else {
                None
            };
            let guard = 64usize;
            image.format = fmt;
            if c.set_flags != 0xFFFF_FFFF {
                image.flags = c.set_flags;
            }
            let stride = stride_for(c.stride_mode, &image);
            let bufsz = image_buffer_size(&image, abs_or_default(stride, &image)) as usize;
            let mut buf = vec![0xaau8; bufsz + guard];
            let mut cm_size = 0usize;
            let mut cmap: Option<Vec<u8>> = None;
            if fmt & FORMAT_FLAG_COLORMAP_U != 0 && c.no_colormap == 0 {
                cm_size = image_colormap_size(&image) as usize;
                cmap = Some(vec![0xaau8; cm_size + guard]);
            }
            ret = image.finish_read_with_background(bg, &mut buf, stride, cmap.as_deref_mut());
            let _ = writeln!(t, "{} finish ret={}", pre, ret as i32);
            image_line(&mut t, "SR info", &image);
            let h = image.height as u64;
            let rowb =
                image_pixel_component_size(fmt) as usize * abs_or_default(stride, &image) as usize;
            let _ = writeln!(
                t,
                "SR buf size={} rowbytes={} hash={:016x} guard={:016x}",
                bufsz,
                rowb,
                fnv(&buf[..bufsz]),
                fnv(&buf[bufsz..])
            );
            if ret && rowb > 0 {
                for i in 0..h {
                    let off = i as usize * rowb;
                    let end = (off + rowb).min(buf.len());
                    row_line(&mut t, verbose, "simg", i, &buf[off.min(end)..end]);
                }
            }
            if let Some(cm) = &cmap {
                let _ = writeln!(
                    t,
                    "SR cmap size={} hash={:016x} guard={:016x}",
                    cm_size,
                    fnv(&cm[..cm_size]),
                    fnv(&cm[cm_size..])
                );
            }
        }
        image.free();
        let _ = writeln!(t, "SR freed opaque={}", image.opaque.is_some() as i32);
        image = Image::default();
    }
    t
}

const FORMAT_FLAG_COLORMAP_U: u32 = PNG_FORMAT_FLAG_COLORMAP as u32;

pub fn simple_write(c: &SimpleWriteCase) -> WriteResult {
    let mut t = String::new();
    let mut out: Vec<u8> = Vec::new();
    let guard = 64usize;
    let mut image = Image {
        version: if c.version_bad != 0 {
            0
        } else {
            PNG_IMAGE_VERSION as u32
        },
        width: c.width,
        height: c.height,
        format: c.format,
        flags: c.flags,
        colormap_entries: c.colormap_entries,
        ..Default::default()
    };
    let stride = stride_for(c.stride_mode, &image);
    let need = image_buffer_size(&image, abs_or_default(stride, &image)) as usize;
    let mut buf = vec![0u8; need + guard];
    let n = c.buffer.len().min(need);
    buf[..n].copy_from_slice(&c.buffer[..n]);
    let cm_need = image_sample_size(image.format) as usize * 256;
    let cmap: Option<Vec<u8>> = c.colormap.as_ref().map(|cm| {
        let mut v = vec![0u8; cm_need + guard];
        let n = cm.len().min(cm_need);
        v[..n].copy_from_slice(&cm[..n]);
        v
    });
    let _ = writeln!(t, "SW stride={} need={}", stride, need);
    let mut ret: i32;
    if c.api == 1 {
        let mut sink: Vec<u8> = Vec::new();
        ret = image.write_to_stdio_c(
            Some(&mut sink),
            c.convert_to_8bit,
            Some(&buf),
            stride,
            cmap.as_deref(),
        );
        let _ = writeln!(t, "SW stdio ret={} len={}", ret, sink.len());
        out = sink;
    } else {
        let mut mbytes: usize = 0;
        ret = image.write_to_memory_c(
            None,
            Some(&mut mbytes),
            c.convert_to_8bit,
            Some(&buf),
            stride,
            cmap.as_deref(),
        );
        let _ = writeln!(t, "SW size ret={} bytes={}", ret, mbytes);
        image_line(&mut t, "SW info", &image);
        if ret != 0 || c.mem_mode == 2 {
            let mut cap = mbytes;
            if c.mem_mode == 1 && cap > 0 {
                cap -= 1;
            }
            if c.mem_mode == 2 {
                ret = image.write_to_memory_c(
                    None,
                    Some(&mut cap),
                    c.convert_to_8bit,
                    Some(&buf),
                    stride,
                    cmap.as_deref(),
                );
                let _ = writeln!(t, "SW count ret={} bytes={}", ret, cap);
            } else {
                let acap = cap;
                let mut mem = vec![0xaau8; acap + guard];
                ret = image.write_to_memory_c(
                    Some(&mut mem[..acap]),
                    Some(&mut cap),
                    c.convert_to_8bit,
                    Some(&buf),
                    stride,
                    cmap.as_deref(),
                );
                let _ = writeln!(t, "SW write ret={} bytes={}", ret, cap);
                if ret != 0 {
                    out.extend_from_slice(&mem[..cap.min(acap)]);
                }
                let _ = writeln!(t, "SW guard={:016x}", fnv(&mem[acap..]));
            }
        }
    }
    image_line(&mut t, "SW info", &image);
    let _ = writeln!(t, "OUT len={} hash={:016x}", out.len(), fnv(&out));
    image.free();
    WriteResult {
        trace: t,
        bytes: out,
    }
}
