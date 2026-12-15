// Port of zlib 1.3.1 gzlib.c, gzread.c, gzwrite.c, gzclose.c (Copyright (C) 2004-2024 Mark Adler; zlib licence, see
// LICENSE). The gz* file API over any `GzIo` (std::fs::File, any `Read + Write + Seek`, `ReadOnly`/`WriteOnly`
// wrappers for pipes). The C `gzFile` is a `GzFile`; every `gzXXX(file, ...)` is a method.
//
// The C `z_stream` of `gz_state` (next_in/avail_in/next_out/avail_out) is modelled by explicit offsets into the
// state's `in`/`out` buffers (or the caller's buffer, which is what `strm->next_in`/`next_out` point to in the
// direct-compress / direct-decompress paths). DEVIATIONS: (1) `close(fd)` errors cannot be observed through
// std::fs::File (the descriptor is closed by drop), so gzclose never returns Z_ERRNO for a failing close();
// (2) gzdopen takes a `GzIo` instead of a raw descriptor (this crate forbids unsafe); (3) allocation failure
// (Z_MEM_ERROR / "out of memory") is never produced by the Rust allocator paths.
use crate::consts::*;
use crate::deflate::Deflater;
use crate::inflate::Inflater;
use std::io::{self, Read, Seek, SeekFrom, Write};

pub const GZ_NONE: i32 = 0;
pub const GZ_READ: i32 = 7247;
pub const GZ_WRITE: i32 = 31153;
pub const GZ_APPEND: i32 = 1;
pub const GZBUFSIZE: u32 = 8192;
pub const SEEK_SET: i32 = 0;
pub const SEEK_CUR: i32 = 1;

// values for gz_state how
const LOOK: i32 = 0; // look for a gzip header
const COPY: i32 = 1; // copy input directly
const GZIP: i32 = 2; // decompress a gzip stream

/// The file descriptor of the C: `read`/`write`/`lseek` on it. Errors carry the OS error (for `strerror` text).
pub trait GzIo {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize>;
    fn write(&mut self, buf: &[u8]) -> io::Result<usize>;
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64>;
}

impl<T: Read + Write + Seek> GzIo for T {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        Read::read(self, buf)
    }
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        Write::write(self, buf)
    }
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        Seek::seek(self, pos)
    }
}

const EBADF: i32 = 9;
const ESPIPE: i32 = 29;

/// A readable-only stream (e.g. stdin): writes fail with EBADF, seeks with ESPIPE (as `read`-only pipe fds do).
pub struct ReadOnly<R>(pub R);
/// A writable-only stream (e.g. stdout): reads fail with EBADF, seeks with ESPIPE.
pub struct WriteOnly<W>(pub W);

impl<R: Read> GzIo for ReadOnly<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::from_raw_os_error(EBADF))
    }
    fn seek(&mut self, _pos: SeekFrom) -> io::Result<u64> {
        Err(io::Error::from_raw_os_error(ESPIPE))
    }
}

impl<W: Write> GzIo for WriteOnly<W> {
    fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::from_raw_os_error(EBADF))
    }
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }
    fn seek(&mut self, _pos: SeekFrom) -> io::Result<u64> {
        Err(io::Error::from_raw_os_error(ESPIPE))
    }
}

/// C: `zstrerror()` for an I/O error: the `strerror(errno)` text (Rust's Display adds " (os error N)").
fn zstrerror(e: &io::Error) -> String {
    let s = e.to_string();
    match (e.raw_os_error(), s.rfind(" (os error ")) {
        (Some(_), Some(i)) => s[..i].to_string(),
        _ => s,
    }
}

/// Where `strm->next_in` points while writing: the state's own `in` buffer or the caller's buffer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum InSrc {
    State,
    User,
}

/// C: `gzFile` (gz_state).
pub struct GzFile {
    // exposed contents (C: x)
    have: u32,   // number of bytes available at x.next
    next: usize, // next output data to deliver or write (offset into `out`)
    pos: i64,    // current position in uncompressed data
    // used for both reading and writing
    mode: i32,
    io: Option<Box<dyn GzIo>>,
    path: String,
    size: u32,
    want: u32,
    inb: Vec<u8>,
    outb: Vec<u8>,
    direct: i32,
    // just for reading
    how: i32,
    start: i64,
    eof: i32,
    past: i32,
    // just for writing
    level: i32,
    strategy: i32,
    reset: i32,
    // seek request
    skip: i64,
    seek: i32,
    // error information
    err: i32,
    msg: Option<String>,
    // the z_stream
    avail_in: u32,
    next_in: usize,
    in_src: InSrc,
    avail_out: u32,
    next_out: usize,
    inflater: Option<Inflater>,
    deflater: Option<Deflater>,
}

/// Target of `gz_load`.
enum Target<'a> {
    In(usize), // `in` buffer from this offset
    Out,       // the `out` buffer
    User(&'a mut [u8]),
}

impl GzFile {
    // C: gzlib.c:gz_reset
    fn gz_reset(&mut self) {
        self.have = 0; // no output data available
        if self.mode == GZ_READ {
            // for reading ...
            self.eof = 0; // not at end of file
            self.past = 0; // have not read past end yet
            self.how = LOOK; // look for gzip header
        } else {
            // for writing ...
            self.reset = 0; // no deflateReset pending
        }
        self.seek = 0; // no seek request pending
        self.gz_error(Z_OK, None); // clear error
        self.pos = 0; // no uncompressed data yet
        self.avail_in = 0; // no input data yet
    }

