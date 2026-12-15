// Port of zlib 1.3.1 infback.c (Copyright (C) 1995-2022 Mark Adler; zlib licence, see LICENSE).
//
// `inflateBack` is callback driven: `in()` supplies input chunks, `out()` consumes the window. The C `z_stream` +
// `inflate_state` pair is an `InflateBack` (it wraps an `Inflater` so that `inflate_fast` is shared with inflate.c,
// as in C). DEVIATION: the user-supplied window of `inflateBackInit_` is owned by the `InflateBack` (2^windowBits
// bytes, see `window()`); the `out` callback receives a slice of it.
use crate::consts::*;
use crate::inflate::{CodeRef, Inflater, Io, Mode};
use crate::inftrees::{inflate_table, CodeType};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;

const ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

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

struct SliceIn<'a, I> {
    cur: &'a [u8],
    f: I,
}

impl<'a, I: FnMut(&mut &'a [u8]) -> u32> BackIn for SliceIn<'a, I> {
    fn refill(&mut self) -> u32 {
        let mut slot: &'a [u8] = &[];
        let n = (self.f)(&mut slot);
        let n = (n as usize).min(slot.len());
        self.cur = &slot[..n];
        n as u32
    }
    fn chunk(&self) -> &[u8] {
        self.cur
    }
}

struct BufIn<I> {
    cur: Vec<u8>,
    f: I,
}

impl<I: FnMut(&mut Vec<u8>) -> u32> BackIn for BufIn<I> {
    fn refill(&mut self) -> u32 {
        self.cur.clear();
        let n = (self.f)(&mut self.cur);
        let n = (n as usize).min(self.cur.len());
        self.cur.truncate(n);
        n as u32
    }
    fn chunk(&self) -> &[u8] {
        &self.cur
    }
}

/// Registers of C's inflateBack() that survive to `inf_leave`.
struct Regs {
    next: usize, // index into the current chunk
    have: u32,
    next_null: bool,
    put: usize, // index into the window
    left: u32,
    force_sync: bool,     // test hook (see `force_sync_on_pull`)
    poke: Arc<AtomicI32>, // see `mode_poke`
}

/// C: `z_stream` + `inflate_state` as used by inflateBack.
pub struct InflateBack {
    st: Inflater,
    force_sync: bool,
    poke: Arc<AtomicI32>,
}

impl InflateBack {
    /// C: infback.c:inflateBackInit_ (window owned here). `Z_STREAM_ERROR` for windowBits outside 8..=15.
    pub fn new(window_bits: i32) -> Result<InflateBack, i32> {
        if !(8..=15).contains(&window_bits) {
            return Err(Z_STREAM_ERROR);
        }
        // the Inflater::new(15) allocation is replaced by the fields infback uses
        let mut st = Inflater::new(15)?;
        st.msg = None;
        st.dmax = 32768;
        st.wbits = window_bits as u32;
        st.wsize = 1u32 << window_bits;
        st.window = vec![0u8; st.wsize as usize];
        st.wnext = 0;
        st.whave = 0;
        st.sane = 1;
        Ok(InflateBack {
            st,
            force_sync: false,
            poke: Arc::new(AtomicI32::new(0)),
        })
    }

    /// Test hook for infcover.c's `pull()`, which sets `state->mode = SYNC` on every call "to force an otherwise
    /// impossible situation": makes every `in` callback invocation do the same.
    #[doc(hidden)]
    pub fn force_sync_on_pull(&mut self, on: bool) {
        self.force_sync = on;
    }

    /// For the C ABI layer: a C program can write `state->mode` from inside its `in()` callback (infcover.c's
    /// `pull()` does). The layer stores the new C `inflate_mode` value (see `Inflater::mode_code`) in this cell
    /// from the callback; the next time the core resumes after the callback returns it takes the mode over.
    #[doc(hidden)]
    pub fn mode_poke(&self) -> Arc<AtomicI32> {
        self.poke.clone()
    }

