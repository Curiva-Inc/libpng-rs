//! pngrutil.c row side: IDAT reading (`png_read_IDAT_data`), `png_read_filter_row` (scalar), `png_read_start_row`, `png_read_finish_row`,
//! `png_combine_row`, `png_do_read_interlace`, `png_read_finish_IDAT`. Owner: worker "read".
use crate::types::*;

/// Worker-owned extra `png_struct` state.
#[derive(Default)]
pub struct RrowState {}