    // C: gzlib.c:gz_open (the part after the file has been opened is `finish_open`)
    fn parse_mode(mode: &str) -> Option<(i32, i32, i32, i32, bool, bool)> {
        // (mode, level, strategy, direct, cloexec, exclusive)
        let mut m = GZ_NONE;
        let mut level = Z_DEFAULT_COMPRESSION;
        let mut strategy = Z_DEFAULT_STRATEGY;
        let mut direct = 0;
        let mut exclusive = false;
        let cloexec = false;
        for &c in mode.as_bytes() {
            if c.is_ascii_digit() {
                level = (c - b'0') as i32;
            } else {
                match c {
                    b'r' => m = GZ_READ,
                    b'w' => m = GZ_WRITE,
                    b'a' => m = GZ_APPEND,
                    b'+' => return None, // can't read and write at the same time
                    b'b' => {}           // ignore -- will request binary anyway
                    b'e' => {}           // O_CLOEXEC: Rust always sets it
                    b'x' => exclusive = true,
                    b'f' => strategy = Z_FILTERED,
                    b'h' => strategy = Z_HUFFMAN_ONLY,
                    b'R' => strategy = Z_RLE,
                    b'F' => strategy = Z_FIXED,
                    b'T' => direct = 1,
                    _ => {} // could consider as an error, but just ignore
                }
            }
        }
        // must provide an "r", "w", or "a"
        if m == GZ_NONE {
            return None;
        }
        // can't force transparent read
        if m == GZ_READ {
            if direct != 0 {
                return None;
            }
            direct = 1; // for empty file
        }
        Some((m, level, strategy, direct, cloexec, exclusive))
    }

    fn new_state(
        path: &str,
        mode: i32,
        level: i32,
        strategy: i32,
        direct: i32,
        io: Box<dyn GzIo>,
    ) -> GzFile {
        let mut st = GzFile {
            have: 0,
            next: 0,
            pos: 0,
            mode,
            io: Some(io),
            path: path.to_string(),
            size: 0,
            want: GZBUFSIZE,
            inb: Vec::new(),
            outb: Vec::new(),
            direct,
            how: LOOK,
            start: 0,
            eof: 0,
            past: 0,
            level,
            strategy,
            reset: 0,
            skip: 0,
            seek: 0,
            err: Z_OK,
            msg: None,
            avail_in: 0,
            next_in: 0,
            in_src: InSrc::State,
            avail_out: 0,
            next_out: 0,
            inflater: None,
            deflater: None,
        };
        if st.mode == GZ_APPEND {
            let _ = st.io.as_mut().unwrap().seek(SeekFrom::End(0)); // so gzoffset() is correct
            st.mode = GZ_WRITE; // simplify later checks
        }
        // save the current position for rewinding (only if reading)
        if st.mode == GZ_READ {
            st.start = match st.io.as_mut().unwrap().seek(SeekFrom::Current(0)) {
                Ok(p) => p as i64,
                Err(_) => 0,
            };
        }
        // initialize stream
        st.gz_reset();
        st
    }

