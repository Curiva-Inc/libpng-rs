//! pngrio.c: read-side I/O.
// C: pngrio.c

use crate::types::*;

impl Png {
    /// `png_read_data`: fills `data` through the installed read callback; "Call to NULL read function" when none.
    // C: pngrio.c:png_read_data
    pub fn read_data(&mut self, data: &mut [u8]) -> Result<()> {
        let _ = data;
        todo!()
    }

    /// `png_set_read_fn`: `None` installs the default reader (`png_default_read_data`, which needs a stream and fails
    /// with "Read Error" when none was provided via [`Png::init_io_read`]).
    // C: pngrio.c:png_set_read_fn
    pub fn set_read_fn(&mut self, io_ptr: usize, read_data_fn: Option<ReadFn>) {
        let _ = (io_ptr, read_data_fn);
        todo!()
    }

    /// Rust helper: read from any `std::io::Read` the way `png_default_read_data` reads from a `FILE*` (a short
    /// read is the error "Read Error").
    // C: pngrio.c:png_default_read_data
    pub fn init_io_read(&mut self, reader: Box<dyn std::io::Read>) {
        let _ = reader;
        todo!()
    }
}
