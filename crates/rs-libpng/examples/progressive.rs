//! Decode a PNG as its bytes arrive (a download, a socket) with the push reader (`png_process_data` in C):
//! callbacks fire when the header is complete, for every row, and at the end.
//!
//! ```text
//! cargo run --release -p libpng-rs --example progressive [input.png [chunk_bytes]]
//! ```
//!
//! Without an input file an interlaced test picture is made in memory.

use rs_libpng::png::PNG_LIBPNG_VER_STRING;
use rs_libpng::*;
use std::cell::RefCell;
use std::rc::Rc;

/// A 320x240 RGB picture, Adam7 interlaced: the first pass already covers the whole area coarsely.
fn test_file() -> Result<Vec<u8>> {
    let (w, h) = (320u32, 240u32);
    let mut png =
        Png::create_write_struct(PNG_LIBPNG_VER_STRING, 0, None, None).expect("version mismatch");
    let mut info = Info::new();
    let out = Rc::new(RefCell::new(Vec::new()));
    let sink = out.clone();
    let write: WriteFn = Box::new(move |_: &mut Png, bytes: &[u8]| {
        sink.borrow_mut().extend_from_slice(bytes);
        Ok(())
    });
    png.set_write_fn(0, Some(write), None);
    png.set_IHDR(
        &mut info,
        w,
        h,
        8,
        PNG_COLOR_TYPE_RGB as i32,
        PNG_INTERLACE_ADAM7,
        0,
        0,
    )?;
    png.write_info(&mut info)?;
    let rows: Vec<Vec<u8>> = (0..h)
        .map(|y| {
            (0..w)
                .flat_map(|x| {
                    [
                        (x * 255 / w) as u8,
                        (y * 255 / h) as u8,
                        ((x * y) >> 4) as u8,
                    ]
                })
                .collect()
        })
        .collect();
    let refs: Vec<&[u8]> = rows.iter().map(|r| r.as_slice()).collect();
    png.write_image(&refs)?;
    png.write_end(None)?;
    let file = out.borrow().clone();
    Ok(file)
}

/// What the callbacks share with `main`.
#[derive(Default)]
struct Picture {
    width: u32,
    height: u32,
    channels: u8,
    rows: Vec<Vec<u8>>,
    rows_touched: u32,
    pass: i32,
    passes: i32,
    finished: bool,
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let file = match args.next() {
        Some(path) => std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}")),
        None => test_file()?,
    };
    let chunk_bytes: usize = args.next().map_or(4096, |s| s.parse().expect("chunk size"));

    let picture = Rc::new(RefCell::new(Picture::default()));
    let mut png =
        Png::create_read_struct(PNG_LIBPNG_VER_STRING, 0, None, None).expect("version mismatch");
    let mut info = Info::new();

    // Called once, when everything in front of the image data has been read: set up transforms and buffers.
    let p = picture.clone();
    let on_info: ProgInfoFn = Box::new(move |png: &mut Png, info: &mut Info| {
        png.set_expand()?; // palette -> RGB, low bit depths -> 8, tRNS -> alpha
        png.set_scale_16()?;
        let passes = png.set_interlace_handling(); // 7 for an interlaced file, else 1
        png.read_update_info(info)?;
        let mut p = p.borrow_mut();
        p.passes = passes;
        p.width = png.get_image_width(info);
        p.height = png.get_image_height(info);
        p.channels = png.get_channels(info);
        p.rows = vec![vec![0u8; png.get_rowbytes(info)]; p.height as usize];
        Ok(())
    });

    // Called for every row of every pass. `new_row` is `None` when an interlace pass has nothing new for the
    // row; `progressive_combine_row` merges the pass into what earlier passes left in the buffer.
    let p = picture.clone();
    let on_row: ProgRowFn = Box::new(
        move |png: &mut Png, new_row: Option<&mut [u8]>, row: u32, pass: i32| {
            let mut p = p.borrow_mut();
            png.progressive_combine_row(&mut p.rows[row as usize], new_row.as_deref())?;
            p.rows_touched = row + 1;
            p.pass = pass;
            Ok(())
        },
    );

    // Called once, after IEND.
    let p = picture.clone();
    let on_end: ProgInfoFn = Box::new(move |_: &mut Png, _: &mut Info| {
        p.borrow_mut().finished = true;
        Ok(())
    });

    png.set_progressive_read_fn(0, Some(on_info), Some(on_row), Some(on_end));

    let mut fed = 0;
    let mut reported = (0, -1);
    for chunk in file.chunks(chunk_bytes.max(1)) {
        // An `Err` here means the data is not a valid PNG; the rows received so far stay usable.
        png.process_data(&mut info, chunk)?;
        fed += chunk.len();
        let p = picture.borrow();
        if p.height != 0 && (p.rows_touched, p.pass) != reported {
            reported = (p.rows_touched, p.pass);
            println!(
                "{fed:>8} of {} bytes: {}x{}, pass {} of {}, up to row {}",
                file.len(),
                p.width,
                p.height,
                p.pass + 1,
                p.passes,
                p.rows_touched
            );
        }
    }

    let p = picture.borrow();
    if !p.finished {
        println!("the file is incomplete: no IEND chunk seen");
        return Ok(());
    }

    // The result is the same as reading the whole file with the pull reader and the same transforms.
    assert_eq!(p.rows, sequential(&file)?);
    println!(
        "done: {} rows of {} channels, identical to a one-shot decode",
        p.height, p.channels
    );
    Ok(())
}

/// The pull reader, for comparison: it asks for bytes when it wants them.
fn sequential(file: &[u8]) -> Result<Vec<Vec<u8>>> {
    let mut png =
        Png::create_read_struct(PNG_LIBPNG_VER_STRING, 0, None, None).expect("version mismatch");
    let mut info = Info::new();
    png.init_io_read(Box::new(std::io::Cursor::new(file.to_vec())));
    png.read_info(&mut info)?;
    png.set_expand()?;
    png.set_scale_16()?;
    png.set_interlace_handling();
    png.read_update_info(&mut info)?;
    let mut rows = vec![vec![0u8; png.get_rowbytes(&info)]; png.get_image_height(&info) as usize];
    let mut refs: Vec<&mut [u8]> = rows.iter_mut().map(|r| r.as_mut_slice()).collect();
    png.read_image(&mut refs)?;
    png.read_end(None)?;
    Ok(rows)
}