    /// C: the numeric value of `state->mode` after the last call.
    #[doc(hidden)]
    pub fn mode_code(&self) -> i32 {
        self.st.mode_code()
    }

    /// The window / output buffer (2^windowBits bytes).
    pub fn window(&self) -> &[u8] {
        &self.st.window
    }

    /// C: infback.c:inflateBack. `next_in` is the initial input (C: `strm->next_in/avail_in`, usually empty);
    /// `in_fn` sets the slot to its next chunk and returns the chunk length (0 = failure); `out_fn` receives the
    /// window bytes to write and returns non-zero on failure.
    pub fn inflate_back<'a, I, O>(&mut self, next_in: &'a [u8], in_fn: I, out_fn: O) -> BackResult
    where
        I: FnMut(&mut &'a [u8]) -> u32,
        O: FnMut(&[u8]) -> i32,
    {
        let mut src = SliceIn {
            cur: next_in,
            f: in_fn,
        };
        self.run(&mut src, out_fn)
    }

    /// Like `inflate_back`, but `in_fn` fills a buffer it is given (it overwrites the `Vec` with its next
    /// chunk and returns the chunk length, 0 = failure); for sources that need to mutate state to produce input.
    pub fn inflate_back_buf<I, O>(&mut self, next_in: &[u8], in_fn: I, out_fn: O) -> BackResult
    where
        I: FnMut(&mut Vec<u8>) -> u32,
        O: FnMut(&[u8]) -> i32,
    {
        let mut src = BufIn {
            cur: next_in.to_vec(),
            f: in_fn,
        };
        self.run(&mut src, out_fn)
    }

    /// C: `strm->msg` after a Z_DATA_ERROR
    pub fn msg(&self) -> Option<String> {
        self.st.msg.map(|m| m.to_string())
    }

    /// C: infback.c:inflateBackEnd
    pub fn end(self) -> i32 {
        Z_OK
    }

    // C: infback.c:inflateBack (body)
    fn run<S: BackIn, O: FnMut(&[u8]) -> i32>(&mut self, src: &mut S, mut out_fn: O) -> BackResult {
        let st = &mut self.st;
        // reset the state
        st.msg = None;
        st.mode = Mode::Type;
        st.last = 0;
        st.whave = 0;
        let mut win = std::mem::take(&mut st.window);
        let mut r = Regs {
            next: 0,
            have: src.chunk().len() as u32,
            next_null: false,
            put: 0,
            left: st.wsize,
            force_sync: self.force_sync,
            poke: self.poke.clone(),
        };
        let ret = Self::core(st, src, &mut out_fn, &mut win, &mut r);
        let mut ret = ret;
        // write leftover output and return unused input (C: inf_leave)
        if r.left < st.wsize {
            let n = (st.wsize - r.left) as usize;
            if out_fn(&win[..n]) != 0 && ret == Z_STREAM_END {
                ret = Z_BUF_ERROR;
            }
        }
        st.window = win;
        BackResult {
            ret,
            avail_in: r.have,
            in_failed: r.next_null,
        }
    }

    fn core<S: BackIn, O: FnMut(&[u8]) -> i32>(
        st: &mut Inflater,
        src: &mut S,
        out_fn: &mut O,
        win: &mut [u8],
        r: &mut Regs,
    ) -> i32 {
        let mut hold: u64 = 0; // bit buffer
        let mut bits: u32 = 0; // bits in bit buffer

        macro_rules! pull {
            () => {
                if r.have == 0 {
                    r.have = src.refill();
                    r.next = 0;
                    if r.force_sync {
                        st.mode = Mode::Sync;
                    }
                    let poked = r.poke.swap(0, Ordering::Relaxed);
                    if poked != 0 {
                        st.set_mode_code(poked);
                    }
                    if r.have == 0 {
                        r.next_null = true;
                        return Z_BUF_ERROR;
                    }
                }
            };
        }
        macro_rules! pullbyte {
            () => {
                pull!();
                r.have -= 1;
                hold = hold.wrapping_add((src.chunk()[r.next] as u64) << bits);
                r.next += 1;
                bits += 8;
            };
        }
        macro_rules! needbits {
            ($n:expr) => {
                while bits < ($n) as u32 {
                    pullbyte!();
                }
            };
        }
        macro_rules! bitsn {
            ($n:expr) => {
                (hold as u32) & ((1u32 << ($n)) - 1)
            };
        }
        macro_rules! dropbits {
            ($n:expr) => {
                hold >>= ($n);
                bits -= ($n) as u32;
            };
        }
        macro_rules! bytebits {
            () => {
                hold >>= bits & 7;
                bits -= bits & 7;
            };
        }
        macro_rules! room {
            () => {
                if r.left == 0 {
                    r.put = 0;
                    r.left = st.wsize;
                    st.whave = r.left;
                    if out_fn(&win[..r.left as usize]) != 0 {
                        return Z_BUF_ERROR;
                    }
                }
            };
        }

        // inflate until end of block marked as last
        loop {
            match st.mode {
                Mode::Type => {
                    // determine and dispatch block type
                    if st.last != 0 {
                        bytebits!();
                        st.mode = Mode::Done;
                        continue;
                    }
                    needbits!(3);
                    st.last = bitsn!(1) as i32;
                    dropbits!(1);
                    match bitsn!(2) {
                        0 => st.mode = Mode::Stored,
                        1 => {
                            st.fixedtables();
                            st.mode = Mode::Len; // decode codes
                        }
                        2 => st.mode = Mode::Table,
                        _ => {
                            st.msg = Some("invalid block type");
                            st.mode = Mode::Bad;
                        }
                    }
                    dropbits!(2);
                }
                Mode::Stored => {
                    // get and verify stored block length
                    bytebits!(); // go to byte boundary
                    needbits!(32);
                    if (hold & 0xffff) != ((hold >> 16) ^ 0xffff) {
                        st.msg = Some("invalid stored block lengths");
                        st.mode = Mode::Bad;
                        continue;
                    }
                    st.length = (hold as u32) & 0xffff;
                    hold = 0; // INITBITS
                    bits = 0;
                    // copy stored block from input to output
                    while st.length != 0 {
                        let mut copy = st.length;
                        pull!();
                        room!();
                        if copy > r.have {
                            copy = r.have;
                        }
                        if copy > r.left {
                            copy = r.left;
                        }
                        let c = copy as usize;
                        win[r.put..r.put + c].copy_from_slice(&src.chunk()[r.next..r.next + c]);
                        r.have -= copy;
                        r.next += c;
                        r.left -= copy;
                        r.put += c;
                        st.length -= copy;
                    }
                    st.mode = Mode::Type;
                }
                Mode::Table => {
                    // get dynamic table entries descriptor
                    needbits!(14);
                    st.nlen = bitsn!(5) + 257;
                    dropbits!(5);
                    st.ndist = bitsn!(5) + 1;
                    dropbits!(5);
                    st.ncode = bitsn!(4) + 4;
                    dropbits!(4);
                    if st.nlen > 286 || st.ndist > 30 {
                        st.msg = Some("too many length or distance symbols");
                        st.mode = Mode::Bad;
                        continue;
                    }
                    // get code length code lengths (not a typo)
                    st.have = 0;
                    while st.have < st.ncode {
                        needbits!(3);
                        st.lens[ORDER[st.have as usize]] = bitsn!(3) as u16;
                        st.have += 1;
                        dropbits!(3);
                    }
                    while st.have < 19 {
                        st.lens[ORDER[st.have as usize]] = 0;
                        st.have += 1;
                    }
                    st.next = 0;
                    st.lencode = CodeRef::Codes(st.next);
                    st.lenbits = 7;
                    let ret = inflate_table(
                        CodeType::Codes,
                        &st.lens,
                        19,
                        &mut st.codes,
                        &mut st.next,
                        &mut st.lenbits,
                        &mut st.work,
                    );
                    if ret != 0 {
                        st.msg = Some("invalid code lengths set");
                        st.mode = Mode::Bad;
                        continue;
                    }
                    // get length and distance code code lengths
                    st.have = 0;
                    while st.have < st.nlen + st.ndist {
                        let mut here;
                        loop {
                            here = st.lencode_at(bitsn!(st.lenbits) as usize);
                            if here.bits as u32 <= bits {
                                break;
                            }
                            pullbyte!();
                        }
                        if here.val < 16 {
                            dropbits!(here.bits);
                            st.lens[st.have as usize] = here.val;
                            st.have += 1;
                        } else {
                            let len: u32;
                            let mut copy: u32;
                            if here.val == 16 {
                                needbits!(here.bits as u32 + 2);
                                dropbits!(here.bits);
                                if st.have == 0 {
                                    st.msg = Some("invalid bit length repeat");
                                    st.mode = Mode::Bad;
                                    break;
                                }
                                len = st.lens[st.have as usize - 1] as u32;
                                copy = 3 + bitsn!(2);
                                dropbits!(2);
                            } else if here.val == 17 {
                                needbits!(here.bits as u32 + 3);
                                dropbits!(here.bits);
                                len = 0;
                                copy = 3 + bitsn!(3);
                                dropbits!(3);
                            } else {
                                needbits!(here.bits as u32 + 7);
                                dropbits!(here.bits);
                                len = 0;
                                copy = 11 + bitsn!(7);
                                dropbits!(7);
                            }
                            if st.have + copy > st.nlen + st.ndist {
                                st.msg = Some("invalid bit length repeat");
                                st.mode = Mode::Bad;
                                break;
                            }
                            while copy > 0 {
                                copy -= 1;
                                st.lens[st.have as usize] = len as u16;
                                st.have += 1;
                            }
                        }
                    }
                    // handle error breaks in while
                    if st.mode == Mode::Bad {
                        continue;
                    }
                    // check for end-of-block code (better have one)
                    if st.lens[256] == 0 {
                        st.msg = Some("invalid code -- missing end-of-block");
                        st.mode = Mode::Bad;
                        continue;
                    }
                    // build code tables
                    st.next = 0;
                    st.lencode = CodeRef::Codes(st.next);
                    st.lenbits = 9;
                    let ret = inflate_table(
                        CodeType::Lens,
                        &st.lens,
                        st.nlen as usize,
                        &mut st.codes,
                        &mut st.next,
                        &mut st.lenbits,
                        &mut st.work,
                    );
                    if ret != 0 {
                        st.msg = Some("invalid literal/lengths set");
                        st.mode = Mode::Bad;
                        continue;
                    }
                    st.distcode = CodeRef::Codes(st.next);
                    st.distbits = 6;
                    let nlen = st.nlen as usize;
                    let ret = inflate_table(
                        CodeType::Dists,
                        &st.lens[nlen..],
                        st.ndist as usize,
                        &mut st.codes,
                        &mut st.next,
                        &mut st.distbits,
                        &mut st.work,
                    );
                    if ret != 0 {
                        st.msg = Some("invalid distances set");
                        st.mode = Mode::Bad;
                        continue;
                    }
                    st.mode = Mode::Len;
                }
                Mode::Len => {
                    // use inflate_fast() if we have enough input and output
                    if r.have >= 6 && r.left >= 258 {
                        st.hold = hold;
                        st.bits = bits;
                        if st.whave < st.wsize {
                            st.whave = st.wsize - r.left;
                        }
                        let mut io = Io {
                            next: r.next,
                            have: r.have,
                            put: r.put,
                            left: r.left,
                        };
                        let wsize = st.wsize;
                        st.inflate_fast_ex(src.chunk(), win, &mut io, wsize, true);
                        r.next = io.next;
                        r.have = io.have;
                        r.put = io.put;
                        r.left = io.left;
                        hold = st.hold;
                        bits = st.bits;
                        continue;
                    }
                    // get a literal, length, or end-of-block code
                    let mut here;
                    loop {
                        here = st.lencode_at(bitsn!(st.lenbits) as usize);
                        if here.bits as u32 <= bits {
                            break;
                        }
                        pullbyte!();
                    }
                    if here.op != 0 && (here.op & 0xf0) == 0 {
                        let last = here;
                        loop {
                            here = st.lencode_at(
                                last.val as usize
                                    + (bitsn!(last.bits as u32 + last.op as u32) >> last.bits)
                                        as usize,
                            );
                            if (last.bits + here.bits) as u32 <= bits {
                                break;
                            }
                            pullbyte!();
                        }
                        dropbits!(last.bits);
                    }
                    dropbits!(here.bits);
                    st.length = here.val as u32;
                    // process literal
                    if here.op == 0 {
                        room!();
                        win[r.put] = st.length as u8;
                        r.put += 1;
                        r.left -= 1;
                        st.mode = Mode::Len;
                        continue;
                    }
                    // process end of block
                    if here.op & 32 != 0 {
                        st.mode = Mode::Type;
                        continue;
                    }
                    // invalid code
                    if here.op & 64 != 0 {
                        st.msg = Some("invalid literal/length code");
                        st.mode = Mode::Bad;
                        continue;
                    }
                    // length code -- get extra bits, if any
                    st.extra = (here.op as u32) & 15;
                    if st.extra != 0 {
                        needbits!(st.extra);
                        st.length += bitsn!(st.extra);
                        dropbits!(st.extra);
                    }
                    // get distance code
                    loop {
                        here = st.distcode_at(bitsn!(st.distbits) as usize);
                        if here.bits as u32 <= bits {
                            break;
                        }
                        pullbyte!();
                    }
                    if (here.op & 0xf0) == 0 {
                        let last = here;
                        loop {
                            here = st.distcode_at(
                                last.val as usize
                                    + (bitsn!(last.bits as u32 + last.op as u32) >> last.bits)
                                        as usize,
                            );
                            if (last.bits + here.bits) as u32 <= bits {
                                break;
                            }
                            pullbyte!();
                        }
                        dropbits!(last.bits);
                    }
                    dropbits!(here.bits);
                    if here.op & 64 != 0 {
                        st.msg = Some("invalid distance code");
                        st.mode = Mode::Bad;
                        continue;
                    }
                    st.offset = here.val as u32;
                    // get distance extra bits, if any
                    st.extra = (here.op as u32) & 15;
                    if st.extra != 0 {
                        needbits!(st.extra);
                        st.offset += bitsn!(st.extra);
                        dropbits!(st.extra);
                    }
                    if st.offset > st.wsize - (if st.whave < st.wsize { r.left } else { 0 }) {
                        st.msg = Some("invalid distance too far back");
                        st.mode = Mode::Bad;
                        continue;
                    }
                    // copy match from window to output
                    loop {
                        room!();
                        let mut copy = st.wsize - st.offset;
                        let mut from;
                        if copy < r.left {
                            from = r.put + copy as usize;
                            copy = r.left - copy;
                        } else {
                            from = r.put - st.offset as usize;
                            copy = r.left;
                        }
                        if copy > st.length {
                            copy = st.length;
                        }
                        st.length -= copy;
                        r.left -= copy;
                        loop {
                            win[r.put] = win[from];
                            r.put += 1;
                            from += 1;
                            copy -= 1;
                            if copy == 0 {
                                break;
                            }
                        }
                        if st.length == 0 {
                            break;
                        }
                    }
                }
                Mode::Done => {
                    // inflate stream terminated properly
                    return Z_STREAM_END;
                }
                Mode::Bad => return Z_DATA_ERROR,
                _ => return Z_STREAM_ERROR, // can't happen, but makes compilers happy
            }
        }
    }
}
