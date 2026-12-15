// Port of zlib 1.3.1 infback.c (Copyright (C) 1995-2022 Mark Adler; zlib licence, see LICENSE).
//
// `inflateBack` is callback driven: `in()` supplies input chunks, `out()` consumes the window. The C `z_stream` +
// `inflate_state` pair is an `InflateBack` (it wraps an `Inflater` so that `inflate_fast` is shared with inflate.c,
// as in C). DEVIATION: the user-supplied window of `inflateBackInit_` is owned by the `InflateBack` (2^windowBits
// bytes, see `window()`); the `out` callback receives a slice of it.
use crate::inflate::Inflater;

/// Result of `InflateBack::inflate_back` (C: return value plus `strm->next_in` / `strm->avail_in`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackResult {
    /// C: return value (`Z_STREAM_END`, `Z_BUF_ERROR`, `Z_DATA_ERROR`, `Z_STREAM_ERROR`)
    pub ret: i32,
    /// C: `strm->avail_in` on return: bytes of the last input chunk that were not used
    pub avail_in: u32,
    /// C: `strm->next_in == Z_NULL` on return, i.e. `in()` failed (as opposed to `out()`)
    pub in_failed: bool,
}

/// Input source of the core loop: a current chunk plus a refill step (private plumbing).
trait BackIn {
    /// Fetches the next chunk; returns its length (0 = failure, C: `in()` returned 0).
    fn refill(&mut self) -> u32;
    fn chunk(&self) -> &[u8];
}

/// C: `z_stream` + `inflate_state` as used by inflateBack.
pub struct InflateBack {
    st: Inflater,
}

impl InflateBack {
    /// C: infback.c:inflateBackInit_ (window owned here). `Z_STREAM_ERROR` for windowBits outside 8..=15.
    pub fn new(window_bits: i32) -> Result<InflateBack, i32> {
        let _ = window_bits;
        todo!()
    }

    /// The window / output buffer (2^windowBits bytes).
    pub fn window(&self) -> &[u8] {
        todo!()
    }

    /// C: infback.c:inflateBack. `next_in` is the initial input (C: `strm->next_in/avail_in`, usually empty);
    /// `in_fn` sets the slot to its next chunk and returns the chunk length (0 = failure); `out_fn` receives the
    /// window bytes to write and returns non-zero on failure.
    pub fn inflate_back<'a, I, O>(&mut self, next_in: &'a [u8], in_fn: I, out_fn: O) -> BackResult
    where
        I: FnMut(&mut &'a [u8]) -> u32,
        O: FnMut(&[u8]) -> i32,
    {
        let _ = (next_in, in_fn, out_fn);
        todo!()
    }

    /// Like `inflate_back`, but `in_fn` fills a buffer it is given (it clears/overwrites the `Vec` with its next
    /// chunk and returns the chunk length, 0 = failure); for sources that need to mutate state to produce input.
    pub fn inflate_back_buf<I, O>(&mut self, next_in: &[u8], in_fn: I, out_fn: O) -> BackResult
    where
        I: FnMut(&mut Vec<u8>) -> u32,
        O: FnMut(&[u8]) -> i32,
    {
        let _ = (next_in, in_fn, out_fn);
        todo!()
    }

    /// C: `strm->msg` after a Z_DATA_ERROR
    pub fn msg(&self) -> Option<String> {
        todo!()
    }

    /// C: infback.c:inflateBackEnd
    pub fn end(self) -> i32 {
        todo!()
    }
}
