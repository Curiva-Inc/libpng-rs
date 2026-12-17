//! Self-contained tests of the public API: write a PNG with the port, read it back with the port, check the result.
//!
//! These need no C oracle, no downloads and no test corpus, so they run in a bare
//! `cargo test -p rs-libpng --test api_roundtrip`. They do not show exactness with the C library (that is the job
//! of the `*_diff` tests and of `png-difftest`); they show that the documented entry points work together and
//! that bad input is reported as an error instead of a panic.

use rs_libpng::get::Ihdr;
use rs_libpng::png::{sig_cmp, PNG_LIBPNG_VER_STRING};
use rs_libpng::simplified::{image_size, Image};
use rs_libpng::*;
use std::cell::RefCell;
use std::rc::Rc;

// ---- helpers ----

const GRAY: i32 = PNG_COLOR_TYPE_GRAY as i32;
const RGB: i32 = PNG_COLOR_TYPE_RGB as i32;
const PALETTE: i32 = PNG_COLOR_TYPE_PALETTE as i32;
const GA: i32 = PNG_COLOR_TYPE_GRAY_ALPHA as i32;
const RGBA: i32 = PNG_COLOR_TYPE_RGB_ALPHA as i32;

/// Every colour type / bit depth pair the PNG format allows.
const FORMATS: &[(i32, i32)] = &[
    (GRAY, 1),
    (GRAY, 2),
    (GRAY, 4),
    (GRAY, 8),
    (GRAY, 16),
    (RGB, 8),
    (RGB, 16),
    (PALETTE, 1),
    (PALETTE, 2),
    (PALETTE, 4),
    (PALETTE, 8),
    (GA, 8),
    (GA, 16),
    (RGBA, 8),
    (RGBA, 16),
];

const SIZES: &[(u32, u32)] = &[(1, 1), (1, 9), (9, 1), (5, 7), (8, 8), (33, 17), (64, 48)];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Spec {
    width: u32,
    height: u32,
    color_type: i32,
    bit_depth: i32,
    interlace: i32,
}

impl Spec {
    fn new(width: u32, height: u32, color_type: i32, bit_depth: i32) -> Spec {
        Spec {
            width,
            height,
            color_type,
            bit_depth,
            interlace: PNG_INTERLACE_NONE,
        }
    }
    fn adam7(mut self) -> Spec {
        self.interlace = PNG_INTERLACE_ADAM7;
        self
    }
    fn channels(&self) -> usize {
        match self.color_type {
            GRAY | PALETTE => 1,
            GA => 2,
            RGB => 3,
            _ => 4,
        }
    }
    fn rowbytes(&self) -> usize {
        (self.width as usize * self.channels() * self.bit_depth as usize).div_ceil(8)
    }
}

/// Deterministic noisy rows in PNG layout (packed below 8 bits, big-endian at 16). Unused bits at the end of a
/// packed row are zero, so rows can be compared byte for byte after a round trip.
fn pixels(spec: &Spec, seed: u32) -> Vec<Vec<u8>> {
    let mut state = seed.wrapping_mul(2654435761).wrapping_add(12345);
    let rowbytes = spec.rowbytes();
    let used_bits = spec.width as usize * spec.channels() * spec.bit_depth as usize;
    let pad_bits = rowbytes * 8 - used_bits;
    (0..spec.height)
        .map(|y| {
            let mut row: Vec<u8> = (0..rowbytes)
                .map(|x| {
                    state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                    // a gradient plus noise, so that filters and deflate both have something to do
                    ((x as u32 * 3 + y * 5) as u8).wrapping_add((state >> 28) as u8)
                })
                .collect();
            if pad_bits != 0 {
                *row.last_mut().unwrap() &= 0xffu8 << pad_bits;
            }
            row
        })
        .collect()
}

/// A palette with `1 << bit_depth` distinct colours.
fn palette(bit_depth: i32) -> Vec<Color> {
    (0..1u32 << bit_depth)
        .map(|i| Color {
            red: i as u8,
            green: (255 - i) as u8,
            blue: (i * 7 + 3) as u8,
        })
        .collect()
}

/// Error and warning handlers that record instead of printing to stderr.
type Log = Rc<RefCell<Vec<String>>>;
fn handlers(log: &Log) -> (Option<ErrorFn>, Option<WarnFn>) {
    let (e, w) = (log.clone(), log.clone());
    (
        Some(Box::new(move |_: &mut Png, msg: &[u8]| {
            e.borrow_mut()
                .push(format!("error: {}", String::from_utf8_lossy(msg)));
            Some(1)
        })),
        Some(Box::new(move |_: &mut Png, msg: &[u8]| {
            w.borrow_mut()
                .push(format!("warning: {}", String::from_utf8_lossy(msg)));
            None
        })),
    )
}

/// A write struct whose output is collected in the returned buffer.
fn writer() -> (Box<Png>, Rc<RefCell<Vec<u8>>>, Log) {
    let log = Log::default();
    let (e, w) = handlers(&log);
    let mut png = Png::create_write_struct(PNG_LIBPNG_VER_STRING, 0, e, w).expect("write struct");
    let out = Rc::new(RefCell::new(Vec::new()));
    let sink = out.clone();
    png.set_write_fn(
        0,
        Some(Box::new(move |_: &mut Png, data: &[u8]| {
            sink.borrow_mut().extend_from_slice(data);
            Ok(())
        })),
        Some(Box::new(|_: &mut Png| Ok(()))),
    );
    (png, out, log)
}

/// Writes `rows` as a PNG. `before_info` runs after `set_IHDR` (and `set_PLTE`) and before `write_info`: the place
/// for metadata chunks and encoder settings. `after_info` runs between `write_info` and the rows: the place for
/// write transforms.
fn encode_with(
    spec: &Spec,
    rows: &[Vec<u8>],
    before_info: impl FnOnce(&mut Png, &mut Info) -> Result<()>,
    after_info: impl FnOnce(&mut Png) -> Result<()>,
) -> Result<Vec<u8>> {
    let (mut png, out, _log) = writer();
    let mut info = Info::new();
    png.set_IHDR(
        &mut info,
        spec.width,
        spec.height,
        spec.bit_depth,
        spec.color_type,
        spec.interlace,
        PNG_COMPRESSION_TYPE_BASE as i32,
        PNG_FILTER_TYPE_BASE as i32,
    )?;
    if spec.color_type == PALETTE {
        let pal = palette(spec.bit_depth);
        png.set_PLTE(&mut info, &pal, pal.len() as i32)?;
    }
    before_info(&mut png, &mut info)?;
    png.write_info(&mut info)?;
    after_info(&mut png)?;
    let refs: Vec<&[u8]> = rows.iter().map(|r| r.as_slice()).collect();
    png.write_image(&refs)?;
    png.write_end(Some(&mut info))?;
    let bytes = out.borrow().clone();
    Ok(bytes)
}

fn encode(spec: &Spec, rows: &[Vec<u8>]) -> Vec<u8> {
    encode_with(spec, rows, |_, _| Ok(()), |_| Ok(())).expect("encode")
}

struct Decoded {
    /// The read struct, for the `get_*` accessors.
    png: Box<Png>,
    /// IHDR as stored in the file.
    ihdr: Ihdr,
    /// `Info` after `read_update_info` and `read_end`: describes the rows as delivered.
    info: Info,
    rows: Vec<Vec<u8>>,
    messages: Vec<String>,
}

/// A read struct that reads `data`, with recording handlers.
fn reader(data: &[u8]) -> (Box<Png>, Log) {
    let log = Log::default();
    let (e, w) = handlers(&log);
    let mut png = Png::create_read_struct(PNG_LIBPNG_VER_STRING, 0, e, w).expect("read struct");
    png.init_io_read(Box::new(std::io::Cursor::new(data.to_vec())));
    (png, log)
}

/// Reads a PNG with the row API. `setup` runs between `read_info` and `read_update_info`: the place for read
/// transforms.
fn decode_with(
    data: &[u8],
    setup: impl FnOnce(&mut Png, &mut Info) -> Result<()>,
) -> Result<Decoded> {
    let (mut png, log) = reader(data);
    let mut info = Info::new();
    png.read_info(&mut info)?;
    let ihdr = png.get_IHDR(&info)?;
    setup(&mut png, &mut info)?;
    png.set_interlace_handling(); // read_image warns about an interlaced file otherwise
    png.read_update_info(&mut info)?;
    let rowbytes = png.get_rowbytes(&info);
    let mut rows = vec![vec![0u8; rowbytes]; ihdr.height as usize];
    {
        let mut refs: Vec<&mut [u8]> = rows.iter_mut().map(|r| r.as_mut_slice()).collect();
        png.read_image(&mut refs)?;
    }
    png.read_end(Some(&mut info))?;
    let messages = log.borrow().clone();
    Ok(Decoded {
        png,
        ihdr,
        info,
        rows,
        messages,
    })
}

fn decode(data: &[u8]) -> Result<Decoded> {
    decode_with(data, |_, _| Ok(()))
}

/// Splits a PNG into `(type, data)` chunks, checking the framing and every CRC on the way.
fn chunks(png: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let mut out = Vec::new();
    let mut pos = 8;
    while pos < png.len() {
        let len = u32::from_be_bytes(png[pos..pos + 4].try_into().unwrap()) as usize;
        let name: [u8; 4] = png[pos + 4..pos + 8].try_into().unwrap();
        let data = png[pos + 8..pos + 8 + len].to_vec();
        let crc = u32::from_be_bytes(png[pos + 8 + len..pos + 12 + len].try_into().unwrap());
        assert_eq!(
            crc,
            crc32(&png[pos + 4..pos + 8 + len]),
            "CRC of {}",
            String::from_utf8_lossy(&name)
        );
        out.push((name, data));
        pos += 12 + len;
    }
    assert_eq!(pos, png.len());
    out
}

