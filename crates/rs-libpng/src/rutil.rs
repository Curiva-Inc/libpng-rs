//! pngrutil.c: chunk handlers, row reading/unfiltering, IDAT inflate. Owner: worker "rutil".
use crate::types::*;

/// Worker-owned extra `png_struct` state.
#[derive(Default)]
pub struct ReadState {}
