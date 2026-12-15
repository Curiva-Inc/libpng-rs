//! pngwio.c: write-side I/O. Owner: worker "wutil".
use crate::types::*;

impl Png {
    /// `png_write_data`: hand `data` to the installed write callback.
    // C: pngwio.c:png_write_data
    pub fn write_data(&mut self, data: &[u8]) -> Result<()> {
        match self.write_data_fn.take() {
            Some(mut f) => {
                let r = f(self, data);
                // restore the callback unless it replaced itself
                if self.write_data_fn.is_none() {
                    self.write_data_fn = Some(f);
                }
                r
            }
            None => Err(self.error("Call to NULL write function")),
        }
    }

    /// `png_default_write_data`: the default write callback; writes to the writer installed by
    /// [`Png::init_io_write`] ("Write Error" when the writer fails or there is none).
    // C: pngwio.c:png_default_write_data
    pub fn default_write_data(&mut self, data: &[u8]) -> Result<()> {
        let ok = match self.wr.writer.as_mut() {
            Some(w) => w.write_all(data).is_ok(),
            None => false,
        };
        if !ok {
            return Err(self.error("Write Error"));
        }
        Ok(())
    }

    /// `png_flush`: call the output flush callback, if any.
    // C: pngwio.c:png_flush
    pub fn flush(&mut self) -> Result<()> {
        if let Some(mut f) = self.output_flush_fn.take() {
            let r = f(self);
            if self.output_flush_fn.is_none() {
                self.output_flush_fn = Some(f);
            }
            return r;
        }
        Ok(())
    }

    /// `png_default_flush`: flush the writer installed by [`Png::init_io_write`].
    // C: pngwio.c:png_default_flush
    pub fn default_flush(&mut self) -> Result<()> {
        if let Some(w) = self.wr.writer.as_mut() {
            // fflush(): its result is ignored by the C
            let _ = w.flush();
        }
        Ok(())
    }

    /// `png_set_write_fn`: `None` selects the default write / flush callbacks (as the C does with
    /// `png_default_write_data` / `png_default_flush`).
    // C: pngwio.c:png_set_write_fn
    pub fn set_write_fn(
        &mut self,
        io_ptr: usize,
        write_data_fn: Option<WriteFn>,
        output_flush_fn: Option<FlushFn>,
    ) {
        self.io_ptr = io_ptr;

        self.write_data_fn = match write_data_fn {
            Some(f) => Some(f),
            None => Some(Box::new(|png: &mut Png, data: &[u8]| {
                png.default_write_data(data)
            })),
        };

        self.output_flush_fn = match output_flush_fn {
            Some(f) => Some(f),
            None => Some(Box::new(|png: &mut Png| png.default_flush())),
        };

        // It is an error to read while writing a png file
        if self.read_data_fn.is_some() {
            self.read_data_fn = None;
            self.warning("Can't set both read_data_fn and write_data_fn in the same structure");
        }
    }

    /// Pure-Rust convenience for `png_init_io` on a write struct: the default write/flush callbacks write to `writer`.
    /// Callbacks already installed by `png_set_write_fn` are kept; missing ones become the defaults.
    // C: pngwio.c:png_default_write_data (png_init_io + FILE* analogue)
    pub fn init_io_write(&mut self, writer: Box<dyn std::io::Write>) {
        self.wr.writer = Some(writer);
        if self.write_data_fn.is_none() {
            self.write_data_fn = Some(Box::new(|png: &mut Png, data: &[u8]| {
                png.default_write_data(data)
            }));
        }
        if self.output_flush_fn.is_none() {
            self.output_flush_fn = Some(Box::new(|png: &mut Png| png.default_flush()));
        }
    }
}
