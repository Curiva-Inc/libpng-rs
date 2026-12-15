//! Rust port of `contrib/libtests/pnggetset.c`: getter and setter correctness (get a value, feed it straight back
//! to the setter, verify the round trip), plus the palette sync after gamma correction.
//!
//! DEVIATION (documented in the report): in C the getters return pointers that alias the `png_info` storage and the
//! tests pass them straight back to the setters ("this is the critical call: the pointer aliases ..."). Safe Rust
//! cannot hold a borrow of `Info` while mutating it, so the values returned by the getters are cloned first; the
//! getter -> setter -> getter sequence, the counts and the content checks are otherwise identical.
// C: contrib/libtests/pnggetset.c
#![allow(
    clippy::unnecessary_cast,
    clippy::needless_range_loop,
    clippy::field_reassign_with_default,
    clippy::needless_late_init
)] // mirrors the C

use png_progs::{common, err, out};
use rs_libpng::png::PNG_LIBPNG_VER_STRING;
use rs_libpng::*;
use std::cell::RefCell;
use std::rc::Rc;

/// Shared state of one test: create a write struct + info, run `body`, destroy.
// C: pnggetset.c (the common prologue/epilogue of every test_*_roundtrip)
fn with_write_struct(name: &str, body: impl FnOnce(&mut Png, &mut Info) -> Result<i32>) -> i32 {
    let mut png = match Png::create_write_struct(PNG_LIBPNG_VER_STRING, 0, None, None) {
        Some(p) => p,
        None => {
            err!("pnggetset: png_create_write_struct failed\n");
            return 1;
        }
    };

    let mut info = match png.create_info_struct() {
        Some(i) => i,
        None => {
            err!("pnggetset: png_create_info_struct failed\n");
            png.destroy_write_struct(None);
            return 1;
        }
    };

    let r = match body(&mut png, &mut info) {
        Ok(v) => v,
        Err(_) => {
            // the setjmp(png_jmpbuf(png_ptr)) branch
            err!("pnggetset: libpng error in {}\n", name);
            1
        }
    };
    png.destroy_write_struct(Some(&mut info));
    r
}

/// Test: get the PLTE, pass it straight back to set, verify roundtrip.
// C: pnggetset.c:test_plte_roundtrip
fn test_plte_roundtrip() -> i32 {
    with_write_struct("test_plte_roundtrip", |png, info| {
        let mut palette = [Color::default(); 4];

        // Set up a palette-color image header.
        png.set_IHDR(
            info,
            1,
            1,
            8,
            PNG_COLOR_TYPE_PALETTE as i32,
            PNG_INTERLACE_NONE as i32,
            PNG_COMPRESSION_TYPE_BASE as i32,
            PNG_FILTER_TYPE_BASE as i32,
        )?;

        // Populate with recognizable values.
        for i in 0..4usize {
            palette[i].red = (i * 10) as u8;
            palette[i].green = (i * 20) as u8;
            palette[i].blue = (i * 30) as u8;
        }
        png.set_PLTE(info, &palette, 4)?;

        // Get the internal pointer and feed it straight back.
        let (got_palette, num_palette) = match png.get_PLTE(info) {
            Some((p, n)) => (p.to_vec(), n),
            None => (Vec::new(), 0),
        };
        if got_palette.is_empty() || num_palette != 4 {
            err!("pnggetset: png_get_PLTE returned unexpected values\n");
            return Ok(1);
        }

        // This is the critical call: the pointer aliases info_ptr->palette.
        png.set_PLTE(info, &got_palette, num_palette)?;

        // Verify the data survived the roundtrip.
        let (got_palette, num_palette) = match png.get_PLTE(info) {
            Some((p, n)) => (p.to_vec(), n),
            None => (Vec::new(), 0),
        };
        if got_palette.is_empty() || num_palette != 4 {
            err!("pnggetset: PLTE lost after roundtrip\n");
            return Ok(1);
        }
        for i in 0..4usize {
            if got_palette[i].red != (i * 10) as u8
                || got_palette[i].green != (i * 20) as u8
                || got_palette[i].blue != (i * 30) as u8
            {
                err!("pnggetset: PLTE entry {} corrupted after roundtrip\n", i);
                return Ok(1);
            }
        }
        Ok(0)
    })
}