/// Bitwise CRC-32 (the PNG polynomial), independent of the library's own.
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn chunk_names(png: &[u8]) -> Vec<String> {
    chunks(png)
        .iter()
        .map(|(n, _)| String::from_utf8_lossy(n).into_owned())
        .collect()
}

/// Sample `i` of a packed row.
fn sample(row: &[u8], bit_depth: i32, i: usize) -> u32 {
    match bit_depth {
        16 => u32::from(row[2 * i]) << 8 | u32::from(row[2 * i + 1]),
        8 => row[i] as u32,
        d => {
            let d = d as usize;
            let shift = 8 - d - (i * d) % 8;
            (row[i * d / 8] as u32 >> shift) & ((1 << d) - 1)
        }
    }
}

// ---- round trips ----

#[test]
fn roundtrip_every_format_is_exact() {
    let mut cases = 0;
    for &(w, h) in SIZES {
        for &(color_type, bit_depth) in FORMATS {
            for interlace in [PNG_INTERLACE_NONE, PNG_INTERLACE_ADAM7] {
                let spec = Spec {
                    width: w,
                    height: h,
                    color_type,
                    bit_depth,
                    interlace,
                };
                let rows = pixels(&spec, cases);
                let file = encode(&spec, &rows);

                // the file is well formed: signature, IHDR first, IEND last, every CRC right
                let names = chunk_names(&file);
                assert_eq!(names.first().map(String::as_str), Some("IHDR"), "{spec:?}");
                assert_eq!(names.last().map(String::as_str), Some("IEND"), "{spec:?}");
                assert_eq!(
                    names.contains(&"PLTE".to_string()),
                    color_type == PALETTE,
                    "{spec:?}"
                );

                let d = decode(&file).unwrap_or_else(|e| panic!("{spec:?}: {e}"));
                assert_eq!(
                    d.ihdr,
                    Ihdr {
                        width: w,
                        height: h,
                        bit_depth,
                        color_type,
                        interlace_type: interlace,
                        compression_type: 0,
                        filter_type: 0
                    }
                );
                assert_eq!(d.info.rowbytes, spec.rowbytes(), "{spec:?}");
                assert_eq!(d.info.channels as usize, spec.channels(), "{spec:?}");
                assert_eq!(d.rows, rows, "{spec:?}");
                assert_eq!(d.messages, Vec::<String>::new(), "{spec:?}");
                if color_type == PALETTE {
                    // `Info::palette` always has room for 256 entries; `num_palette` are in use
                    let n = d.info.num_palette as usize;
                    assert_eq!(d.info.palette[..n], palette(bit_depth), "{spec:?}");
                }
                cases += 1;
            }
        }
    }
    assert_eq!(cases as usize, SIZES.len() * FORMATS.len() * 2);
}

#[test]
fn row_at_a_time_matches_whole_image() {
    for &(color_type, bit_depth) in FORMATS {
        for interlace in [PNG_INTERLACE_NONE, PNG_INTERLACE_ADAM7] {
            let spec = Spec {
                width: 19,
                height: 13,
                color_type,
                bit_depth,
                interlace,
            };
            let rows = pixels(&spec, 7);

            // write: every row once per pass
            let (mut png, out, _) = writer();
            let mut info = Info::new();
            png.set_IHDR(&mut info, 19, 13, bit_depth, color_type, interlace, 0, 0)
                .unwrap();
            if color_type == PALETTE {
                let pal = palette(bit_depth);
                png.set_PLTE(&mut info, &pal, pal.len() as i32).unwrap();
            }
            png.write_info(&mut info).unwrap();
            let passes = png.set_interlace_handling();
            assert_eq!(
                passes,
                if interlace == PNG_INTERLACE_ADAM7 {
                    7
                } else {
                    1
                }
            );
            for _ in 0..passes {
                for row in &rows {
                    png.write_row(row).unwrap();
                }
            }
            png.write_end(None).unwrap();
            let file = out.borrow().clone();
            assert_eq!(
                file,
                encode(&spec, &rows),
                "write_row and write_image agree, {spec:?}"
            );

            // read: every row once per pass, into the same buffers
            let (mut png, _) = reader(&file);
            let mut info = Info::new();
            png.read_info(&mut info).unwrap();
            let passes = png.set_interlace_handling();
            png.read_update_info(&mut info).unwrap();
            let mut got = vec![vec![0u8; png.get_rowbytes(&info)]; 13];
            for _ in 0..passes {
                for row in got.iter_mut() {
                    png.read_row(Some(row), None).unwrap();
                }
            }
            png.read_end(None).unwrap();
            assert_eq!(got, rows, "{spec:?}");
        }
    }
}

#[test]
fn filters_and_compression_levels_keep_pixels() {
    let spec = Spec::new(64, 48, RGB, 8);
    // a smooth picture, so that filtering and compression level visibly matter
    let rows: Vec<Vec<u8>> = (0..48u32)
        .map(|y| {
            (0..64u32)
                .flat_map(|x| [(x * 4) as u8, (y * 5) as u8, (x + y) as u8])
                .collect()
        })
        .collect();
    let filters = [
        PNG_FILTER_NONE,
        PNG_FILTER_SUB,
        PNG_FILTER_UP,
        PNG_FILTER_AVG,
        PNG_FILTER_PAETH,
        PNG_ALL_FILTERS,
    ];
    let mut sizes = Vec::new();
    for filter in filters {
        for level in [0, 1, 6, 9] {
            let file = encode_with(
                &spec,
                &rows,
                |png, _| {
                    png.set_filter(PNG_FILTER_TYPE_BASE as i32, filter as i32)?;
                    png.set_compression_level(level);
                    Ok(())
                },
                |_| Ok(()),
            )
            .unwrap();
            assert_eq!(
                decode(&file).unwrap().rows,
                rows,
                "filter {filter} level {level}"
            );
            sizes.push((filter, level, file.len()));
        }
    }
    let size = |f: u32, l: i32| sizes.iter().find(|s| s.0 == f && s.1 == l).unwrap().2;
    let raw = 48 * (64 * 3 + 1);
    for filter in filters {
        assert!(
            size(filter, 0) > raw,
            "level 0 stores the rows, filter {filter}"
        );
        assert!(
            size(filter, 9) < size(filter, 0),
            "level 9 compresses, filter {filter}"
        );
    }
    assert!(
        size(PNG_FILTER_SUB, 9) < size(PNG_FILTER_NONE, 9),
        "SUB helps on a gradient"
    );
}

#[test]
fn idat_is_split_at_the_compression_buffer_size() {
    let spec = Spec::new(64, 48, RGBA, 8);
    let rows = pixels(&spec, 3);
    let file = encode_with(
        &spec,
        &rows,
        |png, _| png.set_compression_buffer_size(100),
        |_| Ok(()),
    )
    .unwrap();
    let idat: Vec<usize> = chunks(&file)
        .iter()
        .filter(|c| &c.0 == b"IDAT")
        .map(|c| c.1.len())
        .collect();
    assert!(idat.len() > 10, "{} IDAT chunks", idat.len());
    assert!(idat.iter().all(|&n| n <= 100));
    assert_eq!(decode(&file).unwrap().rows, rows);
    // the default is one IDAT for an image this small
    assert_eq!(
        chunk_names(&encode(&spec, &rows))
            .iter()
            .filter(|n| *n == "IDAT")
            .count(),
        1
    );
}

#[test]
fn read_png_and_write_png_one_call_api() {
    for &(color_type, bit_depth) in FORMATS {
        let spec = Spec::new(21, 10, color_type, bit_depth).adam7();
        let rows = pixels(&spec, 11);

        let (mut png, out, _) = writer();
        let mut info = Info::new();
        png.set_IHDR(
            &mut info,
            21,
            10,
            bit_depth,
            color_type,
            PNG_INTERLACE_ADAM7,
            0,
            0,
        )
        .unwrap();
        if color_type == PALETTE {
            let pal = palette(bit_depth);
            png.set_PLTE(&mut info, &pal, pal.len() as i32).unwrap();
        }
        png.set_rows(&mut info, Some(rows.clone()));
        png.write_png(&mut info, PNG_TRANSFORM_IDENTITY).unwrap();
        let file = out.borrow().clone();
        assert_eq!(file, encode(&spec, &rows), "{spec:?}");

        let (mut png, _) = reader(&file);
        let mut info = Info::new();
        png.read_png(&mut info, PNG_TRANSFORM_IDENTITY).unwrap();
        assert_eq!(
            png.get_rows(&info).expect("rows"),
            rows.as_slice(),
            "{spec:?}"
        );
        assert_eq!(
            (png.get_image_width(&info), png.get_image_height(&info)),
            (21, 10)
        );
        assert_eq!(png.get_bit_depth(&info) as i32, bit_depth);
        assert_eq!(png.get_color_type(&info) as i32, color_type);
        assert_eq!(png.get_interlace_type(&info) as i32, PNG_INTERLACE_ADAM7);
    }

    // read_png with transforms: 16-bit RGBA delivered as 8-bit BGR
    let spec = Spec::new(21, 10, RGBA, 16);
    let rows = pixels(&spec, 12);
    let (mut png, _) = reader(&encode(&spec, &rows));
    let mut info = Info::new();
    png.read_png(
        &mut info,
        PNG_TRANSFORM_STRIP_16 | PNG_TRANSFORM_STRIP_ALPHA | PNG_TRANSFORM_BGR,
    )
    .unwrap();
    let got = png.get_rows(&info).unwrap();
    for (g, r) in got.iter().zip(&rows) {
        let want: Vec<u8> = r
            .as_chunks::<8>()
            .0
            .iter()
            .flat_map(|p| [p[4], p[2], p[0]])
            .collect();
        assert_eq!(g, &want);
    }
}

// ---- read transforms ----

