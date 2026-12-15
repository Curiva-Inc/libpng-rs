//! Raw access to the flat C shim over the ORIGINAL zlib 1.3.1 (`csrc/orc_zlib.c`, symbols `orcz_*`; zlib's own symbols
//! are renamed `oz_*`). Test-only; safe wrappers can be layered on top by the callers that need them.

#![allow(clippy::missing_safety_doc)]

extern "C" {
    pub fn orcz_zlib_version() -> *const std::os::raw::c_char;
    pub fn orcz_crc32(
        crc: std::os::raw::c_ulong,
        d: *const u8,
        n: std::os::raw::c_uint,
    ) -> std::os::raw::c_ulong;
    pub fn orcz_adler32(
        a: std::os::raw::c_ulong,
        d: *const u8,
        n: std::os::raw::c_uint,
    ) -> std::os::raw::c_ulong;
}
