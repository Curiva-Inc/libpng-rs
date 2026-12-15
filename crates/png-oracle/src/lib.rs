//! The ORIGINAL C libpng 1.6.59 + zlib 1.3.1 (pinned in `oracle/`) compiled by `build.rs` for differential tests
//! (never linked into the port). Four variants ([`Variant`]): default prebuilt `pnglibconf.h` / full-feature
//! `pnglibconf.h`, each scalar or with the architecture's SIMD code. All C symbols are renamed (see `build.rs`).
//!
//! The test API is a *scripted driver*: a case is plain data ([`ReadCase`], [`WriteCase`], [`SimpleReadCase`],
//! [`SimpleWriteCase`]) containing a list of [`Op`]s (one per `png_set_*`-style call, op codes in [`ops`]); the C
//! driver (`csrc/drv*.inc`) executes it against the original library and returns a *transcript* (text lines: every
//! warning/error in order, info fields, per-row hashes, output size/hash...). `png-difftest::exec` runs the same case
//! against `rs-libpng` and produces a transcript in the same format; the two must be byte-identical. Format and the
//! per-op parameter conventions: `docs/difftest.md`.
//!
//! The API of this crate is test-only and uses `unsafe` for the FFI.

#![allow(clippy::missing_safety_doc)]

pub mod zlib;

/// Op codes of `csrc/ops.def` (`OP_EXPAND` ... ), generated.
pub mod ops {
    include!(concat!(env!("OUT_DIR"), "/ops.rs"));
}

// ---- read modes / row variants / flags (mirror of csrc/drv.h) ----
pub const RM_IMAGE: i32 = 0;
pub const RM_ROWS: i32 = 1;
pub const RM_PROG: i32 = 2;
pub const RM_INFO: i32 = 3;
pub const RV_ROW: i64 = 0;
pub const RV_ROW_DISPLAY: i64 = 1;
pub const RV_DISPLAY_ONLY: i64 = 2;
pub const RV_SKIP: i64 = 3;
pub const RV_ROWS: i64 = 4;
pub const RV_IMAGE: i64 = 5;
pub const RF_NO_END: i32 = 1;
pub const RF_END_NULL: i32 = 2;
pub const RF_END_SAME_INFO: i32 = 4;
pub const RF_START_IMAGE: i32 = 8;
pub const RF_VERBOSE: i32 = 16;
pub const RF_NO_UPDATE: i32 = 32;
pub const RF_PROG_ROWS_NULL: i32 = 64;
// ---- write modes / flags ----
pub const WM_ROWS: i32 = 0;
pub const WM_IMAGE: i32 = 1;
pub const WM_PNG: i32 = 2;
pub const WM_ROWS_BULK: i32 = 3;
pub const WF_NO_END: i32 = 1;
pub const WF_END_NULL: i32 = 2;
pub const WF_VERBOSE: i32 = 4;
pub const WF_NO_IHDR: i32 = 8;
pub const WF_INFO_AS_END: i32 = 16;

/// One scripted operation: `code` (an `ops::OP_*`), up to 10 integer and 10 double arguments and byte-string blobs.
#[derive(Clone, Debug, Default)]
pub struct Op {
    pub code: i32,
    pub i: [i64; 10],
    pub d: [f64; 10],
    pub blobs: Vec<Vec<u8>>,
}

impl Op {
    pub fn new(code: i32) -> Op {
        Op {
            code,
            ..Default::default()
        }
    }
    /// Sets `i[0..vals.len()]`.
    pub fn ints(mut self, vals: &[i64]) -> Op {
        self.i[..vals.len()].copy_from_slice(vals);
        self
    }
    /// Sets `d[0..vals.len()]`.
    pub fn dbls(mut self, vals: &[f64]) -> Op {
        self.d[..vals.len()].copy_from_slice(vals);
        self
    }
    pub fn blob(mut self, b: impl Into<Vec<u8>>) -> Op {
        self.blobs.push(b.into());
        self
    }
}

/// Sequential or progressive read of `data`.
#[derive(Clone, Debug, Default)]
pub struct ReadCase {
    pub data: Vec<u8>,
    /// `RM_*`
    pub mode: i32,
    /// `RF_*`
    pub flags: i32,
    /// RM_IMAGE: transforms; RM_ROWS: `RV_*`; RM_PROG: bytes per `png_process_data` call (0 = all at once)
    pub arg: i64,
    /// RM_ROWS with RV_ROWS: rows per call (low 16 bits), bit 16: also pass display rows
    pub arg2: i64,
    /// signature bytes "already read" by the application
    pub sig_skip: i32,
    /// ops before `png_read_info`
    pub pre: Vec<Op>,
    /// ops after `png_read_info`, before `png_read_update_info` (transforms; run in the info callback when progressive)
    pub post: Vec<Op>,
}

