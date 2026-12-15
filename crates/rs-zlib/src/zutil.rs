// C: zutil.h / zutil.c (internal constants and the error message table shared by deflate and inflate).

pub const MIN_MATCH: usize = 3;
pub const MAX_MATCH: usize = 258;
pub const STORED_BLOCK: i32 = 0;
pub const STATIC_TREES: i32 = 1;
pub const DYN_TREES: i32 = 2;
/// preset dictionary flag in zlib header
pub const PRESET_DICT: u32 = 0x20;
/// OS_CODE of a Unix build (what the oracle's gzip header writes)
pub const OS_CODE: u8 = 3;

// C: zutil.c:z_errmsg
const Z_ERRMSG: [&str; 10] = [
    "need dictionary",      // Z_NEED_DICT       2
    "stream end",           // Z_STREAM_END      1
    "",                     // Z_OK              0
    "file error",           // Z_ERRNO         (-1)
    "stream error",         // Z_STREAM_ERROR  (-2)
    "data error",           // Z_DATA_ERROR    (-3)
    "insufficient memory",  // Z_MEM_ERROR     (-4)
    "buffer error",         // Z_BUF_ERROR     (-5)
    "incompatible version", // Z_VERSION_ERROR (-6)
    "",
];

/// C: `ERR_MSG(err)` = `z_errmsg[Z_NEED_DICT - err]`
pub fn err_msg(err: i32) -> &'static str {
    // out-of-range codes are undefined behaviour in C (an out-of-bounds read); here they map to "" and `2 - err`
    // cannot overflow
    match 2i32.checked_sub(err) {
        Some(i) if i >= 0 => Z_ERRMSG.get(i as usize).copied().unwrap_or(""),
        _ => "",
    }
}

/// C: `zlibVersion()`
pub const ZLIB_VERSION: &str = "1.3.1";

/// C: zutil.c:zlibVersion
pub fn zlib_version() -> &'static str {
    ZLIB_VERSION
}

/// C: zutil.c:zlibCompileFlags for the reference build on LP64 (4-byte uInt, 8-byte uLong / pointers / z_off_t,
/// no debug/asm/`NO_*` options): the size codes only.
pub fn zlib_compile_flags() -> u64 {
    1 | (2 << 2) | (2 << 4) | (2 << 6)
}

/// C: zutil.c:zError
pub fn z_error(err: i32) -> &'static str {
    err_msg(err)
}