/// Test: get the hIST, pass it straight back to set, verify roundtrip.
// C: pnggetset.c:test_hist_roundtrip
fn test_hist_roundtrip() -> i32 {
    with_write_struct("test_hist_roundtrip", |png, info| {
        let palette = [Color::default(); 4];
        let mut hist = [0u16; 4];

        // Set up a palette-color image header.
        png.set_IHDR(
            info,
            1,
            1,
            8,
            PNG_COLOR_TYPE_PALETTE as i32,
            PNG_INTERLACE_NONE as i32,
            PNG_COMPRESSION_TYPE_BASE as i32,
            PNG_FILTER_TYPE_BASE as i32,
        )?;
        png.set_PLTE(info, &palette, 4)?;

        // Populate with recognizable values.
        for i in 0..4usize {
            hist[i] = (i * 100 + 42) as u16;
        }

        png.set_hIST(info, &hist);

        // Get the internal pointer and feed it straight back.
        let got_hist = match png.get_hIST(info) {
            Some(h) => h.to_vec(),
            None => {
                err!("pnggetset: png_get_hIST returned unexpected values\n");
                return Ok(1);
            }
        };

        // This is the critical call: the pointer aliases info_ptr->hist.
        png.set_hIST(info, &got_hist);

        // Verify the data survived the roundtrip.
        let got_hist = match png.get_hIST(info) {
            Some(h) => h.to_vec(),
            None => {
                err!("pnggetset: hIST lost after roundtrip\n");
                return Ok(1);
            }
        };
        for i in 0..4usize {
            if got_hist.get(i).copied() != Some((i * 100 + 42) as u16) {
                err!("pnggetset: hIST entry {} corrupted after roundtrip\n", i);
                return Ok(1);
            }
        }
        Ok(0)
    })
}

/// Test: get the tRNS, pass it straight back to set, verify roundtrip.
// C: pnggetset.c:test_trns_roundtrip
fn test_trns_roundtrip() -> i32 {
    with_write_struct("test_trns_roundtrip", |png, info| {
        let palette = [Color::default(); 4];
        let mut trans_alpha = [0u8; 4];
        let trans_color = Color16::default();

        // Set up a palette-color image.
        png.set_IHDR(
            info,
            1,
            1,
            8,
            PNG_COLOR_TYPE_PALETTE as i32,
            PNG_INTERLACE_NONE as i32,
            PNG_COMPRESSION_TYPE_BASE as i32,
            PNG_FILTER_TYPE_BASE as i32,
        )?;
        png.set_PLTE(info, &palette, 4)?;

        // Populate tRNS with recognizable values.
        for i in 0..4usize {
            trans_alpha[i] = (0xff - i * 0x11) as u8;
        }

        png.set_tRNS(info, Some(&trans_alpha), 4, Some(&trans_color))?;

        // Get the internal pointer and feed it straight back.
        let (got_alpha, num_trans, got_color) = match png.get_tRNS(info) {
            Some(t) => (
                t.trans_alpha.map(|a| a.to_vec()),
                t.num_trans,
                *t.trans_color,
            ),
            None => (None, 0, Color16::default()),
        };
        if got_alpha.is_none() || num_trans != 4 {
            err!("pnggetset: png_get_tRNS returned unexpected values\n");
            return Ok(1);
        }

        // This is the critical call: the pointer aliases info_ptr->trans_alpha.
        png.set_tRNS(info, got_alpha.as_deref(), num_trans, Some(&got_color))?;

        // Verify the data survived the roundtrip.
        let (got_alpha, num_trans) = match png.get_tRNS(info) {
            Some(t) => (t.trans_alpha.map(|a| a.to_vec()), t.num_trans),
            None => (None, 0),
        };
        if got_alpha.is_none() || num_trans != 4 {
            err!("pnggetset: tRNS lost after roundtrip\n");
            return Ok(1);
        }
        let got_alpha = got_alpha.unwrap_or_default();
        for i in 0..4usize {
            if got_alpha.get(i).copied() != Some((0xff - i * 0x11) as u8) {
                err!("pnggetset: tRNS entry {} corrupted after roundtrip\n", i);
                return Ok(1);
            }
        }
        Ok(0)
    })
}