/// Decodes with one transform and returns `(color_type, bit_depth, channels, rows)` as reported after
/// `read_update_info`.
fn transformed(
    file: &[u8],
    setup: impl FnOnce(&mut Png, &mut Info) -> Result<()>,
) -> (i32, i32, usize, Vec<Vec<u8>>) {
    let d = decode_with(file, setup).expect("decode");
    (
        d.info.color_type as i32,
        d.info.bit_depth as i32,
        d.info.channels as usize,
        d.rows,
    )
}

fn map_rows(rows: &[Vec<u8>], n: usize, f: impl Fn(&[u8]) -> Vec<u8>) -> Vec<Vec<u8>> {
    rows.iter()
        .map(|r| r.chunks_exact(n).flat_map(&f).collect())
        .collect()
}

#[test]
fn read_transforms_expand() {
    // palette -> RGB
    for bit_depth in [1, 2, 4, 8] {
        let spec = Spec::new(13, 6, PALETTE, bit_depth);
        let rows = pixels(&spec, 20);
        let pal = palette(bit_depth);
        let (ct, bd, ch, got) = transformed(&encode(&spec, &rows), |p, _| p.set_palette_to_rgb());
        assert_eq!((ct, bd, ch), (RGB, 8, 3));
        for (g, r) in got.iter().zip(&rows) {
            for x in 0..13 {
                let c = pal[sample(r, bit_depth, x) as usize];
                assert_eq!(
                    g[3 * x..3 * x + 3],
                    [c.red, c.green, c.blue],
                    "depth {bit_depth} x {x}"
                );
            }
        }
    }

    // palette + tRNS -> RGBA
    let spec = Spec::new(13, 6, PALETTE, 4);
    let rows = pixels(&spec, 21);
    let pal = palette(4);
    let alpha = [0u8, 64, 128, 200];
    let file = encode_with(
        &spec,
        &rows,
        |p, i| p.set_tRNS(i, Some(&alpha), 4, None),
        |_| Ok(()),
    )
    .unwrap();
    let (ct, bd, ch, got) = transformed(&file, |p, _| p.set_expand());
    assert_eq!((ct, bd, ch), (RGBA, 8, 4));
    for (g, r) in got.iter().zip(&rows) {
        for x in 0..13 {
            let i = sample(r, 4, x) as usize;
            let a = alpha.get(i).copied().unwrap_or(255);
            assert_eq!(
                g[4 * x..4 * x + 4],
                [pal[i].red, pal[i].green, pal[i].blue, a]
            );
        }
    }

    // low bit depth grey -> 8 bits, scaled to the full range
    for bit_depth in [1, 2, 4] {
        let spec = Spec::new(13, 6, GRAY, bit_depth);
        let rows = pixels(&spec, 22);
        let (ct, bd, ch, got) =
            transformed(&encode(&spec, &rows), |p, _| p.set_expand_gray_1_2_4_to_8());
        assert_eq!((ct, bd, ch), (GRAY, 8, 1));
        let scale = 255 / ((1u32 << bit_depth) - 1);
        for (g, r) in got.iter().zip(&rows) {
            for (x, &v) in g.iter().enumerate() {
                assert_eq!(v as u32, sample(r, bit_depth, x) * scale);
            }
        }

        // set_packing: one pixel per byte, values not scaled
        let (ct, bd, ch, got) = transformed(&encode(&spec, &rows), |p, _| {
            p.set_packing();
            Ok(())
        });
        assert_eq!((ct, bd, ch), (GRAY, 8, 1));
        for (g, r) in got.iter().zip(&rows) {
            for (x, &v) in g.iter().enumerate() {
                assert_eq!(v as u32, sample(r, bit_depth, x));
            }
        }
    }

    // grey -> RGB, and 8 -> 16 bits
    let spec = Spec::new(13, 6, GA, 8);
    let rows = pixels(&spec, 23);
    let file = encode(&spec, &rows);
    let (ct, bd, ch, got) = transformed(&file, |p, _| p.set_gray_to_rgb());
    assert_eq!((ct, bd, ch), (RGBA, 8, 4));
    assert_eq!(got, map_rows(&rows, 2, |p| vec![p[0], p[0], p[0], p[1]]));
    let (ct, bd, ch, got) = transformed(&file, |p, _| p.set_expand_16());
    assert_eq!((ct, bd, ch), (GA, 16, 2));
    assert_eq!(got, map_rows(&rows, 2, |p| vec![p[0], p[0], p[1], p[1]]));

    // a tRNS colour key -> alpha channel
    let spec = Spec::new(16, 4, RGB, 8);
    let mut rows = pixels(&spec, 24);
    rows[1][6..9].copy_from_slice(&[10, 20, 30]);
    rows[3][0..3].copy_from_slice(&[10, 20, 30]);
    let key = Color16 {
        red: 10,
        green: 20,
        blue: 30,
        ..Default::default()
    };
    let file = encode_with(
        &spec,
        &rows,
        |p, i| p.set_tRNS(i, None, 1, Some(&key)),
        |_| Ok(()),
    )
    .unwrap();
    let (ct, bd, ch, got) = transformed(&file, |p, _| p.set_tRNS_to_alpha());
    assert_eq!((ct, bd, ch), (RGBA, 8, 4));
    let want = map_rows(&rows, 3, |p| {
        vec![p[0], p[1], p[2], if p == [10, 20, 30] { 0 } else { 255 }]
    });
    assert_eq!(got, want);
    assert_eq!((got[1][11], got[3][3], got[0][3]), (0, 0, 255));
}

#[test]
fn read_transforms_reduce_and_reorder() {
    let spec = Spec::new(11, 5, RGBA, 16);
    let rows = pixels(&spec, 30);
    let file = encode(&spec, &rows);

    // 16 -> 8 bits: strip takes the high byte, scale rounds to the nearest 8-bit value
    let (ct, bd, ch, got) = transformed(&file, |p, _| p.set_strip_16());
    assert_eq!((ct, bd, ch), (RGBA, 8, 4));
    assert_eq!(got, map_rows(&rows, 2, |s| vec![s[0]]));
    let (_, bd, _, got) = transformed(&file, |p, _| p.set_scale_16());
    assert_eq!(bd, 8);
    let scale = |s: &[u8]| {
        let v = u32::from(s[0]) << 8 | u32::from(s[1]);
        vec![((v as f64) * 255.0 / 65535.0).round() as u8]
    };
    assert_eq!(got, map_rows(&rows, 2, scale));

    // byte order of 16-bit samples
    let (_, bd, _, got) = transformed(&file, |p, _| {
        p.set_swap();
        Ok(())
    });
    assert_eq!(bd, 16);
    assert_eq!(got, map_rows(&rows, 2, |s| vec![s[1], s[0]]));

    // drop the alpha channel
    let (ct, _, ch, got) = transformed(&file, |p, _| p.set_strip_alpha());
    assert_eq!((ct, ch), (RGB, 3));
    assert_eq!(got, map_rows(&rows, 8, |p| p[..6].to_vec()));

    // channel order
    let spec = Spec::new(11, 5, RGBA, 8);
    let rows = pixels(&spec, 31);
    let file = encode(&spec, &rows);
    let (ct, _, _, got) = transformed(&file, |p, _| {
        p.set_bgr();
        Ok(())
    });
    assert_eq!(ct, RGBA);
    assert_eq!(got, map_rows(&rows, 4, |p| vec![p[2], p[1], p[0], p[3]]));
    let (_, _, _, got) = transformed(&file, |p, _| {
        p.set_swap_alpha();
        Ok(())
    });
    assert_eq!(got, map_rows(&rows, 4, |p| vec![p[3], p[0], p[1], p[2]]));
    let (_, _, _, got) = transformed(&file, |p, _| {
        p.set_invert_alpha();
        Ok(())
    });
    assert_eq!(
        got,
        map_rows(&rows, 4, |p| vec![p[0], p[1], p[2], 255 - p[3]])
    );

    // filler / added alpha on RGB
    let spec = Spec::new(11, 5, RGB, 8);
    let rows = pixels(&spec, 32);
    let file = encode(&spec, &rows);
    let (ct, _, ch, got) = transformed(&file, |p, _| p.set_filler(0xAB, PNG_FILLER_AFTER));
    assert_eq!((ct, ch), (RGB, 4), "a filler is not an alpha channel");
    assert_eq!(got, map_rows(&rows, 3, |p| vec![p[0], p[1], p[2], 0xAB]));
    let (ct, _, ch, got) = transformed(&file, |p, _| p.set_add_alpha(0xCD, PNG_FILLER_BEFORE));
    assert_eq!((ct, ch), (RGBA, 4));
    assert_eq!(got, map_rows(&rows, 3, |p| vec![0xCD, p[0], p[1], p[2]]));

    // 1-bit grey inverted
    let spec = Spec::new(16, 5, GRAY, 1);
    let rows = pixels(&spec, 33);
    let (_, bd, _, got) = transformed(&encode(&spec, &rows), |p, _| {
        p.set_invert_mono();
        Ok(())
    });
    assert_eq!(bd, 1);
    assert_eq!(got, map_rows(&rows, 1, |b| vec![!b[0]]));

    // pixel order inside a byte
    let (_, _, _, got) = transformed(&encode(&spec, &rows), |p, _| {
        p.set_packswap();
        Ok(())
    });
    assert_eq!(got, map_rows(&rows, 1, |b| vec![b[0].reverse_bits()]));
}

