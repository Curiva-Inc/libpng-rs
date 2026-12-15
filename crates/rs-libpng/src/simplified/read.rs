//! png_image_begin_read_*, png_image_finish_read, colormaps, sRGB conversions (pngread.c, from
//! `PNG_SIMPLIFIED_READ_SUPPORTED` to the end). Owner: worker "simpread".
// C: pngread.c (simplified read)

use super::*;
use crate::types::*;

impl Image {
    /// `png_image_begin_read_from_memory`
    // C: pngread.c:png_image_begin_read_from_memory
    pub fn begin_read_from_memory(&mut self, data: &[u8]) -> bool {
        let _ = data;
        todo!()
    }

    /// `png_image_begin_read_from_stdio`: read from any `Read` (the reader is owned by the image from here on).
    // C: pngread.c:png_image_begin_read_from_stdio
    pub fn begin_read_from_reader<R: std::io::Read + 'static>(&mut self, reader: R) -> bool {
        let _ = reader;
        todo!()
    }

    /// `png_image_begin_read_from_file`
    // C: pngread.c:png_image_begin_read_from_file
    pub fn begin_read_from_file(&mut self, file_name: &std::path::Path) -> bool {
        let _ = file_name;
        todo!()
    }

    /// `png_image_finish_read` without a background colour.
    pub fn finish_read(
        &mut self,
        buffer: &mut [u8],
        row_stride: i32,
        colormap: Option<&mut [u8]>,
    ) -> bool {
        self.finish_read_with_background(None, buffer, row_stride, colormap)
    }

    /// `png_image_finish_read`.
    // C: pngread.c:png_image_finish_read
    pub fn finish_read_with_background(
        &mut self,
        background: Option<Color>,
        buffer: &mut [u8],
        row_stride: i32,
        colormap: Option<&mut [u8]>,
    ) -> bool {
        let _ = (background, buffer, row_stride, colormap);
        todo!()
    }
}