/// Test: get the text array, pass it straight back to set, verify data.
// C: pnggetset.c:test_text_roundtrip
fn test_text_roundtrip() -> i32 {
    const TEXT_COUNT: usize = 6; // enough to trigger reallocation on the second set
                                 // Recognizable keys and values.
    const KEYS: [&str; TEXT_COUNT] = ["Title", "Author", "Desc", "Copyright", "Source", "Comment"];
    const VALS: [&str; TEXT_COUNT] = ["t0", "t1", "t2", "t3", "t4", "t5"];

    with_write_struct("test_text_roundtrip", |png, info| {
        // Populate the text entries.
        let mut text_entries: Vec<Text> = vec![Text::default(); TEXT_COUNT];
        for i in 0..TEXT_COUNT {
            text_entries[i].compression = PNG_TEXT_COMPRESSION_NONE;
            text_entries[i].key = KEYS[i].as_bytes().to_vec();
            text_entries[i].text = Some(VALS[i].as_bytes().to_vec());
        }
        png.set_text(info, &text_entries)?;

        // Get the internal pointer and feed it straight back (append).
        let got_text: Vec<Text> = png.get_text(info).to_vec();
        if got_text.is_empty() || got_text.len() != TEXT_COUNT {
            err!("pnggetset: png_get_text returned unexpected values\n");
            return Ok(1);
        }

        // This is the critical call: got_text aliases info_ptr->text.
        png.set_text(info, &got_text)?;

        // Verify the original entries survived.
        let got_text = png.get_text(info);
        if got_text.is_empty() || got_text.len() != TEXT_COUNT * 2 {
            err!(
                "pnggetset: text count {}, expected {} after roundtrip\n",
                got_text.len(),
                TEXT_COUNT * 2
            );
            return Ok(1);
        }
        for i in 0..TEXT_COUNT {
            // strcmp(got_text[i].key, keys[i]) / strcmp(got_text[i].text, vals[i]); the stored strings are
            // NUL-terminated in C, here they carry no terminator.
            let key_ok = common::cstr_lossy(&got_text[i].key) == KEYS[i];
            let text_ok = match &got_text[i].text {
                Some(t) => common::cstr_lossy(t) == VALS[i],
                None => false,
            };
            if !key_ok || !text_ok {
                err!("pnggetset: text entry {} corrupted after roundtrip\n", i);
                return Ok(1);
            }
        }
        Ok(0)
    })
}