/// Write of an image. `pix` holds `height` rows of `row_stride` bytes (rows are copied; short data is zero padded).
#[derive(Clone, Debug, Default)]
pub struct WriteCase {
    pub width: u32,
    pub height: u32,
    pub color_type: i32,
    pub bit_depth: i32,
    pub interlace: i32,
    pub compression: i32,
    pub filter: i32,
    /// `WM_*`
    pub mode: i32,
    /// `WF_*`
    pub flags: i32,
    /// WM_PNG: transforms; WM_ROWS_BULK: rows per `png_write_rows` call
    pub arg: i64,
    pub pix: Vec<u8>,
    pub row_stride: usize,
    /// png_struct set-up before `png_set_IHDR`
    pub png_ops: Vec<Op>,
    /// info_ptr set-up before `png_write_info`
    pub info_ops: Vec<Op>,
    /// after `png_write_info`
    pub after_ops: Vec<Op>,
    /// `i[0]` = apply after that many rows have been written (counted across passes)
    pub row_ops: Vec<Op>,
    /// end_info set-up before `png_write_end`
    pub end_ops: Vec<Op>,
}

#[derive(Clone, Debug, Default)]
pub struct WriteResult {
    pub trace: String,
    pub bytes: Vec<u8>,
}

/// Simplified API read (`png_image_begin_read_*` / `png_image_finish_read`).
#[derive(Clone, Debug, Default)]
pub struct SimpleReadCase {
    pub data: Vec<u8>,
    /// `0xFFFF_FFFF`: keep the native format
    pub format: u32,
    /// `0xFFFF_FFFF`: leave `image.flags`
    pub set_flags: u32,
    pub bg_mode: i32,
    pub bg: [u8; 3],
    /// 0: row_stride 0, 1: tight, 2: negative, 3: padded
    pub stride_mode: i32,
    pub version_bad: i32,
    pub no_colormap: i32,
    pub two_pass: i32,
    pub verbose: i32,
    /// 0: memory, 1: stdio
    pub source: i32,
}

/// Simplified API write (`png_image_write_to_memory` / `_to_stdio`).
#[derive(Clone, Debug, Default)]
pub struct SimpleWriteCase {
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub flags: u32,
    pub colormap_entries: u32,
    pub convert_to_8bit: i32,
    pub stride_mode: i32,
    /// 0: size then write; 1: buffer one byte too small; 2: count only (NULL memory)
    pub mem_mode: i32,
    pub version_bad: i32,
    /// 0: memory, 1: stdio
    pub api: i32,
    pub buffer: Vec<u8>,
    pub colormap: Option<Vec<u8>>,
}

/// The four builds of the C original.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Variant {
    /// default prebuilt `pnglibconf.h`, scalar
    Default,
    /// full-feature `pnglibconf.h` (every default-off option on), scalar
    Full,
    /// default config + the architecture's filter/palette SIMD code (NEON / SSE2; same as `Default` elsewhere)
    DefaultSimd,
    /// full config + SIMD
    FullSimd,
}