#[test]
fn read_transforms_colour() {
    // RGB -> grey: a pixel with R = G = B keeps its value, and the result lies between min and max otherwise
    let spec = Spec::new(16, 8, RGB, 8);
    let mut rows = pixels(&spec, 40);
    for x in 0..8 {
        let v = rows[0][3 * x];
        rows[0][3 * x + 1] = v;
        rows[0][3 * x + 2] = v;
    }
    let file = encode(&spec, &rows);
    let d = decode_with(&file, |p, _| {
        p.set_rgb_to_gray(PNG_ERROR_ACTION_NONE, -1.0, -1.0)
    })
    .unwrap();
    assert_eq!((d.info.color_type as i32, d.info.channels), (GRAY, 1));
    for (g, r) in d.rows.iter().zip(&rows) {
        for x in 0..16 {
            let p = &r[3 * x..3 * x + 3];
            let (lo, hi) = (*p.iter().min().unwrap(), *p.iter().max().unwrap());
            assert!(lo <= g[x] && g[x] <= hi, "{p:?} -> {}", g[x]);
        }
    }
    for x in 0..8 {
        assert_eq!(d.rows[0][x], rows[0][3 * x]);
    }

    // background: alpha 0 gives the background, alpha 255 the pixel, anything else lies between the two
    let spec = Spec::new(16, 8, RGBA, 8);
    let mut rows = pixels(&spec, 41);
    rows[0][3] = 0;
    rows[0][7] = 255;
    let bg = Color16 {
        red: 200,
        green: 100,
        blue: 50,
        ..Default::default()
    };
    let d = decode_with(&encode(&spec, &rows), |p, _| {
        p.set_background(Some(&bg), PNG_BACKGROUND_GAMMA_SCREEN, 0, 1.0)
    })
    .unwrap();
    assert_eq!((d.info.color_type as i32, d.info.channels), (RGB, 3));
    assert_eq!(d.rows[0][0..3], [200, 100, 50]);
    assert_eq!(d.rows[0][3..6], rows[0][4..7]);
    for (g, r) in d.rows.iter().zip(&rows) {
        for x in 0..16 {
            for (c, b) in [200u8, 100, 50].into_iter().enumerate() {
                let (f, v) = (r[4 * x + c], g[3 * x + c]);
                assert!(
                    f.min(b) <= v && v <= f.max(b),
                    "fg {f} bg {b} alpha {} -> {v}",
                    r[4 * x + 3]
                );
            }
        }
    }

    // gamma: file gamma 1.0 shown on a 2.2 screen is the power 1/2.2
    let spec = Spec::new(256, 1, GRAY, 8);
    let rows = vec![(0..=255u8).collect::<Vec<u8>>()];
    let file = encode_with(&spec, &rows, |p, i| p.set_gAMA(i, 1.0), |_| Ok(())).unwrap();
    let d = decode_with(&file, |p, _| p.set_gamma(2.2, 1.0)).unwrap();
    for v in 0..256usize {
        let want = ((v as f64 / 255.0).powf(1.0 / 2.2) * 255.0).round() as i32;
        assert!(
            (d.rows[0][v] as i32 - want).abs() <= 1,
            "{v}: {} vs {want}",
            d.rows[0][v]
        );
    }
    assert!(
        d.rows[0].windows(2).all(|w| w[0] <= w[1]),
        "gamma correction is monotonic"
    );
}

#[test]
fn user_transform_and_status_callbacks() {
    let spec = Spec::new(9, 6, RGB, 8).adam7();
    let rows = pixels(&spec, 50);

    // write side: the callback sees every row before it is filtered; here it inverts the samples
    let written = Rc::new(RefCell::new(Vec::new()));
    let w2 = written.clone();
    let file = encode_with(
        &spec,
        &rows,
        |png, _| {
            png.set_write_user_transform_fn(Some(Box::new(
                |_: &mut Png, ri: &mut RowInfo, row: &mut [u8]| {
                    row[..ri.rowbytes].iter_mut().for_each(|b| *b = !*b);
                    Ok(())
                },
            )));
            png.set_write_status_fn(Some(Box::new(move |_: &mut Png, row: u32, pass: i32| {
                w2.borrow_mut().push((pass, row));
                Ok(())
            })));
            Ok(())
        },
        |_| Ok(()),
    )
    .unwrap();
    let inverted = map_rows(&rows, 1, |b| vec![!b[0]]);
    assert_eq!(decode(&file).unwrap().rows, inverted);
    // 9x6 Adam7: the seven passes hold 1, 1, 1, 2, 1, 3 and 3 rows
    assert_eq!(written.borrow().len(), 12);
    // the callback is told where the writer is after the row, as in C: the last call reports "pass 7"
    assert!(written.borrow().windows(2).all(|w| w[0].0 <= w[1].0));
    assert_eq!(written.borrow().last(), Some(&(7, 0)));

    // read side: invert again and count
    let seen = Rc::new(RefCell::new(0u32));
    let s2 = seen.clone();
    let d = decode_with(&file, |png, _| {
        png.set_read_user_transform_fn(Some(Box::new(
            |_: &mut Png, ri: &mut RowInfo, row: &mut [u8]| {
                assert_eq!(
                    (ri.color_type as i32, ri.bit_depth, ri.channels),
                    (RGB, 8, 3)
                );
                row[..ri.rowbytes].iter_mut().for_each(|b| *b = !*b);
                Ok(())
            },
        )));
        png.set_read_status_fn(Some(Box::new(move |_: &mut Png, _row: u32, _pass: i32| {
            *s2.borrow_mut() += 1;
            Ok(())
        })));
        Ok(())
    })
    .unwrap();
    assert_eq!(d.rows, rows);
    assert!(*seen.borrow() >= 12, "{} status calls", seen.borrow());
}

// ---- write transforms ----

