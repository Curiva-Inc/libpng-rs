// Port of zlib 1.3.1 gzlib.c, gzread.c, gzwrite.c, gzclose.c (Copyright (C) 2004-2024 Mark Adler; zlib licence, see
// LICENSE). The gz* file API over any `GzIo` (std::fs::File, any `Read + Write + Seek`, `ReadOnly`/`WriteOnly`
// wrappers for pipes). The C `gzFile` is a `GzFile`; every `gzXXX(file, ...)` is a method.
use std::io;

pub const GZ_NONE: i32 = 0;
pub const GZ_READ: i32 = 7247;
pub const GZ_WRITE: i32 = 31153;
pub const GZ_APPEND: i32 = 1;
pub const GZBUFSIZE: u32 = 8192;
pub const SEEK_SET: i32 = 0;
pub const SEEK_CUR: i32 = 1;

/// The file descriptor of the C: `read`/`write`/`lseek` on it. Errors carry the OS error (for `strerror` text).
pub trait GzIo {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize>;
    fn write(&mut self, buf: &[u8]) -> io::Result<usize>;
    fn seek(&mut self, pos: io::SeekFrom) -> io::Result<u64>;
}

/// A readable-only stream (e.g. stdin): writes fail with EBADF, seeks with ESPIPE (as `read`-only pipe fds do).
pub struct ReadOnly<R>(pub R);
/// A writable-only stream (e.g. stdout): reads fail with EBADF, seeks with ESPIPE.
pub struct WriteOnly<W>(pub W);

/// C: `gzFile`.
pub struct GzFile {
    _private: (),
}

impl GzFile {
    /// C: gzlib.c:gzopen / gzopen64. `None` is the C NULL.
    pub fn open(path: &str, mode: &str) -> Option<GzFile> {
        let _ = (path, mode);
        todo!()
    }
    /// C: gzlib.c:gzdopen. `fd_name` is the descriptor number used for the `<fd:N>` error-message path.
    pub fn dopen(io: Box<dyn GzIo>, fd_name: i32, mode: &str) -> Option<GzFile> {
        let _ = (io, fd_name, mode);
        todo!()
    }
    /// C: gzlib.c:gz_open for an arbitrary stream with an explicit path name for error messages.
    pub fn from_io(io: Box<dyn GzIo>, path: &str, mode: &str) -> Option<GzFile> {
        let _ = (io, path, mode);
        todo!()
    }
    /// C: gzlib.c:gzbuffer
    pub fn buffer(&mut self, size: u32) -> i32 {
        let _ = size;
        todo!()
    }
    /// C: gzlib.c:gzrewind
    pub fn rewind(&mut self) -> i32 {
        todo!()
    }
    /// C: gzlib.c:gzseek64 (also gzseek)
    pub fn seek(&mut self, offset: i64, whence: i32) -> i64 {
        let _ = (offset, whence);
        todo!()
    }
    /// C: gzlib.c:gztell64
    pub fn tell(&self) -> i64 {
        todo!()
    }
    /// C: gzlib.c:gzoffset64
    pub fn offset(&mut self) -> i64 {
        todo!()
    }
    /// C: gzlib.c:gzeof
    pub fn eof(&self) -> i32 {
        todo!()
    }
    /// C: gzlib.c:gzerror: (message, errnum)
    pub fn error(&self) -> (&str, i32) {
        todo!()
    }
    /// C: gzlib.c:gzclearerr
    pub fn clearerr(&mut self) {
        todo!()
    }
    /// C: gzread.c:gzread (len = `buf.len()`)
    pub fn read(&mut self, buf: &mut [u8]) -> i32 {
        let _ = buf;
        todo!()
    }
    /// C: gzread.c:gzfread
    pub fn fread(&mut self, buf: &mut [u8], size: usize, nitems: usize) -> usize {
        let _ = (buf, size, nitems);
        todo!()
    }
    /// C: gzread.c:gzgetc
    pub fn getc(&mut self) -> i32 {
        todo!()
    }
    /// C: gzread.c:gzungetc
    pub fn ungetc(&mut self, c: i32) -> i32 {
        let _ = c;
        todo!()
    }
    /// C: gzread.c:gzgets (len = `buf.len()`); returns the string length (excluding the NUL it stores), or
    /// `None` for the C NULL.
    pub fn gets(&mut self, buf: &mut [u8]) -> Option<usize> {
        let _ = buf;
        todo!()
    }
    /// C: gzread.c:gzdirect
    pub fn direct(&mut self) -> i32 {
        todo!()
    }
    /// C: gzwrite.c:gzwrite (len = `buf.len()`)
    pub fn write(&mut self, buf: &[u8]) -> i32 {
        let _ = buf;
        todo!()
    }
    /// C: gzwrite.c:gzfwrite
    pub fn fwrite(&mut self, buf: &[u8], size: usize, nitems: usize) -> usize {
        let _ = (buf, size, nitems);
        todo!()
    }
    /// C: gzwrite.c:gzputc
    pub fn putc(&mut self, c: i32) -> i32 {
        let _ = c;
        todo!()
    }
    /// C: gzwrite.c:gzputs
    pub fn puts(&mut self, s: &[u8]) -> i32 {
        let _ = s;
        todo!()
    }
    /// C: gzwrite.c:gzvprintf / gzprintf with the text already formatted
    pub fn printf(&mut self, formatted: &str) -> i32 {
        let _ = formatted;
        todo!()
    }
    /// C: gzwrite.c:gzflush
    pub fn flush(&mut self, flush: i32) -> i32 {
        let _ = flush;
        todo!()
    }
    /// C: gzwrite.c:gzsetparams
    pub fn setparams(&mut self, level: i32, strategy: i32) -> i32 {
        let _ = (level, strategy);
        todo!()
    }
    /// C: gzread.c:gzclose_r
    pub fn close_r(&mut self) -> i32 {
        todo!()
    }
    /// C: gzwrite.c:gzclose_w
    pub fn close_w(&mut self) -> i32 {
        todo!()
    }
    /// C: gzclose.c:gzclose
    pub fn close(&mut self) -> i32 {
        todo!()
    }
}
