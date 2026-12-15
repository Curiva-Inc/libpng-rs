//! pngrio.c: read-side I/O.
// C: pngrio.c

use crate::types::*;

/// `png_default_read_data` without a stream: `fread` on a FILE that cannot deliver the bytes is the error
/// "Read Error". (With a stream, [`Png::init_io_read`] installs a reader that behaves like `fread`.)
// C: pngrio.c:png_default_read_data
fn default_read_data(png: &mut Png, data: &mut [u8]) -> Result<()> {
    if data.is_empty() {
        return Ok(());
    }
    Err(png.error("Read Error"))
}

impl Png {
    /// `png_read_data`: fills `data` through the installed read callback; "Call to NULL read function" when none.
    // C: pngrio.c:png_read_data
    pub fn read_data(&mut self, data: &mut [u8]) -> Result<()> {
        match self.read_data_fn.take() {
            Some(mut f) => {
                let r = f(self, data);
                // The callback may have installed a replacement through png_set_read_fn(); keep that one.
                if self.read_data_fn.is_none() {
                    self.read_data_fn = Some(f);
                }
                r
            }
            None => Err(self.error("Call to NULL read function")),
        }
    }

    /// `png_set_read_fn`: `None` installs the default reader (`png_default_read_data`, which needs a stream and fails
    /// with "Read Error" when none was provided via [`Png::init_io_read`]).
    // C: pngrio.c:png_set_read_fn
    pub fn set_read_fn(&mut self, io_ptr: usize, read_data_fn: Option<ReadFn>) {
        self.io_ptr = io_ptr;

        self.read_data_fn = match read_data_fn {
            Some(f) => Some(f),
            None => Some(Box::new(default_read_data)),
        };

        // It is an error to write to a read device.
        if self.write_data_fn.is_some() {
            self.write_data_fn = None;
            self.warning("Can't set both read_data_fn and write_data_fn in the same structure");
        }

        self.output_flush_fn = None;
    }

    /// Rust helper: read from any `std::io::Read` the way `png_default_read_data` reads from a `FILE*`: `fread`
    /// semantics (keep reading until the request is satisfied or the stream ends/fails); a short read is the error
    /// "Read Error". Installs the reader through [`Png::set_read_fn`] (so the write-function warning and the flush
    /// reset apply); `io_ptr` is left as it is.
    // C: pngrio.c:png_default_read_data
    pub fn init_io_read(&mut self, reader: Box<dyn std::io::Read>) {
        let mut reader = reader;
        let f: ReadFn = Box::new(move |png: &mut Png, data: &mut [u8]| -> Result<()> {
            let length = data.len();
            let mut check = 0usize;
            while check < length {
                match reader.read(&mut data[check..]) {
                    Ok(0) => break,
                    Ok(n) => check += n,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            if check != length {
                return Err(png.error("Read Error"));
            }
            Ok(())
        });
        let io_ptr = self.io_ptr;
        self.set_read_fn(io_ptr, Some(f));
    }
}