impl Variant {
    pub const ALL: [Variant; 4] = [
        Variant::Default,
        Variant::Full,
        Variant::DefaultSimd,
        Variant::FullSimd,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Variant::Default => "default",
            Variant::Full => "full",
            Variant::DefaultSimd => "default-simd",
            Variant::FullSimd => "full-simd",
        }
    }
    pub fn is_full(self) -> bool {
        matches!(self, Variant::Full | Variant::FullSimd)
    }
    pub fn is_simd(self) -> bool {
        matches!(self, Variant::DefaultSimd | Variant::FullSimd)
    }
    /// The scalar oracle variant matching the cargo feature `full-config` of `rs-libpng` (callers pass their own cfg).
    pub fn for_config(full: bool) -> Variant {
        if full {
            Variant::Full
        } else {
            Variant::Default
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// FFI
// ---------------------------------------------------------------------------------------------------------------

#[repr(C)]
struct CBlob {
    p: *const u8,
    n: usize,
}

#[repr(C)]
struct COp {
    code: i32,
    nblobs: i32,
    i: [i64; 10],
    d: [f64; 10],
    blobs: *const CBlob,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct COps {
    ops: *const COp,
    n: usize,
}

#[repr(C)]
pub(crate) struct CReadCase {
    data: *const u8,
    len: usize,
    mode: i32,
    flags: i32,
    arg: i64,
    arg2: i64,
    sig_skip: i32,
    pre: COps,
    post: COps,
}

#[repr(C)]
pub(crate) struct CWriteCase {
    width: u32,
    height: u32,
    color_type: i32,
    bit_depth: i32,
    interlace: i32,
    compression: i32,
    filter: i32,
    mode: i32,
    flags: i32,
    arg: i64,
    pix: *const u8,
    pix_len: usize,
    row_stride: usize,
    png_ops: COps,
    info_ops: COps,
    after_ops: COps,
    row_ops: COps,
    end_ops: COps,
}

#[repr(C)]
pub(crate) struct CSimpleRead {
    data: *const u8,
    len: usize,
    format: u32,
    set_flags: u32,
    bg_mode: i32,
    bg: [u8; 3],
    stride_mode: i32,
    version_bad: i32,
    no_colormap: i32,
    two_pass: i32,
    verbose: i32,
    source: i32,
}

#[repr(C)]
pub(crate) struct CSimpleWrite {
    width: u32,
    height: u32,
    format: u32,
    flags: u32,
    colormap_entries: u32,
    convert_to_8bit: i32,
    stride_mode: i32,
    mem_mode: i32,
    version_bad: i32,
    api: i32,
    buffer: *const u8,
    buffer_len: usize,
    colormap: *const u8,
    colormap_len: usize,
}

mod ffi {
    use super::*;
    include!(concat!(env!("OUT_DIR"), "/ffi.rs"));
}

/// Owns the C-side arrays of a list of ops for the duration of one call.
struct OpsHolder {
    ops: Vec<COp>,
    _blobs: Vec<Vec<CBlob>>,
}

impl OpsHolder {
    fn new(ops: &[Op]) -> OpsHolder {
        let blobs: Vec<Vec<CBlob>> = ops
            .iter()
            .map(|o| {
                o.blobs
                    .iter()
                    .map(|b| CBlob {
                        p: b.as_ptr(),
                        n: b.len(),
                    })
                    .collect()
            })
            .collect();
        let cops = ops
            .iter()
            .zip(blobs.iter())
            .map(|(o, b)| COp {
                code: o.code,
                nblobs: b.len() as i32,
                i: o.i,
                d: o.d,
                blobs: b.as_ptr(),
            })
            .collect();
        OpsHolder {
            ops: cops,
            _blobs: blobs,
        }
    }
    fn c(&self) -> COps {
        COps {
            ops: self.ops.as_ptr(),
            n: self.ops.len(),
        }
    }
}

unsafe fn take_string(p: *mut u8, n: usize) -> String {
    let s = String::from_utf8_lossy(std::slice::from_raw_parts(p, n)).into_owned();
    libc::free(p as *mut libc::c_void);
    s
}

unsafe fn take_bytes(p: *mut u8, n: usize) -> Vec<u8> {
    let v = std::slice::from_raw_parts(p, n).to_vec();
    libc::free(p as *mut libc::c_void);
    v
}

/// Runs a sequential/progressive read session of the original and returns its transcript.
pub fn read_session(v: Variant, case: &ReadCase) -> String {
    let pre = OpsHolder::new(&case.pre);
    let post = OpsHolder::new(&case.post);
    let c = CReadCase {
        data: case.data.as_ptr(),
        len: case.data.len(),
        mode: case.mode,
        flags: case.flags,
        arg: case.arg,
        arg2: case.arg2,
        sig_skip: case.sig_skip,
        pre: pre.c(),
        post: post.c(),
    };
    let mut n = 0usize;
    unsafe {
        let p = match v {
            Variant::Default => ffi::v_d::drv_d_read(&c, &mut n),
            Variant::Full => ffi::v_f::drv_f_read(&c, &mut n),
            Variant::DefaultSimd => ffi::v_ds::drv_ds_read(&c, &mut n),
            Variant::FullSimd => ffi::v_fs::drv_fs_read(&c, &mut n),
        };
        take_string(p, n)
    }
}

/// Runs a write session of the original: transcript plus the bytes it wrote.
pub fn write_session(v: Variant, case: &WriteCase) -> WriteResult {
    let h: Vec<OpsHolder> = [
        &case.png_ops,
        &case.info_ops,
        &case.after_ops,
        &case.row_ops,
        &case.end_ops,
    ]
    .iter()
    .map(|o| OpsHolder::new(o))
    .collect();
    let c = CWriteCase {
        width: case.width,
        height: case.height,
        color_type: case.color_type,
        bit_depth: case.bit_depth,
        interlace: case.interlace,
        compression: case.compression,
        filter: case.filter,
        mode: case.mode,
        flags: case.flags,
        arg: case.arg,
        pix: case.pix.as_ptr(),
        pix_len: case.pix.len(),
        row_stride: case.row_stride,
        png_ops: h[0].c(),
        info_ops: h[1].c(),
        after_ops: h[2].c(),
        row_ops: h[3].c(),
        end_ops: h[4].c(),
    };
    let (mut tl, mut bl) = (0usize, 0usize);
    let mut bp: *mut u8 = std::ptr::null_mut();
    unsafe {
        let t = match v {
            Variant::Default => ffi::v_d::drv_d_write(&c, &mut tl, &mut bp, &mut bl),
            Variant::Full => ffi::v_f::drv_f_write(&c, &mut tl, &mut bp, &mut bl),
            Variant::DefaultSimd => ffi::v_ds::drv_ds_write(&c, &mut tl, &mut bp, &mut bl),
            Variant::FullSimd => ffi::v_fs::drv_fs_write(&c, &mut tl, &mut bp, &mut bl),
        };
        WriteResult {
            trace: take_string(t, tl),
            bytes: take_bytes(bp, bl),
        }
    }
}

/// Simplified-API read session of the original; transcript.
pub fn simple_read(v: Variant, case: &SimpleReadCase) -> String {
    let c = CSimpleRead {
        data: case.data.as_ptr(),
        len: case.data.len(),
        format: case.format,
        set_flags: case.set_flags,
        bg_mode: case.bg_mode,
        bg: case.bg,
        stride_mode: case.stride_mode,
        version_bad: case.version_bad,
        no_colormap: case.no_colormap,
        two_pass: case.two_pass,
        verbose: case.verbose,
        source: case.source,
    };
    let mut n = 0usize;
    unsafe {
        let p = match v {
            Variant::Default => ffi::v_d::drv_d_sread(&c, &mut n),
            Variant::Full => ffi::v_f::drv_f_sread(&c, &mut n),
            Variant::DefaultSimd => ffi::v_ds::drv_ds_sread(&c, &mut n),
            Variant::FullSimd => ffi::v_fs::drv_fs_sread(&c, &mut n),
        };
        take_string(p, n)
    }
}

/// Simplified-API write session of the original: transcript plus the bytes written.
pub fn simple_write(v: Variant, case: &SimpleWriteCase) -> WriteResult {
    let c = CSimpleWrite {
        width: case.width,
        height: case.height,
        format: case.format,
        flags: case.flags,
        colormap_entries: case.colormap_entries,
        convert_to_8bit: case.convert_to_8bit,
        stride_mode: case.stride_mode,
        mem_mode: case.mem_mode,
        version_bad: case.version_bad,
        api: case.api,
        buffer: case.buffer.as_ptr(),
        buffer_len: case.buffer.len(),
        colormap: case
            .colormap
            .as_ref()
            .map_or(std::ptr::null(), |c| c.as_ptr()),
        colormap_len: case.colormap.as_ref().map_or(0, |c| c.len()),
    };
    let (mut tl, mut bl) = (0usize, 0usize);
    let mut bp: *mut u8 = std::ptr::null_mut();
    unsafe {
        let t = match v {
            Variant::Default => ffi::v_d::drv_d_swrite(&c, &mut tl, &mut bp, &mut bl),
            Variant::Full => ffi::v_f::drv_f_swrite(&c, &mut tl, &mut bp, &mut bl),
            Variant::DefaultSimd => ffi::v_ds::drv_ds_swrite(&c, &mut tl, &mut bp, &mut bl),
            Variant::FullSimd => ffi::v_fs::drv_fs_swrite(&c, &mut tl, &mut bp, &mut bl),
        };
        WriteResult {
            trace: take_string(t, tl),
            bytes: take_bytes(bp, bl),
        }
    }
}
