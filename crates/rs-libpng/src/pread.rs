//! pngpread.c: the progressive reader. Owner: worker "pread".
use crate::types::*;

/// Worker-owned extra `png_struct` state.
#[derive(Default)]
pub struct ProgState {}