/// Test: get the sPLT array, pass it straight back to set, verify data.
// C: pnggetset.c:test_splt_roundtrip
fn test_splt_roundtrip() -> i32 {
    with_write_struct("test_splt_roundtrip", |png, info| {
        // Populate with recognizable values.
        let mut splt_entries = [SPltEntry::default(); 4];
        for i in 0..4usize {
            splt_entries[i].red = (i * 1000) as u16;
            splt_entries[i].green = (i * 2000) as u16;
            splt_entries[i].blue = (i * 3000) as u16;
            splt_entries[i].alpha = 0xffff;
            splt_entries[i].frequency = (i + 1) as u16;
        }
        let splt = SPlt {
            name: b"test_sPLT".to_vec(),
            depth: 16,
            entries: splt_entries.to_vec(),
        };

        png.set_sPLT(info, std::slice::from_ref(&splt))?;

        // Get the internal pointer and feed it straight back (append).
        let got_spalettes: Vec<SPlt> = png.get_sPLT(info).to_vec();
        if got_spalettes.is_empty() || got_spalettes.len() != 1 {
            err!("pnggetset: png_get_sPLT returned unexpected values\n");
            return Ok(1);
        }

        // This is the critical call: got_spalettes aliases internal storage.
        png.set_sPLT(info, &got_spalettes)?;

        // Verify the original entry survived.
        let got_spalettes = png.get_sPLT(info);
        if got_spalettes.is_empty() || got_spalettes.len() != 2 {
            err!(
                "pnggetset: sPLT count {}, expected 2 after roundtrip\n",
                got_spalettes.len()
            );
            return Ok(1);
        }
        if common::cstr_lossy(&got_spalettes[0].name) != "test_sPLT"
            || got_spalettes[0].entries.len() != 4
            || got_spalettes[0].depth != 16
        {
            err!("pnggetset: sPLT entry 0 corrupted after roundtrip\n");
            return Ok(1);
        }
        for i in 0..4usize {
            let e = &got_spalettes[0].entries[i];
            if e.red != (i * 1000) as u16
                || e.green != (i * 2000) as u16
                || e.blue != (i * 3000) as u16
            {
                err!("pnggetset: sPLT[0] entry {} corrupted after roundtrip\n", i);
                return Ok(1);
            }
        }
        Ok(0)
    })
}

/// Test: get unknown chunks, pass them straight back to set, verify data.
// C: pnggetset.c:test_unknown_roundtrip
fn test_unknown_roundtrip() -> i32 {
    const TEST_DATA: [u8; 4] = [0xde, 0xad, 0xbe, 0xef];

    with_write_struct("test_unknown_roundtrip", |png, info| {
        // Set up an unknown chunk with recognizable data.
        let mut unk = UnknownChunk::default();
        unk.name = *b"teSt\0";
        unk.data = TEST_DATA.to_vec();
        unk.location = PNG_HAVE_IHDR as u8;

        png.set_keep_unknown_chunks(PNG_HANDLE_CHUNK_ALWAYS, None, 0)?;
        png.set_unknown_chunks(info, std::slice::from_ref(&unk))?;

        // Get the internal pointer and feed it straight back (append).
        let got_unknowns: Vec<UnknownChunk> = png.get_unknown_chunks(info).to_vec();
        if got_unknowns.is_empty() || got_unknowns.len() != 1 {
            err!("pnggetset: png_get_unknown_chunks returned unexpected values\n");
            return Ok(1);
        }

        // This is the critical call: got_unknowns aliases internal storage.
        png.set_unknown_chunks(info, &got_unknowns)?;

        // Verify the original entry survived.
        let got_unknowns = png.get_unknown_chunks(info);
        if got_unknowns.is_empty() || got_unknowns.len() != 2 {
            err!(
                "pnggetset: unknown_chunks count {}, expected 2 after roundtrip\n",
                got_unknowns.len()
            );
            return Ok(1);
        }
        if got_unknowns[0].name[..4] != *b"teSt"
            || got_unknowns[0].data.len() != TEST_DATA.len()
            || got_unknowns[0].data[..] != TEST_DATA[..]
        {
            err!("pnggetset: unknown chunk 0 corrupted after roundtrip\n");
            return Ok(1);
        }
        Ok(0)
    })
}

/// Memory buffer for PNG I/O without temp files.
const MEM_BUF_SIZE: usize = 4096;

#[derive(Default)]
struct MemBuf {
    data: Vec<u8>,
    len: usize,
    pos: usize,
}

/// Palette sync after gamma correction.
///
/// When info_ptr->palette and png_ptr->palette are separate buffers, in-place gamma correction of png_ptr->palette
/// must be synced back to info_ptr->palette so that png_get_PLTE returns the corrected values.
const PLTE_SYNC_NPALETTE: usize = 4;

const PLTE_SYNC_ORIGINAL: [Color; PLTE_SYNC_NPALETTE] = [
    Color {
        red: 64,
        green: 96,
        blue: 128,
    },
    Color {
        red: 128,
        green: 160,
        blue: 192,
    },
    Color {
        red: 192,
        green: 224,
        blue: 240,
    },
    Color {
        red: 32,
        green: 48,
        blue: 64,
    },
];

