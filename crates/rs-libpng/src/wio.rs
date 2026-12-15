//! pngwio.c: write-side I/O. Owner: worker "wutil".
use crate::types::*;

impl Png {
    /// `png_write_data`: hand `data` to the installed write callback.
    // C: pngwio.c:png_write_data
    pub fn write_data(&mut self, data: &[u8]) -> Result<()> {
        let _ = data;
        todo!()
    }

    /// `png_default_write_data`: the default write callback; writes to the writer installed by
    /// [`Png::init_io_write`] ("Write Error" when the writer fails or there is none).
    // C: pngwio.c:png_default_write_data
    pub fn default_write_data(&mut self, data: &[u8]) -> Result<()> {
        let _ = data;
        todo!()
    }

    /// `png_flush`: call the output flush callback, if any.
    // C: pngwio.c:png_flush
    pub fn flush(&mut self) -> Result<()> {
        todo!()
    }

    /// `png_default_flush`: flush the writer installed by [`Png::init_io_write`].
    // C: pngwio.c:png_default_flush
    pub fn default_flush(&mut self) -> Result<()> {
        todo!()
    }

    /// `png_set_write_fn`: `None` selects the default write / flush callbacks (as the C does with
    /// `png_default_write_data` / `png_default_flush`).
    // C: pngwio.c:png_set_write_fn
    pub fn set_write_fn(&mut self, io_ptr: usize, write_data_fn: Option<WriteFn>, output_flush_fn: Option<FlushFn>) {
        let _ = (io_ptr, write_data_fn, output_flush_fn);
        todo!()
    }

    /// Pure-Rust convenience for `png_init_io` on a write struct: the default write/flush callbacks write to `writer`.
    // C: pngwio.c:png_default_write_data (png_init_io + FILE* analogue)
    pub fn init_io_write(&mut self, writer: Box<dyn std::io::Write>) {
        let _ = writer;
        todo!()
    }
}
