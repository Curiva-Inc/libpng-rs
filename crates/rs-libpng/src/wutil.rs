//! pngwutil.c: chunk writers, row filtering, deflate driver. Owner: worker "write".
use crate::types::*;

/// Worker-owned extra `png_struct` state.
#[derive(Default)]
pub struct WriteState {}