/// The write half of `test_plte_palette_sync`.
fn plte_sync_write(png: &mut Png, info: &mut Info, buf: &Rc<RefCell<MemBuf>>) -> Result<()> {
    let wb = Rc::clone(buf);
    // C: pnggetset.c:mem_write
    let mem_write: WriteFn = Box::new(move |png: &mut Png, data: &[u8]| {
        let mut mb = wb.borrow_mut();
        if mb.len + data.len() > MEM_BUF_SIZE {
            return Err(png.error("pnggetset: write overflow"));
        }
        let l = mb.len;
        mb.data[l..l + data.len()].copy_from_slice(data);
        mb.len += data.len();
        Ok(())
    });
    // C: pnggetset.c:mem_flush
    let mem_flush: FlushFn = Box::new(|_png: &mut Png| Ok(()));
    png.set_write_fn(0, Some(mem_write), Some(mem_flush));
    png.set_IHDR(
        info,
        1,
        1,
        8,
        PNG_COLOR_TYPE_PALETTE as i32,
        PNG_INTERLACE_NONE as i32,
        PNG_COMPRESSION_TYPE_BASE as i32,
        PNG_FILTER_TYPE_BASE as i32,
    )?;
    png.set_PLTE(info, &PLTE_SYNC_ORIGINAL, PLTE_SYNC_NPALETTE as i32)?;
    png.set_gAMA(info, 1.0)?;
    png.write_info(info)?;

    let row = [0u8; 1];
    png.write_row(&row)?;
    png.write_end(Some(info))?;
    Ok(())
}

/// The read half of `test_plte_palette_sync`; returns the C `changed` count or an early-failure marker.
fn plte_sync_read(
    png: &mut Png,
    info: &mut Info,
    buf: &Rc<RefCell<MemBuf>>,
    changed: &mut usize,
) -> Result<Option<i32>> {
    let rb = Rc::clone(buf);
    // C: pnggetset.c:mem_read
    let mem_read: ReadFn = Box::new(move |png: &mut Png, out: &mut [u8]| {
        let mut mb = rb.borrow_mut();
        if mb.pos + out.len() > mb.len {
            return Err(png.error("pnggetset: read overflow"));
        }
        let p = mb.pos;
        out.copy_from_slice(&mb.data[p..p + out.len()]);
        mb.pos += out.len();
        Ok(())
    });
    png.set_read_fn(0, Some(mem_read));
    png.read_info(info)?;

    let file_gamma = match png.get_gAMA(info) {
        Some(g) => g,
        None => {
            err!("pnggetset: gAMA chunk not found\n");
            return Ok(Some(1));
        }
    };

    png.set_gamma(2.2, file_gamma)?;
    png.read_update_info(info)?;

    let (got_palette, num_palette) = match png.get_PLTE(info) {
        Some((p, n)) => (p.to_vec(), n),
        None => {
            err!("pnggetset: png_get_PLTE failed after update\n");
            return Ok(Some(1));
        }
    };

    if num_palette != PLTE_SYNC_NPALETTE as i32 {
        err!(
            "pnggetset: palette size {}, expected {}\n",
            num_palette,
            PLTE_SYNC_NPALETTE
        );
        return Ok(Some(1));
    }

    // Every entry must differ from the original after gamma correction (file_gamma=1.0, screen_gamma=2.2).  If the
    // sync was skipped, info_ptr->palette still holds the stale pre-correction values.
    *changed = 0;

    for i in 0..PLTE_SYNC_NPALETTE {
        let g = got_palette.get(i).copied().unwrap_or_default();
        let o = PLTE_SYNC_ORIGINAL[i];
        if g.red != o.red || g.green != o.green || g.blue != o.blue {
            *changed += 1;
        } else {
            err!("pnggetset: palette entry {} NOT gamma-corrected: got {{{}, {}, {}}}, same as original\n", i, g.red as u32, g.green as u32, g.blue as u32);
        }
    }

    let mut row = [0u8; 1];
    png.read_row(Some(&mut row), None)?;
    png.read_end(None)?;
    Ok(None)
}