#[test]
fn write_transforms() {
    // BGR input rows
    let spec = Spec::new(11, 5, RGB, 8);
    let rows = pixels(&spec, 60);
    let bgr = map_rows(&rows, 3, |p| vec![p[2], p[1], p[0]]);
    let file = encode_with(
        &spec,
        &bgr,
        |_, _| Ok(()),
        |p| {
            p.set_bgr();
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(file, encode(&spec, &rows));

    // RGBX input rows: the filler byte is dropped
    let rgbx = map_rows(&rows, 3, |p| vec![p[0], p[1], p[2], 0x55]);
    let file = encode_with(
        &spec,
        &rgbx,
        |_, _| Ok(()),
        |p| p.set_filler(0, PNG_FILLER_AFTER),
    )
    .unwrap();
    assert_eq!(file, encode(&spec, &rows));

    // little-endian 16-bit input rows
    let spec = Spec::new(11, 5, GA, 16);
    let rows = pixels(&spec, 61);
    let le = map_rows(&rows, 2, |s| vec![s[1], s[0]]);
    let file = encode_with(
        &spec,
        &le,
        |_, _| Ok(()),
        |p| {
            p.set_swap();
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(file, encode(&spec, &rows));

    // one pixel per byte input for a 2-bit image
    let spec = Spec::new(11, 5, GRAY, 2);
    let rows = pixels(&spec, 62);
    let unpacked: Vec<Vec<u8>> = rows
        .iter()
        .map(|r| (0..11).map(|x| sample(r, 2, x) as u8).collect())
        .collect();
    let file = encode_with(
        &spec,
        &unpacked,
        |_, _| Ok(()),
        |p| {
            p.set_packing();
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(file, encode(&spec, &rows));

    // ARGB input rows, alpha stored inverted
    let spec = Spec::new(11, 5, RGBA, 8);
    let rows = pixels(&spec, 63);
    let argb = map_rows(&rows, 4, |p| vec![255 - p[3], p[0], p[1], p[2]]);
    let file = encode_with(
        &spec,
        &argb,
        |_, _| Ok(()),
        |p| {
            p.set_swap_alpha();
            p.set_invert_alpha();
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(file, encode(&spec, &rows));
}

// ---- metadata ----

fn text(compression: i32, key: &str, value: &str) -> Text {
    Text {
        compression,
        key: key.as_bytes().to_vec(),
        text: Some(value.as_bytes().to_vec()),
        ..Default::default()
    }
}

#[test]
fn metadata_chunks_roundtrip() {
    let spec = Spec::new(8, 8, PALETTE, 4);
    let rows = pixels(&spec, 70);
    let long = "The quick brown fox jumps over the lazy dog. ".repeat(40);
    let time = Time {
        year: 2025,
        month: 2,
        day: 28,
        hour: 23,
        minute: 59,
        second: 58,
    };
    let hist: Vec<u16> = (0..16).map(|i| i * 1000 + 1).collect();
    let alpha = [0u8, 10, 20, 250];
    let bkgd = Color16 {
        index: 5,
        ..Default::default()
    };
    let sbit = Color8 {
        red: 5,
        green: 6,
        blue: 7,
        ..Default::default()
    };
    let exif = b"MM\0\x2a\0\0\0\x08\0\0".to_vec();
    let splt = SPlt {
        name: b"suggested".to_vec(),
        depth: 8,
        entries: (0..5)
            .map(|i| SPltEntry {
                red: i,
                green: 2 * i,
                blue: 3 * i,
                alpha: 255,
                frequency: 100 - i,
            })
            .collect(),
    };
    let mut itxt = text(PNG_ITXT_COMPRESSION_NONE, "Title", "Grüße, 世界");
    itxt.lang = Some(b"de".to_vec());
    itxt.lang_key = Some("Titel".as_bytes().to_vec());

    let file = encode_with(
        &spec,
        &rows,
        |png, info| {
            png.set_gAMA(info, 0.45455)?;
            png.set_cHRM(info, 0.3127, 0.329, 0.64, 0.33, 0.3, 0.6, 0.15, 0.06)?;
            png.set_pHYs(info, 3780, 3779, PNG_RESOLUTION_METER as i32);
            png.set_oFFs(info, -12, 34, PNG_OFFSET_PIXEL as i32);
            png.set_tIME(info, &time);
            png.set_hIST(info, &hist);
            png.set_tRNS(info, Some(&alpha), 4, None)?;
            png.set_bKGD(info, &bkgd);
            png.set_sBIT(info, &sbit);
            png.set_eXIf_1(info, &exif);
            png.set_sPLT(info, std::slice::from_ref(&splt))?;
            png.set_sCAL(info, PNG_SCALE_METER as i32, 1.5, 2.25)?;
            png.set_text(
                info,
                &[
                    text(PNG_TEXT_COMPRESSION_NONE, "Comment", "plain"),
                    text(PNG_TEXT_COMPRESSION_zTXt, "Description", &long),
                    itxt.clone(),
                    text(PNG_ITXT_COMPRESSION_zTXt, "Long", &long),
                ],
            )?;
            Ok(())
        },
        |_| Ok(()),
    )
    .unwrap();

    // the chunks are really in the file, in an order the PNG specification allows
    let names = chunk_names(&file);
    for name in [
        "gAMA", "cHRM", "pHYs", "oFFs", "tIME", "hIST", "tRNS", "bKGD", "sBIT", "eXIf", "sPLT",
        "sCAL", "tEXt", "zTXt", "iTXt",
    ] {
        assert!(
            names.iter().any(|n| n == name),
            "{name} missing from {names:?}"
        );
    }
    let at = |n: &str| names.iter().position(|x| x == n).unwrap();
    assert!(at("gAMA") < at("PLTE") && at("cHRM") < at("PLTE") && at("sBIT") < at("PLTE"));
    assert!(at("PLTE") < at("hIST") && at("PLTE") < at("tRNS") && at("PLTE") < at("bKGD"));
    assert!(at("pHYs") < at("IDAT") && at("tRNS") < at("IDAT"));
    assert_eq!(names.iter().filter(|n| *n == "iTXt").count(), 2);
    // the zTXt payload is compressed
    let ztxt = &chunks(&file)[at("zTXt")].1;
    assert!(
        ztxt.len() < long.len() / 4,
        "zTXt is {} bytes for {} of text",
        ztxt.len(),
        long.len()
    );

    let d = decode(&file).unwrap();
    assert_eq!(d.messages, Vec::<String>::new());
    assert_eq!(d.rows, rows);
    let (png, info) = (&d.png, &d.info);
    assert_eq!(png.get_gAMA_fixed(info), Some(45455));
    assert!((png.get_gAMA(info).unwrap() - 0.45455).abs() < 1e-9);
    let c = png.get_cHRM(info).unwrap();
    for (got, want) in [
        (c.whitex, 0.3127),
        (c.whitey, 0.329),
        (c.redx, 0.64),
        (c.redy, 0.33),
        (c.greenx, 0.3),
        (c.greeny, 0.6),
        (c.bluex, 0.15),
        (c.bluey, 0.06),
    ] {
        assert!((got - want).abs() < 1e-5, "cHRM {got} vs {want}");
    }
    assert_eq!(
        png.get_pHYs(info),
        Some((3780, 3779, PNG_RESOLUTION_METER as i32))
    );
    assert_eq!(png.get_x_pixels_per_inch(info), 96);
    assert_eq!(png.get_oFFs(info), Some((-12, 34, PNG_OFFSET_PIXEL as i32)));
    assert_eq!(png.get_tIME(info), Some(&time));
    // one histogram entry per palette entry; the buffer behind it always has room for 256
    assert_eq!(png.get_hIST(info).unwrap()[..16], hist);
    let t = png.get_tRNS(info).unwrap();
    assert_eq!((&t.trans_alpha.unwrap()[..4], t.num_trans), (&alpha[..], 4));
    assert_eq!(png.get_bKGD(info).unwrap().index, 5);
    let s = png.get_sBIT(info).unwrap();
    assert_eq!((s.red, s.green, s.blue), (5, 6, 7));
    assert_eq!(
        png.get_eXIf_1(info),
        Some((exif.len() as u32, exif.as_slice()))
    );
    assert_eq!(png.get_sPLT(info), std::slice::from_ref(&splt));
    let (unit, w, h) = png.get_sCAL(info).unwrap();
    assert_eq!((unit, w, h), (PNG_SCALE_METER as i32, 1.5, 2.25));
    let (pal, n) = png.get_PLTE(info).unwrap();
    assert_eq!((&pal[..n as usize], n), (palette(4).as_slice(), 16));

    let texts = png.get_text(info);
    assert_eq!(texts.len(), 4);
    let find = |key: &str| texts.iter().find(|t| t.key == key.as_bytes()).unwrap();
    assert_eq!(find("Comment").text.as_deref(), Some(&b"plain"[..]));
    assert_eq!(find("Comment").compression, PNG_TEXT_COMPRESSION_NONE);
    assert_eq!(find("Description").text.as_deref(), Some(long.as_bytes()));
    assert_eq!(find("Description").compression, PNG_TEXT_COMPRESSION_zTXt);
    let title = find("Title");
    assert_eq!(title.text.as_deref(), Some("Grüße, 世界".as_bytes()));
    assert_eq!(title.lang.as_deref(), Some(&b"de"[..]));
    assert_eq!(title.lang_key.as_deref(), Some("Titel".as_bytes()));
    assert_eq!(title.compression, PNG_ITXT_COMPRESSION_NONE);
    assert_eq!(find("Long").text.as_deref(), Some(long.as_bytes()));

    for flag in [
        PNG_INFO_gAMA,
        PNG_INFO_cHRM,
        PNG_INFO_pHYs,
        PNG_INFO_oFFs,
        PNG_INFO_tIME,
        PNG_INFO_hIST,
        PNG_INFO_tRNS,
        PNG_INFO_bKGD,
        PNG_INFO_sBIT,
        PNG_INFO_eXIf,
        PNG_INFO_sPLT,
        PNG_INFO_sCAL,
        PNG_INFO_PLTE,
    ] {
        assert_ne!(png.get_valid(info, flag), 0, "valid flag {flag:#x}");
    }
    assert_eq!(
        png.get_valid(info, PNG_INFO_sRGB | PNG_INFO_iCCP | PNG_INFO_pCAL),
        0
    );
}

#[test]
fn colour_space_chunks_roundtrip() {
    let spec = Spec::new(4, 4, RGB, 8);
    let rows = pixels(&spec, 71);

    // sRGB
    let file = encode_with(
        &spec,
        &rows,
        |p, i| {
            p.set_sRGB(i, PNG_sRGB_INTENT_RELATIVE);
            Ok(())
        },
        |_| Ok(()),
    )
    .unwrap();
    assert!(chunk_names(&file).contains(&"sRGB".to_string()));
    let d = decode(&file).unwrap();
    assert_eq!(d.png.get_sRGB(&d.info), Some(PNG_sRGB_INTENT_RELATIVE));

    // cICP, cLLI, mDCV (the HDR chunks of PNG third edition)
    let file = encode_with(
        &spec,
        &rows,
        |p, i| {
            p.set_cICP(i, 9, 16, 0, 1);
            p.set_cLLI(i, 1000.0, 400.0)?;
            p.set_mDCV(
                i, 0.3127, 0.329, 0.708, 0.292, 0.17, 0.797, 0.131, 0.046, 1000.0, 0.005,
            )?;
            Ok(())
        },
        |_| Ok(()),
    )
    .unwrap();
    let names = chunk_names(&file);
    assert!(
        ["cICP", "cLLI", "mDCV"]
            .iter()
            .all(|n| names.iter().any(|x| x == n)),
        "{names:?}"
    );
    let d = decode(&file).unwrap();
    assert_eq!(d.png.get_cICP(&d.info), Some((9, 16, 0, 1)));
    assert_eq!(d.png.get_cLLI(&d.info), Some((1000.0, 400.0)));
    let m = d.png.get_mDCV(&d.info).unwrap();
    assert!(
        (m.red_x - 0.708).abs() < 1e-4 && (m.white_y - 0.329).abs() < 1e-4,
        "{m:?}"
    );
    assert!(
        (m.mastering_max_dl - 1000.0).abs() < 1e-3 && (m.mastering_min_dl - 0.005).abs() < 1e-4
    );

    // pCAL
    let file = encode_with(
        &spec,
        &rows,
        |p, i| {
            p.set_pCAL(
                i,
                b"calibration",
                -5,
                1000,
                PNG_EQUATION_LINEAR as i32,
                2,
                b"metres",
                &[b"0.5", b"2.0"],
            )
        },
        |_| Ok(()),
    )
    .unwrap();
    let d = decode(&file).unwrap();
    let c = d.png.get_pCAL(&d.info).unwrap();
    assert_eq!(
        (c.purpose, c.x0, c.x1, c.nparams, c.units),
        (&b"calibration"[..], -5, 1000, 2, &b"metres"[..])
    );
    assert_eq!(c.params, &[b"0.5".to_vec(), b"2.0".to_vec()]);
}

#[test]
fn text_after_idat_and_unknown_chunks() {
    let spec = Spec::new(4, 4, GRAY, 8);
    let rows = pixels(&spec, 72);

    // a private chunk before IDAT, and a tEXt added between the image and IEND
    let private = UnknownChunk {
        name: *b"prVt\0",
        data: b"private payload".to_vec(),
        location: PNG_HAVE_IHDR as u8,
    };
    let (mut png, out, _) = writer();
    let mut info = Info::new();
    png.set_IHDR(&mut info, 4, 4, 8, GRAY, 0, 0, 0).unwrap();
    png.set_unknown_chunks(&mut info, std::slice::from_ref(&private))
        .unwrap();
    png.write_info(&mut info).unwrap();
    for row in &rows {
        png.write_row(row).unwrap();
    }
    let mut end_info = Info::new();
    png.set_text(
        &mut end_info,
        &[text(PNG_TEXT_COMPRESSION_NONE, "Software", "rs-libpng")],
    )
    .unwrap();
    png.write_end(Some(&mut end_info)).unwrap();
    let file = out.borrow().clone();
    let names = chunk_names(&file);
    assert_eq!(names, ["IHDR", "prVt", "IDAT", "tEXt", "IEND"]);

    // by default an unknown ancillary chunk is skipped silently; the late tEXt is seen by read_end
    let d = decode(&file).unwrap();
    assert_eq!(d.rows, rows);
    assert!(d.info.unknown_chunks.is_empty());
    assert_eq!(d.info.text.len(), 1);
    assert_eq!(d.info.text[0].key, b"Software");

    // asked to keep them, the reader hands the chunk back
    let d = decode_with(&file, |_, _| Ok(())).unwrap();
    assert!(d.info.unknown_chunks.is_empty());
    let (mut png, _) = reader(&file);
    png.set_keep_unknown_chunks(PNG_HANDLE_CHUNK_ALWAYS, None, 0)
        .unwrap();
    let mut info = Info::new();
    png.read_png(&mut info, PNG_TRANSFORM_IDENTITY).unwrap();
    let kept = png.get_unknown_chunks(&info);
    assert_eq!(kept.len(), 1);
    assert_eq!(
        (&kept[0].name[..4], kept[0].data.as_slice()),
        (&b"prVt"[..], &b"private payload"[..])
    );

    // or passes it to a callback
    let seen = Rc::new(RefCell::new(Vec::new()));
    let s2 = seen.clone();
    let (mut png, _) = reader(&file);
    png.set_read_user_chunk_fn(
        0,
        Some(Box::new(move |_: &mut Png, chunk: &mut UnknownChunk| {
            s2.borrow_mut().push((chunk.name, chunk.data.clone()));
            Ok(1) // handled
        })),
    );
    let mut info = Info::new();
    png.read_png(&mut info, PNG_TRANSFORM_IDENTITY).unwrap();
    assert_eq!(
        *seen.borrow(),
        vec![(*b"prVt\0", b"private payload".to_vec())]
    );
    assert!(png.get_unknown_chunks(&info).is_empty());
}

// ---- progressive reading ----

struct Progressive {
    info_calls: u32,
    end_calls: u32,
    ihdr: Ihdr,
    rows: Vec<Vec<u8>>,
    row_calls: u32,
}

/// Feeds `file` to the push reader in pieces of `piece` bytes.
fn progressive(file: &[u8], piece: usize) -> (Result<()>, Progressive) {
    let state = Rc::new(RefCell::new(Progressive {
        info_calls: 0,
        end_calls: 0,
        ihdr: Ihdr::default(),
        rows: Vec::new(),
        row_calls: 0,
    }));
    let log = Log::default();
    let (e, w) = handlers(&log);
    let mut png = Png::create_read_struct(PNG_LIBPNG_VER_STRING, 0, e, w).unwrap();
    let mut info = Info::new();
    let (s1, s2, s3) = (state.clone(), state.clone(), state.clone());
    png.set_progressive_read_fn(
        0,
        Some(Box::new(move |png: &mut Png, info: &mut Info| {
            let mut s = s1.borrow_mut();
            s.info_calls += 1;
            s.ihdr = png.get_IHDR(info)?;
            png.set_interlace_handling();
            png.read_update_info(info)?;
            s.rows = vec![vec![0u8; png.get_rowbytes(info)]; s.ihdr.height as usize];
            Ok(())
        })),
        Some(Box::new(
            move |png: &mut Png, new_row: Option<&mut [u8]>, row: u32, _pass: i32| {
                let mut s = s2.borrow_mut();
                s.row_calls += 1;
                png.progressive_combine_row(&mut s.rows[row as usize], new_row.as_deref())
            },
        )),
        Some(Box::new(move |_: &mut Png, _: &mut Info| {
            s3.borrow_mut().end_calls += 1;
            Ok(())
        })),
    );
    let mut result = Ok(());
    for part in file.chunks(piece) {
        result = png.process_data(&mut info, part);
        if result.is_err() {
            break;
        }
    }
    drop(png);
    let state = Rc::try_unwrap(state)
        .ok()
        .expect("callbacks dropped")
        .into_inner();
    (result, state)
}

#[test]
fn progressive_read_matches_sequential_for_any_piece_size() {
    for &(color_type, bit_depth) in FORMATS {
        for interlace in [PNG_INTERLACE_NONE, PNG_INTERLACE_ADAM7] {
            let spec = Spec {
                width: 23,
                height: 14,
                color_type,
                bit_depth,
                interlace,
            };
            let rows = pixels(&spec, 80);
            let file = encode(&spec, &rows);
            for piece in [1, 2, 7, 64, 1000, file.len()] {
                let (result, s) = progressive(&file, piece);
                result.unwrap_or_else(|e| panic!("{spec:?} piece {piece}: {e}"));
                assert_eq!(
                    (s.info_calls, s.end_calls),
                    (1, 1),
                    "{spec:?} piece {piece}"
                );
                assert_eq!(
                    (s.ihdr.width, s.ihdr.height, s.ihdr.interlace_type),
                    (23, 14, interlace)
                );
                assert_eq!(s.rows, rows, "{spec:?} piece {piece}");
                // with interlace handling on, every row is reported in each of the 7 passes
                assert_eq!(
                    s.row_calls,
                    if interlace == PNG_INTERLACE_ADAM7 {
                        7 * 14
                    } else {
                        14
                    }
                );
            }
        }
    }
}

#[test]
fn progressive_read_of_a_partial_file_delivers_the_rows_received() {
    let spec = Spec::new(40, 30, RGB, 8);
    // incompressible rows, stored (level 0), so that half of the file holds about half of the rows
    let rows = pixels(&spec, 81);
    let file = encode_with(
        &spec,
        &rows,
        |p, _| {
            p.set_compression_level(0);
            p.set_filter(0, PNG_FILTER_NONE as i32)
        },
        |_| Ok(()),
    )
    .unwrap();
    let (result, s) = progressive(&file[..file.len() / 2], 50);
    assert!(
        result.is_ok(),
        "a partial file is not an error until more data fails to arrive"
    );
    assert_eq!((s.info_calls, s.end_calls), (1, 0));
    assert!(
        s.row_calls >= 10 && s.row_calls <= 16,
        "{} rows from half of the file",
        s.row_calls
    );
    assert_eq!(s.rows[..s.row_calls as usize], rows[..s.row_calls as usize]);
}

// ---- simplified API ----

/// Writes `pixels` in `format` with the simplified API.
fn simple_write(width: u32, height: u32, format: i32, pixels: &[u8]) -> Vec<u8> {
    let mut image = Image::new();
    image.width = width;
    image.height = height;
    image.format = format as u32;
    let file = image.write_to_memory(false, pixels, 0, None);
    assert!(
        !image.failed(),
        "{}",
        String::from_utf8_lossy(image.message_bytes())
    );
    file.expect("write_to_memory")
}

/// Reads `file` as `format` with the simplified API: `(width, height, pixels)`.
fn simple_read(file: &[u8], format: i32) -> std::result::Result<(u32, u32, Vec<u8>), String> {
    let mut image = Image::new();
    let message = |image: &Image| String::from_utf8_lossy(image.message_bytes()).into_owned();
    if !image.begin_read_from_memory(file) {
        return Err(message(&image));
    }
    image.format = format as u32;
    let mut buffer = vec![0u8; image_size(&image) as usize];
    if !image.finish_read(&mut buffer, 0, None) {
        return Err(message(&image));
    }
    Ok((image.width, image.height, buffer))
}

#[test]
fn simplified_api_roundtrip() {
    let (w, h) = (31u32, 17u32);
    let n = (w * h) as usize;
    let noise = |len: usize, seed: u32| -> Vec<u8> {
        let spec = Spec::new(len as u32, 1, GRAY, 8);
        pixels(&spec, seed).remove(0)
    };

    // 8-bit formats come back exactly, in the layout that was asked for
    for (format, channels) in [
        (PNG_FORMAT_GRAY, 1),
        (PNG_FORMAT_GA, 2),
        (PNG_FORMAT_AG, 2),
        (PNG_FORMAT_RGB, 3),
        (PNG_FORMAT_BGR, 3),
        (PNG_FORMAT_RGBA, 4),
        (PNG_FORMAT_ARGB, 4),
        (PNG_FORMAT_BGRA, 4),
        (PNG_FORMAT_ABGR, 4),
    ] {
        let px = noise(n * channels, format as u32);
        let file = simple_write(w, h, format, &px);
        let (rw, rh, back) = simple_read(&file, format).unwrap();
        assert_eq!((rw, rh), (w, h));
        assert_eq!(back, px, "format {format}");

        // and the row API sees the matching PNG colour type
        let d = decode(&file).unwrap();
        let want = match channels {
            1 => GRAY,
            2 => GA,
            3 => RGB,
            _ => RGBA,
        };
        assert_eq!(
            (d.ihdr.color_type, d.ihdr.bit_depth),
            (want, 8),
            "format {format}"
        );
    }

    // 16-bit linear formats (native-endian u16 samples) are written as 16-bit PNGs and come back exactly
    for (format, channels) in [(PNG_FORMAT_LINEAR_Y, 1), (PNG_FORMAT_LINEAR_RGB, 3)] {
        let px = noise(n * channels * 2, 99);
        let file = simple_write(w, h, format, &px);
        assert_eq!(decode(&file).unwrap().ihdr.bit_depth, 16);
        let (_, _, back) = simple_read(&file, format).unwrap();
        assert_eq!(back, px, "format {format}");
    }

    // the format is converted on request: an RGB file read as RGBA, BGR and grey
    let rgb = noise(n * 3, 5);
    let file = simple_write(w, h, PNG_FORMAT_RGB, &rgb);
    let image_info = {
        let mut image = Image::new();
        assert!(image.begin_read_from_memory(&file));
        (image.width, image.height, image.format as i32)
    };
    assert_eq!(
        image_info,
        (w, h, PNG_FORMAT_RGB),
        "begin_read reports the file's own format"
    );
    let (_, _, rgba) = simple_read(&file, PNG_FORMAT_RGBA).unwrap();
    let want: Vec<u8> = rgb
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2], 255])
        .collect();
    assert_eq!(rgba, want);
    let (_, _, bgr) = simple_read(&file, PNG_FORMAT_BGR).unwrap();
    let want: Vec<u8> = rgb
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|p| [p[2], p[1], p[0]])
        .collect();
    assert_eq!(bgr, want);
    let (_, _, gray) = simple_read(&file, PNG_FORMAT_GRAY).unwrap();
    assert_eq!(gray.len(), n);
    // a pixel with R = G = B keeps its value
    let grey = noise(n, 6);
    let grey_rgb: Vec<u8> = grey.iter().flat_map(|&v| [v, v, v]).collect();
    let (_, _, gray) = simple_read(
        &simple_write(w, h, PNG_FORMAT_RGB, &grey_rgb),
        PNG_FORMAT_GRAY,
    )
    .unwrap();
    assert_eq!(gray, grey);

    // a row stride larger than the row, and a negative one (bottom-up rows)
    let stride = (w * 3 + 5) as usize;
    let mut padded = vec![0xEEu8; stride * h as usize];
    for y in 0..h as usize {
        padded[y * stride..y * stride + (w * 3) as usize]
            .copy_from_slice(&rgb[y * (w * 3) as usize..(y + 1) * (w * 3) as usize]);
    }
    let mut image = Image::new();
    (image.width, image.height, image.format) = (w, h, PNG_FORMAT_RGB as u32);
    assert_eq!(
        image
            .write_to_memory(false, &padded, stride as i32, None)
            .unwrap(),
        file
    );
    let mut image = Image::new();
    assert!(image.begin_read_from_memory(&file));
    let mut flipped = vec![0u8; rgb.len()];
    assert!(image.finish_read(&mut flipped, -((w * 3) as i32), None));
    let want: Vec<u8> = rgb
        .chunks_exact((w * 3) as usize)
        .rev()
        .flatten()
        .copied()
        .collect();
    assert_eq!(flipped, want);
}

#[test]
fn simplified_api_files_and_colormaps() {
    let (w, h) = (16u32, 16u32);
    // a colour-mapped image: 4 colours, one byte per pixel
    let colormap: Vec<u8> = vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0];
    let indices: Vec<u8> = (0..w * h).map(|i| ((i / 3) % 4) as u8).collect();
    let mut image = Image::new();
    (image.width, image.height, image.format) = (w, h, PNG_FORMAT_RGB_COLORMAP as u32);
    image.colormap_entries = 4;

    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let path = dir.join(format!("api_roundtrip_{}.png", std::process::id()));
    assert!(image.write_to_file(&path, false, &indices, 0, Some(&colormap)));

    // the file is a palette PNG
    let bytes = std::fs::read(&path).unwrap();
    let d = decode(&bytes).unwrap();
    assert_eq!(d.ihdr.color_type, PALETTE);
    assert_eq!(d.info.num_palette, 4);

    // read it back as RGB through the file entry point
    let mut image = Image::new();
    assert!(
        image.begin_read_from_file(&path),
        "{}",
        String::from_utf8_lossy(image.message_bytes())
    );
    assert_eq!((image.width, image.height), (w, h));
    assert_ne!(image.format as i32 & PNG_FORMAT_FLAG_COLORMAP, 0);
    image.format = PNG_FORMAT_RGB as u32;
    let mut rgb = vec![0u8; image_size(&image) as usize];
    assert!(image.finish_read(&mut rgb, 0, None));
    let want: Vec<u8> = indices
        .iter()
        .flat_map(|&i| colormap[3 * i as usize..3 * i as usize + 3].to_vec())
        .collect();
    assert_eq!(rgb, want);

    // and as a colour map again
    let mut image = Image::new();
    assert!(image.begin_read_from_file(&path));
    image.format = PNG_FORMAT_RGB_COLORMAP as u32;
    let mut map = vec![0u8; 256 * 3];
    let mut idx = vec![0u8; (w * h) as usize];
    assert!(image.finish_read(&mut idx, 0, Some(&mut map)));
    assert!(image.colormap_entries >= 4);
    let back: Vec<u8> = idx
        .iter()
        .flat_map(|&i| map[3 * i as usize..3 * i as usize + 3].to_vec())
        .collect();
    assert_eq!(back, want);
    std::fs::remove_file(&path).unwrap();

    // a missing file is a message, not a panic
    let mut image = Image::new();
    assert!(!image.begin_read_from_file(&path));
    assert!(image.failed());
    assert!(!image.message_bytes().is_empty());
}

// ---- bad input ----

fn small_file() -> (Spec, Vec<Vec<u8>>, Vec<u8>) {
    let spec = Spec::new(8, 6, RGB, 8).adam7();
    let rows = pixels(&spec, 90);
    let file = encode(&spec, &rows);
    (spec, rows, file)
}

#[test]
fn not_a_png_is_an_error() {
    let (_, _, file) = small_file();
    let mut bad_sig = file.clone();
    bad_sig[1] = b'J';
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty", vec![]),
        ("one byte", vec![0x89]),
        ("signature only", file[..8].to_vec()),
        (
            "text",
            b"this is not a PNG file at all, just some text".to_vec(),
        ),
        ("zeros", vec![0; 64]),
        (
            "jpeg",
            b"\xff\xd8\xff\xe0\x00\x10JFIF\x00\x01\x01\x00\x00\x01".to_vec(),
        ),
        ("bad signature", bad_sig),
    ];
    for (name, data) in &cases {
        let err = decode(data)
            .err()
            .unwrap_or_else(|| panic!("{name}: accepted"));
        assert!(!err.message.is_empty(), "{name}");
        assert!(!err.to_string().is_empty(), "{name}");
        let (result, s) = progressive(data, 16);
        if data.len() > 8 {
            assert!(result.is_err(), "{name}: progressive reader accepted it");
        }
        assert_eq!(s.end_calls, 0, "{name}");
        if !data.is_empty() {
            assert!(
                simple_read(data, PNG_FORMAT_RGBA).is_err(),
                "{name}: simplified API accepted it"
            );
        }
    }
    assert_eq!(
        decode(b"this is not a PNG file").err().unwrap().to_string(),
        "Not a PNG file"
    );
    assert_eq!(sig_cmp(&file, 0, 8), 0);
    assert_ne!(sig_cmp(&cases[6].1, 0, 8), 0);
    assert_ne!(sig_cmp(b"GIF89a..", 0, 8), 0);
}

#[test]
fn every_truncation_is_an_error() {
    let (_, rows, file) = small_file();
    assert_eq!(decode(&file).unwrap().rows, rows);
    for len in 0..file.len() {
        let cut = &file[..len];
        assert!(
            decode(cut).is_err(),
            "sequential reader accepted {len} of {} bytes",
            file.len()
        );
        // the simplified API stops after the image data (it never reads IEND, as in C), so it only notices a
        // cut that reaches into IDAT
        if len > 0 {
            match simple_read(cut, PNG_FORMAT_RGB) {
                Ok((_, _, px)) => {
                    assert!(
                        len >= file.len() - 12,
                        "simplified API accepted {len} bytes"
                    );
                    assert_eq!(px, rows.concat());
                }
                Err(message) => assert!(!message.is_empty()),
            }
        }
        // the push reader cannot know that no more data will come; it must simply not report the end
        let (result, s) = progressive(cut, 5);
        assert!(result.is_ok(), "progressive, {len} bytes: {result:?}");
        assert_eq!(
            s.end_calls, 0,
            "progressive reader reported the end after {len} bytes"
        );
    }
}

#[test]
fn every_single_bit_flip_is_an_error_or_harmless() {
    let (_, rows, file) = small_file();
    let (mut errors, mut harmless) = (0, 0);
    for byte in 0..file.len() {
        for bit in 0..8 {
            let mut bad = file.clone();
            bad[byte] ^= 1 << bit;
            match decode(&bad) {
                Err(e) => {
                    assert!(!e.message.is_empty());
                    errors += 1;
                }
                // the only flips a reader may survive are ones that leave the image itself intact
                Ok(d) => {
                    assert_eq!(
                        d.rows, rows,
                        "byte {byte} bit {bit} changed the pixels silently"
                    );
                    assert!(byte >= file.len() - 4, "byte {byte} bit {bit} was accepted");
                    assert_eq!(d.messages, ["warning: IEND: CRC error"]);
                    harmless += 1;
                }
            }
            // the other two readers must not panic either, and must not deliver different pixels as good
            let (result, s) = progressive(&bad, 32);
            if result.is_ok() && s.end_calls == 1 {
                assert_eq!(s.rows, rows, "progressive, byte {byte} bit {bit}");
            }
            if let Ok((_, _, px)) = simple_read(&bad, PNG_FORMAT_RGB) {
                assert_eq!(px, rows.concat(), "simplified, byte {byte} bit {bit}");
            }
        }
    }
    assert_eq!(errors + harmless, file.len() * 8);
    // Every byte of this file is covered by the signature check or by the CRC of a critical chunk. The one thing
    // libpng lets pass, with a warning, is a wrong CRC on IEND itself: 4 bytes, 32 flips.
    assert_eq!(harmless, 32);
}

#[test]
fn damaged_ancillary_chunk_is_skipped_with_a_warning() {
    let spec = Spec::new(8, 6, GRAY, 8);
    let rows = pixels(&spec, 91);
    let file = encode_with(
        &spec,
        &rows,
        |p, i| p.set_text(i, &[text(PNG_TEXT_COMPRESSION_NONE, "Comment", "hello")]),
        |_| Ok(()),
    )
    .unwrap();
    assert_eq!(decode(&file).unwrap().info.text.len(), 1);
    let at = file.windows(5).position(|w| w == b"hello").unwrap();
    let mut bad = file.clone();
    bad[at] = b'j';
    let d = decode(&bad).expect("a CRC error in an ancillary chunk is not fatal");
    assert_eq!(d.rows, rows);
    assert!(d.info.text.is_empty(), "the damaged chunk is dropped");
    assert_eq!(d.messages, ["warning: tEXt: CRC error"]);
}

#[test]
fn random_garbage_after_a_valid_header_never_panics() {
    let (_, rows, file) = small_file();
    let mut state = 0x1234_5678u32;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    let (mut accepted, mut rejected) = (0u32, 0u32);
    for round in 0..2000 {
        let mut bad = file.clone();
        // overwrite a run of bytes somewhere after the signature, sometimes cutting the file as well
        let start = 8 + next() as usize % (bad.len() - 8);
        let len = 1 + next() as usize % 12;
        for b in bad.iter_mut().skip(start).take(len) {
            *b = next() as u8;
        }
        if round % 3 == 0 {
            bad.truncate(8 + next() as usize % (bad.len() - 8));
        }
        // whoever accepts a damaged file must deliver the original pixels (the damage hit IEND or its CRC)
        if let Ok(d) = decode(&bad) {
            assert_eq!(d.rows, rows, "round {round}");
            accepted += 1;
        }
        if let Ok((_, _, px)) = simple_read(&bad, PNG_FORMAT_RGB) {
            assert_eq!(px, rows.concat(), "round {round}");
        }
        let (result, s) = progressive(&bad, 1 + next() as usize % 40);
        if result.is_ok() && s.end_calls == 1 {
            assert_eq!(s.rows, rows, "round {round}");
        }
        rejected += decode(&bad).is_err() as u32;
    }
    assert_eq!(accepted + rejected, 2000);
    assert!(
        rejected > 1900,
        "only {rejected} of 2000 damaged files were rejected"
    );
}

#[test]
fn invalid_arguments_on_the_write_side_are_errors() {
    let try_ihdr = |w: u32, h: u32, depth: i32, color: i32, interlace: i32| -> Result<()> {
        let (mut png, _, _) = writer();
        let mut info = Info::new();
        png.set_IHDR(&mut info, w, h, depth, color, interlace, 0, 0)
    };
    assert!(try_ihdr(1, 1, 8, RGB, 0).is_ok());
    assert!(try_ihdr(0, 1, 8, RGB, 0).is_err(), "zero width");
    assert!(try_ihdr(1, 0, 8, RGB, 0).is_err(), "zero height");
    assert!(try_ihdr(1, 1, 4, RGB, 0).is_err(), "4-bit RGB");
    assert!(try_ihdr(1, 1, 16, PALETTE, 0).is_err(), "16-bit palette");
    assert!(try_ihdr(1, 1, 3, GRAY, 0).is_err(), "3-bit grey");
    assert!(try_ihdr(1, 1, 8, 5, 0).is_err(), "colour type 5");
    assert!(try_ihdr(1, 1, 8, RGB, 2).is_err(), "interlace type 2");
    assert!(
        try_ihdr(0x8000_0000, 1, 8, RGB, 0).is_err(),
        "width over 2^31-1"
    );
    let err = try_ihdr(0, 1, 8, RGB, 0).unwrap_err();
    assert_eq!(err.to_string(), "Invalid IHDR data");

    // a palette image needs a palette
    let (mut png, _, log) = writer();
    let mut info = Info::new();
    png.set_IHDR(&mut info, 4, 4, 8, PALETTE, 0, 0, 0).unwrap();
    let err = png.write_info(&mut info).unwrap_err();
    assert_eq!(
        err.to_string(),
        "Valid palette required for paletted images"
    );
    assert_eq!(
        log.borrow().last().unwrap(),
        "error: Valid palette required for paletted images"
    );

    // a palette with more entries than the bit depth can index
    let (mut png, _, _) = writer();
    let mut info = Info::new();
    png.set_IHDR(&mut info, 4, 4, 2, PALETTE, 0, 0, 0).unwrap();
    assert!(png.set_PLTE(&mut info, &palette(8), 256).is_err());

    // ending the file without any image data
    let (mut png, _, _) = writer();
    let mut info = Info::new();
    png.set_IHDR(&mut info, 4, 2, 8, GRAY, 0, 0, 0).unwrap();
    png.write_info(&mut info).unwrap();
    assert_eq!(
        png.write_end(None).unwrap_err().to_string(),
        "No IDATs written into file"
    );

    // a write callback that fails
    let mut png =
        Png::create_write_struct(PNG_LIBPNG_VER_STRING, 0, handlers(&Log::default()).0, None)
            .unwrap();
    png.set_write_fn(
        0,
        Some(Box::new(|png: &mut Png, _: &[u8]| {
            Err(png.error("disk full"))
        })),
        None,
    );
    let mut info = Info::new();
    png.set_IHDR(&mut info, 4, 2, 8, GRAY, 0, 0, 0).unwrap();
    assert_eq!(
        png.write_info(&mut info).unwrap_err().to_string(),
        "disk full"
    );

    // the simplified API reports instead of returning Err
    let mut image = Image::new();
    (image.width, image.height, image.format) = (4, 4, PNG_FORMAT_RGBA as u32);
    assert!(
        image.write_to_memory(false, &[0u8; 8], 0, None).is_none(),
        "buffer far too small"
    );
    assert!(image.failed());
    let mut image = Image::new();
    assert!(!image.begin_read_from_memory(&[]));
    assert!(image.failed());
}

#[test]
fn user_limits_reject_large_images() {
    let spec = Spec::new(64, 48, GRAY, 8);
    let file = encode(&spec, &pixels(&spec, 92));
    let limited = |w: u32, h: u32| -> Result<()> {
        let (mut png, _) = reader(&file);
        png.set_user_limits(w, h);
        assert_eq!(
            (png.get_user_width_max(), png.get_user_height_max()),
            (w, h)
        );
        png.read_info(&mut Info::new())
    };
    assert!(limited(64, 48).is_ok());
    assert!(limited(63, 48).is_err());
    assert!(limited(64, 47).is_err());
    let (png, _) = reader(&file);
    assert_eq!(png.get_user_width_max(), PNG_USER_WIDTH_MAX);
}

// ---- odds and ends ----

#[test]
fn version_and_small_helpers() {
    assert_eq!(PNG_LIBPNG_VER_STRING, "1.6.59");
    assert_eq!(rs_libpng::png::get_libpng_ver(), "1.6.59");
    assert_eq!(rs_libpng::png::access_version_number(), 10659);
    assert!(rs_libpng::png::get_copyright().contains("libpng version 1.6.59"));

    // a caller built against another major.minor version is refused, as in C
    let quiet = |log: &Log| handlers(log);
    let log = Log::default();
    let (e, w) = quiet(&log);
    assert!(Png::create_read_struct("1.5.0", 0, e, w).is_none());
    assert!(!log.borrow().is_empty());
    let (e, w) = quiet(&log);
    assert!(Png::create_read_struct("1.6.0", 0, e, w).is_some());

    // tIME as an RFC 1123 date
    let time = Time {
        year: 2025,
        month: 2,
        day: 28,
        hour: 23,
        minute: 59,
        second: 58,
    };
    let mut buf = [0u8; 29];
    assert!(rs_libpng::png::convert_to_rfc1123_buffer(&mut buf, &time));
    assert_eq!(
        &buf[..buf.iter().position(|&b| b == 0).unwrap()],
        b"28 Feb 2025 23:59:58 +0000"
    );
    let bad = Time { month: 13, ..time };
    assert!(!rs_libpng::png::convert_to_rfc1123_buffer(&mut buf, &bad));

    // seconds since the epoch -> png_time
    let mut t = Time::default();
    rs_libpng::write::convert_from_time_t(&mut t, 1_740_787_198);
    assert_eq!(t, time);
}

#[test]
fn reading_from_a_callback_and_a_file() {
    let spec = Spec::new(12, 9, RGBA, 8);
    let rows = pixels(&spec, 93);
    let file = encode(&spec, &rows);

    // a read callback that hands out the bytes from a slice
    let data = file.clone();
    let mut pos = 0;
    let mut png = Png::create_read_struct(PNG_LIBPNG_VER_STRING, 0, None, None).unwrap();
    png.set_read_fn(
        0,
        Some(Box::new(move |png: &mut Png, out: &mut [u8]| {
            if data.len() - pos < out.len() {
                return Err(png.error("out of data"));
            }
            out.copy_from_slice(&data[pos..pos + out.len()]);
            pos += out.len();
            Ok(())
        })),
    );
    let mut info = Info::new();
    png.read_png(&mut info, PNG_TRANSFORM_IDENTITY).unwrap();
    assert_eq!(png.get_rows(&info).unwrap(), rows.as_slice());

    // the caller has already consumed the signature
    let (mut png, _) = reader(&file[8..]);
    png.set_sig_bytes(8).unwrap();
    let mut info = Info::new();
    png.read_png(&mut info, PNG_TRANSFORM_IDENTITY).unwrap();
    assert_eq!(png.get_rows(&info).unwrap(), rows.as_slice());

    // std::fs::File on both sides
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let path = dir.join(format!("api_roundtrip_file_{}.png", std::process::id()));
    let mut png = Png::create_write_struct(PNG_LIBPNG_VER_STRING, 0, None, None).unwrap();
    png.init_io_write(Box::new(std::fs::File::create(&path).unwrap()));
    let mut info = Info::new();
    png.set_IHDR(&mut info, 12, 9, 8, RGBA, 0, 0, 0).unwrap();
    png.set_rows(&mut info, Some(rows.clone()));
    png.write_png(&mut info, PNG_TRANSFORM_IDENTITY).unwrap();
    drop(png); // closes the file
    assert_eq!(std::fs::read(&path).unwrap(), file);
    let mut png = Png::create_read_struct(PNG_LIBPNG_VER_STRING, 0, None, None).unwrap();
    png.init_io_read(Box::new(std::fs::File::open(&path).unwrap()));
    let mut info = Info::new();
    png.read_png(&mut info, PNG_TRANSFORM_IDENTITY).unwrap();
    assert_eq!(png.get_rows(&info).unwrap(), rows.as_slice());
    std::fs::remove_file(&path).unwrap();
}
