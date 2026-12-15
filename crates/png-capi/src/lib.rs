//! C ABI over `rs-libpng`: exports every function declared in the original `png.h` (libpng 1.6.59) so libpng's own C
//! programs can be compiled unchanged against the original headers and linked to this library (`crate-type`
//! `staticlib`/`cdylib`).  The headers live in `include/{default,full}/` (the original `png.h` / `pngconf.h` plus the
//! two `pnglibconf.h` variants).
//!
//! # Layers
//!
//! * `png_structp` points to a [`handles::PngS`] whose first field is the Rust [`rs_libpng::Png`]; `png_infop` points
//!   to an [`handles::InfoS`] whose first field is the Rust [`rs_libpng::Info`].  When the application supplies
//!   `malloc_fn`/`free_fn` (`png_create_*_struct_2`), those wrappers are allocated through it, like the C library.
//! * Every exported function is `extern "C"`, runs the core inside `catch_unwind`, drops every local that has a
//!   destructor and only then raises a pending error with the shim's `png_rs_raise` (a `longjmp` to the application's
//!   `jmp_buf`, `abort()` when none is installed).  See PORTING.md "setjmp / longjmp contract" and `csrc/png_rs_shim.c`.
//! * User callbacks are called through the shim's `png_rs_call_*` wrappers (see [`callbacks`]).
//! * Getters that return pointers into the info (`png_get_text`, `png_get_PLTE`, ...) hand out pointers into a lazily
//!   built C-layout view ([`handles::View`]) that stays valid until the info is modified or destroyed.
//!
//! All `unsafe` in this crate is FFI: raw pointers received from C are dereferenced after the NULL checks the C
//! library performs; the invariants are the C API contract (valid handles, buffers of the documented size).
#![allow(
    non_camel_case_types,
    non_snake_case,
    non_upper_case_globals,
    clippy::missing_safety_doc,
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::not_unsafe_ptr_arg_deref
)]

pub mod callbacks;
pub mod create;
pub mod errors;
pub mod ffi;
pub mod handles;
pub mod info_get;
pub mod info_set;
pub mod io;
pub mod mem;
pub mod misc;
pub mod progressive;
pub mod read;
pub mod shim;
pub mod simplified;
pub mod transforms;
pub mod util;
pub mod write;
