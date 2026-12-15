//! pngtrans.c: transforms shared by read and write (swap, invert, bgr, packing, shift, interlace, filler, user transform info).
//! Owner: worker "rtran".
use crate::types::*;

/// Worker-owned extra `png_struct` state.
#[derive(Default)]
pub struct TransState {}
