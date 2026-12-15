//! pngread.c (non-simplified): `png_read_info`, `png_read_row(s)`, `png_read_image`, `png_read_end`, `png_read_png`, ... Owner: worker "read".
use crate::consts::*;
use crate::types::*;

impl Png {
    /// `png_create_read_struct`
    // C: pngread.c:png_create_read_struct
    pub fn create_read_struct(
        user_png_ver: &str,
        error_ptr: usize,
        error_fn: Option<ErrorFn>,
        warn_fn: Option<WarnFn>,
    ) -> Option<Png> {
        Png::create_read_struct_2(user_png_ver, error_ptr, error_fn, warn_fn, 0)
    }

    /// `png_create_read_struct_2` (the malloc/free callbacks are the C-ABI crate's business; `mem_ptr` is the token).
    // C: pngread.c:png_create_read_struct_2
    pub fn create_read_struct_2(
        user_png_ver: &str,
        error_ptr: usize,
        error_fn: Option<ErrorFn>,
        warn_fn: Option<WarnFn>,
        mem_ptr: usize,
    ) -> Option<Png> {
        let _ = (user_png_ver, error_ptr, error_fn, warn_fn, mem_ptr);
        todo!()
    }

    /// `png_read_info`
    // C: pngread.c:png_read_info
    pub fn read_info(&mut self, info: &mut Info) -> Result<()> {
        let _ = info;
        todo!()
    }

    /// `png_read_update_info`
    // C: pngread.c:png_read_update_info
    pub fn read_update_info(&mut self, info: &mut Info) -> Result<()> {
        let _ = info;
        todo!()
    }

    /// `png_start_read_image`
    // C: pngread.c:png_start_read_image
    pub fn start_read_image(&mut self) -> Result<()> {
        todo!()
    }

    /// `png_read_row(png_ptr, row, dsp_row)`; `None` is NULL.
    // C: pngread.c:png_read_row
    pub fn read_row(&mut self, row: Option<&mut [u8]>, dsp_row: Option<&mut [u8]>) -> Result<()> {
        let _ = (row, dsp_row);
        todo!()
    }

    /// `png_read_rows(png_ptr, row, display_row, num_rows)`
    // C: pngread.c:png_read_rows
    pub fn read_rows(
        &mut self,
        row: Option<&mut [&mut [u8]]>,
        display_row: Option<&mut [&mut [u8]]>,
        num_rows: u32,
    ) -> Result<()> {
        let _ = (row, display_row, num_rows);
        todo!()
    }

    /// `png_read_image(png_ptr, image)`
    // C: pngread.c:png_read_image
    pub fn read_image(&mut self, image: &mut [&mut [u8]]) -> Result<()> {
        let _ = image;
        todo!()
    }

    /// `png_read_end(png_ptr, info_ptr)`; `None` is a NULL `info_ptr`.
    // C: pngread.c:png_read_end
    pub fn read_end(&mut self, info: Option<&mut Info>) -> Result<()> {
        let _ = info;
        todo!()
    }

    /// `png_read_destroy`
    // C: pngread.c:png_read_destroy
    pub fn read_destroy(&mut self) {
        todo!()
    }

    /// `png_destroy_read_struct`: consumes everything (Rust drop frees the memory).
    // C: pngread.c:png_destroy_read_struct
    pub fn destroy_read_struct(png: Png, info: Option<Info>, end_info: Option<Info>) {
        let _ = (png, info, end_info);
        todo!()
    }

    /// `png_set_read_status_fn`
    // C: pngread.c:png_set_read_status_fn
    pub fn set_read_status_fn(&mut self, read_row_fn: Option<StatusFn>) {
        self.read_row_fn = read_row_fn;
    }

    /// `png_read_png(png_ptr, info_ptr, transforms, params)` (`params` is unused by C)
    // C: pngread.c:png_read_png
    pub fn read_png(&mut self, info: &mut Info, transforms: i32) -> Result<()> {
        let _ = (info, transforms);
        todo!()
    }
}

#[allow(dead_code)]
const _: u32 = PNG_HAVE_IDAT;