// C: pnggetset.c:test_plte_palette_sync
fn test_plte_palette_sync() -> i32 {
    // Write a 1x1 palette PNG with gAMA = 1.0 (linear).
    let buf = Rc::new(RefCell::new(MemBuf {
        data: vec![0u8; MEM_BUF_SIZE],
        len: 0,
        pos: 0,
    }));

    let mut png = match Png::create_write_struct(PNG_LIBPNG_VER_STRING, 0, None, None) {
        Some(p) => p,
        None => {
            err!("pnggetset: png_create_write_struct failed\n");
            return 1;
        }
    };
    let mut info = match png.create_info_struct() {
        Some(i) => i,
        None => {
            err!("pnggetset: png_create_info_struct failed\n");
            png.destroy_write_struct(None);
            return 1;
        }
    };
    if plte_sync_write(&mut png, &mut info, &buf).is_err() {
        err!("pnggetset: libpng error in test_plte_palette_sync (write)\n");
        png.destroy_write_struct(Some(&mut info));
        return 1;
    }
    png.destroy_write_struct(Some(&mut info));

    // Read back with gamma correction as the sole transform.
    buf.borrow_mut().pos = 0;

    let mut png = match Png::create_read_struct(PNG_LIBPNG_VER_STRING, 0, None, None) {
        Some(p) => p,
        None => {
            err!("pnggetset: png_create_read_struct failed\n");
            return 1;
        }
    };
    let info = match png.create_info_struct() {
        Some(i) => i,
        None => {
            err!("pnggetset: png_create_info_struct failed\n");
            Png::destroy_read_struct(png, None, None);
            return 1;
        }
    };
    let mut info = info;

    let mut changed = 0usize;
    match plte_sync_read(&mut png, &mut info, &buf, &mut changed) {
        Err(_) => {
            err!("pnggetset: libpng error in test_plte_palette_sync (read)\n");
            Png::destroy_read_struct(png, Some(info), None);
            return 1;
        }
        Ok(Some(rc)) => {
            Png::destroy_read_struct(png, Some(info), None);
            return rc;
        }
        Ok(None) => {}
    }
    Png::destroy_read_struct(png, Some(info), None);

    if changed != PLTE_SYNC_NPALETTE {
        err!(
            "pnggetset: only {} of {} palette entries were gamma-corrected (palette sync failed)\n",
            changed,
            PLTE_SYNC_NPALETTE
        );
        return 1;
    }

    0
}

fn run_test(title: &str, f: fn() -> i32, result: &mut i32) {
    out!("{}", title);
    common::flush_stdout();
    if f() != 0 {
        out!("FAIL\n");
        *result = 1;
    } else {
        out!("PASS\n");
    }
}

// C: pnggetset.c:main
fn main() {
    let mut result = 0;

    run_test(
        "Testing PLTE get-then-set roundtrip... ",
        test_plte_roundtrip,
        &mut result,
    );
    run_test(
        "Testing hIST get-then-set roundtrip... ",
        test_hist_roundtrip,
        &mut result,
    );
    run_test(
        "Testing tRNS get-then-set roundtrip... ",
        test_trns_roundtrip,
        &mut result,
    );
    run_test(
        "Testing tEXt get-then-set roundtrip... ",
        test_text_roundtrip,
        &mut result,
    );
    run_test(
        "Testing sPLT get-then-set roundtrip... ",
        test_splt_roundtrip,
        &mut result,
    );
    run_test(
        "Testing unknown chunks get-then-set roundtrip... ",
        test_unknown_roundtrip,
        &mut result,
    );
    run_test(
        "Testing PLTE sync after gamma correction... ",
        test_plte_palette_sync,
        &mut result,
    );

    common::exit(result);
}