    /// C: gzlib.c:gzopen / gzopen64. `None` is the C NULL.
    pub fn open(path: &str, mode: &str) -> Option<GzFile> {
        let (m, level, strategy, direct, _cloexec, exclusive) = Self::parse_mode(mode)?;
        let mut oo = std::fs::OpenOptions::new();
        if m == GZ_READ {
            oo.read(true);
        } else {
            oo.write(true).create(true);
            if exclusive {
                oo.create_new(true);
            }
            if m == GZ_WRITE {
                oo.truncate(true);
            } else {
                oo.append(true);
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            oo.mode(0o666);
        }
        let f = oo.open(path).ok()?;
        Some(Self::new_state(
            path,
            m,
            level,
            strategy,
            direct,
            Box::new(f),
        ))
    }

    /// C: gzlib.c:gzdopen. `fd_name` is the descriptor number used for the `<fd:N>` error-message path
    /// (`None`, the C NULL, for -1).
    pub fn dopen(io: Box<dyn GzIo>, fd_name: i32, mode: &str) -> Option<GzFile> {
        if fd_name == -1 {
            return None;
        }
        let path = format!("<fd:{}>", fd_name);
        Self::from_io(io, &path, mode)
    }

    /// C: gzlib.c:gzdopen for a (dup of a) real descriptor: the descriptor itself serves as the `GzIo`, so seeks,
    /// `ESPIPE` on pipes, `strerror` texts and `gzoffset` behave as in C. `fd_name` is the number shown in the
    /// `<fd:N>` path.
    #[cfg(unix)]
    pub fn dopen_fd(fd: std::os::fd::OwnedFd, fd_name: i32, mode: &str) -> Option<GzFile> {
        Self::dopen(Box::new(std::fs::File::from(fd)), fd_name, mode)
    }

    /// C: gzlib.c:gz_open for an arbitrary stream with an explicit path name for error messages.
    pub fn from_io(io: Box<dyn GzIo>, path: &str, mode: &str) -> Option<GzFile> {
        let (m, level, strategy, direct, _c, _x) = Self::parse_mode(mode)?;
        Some(Self::new_state(path, m, level, strategy, direct, io))
    }

    /// C: gzlib.c:gzbuffer
    pub fn buffer(&mut self, size: u32) -> i32 {
        if self.mode != GZ_READ && self.mode != GZ_WRITE {
            return -1;
        }
        // make sure we haven't already allocated memory
        if self.size != 0 {
            return -1;
        }
        // check and set requested size
        if (size << 1) < size {
            return -1; // need to be able to double it
        }
        let size = if size < 8 { 8 } else { size }; // needed to behave well with flushing
        self.want = size;
        0
    }

    /// C: gzlib.c:gzrewind
    pub fn rewind(&mut self) -> i32 {
        // check that we're reading and that there's no error
        if self.mode != GZ_READ || (self.err != Z_OK && self.err != Z_BUF_ERROR) {
            return -1;
        }
        // back up and start over
        if self
            .io
            .as_mut()
            .unwrap()
            .seek(SeekFrom::Start(self.start as u64))
            .is_err()
        {
            return -1;
        }
        self.gz_reset();
        0
    }

    /// C: gzlib.c:gzseek64 (also gzseek)
    pub fn seek(&mut self, offset: i64, whence: i32) -> i64 {
        let mut offset = offset;
        if self.mode != GZ_READ && self.mode != GZ_WRITE {
            return -1;
        }
        // check that there's no error
        if self.err != Z_OK && self.err != Z_BUF_ERROR {
            return -1;
        }
        // can only seek from start or relative to current position
        if whence != SEEK_SET && whence != SEEK_CUR {
            return -1;
        }
        // normalize offset to a SEEK_CUR specification
        if whence == SEEK_SET {
            offset = offset.wrapping_sub(self.pos);
        } else if self.seek != 0 {
            offset = offset.wrapping_add(self.skip);
        }
        self.seek = 0;

        // if within raw area while reading, just go there
        if self.mode == GZ_READ && self.how == COPY && self.pos.wrapping_add(offset) >= 0 {
            let r = self
                .io
                .as_mut()
                .unwrap()
                .seek(SeekFrom::Current(offset.wrapping_sub(self.have as i64)));
            if r.is_err() {
                return -1;
            }
            self.have = 0;
            self.eof = 0;
            self.past = 0;
            self.seek = 0;
            self.gz_error(Z_OK, None);
            self.avail_in = 0;
            self.pos = self.pos.wrapping_add(offset);
            return self.pos;
        }

        // calculate skip amount, rewinding if needed for back seek when reading
        if offset < 0 {
            if self.mode != GZ_READ {
                return -1; // writing -- can't go backwards
            }
            offset = offset.wrapping_add(self.pos);
            if offset < 0 {
                return -1; // before start of file!
            }
            if self.rewind() == -1 {
                return -1; // rewind, then skip to offset
            }
        }

        // if reading, skip what's in output buffer (one less gzgetc() check)
        if self.mode == GZ_READ {
            let n = if (self.have as i64) > offset {
                offset as u32
            } else {
                self.have
            };
            self.have -= n;
            self.next += n as usize;
            self.pos += n as i64;
            offset -= n as i64;
        }

        // request skip (if not zero)
        if offset != 0 {
            self.seek = 1;
            self.skip = offset;
        }
        self.pos.wrapping_add(offset)
    }

    /// C: gzlib.c:gztell64
    pub fn tell(&self) -> i64 {
        if self.mode != GZ_READ && self.mode != GZ_WRITE {
            return -1;
        }
        // return position
        self.pos + if self.seek != 0 { self.skip } else { 0 }
    }

    /// C: gzlib.c:gzoffset64
    pub fn offset(&mut self) -> i64 {
        if self.mode != GZ_READ && self.mode != GZ_WRITE {
            return -1;
        }
        // compute and return effective offset in file
        let mut offset = match self.io.as_mut().unwrap().seek(SeekFrom::Current(0)) {
            Ok(p) => p as i64,
            Err(_) => return -1,
        };
        if self.mode == GZ_READ {
            // reading
            offset -= self.avail_in as i64; // don't count buffered input
        }
        offset
    }

    /// C: gzlib.c:gzeof
    pub fn eof(&self) -> i32 {
        if self.mode != GZ_READ && self.mode != GZ_WRITE {
            return 0;
        }
        // return end-of-file state
        if self.mode == GZ_READ {
            self.past
        } else {
            0
        }
    }

    /// C: gzlib.c:gzerror: (message, errnum)
    pub fn error(&self) -> (&str, i32) {
        if self.mode != GZ_READ && self.mode != GZ_WRITE {
            return ("", Z_OK);
        }
        // return error information
        (
            if self.err == Z_MEM_ERROR {
                "out of memory"
            } else {
                match &self.msg {
                    None => "",
                    Some(m) => m.as_str(),
                }
            },
            self.err,
        )
    }

    /// C: gzlib.c:gzclearerr
    pub fn clearerr(&mut self) {
        if self.mode != GZ_READ && self.mode != GZ_WRITE {
            return;
        }
        // clear error and end-of-file
        if self.mode == GZ_READ {
            self.eof = 0;
            self.past = 0;
        }
        self.gz_error(Z_OK, None);
    }

    // C: gzlib.c:gz_error
    fn gz_error(&mut self, err: i32, msg: Option<&str>) {
        // free previously allocated message and clear
        self.msg = None;
        // if fatal, set state->x.have to 0 so that the gzgetc() macro fails
        if err != Z_OK && err != Z_BUF_ERROR {
            self.have = 0;
        }
        // set error code, and if no message, then done
        self.err = err;
        let msg = match msg {
            None => return,
            Some(m) => m,
        };
        // for an out of memory error, return literal string when requested
        if err == Z_MEM_ERROR {
            return;
        }
        // construct error message with path
        self.msg = Some(format!("{}: {}", self.path, msg));
    }

    // ---- gzread.c

    // C: gzread.c:gz_load. Reads into `target` (`len` bytes at most); returns the number of bytes loaded, or
    // None on error (state->err set).
    fn gz_load(&mut self, target: Target<'_>, len: u32) -> Option<u32> {
        let max: u32 = (u32::MAX >> 2) + 1;
        let mut have: u32 = 0;
        let mut ret: i64;
        {
            let buf: &mut [u8] = match target {
                Target::In(off) => &mut self.inb[off..],
                Target::Out => &mut self.outb[..],
                Target::User(b) => b,
            };
            let io = self.io.as_mut().unwrap();
            let mut err: Option<io::Error> = None;
            loop {
                let mut get = len - have;
                if get > max {
                    get = max;
                }
                match io.read(&mut buf[have as usize..(have + get) as usize]) {
                    Ok(n) => ret = n as i64,
                    Err(e) => {
                        ret = -1;
                        err = Some(e);
                    }
                }
                if ret <= 0 {
                    break;
                }
                have += ret as u32;
                if have >= len {
                    break;
                }
            }
            if ret < 0 {
                let m = zstrerror(err.as_ref().unwrap());
                self.gz_error(Z_ERRNO, Some(&m));
                return None;
            }
        }
        if ret == 0 {
            self.eof = 1;
        }
        Some(have)
    }

    // C: gzread.c:gz_avail
    fn gz_avail(&mut self) -> i32 {
        if self.err != Z_OK && self.err != Z_BUF_ERROR {
            return -1;
        }
        if self.eof == 0 {
            if self.avail_in != 0 {
                // copy what's there to the start
                let (n, s) = (self.avail_in as usize, self.next_in);
                self.inb.copy_within(s..s + n, 0);
            }
            let off = self.avail_in as usize;
            let len = self.size - self.avail_in;
            let got = match self.gz_load(Target::In(off), len) {
                None => return -1,
                Some(g) => g,
            };
            self.avail_in += got;
            self.next_in = 0;
        }
        0
    }

    // C: gzread.c:gz_look
    fn gz_look(&mut self) -> i32 {
        // allocate read buffers and inflate memory
        if self.size == 0 {
            // allocate buffers
            self.inb = vec![0u8; self.want as usize];
            self.outb = vec![0u8; (self.want as usize) << 1];
            self.size = self.want;
            // allocate inflate memory
            self.avail_in = 0;
            self.next_in = 0;
            match Inflater::new(15 + 16) {
                Ok(i) => self.inflater = Some(i), // gunzip
                Err(_) => {
                    self.size = 0;
                    self.gz_error(Z_MEM_ERROR, Some("out of memory"));
                    return -1;
                }
            }
        }

        // get at least the magic bytes in the input buffer
        if self.avail_in < 2 {
            if self.gz_avail() == -1 {
                return -1;
            }
            if self.avail_in == 0 {
                return 0;
            }
        }

        // look for gzip magic bytes -- if there, do gzip decoding
        if self.avail_in > 1 && self.inb[self.next_in] == 31 && self.inb[self.next_in + 1] == 139 {
            self.inflater.as_mut().unwrap().reset();
            self.how = GZIP;
            self.direct = 0;
            return 0;
        }

        // no gzip header -- if we were decoding gzip before, then this is trailing garbage. Ignore the trailing
        // garbage and finish.
        if self.direct == 0 {
            self.avail_in = 0;
            self.eof = 1;
            self.have = 0;
            return 0;
        }

        // doing raw i/o, copy any leftover input to output
        self.next = 0;
        let (n, s) = (self.avail_in as usize, self.next_in);
        self.outb[..n].copy_from_slice(&self.inb[s..s + n]);
        self.have = self.avail_in;
        self.avail_in = 0;
        self.how = COPY;
        self.direct = 1;
        0
    }

    // C: gzread.c:gz_decomp. `user` is the caller's buffer (strm->next_out) or None for the state's `out`; `n`
    // is strm->avail_out on entry.
    fn gz_decomp(&mut self, user: Option<&mut [u8]>, n: u32) -> i32 {
        match user {
            Some(u) => self.gz_decomp_in(u, n),
            None => {
                let mut ob = std::mem::take(&mut self.outb);
                let r = self.gz_decomp_in(&mut ob[..], n);
                self.outb = ob;
                r
            }
        }
    }

    fn gz_decomp_in(&mut self, dst: &mut [u8], n: u32) -> i32 {
        let mut ret = Z_OK;
        let mut avail_out = n;
        let mut out_pos = 0usize;
        // fill output buffer up to end of deflate stream
        let had = avail_out;
        loop {
            // get more input for inflate()
            if self.avail_in == 0 && self.gz_avail() == -1 {
                return -1;
            }
            if self.avail_in == 0 {
                self.gz_error(Z_BUF_ERROR, Some("unexpected end of file"));
                break;
            }

            // decompress and handle errors
            let (r, used_in, used_out) = {
                let s = self.next_in;
                let inp = &self.inb[s..s + self.avail_in as usize];
                self.inflater.as_mut().unwrap().inflate(
                    inp,
                    &mut dst[out_pos..out_pos + avail_out as usize],
                    Z_NO_FLUSH,
                )
            };
            ret = r;
            self.next_in += used_in;
            self.avail_in -= used_in as u32;
            out_pos += used_out;
            avail_out -= used_out as u32;
            if ret == Z_STREAM_ERROR || ret == Z_NEED_DICT {
                self.gz_error(
                    Z_STREAM_ERROR,
                    Some("internal error: inflate stream corrupt"),
                );
                return -1;
            }
            if ret == Z_MEM_ERROR {
                self.gz_error(Z_MEM_ERROR, Some("out of memory"));
                return -1;
            }
            if ret == Z_DATA_ERROR {
                // deflate stream invalid
                let m = self.inflater.as_ref().unwrap().msg();
                let m = m.unwrap_or_else(|| "compressed data error".to_string());
                self.gz_error(Z_DATA_ERROR, Some(&m));
                return -1;
            }
            if !(avail_out != 0 && ret != Z_STREAM_END) {
                break;
            }
        }

        // update available output
        self.have = had - avail_out;
        self.next = 0;

        // if the gzip stream completed successfully, look for another
        if ret == Z_STREAM_END {
            self.how = LOOK;
        }

        // good decompression
        0
    }

    // C: gzread.c:gz_fetch
    fn gz_fetch(&mut self) -> i32 {
        loop {
            match self.how {
                LOOK => {
                    // -> LOOK, COPY (only if never GZIP), or GZIP
                    if self.gz_look() == -1 {
                        return -1;
                    }
                    if self.how == LOOK {
                        return 0;
                    }
                }
                COPY => {
                    // -> COPY
                    match self.gz_load(Target::Out, self.size << 1) {
                        None => return -1,
                        Some(h) => self.have = h,
                    }
                    self.next = 0;
                    return 0;
                }
                _ => {
                    // GZIP: -> GZIP or LOOK (if end of gzip stream)
                    if self.gz_decomp(None, self.size << 1) == -1 {
                        return -1;
                    }
                }
            }
            if !(self.have == 0 && (self.eof == 0 || self.avail_in != 0)) {
                break;
            }
        }
        0
    }

    // C: gzread.c:gz_skip
    fn gz_skip(&mut self, len: i64) -> i32 {
        let mut len = len;
        // skip over len bytes or reach end-of-file, whichever comes first
        while len != 0 {
            // skip over whatever is in output buffer
            if self.have != 0 {
                let n = if (self.have as i64) > len {
                    len as u32
                } else {
                    self.have
                };
                self.have -= n;
                self.next += n as usize;
                self.pos += n as i64;
                len -= n as i64;
            }
            // output buffer empty -- return if we're at the end of the input
            else if self.eof != 0 && self.avail_in == 0 {
                break;
            }
            // need more data to skip -- load up output buffer
            else {
                // get more output, looking for header if required
                if self.gz_fetch() == -1 {
                    return -1;
                }
            }
        }
        0
    }

    // C: gzread.c:gz_read
    fn gz_read(&mut self, buf: &mut [u8], len: usize) -> usize {
        let mut len = len;
        // if len is zero, avoid unnecessary operations
        if len == 0 {
            return 0;
        }
        // process a skip request
        if self.seek != 0 {
            self.seek = 0;
            if self.gz_skip(self.skip) == -1 {
                return 0;
            }
        }
        // get len bytes to buf, or less than len if at the end
        let mut got: usize = 0;
        loop {
            // set n to the maximum amount of len that fits in an unsigned int
            let mut n: u32 = u32::MAX;
            if n as usize > len {
                n = len as u32;
            }
            // first just try copying data from the output buffer
            if self.have != 0 {
                if self.have < n {
                    n = self.have;
                }
                buf[got..got + n as usize]
                    .copy_from_slice(&self.outb[self.next..self.next + n as usize]);
                self.next += n as usize;
                self.have -= n;
            }
            // output buffer empty -- return if we're at the end of the input
            else if self.eof != 0 && self.avail_in == 0 {
                self.past = 1; // tried to read past end
                break;
            }
            // need output data -- for small len or new stream load up our output buffer
            else if self.how == LOOK || n < (self.size << 1) {
                // get more output, looking for header if required
                if self.gz_fetch() == -1 {
                    return 0;
                }
                continue; // no progress yet -- go back to copy above
            }
            // large len -- read directly into user buffer
            else if self.how == COPY {
                // read directly
                match self.gz_load(Target::User(&mut buf[got..got + n as usize]), n) {
                    None => return 0,
                    Some(h) => n = h,
                }
            }
            // large len -- decompress directly into user buffer
            else {
                // self.how == GZIP
                if self.gz_decomp(Some(&mut buf[got..got + n as usize]), n) == -1 {
                    return 0;
                }
                n = self.have;
                self.have = 0;
            }

            // update progress
            len -= n as usize;
            got += n as usize;
            self.pos += n as i64;
            if len == 0 {
                break;
            }
        }
        // return number of bytes read into user buffer
        got
    }

    /// C: gzread.c:gzread (len = `buf.len()`)
    pub fn read(&mut self, buf: &mut [u8]) -> i32 {
        // check that we're reading and that there's no (serious) error
        if self.mode != GZ_READ || (self.err != Z_OK && self.err != Z_BUF_ERROR) {
            return -1;
        }
        // since an int is returned, make sure len fits in one, otherwise return with an error (this avoids a
        // flaw in the interface)
        if buf.len() > i32::MAX as usize {
            self.gz_error(Z_STREAM_ERROR, Some("request does not fit in an int"));
            return -1;
        }
        // read len or fewer bytes to buf
        let len = buf.len();
        let len = self.gz_read(buf, len) as u32;
        // check for an error
        if len == 0 && self.err != Z_OK && self.err != Z_BUF_ERROR {
            return -1;
        }
        // return the number of bytes read (this is assured to fit in an int)
        len as i32
    }

    /// C: gzread.c:gzfread. Reads `size * nitems` bytes into `buf` (which must be at least that long).
    pub fn fread(&mut self, buf: &mut [u8], size: usize, nitems: usize) -> usize {
        // check that we're reading and that there's no (serious) error
        if self.mode != GZ_READ || (self.err != Z_OK && self.err != Z_BUF_ERROR) {
            return 0;
        }
        // compute bytes to read -- error on overflow
        let len = nitems.wrapping_mul(size);
        if size != 0 && len / size != nitems {
            self.gz_error(Z_STREAM_ERROR, Some("request does not fit in a size_t"));
            return 0;
        }
        // read len or fewer bytes to buf, return the number of full items read
        if len != 0 {
            self.gz_read(buf, len) / size
        } else {
            0
        }
    }

    /// C: gzread.c:gzgetc
    pub fn getc(&mut self) -> i32 {
        let mut buf = [0u8; 1];
        // check that we're reading and that there's no (serious) error
        if self.mode != GZ_READ || (self.err != Z_OK && self.err != Z_BUF_ERROR) {
            return -1;
        }
        // try output buffer (no need to check for skip request)
        if self.have != 0 {
            self.have -= 1;
            self.pos += 1;
            let c = self.outb[self.next];
            self.next += 1;
            return c as i32;
        }
        // nothing there -- try gz_read()
        if self.gz_read(&mut buf, 1) < 1 {
            -1
        } else {
            buf[0] as i32
        }
    }

    /// C: gzread.c:gzungetc
    pub fn ungetc(&mut self, c: i32) -> i32 {
        // in case this was just opened, set up the input buffer
        if self.mode == GZ_READ && self.how == LOOK && self.have == 0 {
            let _ = self.gz_look();
        }
        // check that we're reading and that there's no (serious) error
        if self.mode != GZ_READ || (self.err != Z_OK && self.err != Z_BUF_ERROR) {
            return -1;
        }
        // process a skip request
        if self.seek != 0 {
            self.seek = 0;
            if self.gz_skip(self.skip) == -1 {
                return -1;
            }
        }
        // can't push EOF
        if c < 0 {
            return -1;
        }
        // if output buffer empty, put byte at end (allows more pushing)
        if self.have == 0 {
            self.have = 1;
            self.next = ((self.size as usize) << 1) - 1;
            self.outb[self.next] = c as u8;
            self.pos -= 1;
            self.past = 0;
            return c;
        }
        // if no room, give up (must have already done a gzungetc())
        if self.have == (self.size << 1) {
            self.gz_error(Z_DATA_ERROR, Some("out of room to push characters"));
            return -1;
        }
        // slide output data if needed and insert byte before existing data
        if self.next == 0 {
            let have = self.have as usize;
            let dest = (self.size as usize) << 1;
            self.outb.copy_within(0..have, dest - have);
            self.next = dest - have;
        }
        self.have += 1;
        self.next -= 1;
        self.outb[self.next] = c as u8;
        self.pos -= 1;
        self.past = 0;
        c
    }

    /// C: gzread.c:gzgets (len = `buf.len()`); returns the string length (excluding the NUL it stores), or
    /// `None` for the C NULL.
    pub fn gets(&mut self, buf: &mut [u8]) -> Option<usize> {
        let len = buf.len().min(i32::MAX as usize);
        if len < 1 {
            return None;
        }
        // check that we're reading and that there's no (serious) error
        if self.mode != GZ_READ || (self.err != Z_OK && self.err != Z_BUF_ERROR) {
            return None;
        }
        // process a skip request
        if self.seek != 0 {
            self.seek = 0;
            if self.gz_skip(self.skip) == -1 {
                return None;
            }
        }
        // copy output bytes up to new line or len - 1, whichever comes first -- append a terminating zero to the
        // string (we don't check for a zero in the contents, let the user worry about that)
        let mut p = 0usize;
        let mut left = (len - 1) as u32;
        if left != 0 {
            loop {
                // assure that something is in the output buffer
                if self.have == 0 && self.gz_fetch() == -1 {
                    return None; // error
                }
                if self.have == 0 {
                    // end of file
                    self.past = 1; // read past end
                    break; // return what we have
                }
                // look for end-of-line in current output buffer
                let mut n = if self.have > left { left } else { self.have };
                let eol = self.outb[self.next..self.next + n as usize]
                    .iter()
                    .position(|&b| b == b'\n');
                if let Some(i) = eol {
                    n = i as u32 + 1;
                }
                // copy through end-of-line, or remainder if not found
                buf[p..p + n as usize]
                    .copy_from_slice(&self.outb[self.next..self.next + n as usize]);
                self.have -= n;
                self.next += n as usize;
                self.pos += n as i64;
                left -= n;
                p += n as usize;
                if !(left != 0 && eol.is_none()) {
                    break;
                }
            }
        }
        // return terminated string, or if nothing, end of file
        if p == 0 {
            return None;
        }
        buf[p] = 0;
        Some(p)
    }

    /// C: gzread.c:gzdirect
    pub fn direct(&mut self) -> i32 {
        // if the state is not known, but we can find out, then do so (this is mainly for right after a gzopen()
        // or gzdopen())
        if self.mode == GZ_READ && self.how == LOOK && self.have == 0 {
            let _ = self.gz_look();
        }
        // return 1 if transparent, 0 if processing a gzip stream
        self.direct
    }

    /// C: gzread.c:gzclose_r
    pub fn close_r(&mut self) -> i32 {
        // check that we're reading
        if self.mode != GZ_READ {
            return Z_STREAM_ERROR;
        }
        // free memory and close file
        if self.size != 0 {
            self.inflater = None; // inflateEnd
            self.outb = Vec::new();
            self.inb = Vec::new();
        }
        let err = if self.err == Z_BUF_ERROR {
            Z_BUF_ERROR
        } else {
            Z_OK
        };
        self.gz_error(Z_OK, None);
        self.io = None; // close(fd): see DEVIATION (1) above
        self.mode = GZ_NONE;
        err
    }

    // ---- gzwrite.c

    // C: gzwrite.c:gz_init
    fn gz_init(&mut self) -> i32 {
        // allocate input buffer (double size for gzprintf)
        self.inb = vec![0u8; (self.want as usize) << 1];
        // only need output buffer and deflate state if compressing
        if self.direct == 0 {
            // allocate output buffer
            self.outb = vec![0u8; self.want as usize];
            // allocate deflate memory, set up for gzip compression
            match Deflater::new(
                self.level,
                Z_DEFLATED,
                MAX_WBITS + 16,
                DEF_MEM_LEVEL,
                self.strategy,
            ) {
                Ok(d) => self.deflater = Some(d),
                Err(_) => {
                    self.inb = Vec::new();
                    self.outb = Vec::new();
                    self.gz_error(Z_MEM_ERROR, Some("out of memory"));
                    return -1;
                }
            }
            self.next_in = 0;
        }
        // mark state as initialized
        self.size = self.want;
        // initialize write buffer if compressing
        if self.direct == 0 {
            self.avail_out = self.size;
            self.next_out = 0;
            self.next = self.next_out;
        }
        0
    }

    // C: gzwrite.c:gz_comp. `user` is the caller's buffer when `strm->next_in` points into it.
    fn gz_comp(&mut self, flush: i32, user: &[u8]) -> i32 {
        let max: u32 = (u32::MAX >> 2) + 1;
        // allocate memory if this is the first time through
        if self.size == 0 && self.gz_init() == -1 {
            return -1;
        }

        // write directly if requested
        if self.direct != 0 {
            while self.avail_in != 0 {
                let put = if self.avail_in > max {
                    max
                } else {
                    self.avail_in
                };
                let s = self.next_in;
                let r = {
                    let src: &[u8] = if self.in_src == InSrc::User {
                        user
                    } else {
                        &self.inb
                    };
                    self.io.as_mut().unwrap().write(&src[s..s + put as usize])
                };
                match r {
                    Err(e) => {
                        let m = zstrerror(&e);
                        self.gz_error(Z_ERRNO, Some(&m));
                        return -1;
                    }
                    Ok(writ) => {
                        self.avail_in -= writ as u32;
                        self.next_in += writ;
                    }
                }
            }
            return 0;
        }

        // check for a pending reset
        if self.reset != 0 {
            // don't start a new gzip member unless there is data to write
            if self.avail_in == 0 {
                return 0;
            }
            self.deflater.as_mut().unwrap().reset();
            self.reset = 0;
        }

        // run deflate() on provided input until it produces no more output
        let mut ret = Z_OK;
        loop {
            // write out current buffer contents if full, or if flushing, but if doing Z_FINISH then don't write
            // until we get to Z_STREAM_END
            if self.avail_out == 0
                || (flush != Z_NO_FLUSH && (flush != Z_FINISH || ret == Z_STREAM_END))
            {
                while self.next_out > self.next {
                    let pending = self.next_out - self.next;
                    let put = if pending > max as usize {
                        max
                    } else {
                        pending as u32
                    };
                    let r = self
                        .io
                        .as_mut()
                        .unwrap()
                        .write(&self.outb[self.next..self.next + put as usize]);
                    match r {
                        Err(e) => {
                            let m = zstrerror(&e);
                            self.gz_error(Z_ERRNO, Some(&m));
                            return -1;
                        }
                        Ok(writ) => self.next += writ,
                    }
                }
                if self.avail_out == 0 {
                    self.avail_out = self.size;
                    self.next_out = 0;
                    self.next = 0;
                }
            }

            // compress
            let had = self.avail_out;
            let (r, used_in, used_out) = {
                let s = self.next_in;
                let src: &[u8] = if self.in_src == InSrc::User {
                    user
                } else {
                    &self.inb
                };
                let o = self.next_out;
                self.deflater.as_mut().unwrap().deflate(
                    &src[s..s + self.avail_in as usize],
                    &mut self.outb[o..o + self.avail_out as usize],
                    flush,
                )
            };
            ret = r;
            self.next_in += used_in;
            self.avail_in -= used_in as u32;
            self.next_out += used_out;
            self.avail_out -= used_out as u32;
            if ret == Z_STREAM_ERROR {
                self.gz_error(
                    Z_STREAM_ERROR,
                    Some("internal error: deflate stream corrupt"),
                );
                return -1;
            }
            let have = had - self.avail_out;
            if have == 0 {
                break;
            }
        }

        // if that completed a deflate stream, allow another to start
        if flush == Z_FINISH {
            self.reset = 1;
        }

        // all done, no errors
        0
    }

    // C: gzwrite.c:gz_zero
    fn gz_zero(&mut self, len: i64) -> i32 {
        let mut len = len;
        // consume whatever's left in the input buffer
        if self.avail_in != 0 && self.gz_comp(Z_NO_FLUSH, &[]) == -1 {
            return -1;
        }
        // compress len zeros (len guaranteed > 0)
        let mut first = true;
        while len != 0 {
            let n = if (self.size as i64) > len {
                len as u32
            } else {
                self.size
            };
            if first {
                for b in &mut self.inb[..n as usize] {
                    *b = 0;
                }
                first = false;
            }
            self.avail_in = n;
            self.next_in = 0;
            self.in_src = InSrc::State;
            self.pos += n as i64;
            if self.gz_comp(Z_NO_FLUSH, &[]) == -1 {
                return -1;
            }
            len -= n as i64;
        }
        0
    }

    // the C leaves `strm->next_in` pointing into the caller's buffer (dangling, with avail_in 0); here the input
    // source goes back to the state's own buffer (any leftover input after a write error is dropped)
    fn leave_user_buffer(&mut self) {
        self.in_src = InSrc::State;
        self.next_in = 0;
        self.avail_in = 0;
    }

    // C: gzwrite.c:gz_write
    fn gz_write(&mut self, buf: &[u8]) -> usize {
        let put = buf.len();
        let mut len = buf.len();
        let mut bp = 0usize;
        // if len is zero, avoid unnecessary operations
        if len == 0 {
            return 0;
        }
        // allocate memory if this is the first time through
        if self.size == 0 && self.gz_init() == -1 {
            return 0;
        }
        // check for seek request
        if self.seek != 0 {
            self.seek = 0;
            if self.gz_zero(self.skip) == -1 {
                return 0;
            }
        }
        // for small len, copy to input buffer, otherwise compress directly
        if len < self.size as usize {
            // copy to input buffer, compress when full
            loop {
                if self.avail_in == 0 {
                    self.next_in = 0;
                    self.in_src = InSrc::State;
                }
                let have = (self.next_in + self.avail_in as usize) as u32;
                let mut copy = self.size - have;
                if copy as usize > len {
                    copy = len as u32;
                }
                self.inb[have as usize..(have + copy) as usize]
                    .copy_from_slice(&buf[bp..bp + copy as usize]);
                self.avail_in += copy;
                self.pos += copy as i64;
                bp += copy as usize;
                len -= copy as usize;
                if len != 0 && self.gz_comp(Z_NO_FLUSH, &[]) == -1 {
                    return 0;
                }
                if len == 0 {
                    break;
                }
            }
        } else {
            // consume whatever's left in the input buffer
            if self.avail_in != 0 && self.gz_comp(Z_NO_FLUSH, &[]) == -1 {
                return 0;
            }
            // directly compress user buffer to file
            self.in_src = InSrc::User;
            self.next_in = 0;
            loop {
                let mut n: u32 = u32::MAX;
                if n as usize > len {
                    n = len as u32;
                }
                self.avail_in = n;
                self.pos += n as i64;
                if self.gz_comp(Z_NO_FLUSH, buf) == -1 {
                    self.leave_user_buffer();
                    return 0;
                }
                len -= n as usize;
                if len == 0 {
                    break;
                }
            }
            self.leave_user_buffer();
        }
        // input was all buffered or compressed
        put
    }

    /// C: gzwrite.c:gzwrite (len = `buf.len()`)
    pub fn write(&mut self, buf: &[u8]) -> i32 {
        // check that we're writing and that there's no error
        if self.mode != GZ_WRITE || self.err != Z_OK {
            return 0;
        }
        // since an int is returned, make sure len fits in one, otherwise return with an error (this avoids a
        // flaw in the interface)
        if buf.len() > i32::MAX as usize {
            self.gz_error(Z_DATA_ERROR, Some("requested length does not fit in int"));
            return 0;
        }
        // write len bytes from buf (the return value will fit in an int)
        self.gz_write(buf) as i32
    }

    /// C: gzwrite.c:gzfwrite. Writes `size * nitems` bytes of `buf` (which must be at least that long).
    pub fn fwrite(&mut self, buf: &[u8], size: usize, nitems: usize) -> usize {
        // check that we're writing and that there's no error
        if self.mode != GZ_WRITE || self.err != Z_OK {
            return 0;
        }
        // compute bytes to read -- error on overflow
        let len = nitems.wrapping_mul(size);
        if size != 0 && len / size != nitems {
            self.gz_error(Z_STREAM_ERROR, Some("request does not fit in a size_t"));
            return 0;
        }
        // write len bytes to buf, return the number of full items written
        if len != 0 {
            self.gz_write(&buf[..len]) / size
        } else {
            0
        }
    }

    /// C: gzwrite.c:gzputc
    pub fn putc(&mut self, c: i32) -> i32 {
        // check that we're writing and that there's no error
        if self.mode != GZ_WRITE || self.err != Z_OK {
            return -1;
        }
        // check for seek request
        if self.seek != 0 {
            self.seek = 0;
            if self.gz_zero(self.skip) == -1 {
                return -1;
            }
        }
        // try writing to input buffer for speed (state->size == 0 if buffer not initialized)
        if self.size != 0 {
            if self.avail_in == 0 {
                self.next_in = 0;
                self.in_src = InSrc::State;
            }
            let have = (self.next_in + self.avail_in as usize) as u32;
            if have < self.size {
                self.inb[have as usize] = c as u8;
                self.avail_in += 1;
                self.pos += 1;
                return c & 0xff;
            }
        }
        // no room in buffer or not initialized, use gz_write()
        let buf = [c as u8];
        if self.gz_write(&buf) != 1 {
            return -1;
        }
        c & 0xff
    }

    /// C: gzwrite.c:gzputs
    pub fn puts(&mut self, s: &[u8]) -> i32 {
        // check that we're writing and that there's no error
        if self.mode != GZ_WRITE || self.err != Z_OK {
            return -1;
        }
        // write string
        let len = s.len();
        if (len as i32) < 0 || (len as u32) as usize != len {
            self.gz_error(Z_STREAM_ERROR, Some("string length does not fit in int"));
            return -1;
        }
        let put = self.gz_write(s);
        if put < len {
            -1
        } else {
            len as i32
        }
    }

    /// C: gzwrite.c:gzvprintf / gzprintf with the text already formatted. (Like the C `vsnprintf` into the
    /// `size`-byte tail of the double-sized input buffer: output that does not fit is rejected, returning 0.)
    pub fn printf(&mut self, formatted: &str) -> i32 {
        // check that we're writing and that there's no error
        if self.mode != GZ_WRITE || self.err != Z_OK {
            return Z_STREAM_ERROR;
        }
        // make sure we have some buffer space
        if self.size == 0 && self.gz_init() == -1 {
            return self.err;
        }
        // check for seek request
        if self.seek != 0 {
            self.seek = 0;
            if self.gz_zero(self.skip) == -1 {
                return self.err;
            }
        }
        // do the printf() into the input buffer, put length in len -- the input buffer is double-sized just for
        // this function, so there is guaranteed to be state->size bytes available after the current contents
        if self.avail_in == 0 {
            self.next_in = 0;
            self.in_src = InSrc::State;
        }
        let next = self.next_in + self.avail_in as usize;
        let bytes = formatted.as_bytes();
        let len = bytes.len();
        // check that printf() results fit in buffer (C: snprintf truncation => next[size - 1] != 0)
        if len == 0 || len >= self.size as usize {
            return 0;
        }
        self.inb[next..next + len].copy_from_slice(bytes);
        // update buffer and position, compress first half if past that
        self.avail_in += len as u32;
        self.pos += len as i64;
        if self.avail_in >= self.size {
            let left = self.avail_in - self.size;
            self.avail_in = self.size;
            if self.gz_comp(Z_NO_FLUSH, &[]) == -1 {
                return self.err;
            }
            let sz = self.size as usize;
            self.inb.copy_within(sz..sz + left as usize, 0);
            self.next_in = 0;
            self.avail_in = left;
        }
        len as i32
    }

    /// C: gzwrite.c:gzflush
    pub fn flush(&mut self, flush: i32) -> i32 {
        // check that we're writing and that there's no error
        if self.mode != GZ_WRITE || self.err != Z_OK {
            return Z_STREAM_ERROR;
        }
        // check flush parameter
        if flush < 0 || flush > Z_FINISH {
            return Z_STREAM_ERROR;
        }
        // check for seek request
        if self.seek != 0 {
            self.seek = 0;
            if self.gz_zero(self.skip) == -1 {
                return self.err;
            }
        }
        // compress remaining data with requested flush
        let _ = self.gz_comp(flush, &[]);
        self.err
    }

    /// C: gzwrite.c:gzsetparams
    pub fn setparams(&mut self, level: i32, strategy: i32) -> i32 {
        // check that we're writing and that there's no error
        if self.mode != GZ_WRITE || self.err != Z_OK || self.direct != 0 {
            return Z_STREAM_ERROR;
        }
        // if no change is requested, then do nothing
        if level == self.level && strategy == self.strategy {
            return Z_OK;
        }
        // check for seek request
        if self.seek != 0 {
            self.seek = 0;
            if self.gz_zero(self.skip) == -1 {
                return self.err;
            }
        }
        // change compression parameters for subsequent input
        if self.size != 0 {
            // flush previous input with previous parameters before changing
            if self.avail_in != 0 && self.gz_comp(Z_BLOCK, &[]) == -1 {
                return self.err;
            }
            let s = self.next_in;
            let o = self.next_out;
            let (_r, used_in, used_out) = {
                let src: &[u8] = &self.inb;
                self.deflater.as_mut().unwrap().params(
                    level,
                    strategy,
                    &src[s..s + self.avail_in as usize],
                    &mut self.outb[o..o + self.avail_out as usize],
                )
            };
            self.next_in += used_in;
            self.avail_in -= used_in as u32;
            self.next_out += used_out;
            self.avail_out -= used_out as u32;
        }
        self.level = level;
        self.strategy = strategy;
        Z_OK
    }

    /// C: gzwrite.c:gzclose_w
    pub fn close_w(&mut self) -> i32 {
        let mut ret = Z_OK;
        // check that we're writing
        if self.mode != GZ_WRITE {
            return Z_STREAM_ERROR;
        }
        // check for seek request
        if self.seek != 0 {
            self.seek = 0;
            if self.gz_zero(self.skip) == -1 {
                ret = self.err;
            }
        }
        // flush, free memory, and close file
        if self.gz_comp(Z_FINISH, &[]) == -1 {
            ret = self.err;
        }
        if self.size != 0 {
            if self.direct == 0 {
                self.deflater = None; // deflateEnd
                self.outb = Vec::new();
            }
            self.inb = Vec::new();
        }
        self.gz_error(Z_OK, None);
        self.io = None; // close(fd): see DEVIATION (1) above
        self.mode = GZ_NONE;
        ret
    }

    /// C: gzclose.c:gzclose
    pub fn close(&mut self) -> i32 {
        if self.mode == GZ_READ {
            self.close_r()
        } else {
            self.close_w()
        }
    }
}

impl Drop for GzFile {
    // not in C (the caller must gzclose); a GzFile dropped while writing is finished like gzclose_w so that no
    // data is lost
    fn drop(&mut self) {
        if self.mode == GZ_WRITE && self.io.is_some() {
            let _ = self.close_w();
        }
    }
}
